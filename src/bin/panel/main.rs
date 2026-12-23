mod actions;
mod exits;
mod nodes;
mod store;
use anyhow::{Context, Result, anyhow, bail, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    extract::{Path, Query, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine;
use nodeproxy::*;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashMap},
    env,
    sync::Arc,
    time::Duration,
};
use store::*;
use tokio::{
    sync::{Mutex, mpsc, oneshot},
    time::timeout,
};
use totp_rs::{Algorithm, TOTP};
use tower_http::services::ServeDir;

type Shared<T> = Arc<Mutex<T>>;
type Pending = HashMap<String, (String, oneshot::Sender<Result<Vec<u16>, String>>)>;
#[derive(Clone)]
struct App {
    pool: PgPool,
    key: [u8; 32],
    url: String,
    data: Shared<Data>,
    peers: Shared<HashMap<String, (String, mpsc::Sender<Down>)>>,
    waiting: Shared<Pending>,
    sessions: Shared<HashMap<String, (String, i64)>>,
    limits: Shared<HashMap<String, (i64, u32)>>,
}
impl App {
    fn script(&self) -> String {
        include_str!("../../../deploy/install.sh").replace("@BASE@", &self.url)
    }
    fn dev(&self) -> bool {
        self.url.starts_with("http://127.0.0.1:")
    }
    async fn user(&self, h: &HeaderMap) -> Result<(String, bool)> {
        ensure!(h.contains_key("x-nodeproxy"), "未登录");
        let user = self
            .sessions
            .lock()
            .await
            .get(&cookie(h))
            .filter(|v| v.1 > now())
            .context("未登录")?
            .0
            .clone();
        let admin = self
            .data
            .lock()
            .await
            .meta
            .accounts
            .get(&user)
            .context("未登录")?
            .admin;
        Ok((user, admin))
    }
}
fn cookie(h: &HeaderMap) -> String {
    hash(
        h.get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .find_map(|p| p.trim().strip_prefix("np="))
            .unwrap_or_default(),
    )
}
struct Error(anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}
type Api = Result<Json<Value>, Error>;
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let msg = if self.0.is::<sqlx::Error>() {
            eprintln!("数据库操作失败 {}", self.0);
            "数据库操作失败".into()
        } else {
            self.0.to_string()
        };
        (
            if msg == "未登录" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::BAD_REQUEST
            },
            Json(json!({"error":msg})),
        )
            .into_response()
    }
}
async fn password(p: String) -> Result<String> {
    ensure!(p.len() >= 12 && p.len() <= 256, "密码长度须为 12–256 字节");
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(p.as_bytes(), &SaltString::generate(&mut rand::rngs::OsRng))
            .map(|h| h.to_string())
            .map_err(|_| anyhow!("密码加密失败"))
    })
    .await?
}
fn otp(name: &str, key: &str) -> Result<TOTP> {
    Ok(TOTP::new(
        Algorithm::SHA1,
        6,
        1,
        30,
        hex::decode(key)?,
        Some("NodeProxy".to_string()),
        name.into(),
    )?)
}
#[derive(Deserialize)]
struct Login {
    user: String,
    password: String,
    #[serde(default)]
    code: String,
}
async fn login(
    State(a): State<App>,
    headers: HeaderMap,
    Json(v): Json<Login>,
) -> Result<Response, Error> {
    if !headers.contains_key("x-nodeproxy") {
        return Err(anyhow!("请求来源无效").into());
    }
    let account = {
        let mut attempts = a.limits.lock().await;
        attempts.retain(|_, x| x.0 > now());
        let entry = attempts
            .entry(
                headers
                    .get("x-real-ip")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("local")
                    .to_string(),
            )
            .or_insert((now() + 60, 0));
        entry.1 += 1;
        if entry.1 > 10 {
            return Err(anyhow!("次数过多，请一分钟后重试").into());
        }
        a.data.lock().await.meta.accounts.get(&v.user).cloned()
    };
    let fail = || anyhow!("账号、密码或验证码不正确");
    let account = account.ok_or_else(fail)?;
    let good = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&account.password).is_ok_and(|h| {
            Argon2::default()
                .verify_password(v.password.as_bytes(), &h)
                .is_ok()
        })
    })
    .await?;
    if !good
        || (!account.totp.is_empty() && !otp(&v.user, &account.totp)?.check_current(&v.code)?)
    {
        return Err(fail().into());
    }
    let raw = token();
    let mut sessions = a.sessions.lock().await;
    sessions.retain(|_, v| v.1 > now());
    sessions.insert(hash(&raw), (v.user, now() + 43200));
    let extra = if a.dev() { "" } else { "; Secure" };
    Ok((
        [(
            header::SET_COOKIE,
            format!("np={raw}; HttpOnly; Path=/; SameSite=Strict; Max-Age=43200{extra}"),
        )],
        Json(json!({"ok":true})),
    )
        .into_response())
}
async fn logout(State(a): State<App>, h: HeaderMap) -> Api {
    a.user(&h).await?;
    a.sessions.lock().await.remove(&cookie(&h));
    Ok(Json(json!({})))
}
#[derive(Deserialize)]
struct Filter {
    server: Option<String>,
}
async fn state(State(a): State<App>, headers: HeaderMap, Query(f): Query<Filter>) -> Api {
    let (user, admin) = a.user(&headers).await?;
    let logs = sqlx::query_as::<_, Audit>(
        "SELECT at,actor,action,server,detail FROM audit ORDER BY seq DESC LIMIT 150",
    )
    .fetch_all(&a.pool)
    .await?;
    let d = a.data.lock().await;
    let s = f
        .server
        .as_deref()
        .and_then(|id| d.servers.get(id))
        .or_else(|| d.servers.values().next());
    let m = &d.meta;
    let jobs: Vec<_> = d
        .servers
        .values()
        .flat_map(|s| {
            s.jobs
                .iter()
                .take(30)
                .map(|j| json!({"server":s.name,"sid":s.id,"job":j}))
        })
        .collect();
    let customers:Vec<_>=m.customers.values().map(|c|json!({"id":c.id,"name":c.name,"last":c.last,"hits":c.hits,"sub":format!("{}/sub/{}",a.url,c.sub),"count":d.servers.values().flat_map(|s|&s.lines).filter(|l|l.customer==c.id).count()})).collect();
    Ok(Json(
        json!({"user":user,"admin":admin,"otp":!m.accounts[&user].totp.is_empty(),
 "accounts":if admin{m.accounts.keys().collect::<Vec<_>>()}else{vec![]},
 "exits":s.map(|s|s.exit_views(admin)).unwrap_or_default(),
 "servers":d.servers.values().map(Server::summary).collect::<Vec<_>>(),"selected":s.map(|s|&s.id),"lines":s.map(|s|s.views()).unwrap_or_default(),
 "jobs":jobs,"customers":customers,"templates":m.templates.values().collect::<Vec<_>>(),"logs":logs,
 "ledger":if admin{&m.ledger[..]}else{&[]},"version":VERSION,"xray":XRAY}),
    ))
}
async fn sub(State(a): State<App>, Path(key): Path<String>) -> Result<Response, Error> {
    let mut d = a.data.lock().await;
    let Some(c) = d.meta.customers.values().find(|c| c.sub == key) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let cid = c.id.clone();
    let mut links = vec![];
    for s in d.servers.values() {
        for l in &s.lines {
            if l.customer == cid
                && s.report.rev == s.rev
                && s.report
                    .usage
                    .get(&l.id)
                    .is_some_and(|u| u.status == "正常" && l.state(u) == "正常")
            {
                links.push(l.link(s.endpoint()));
            }
        }
    }
    let mut m = d.meta.clone();
    let cust = m.customers.get_mut(&cid).unwrap();
    cust.last = now();
    cust.hits += 1;
    a.commit(&mut d, None, Some(m), None).await?;
    Ok(base64::engine::general_purpose::STANDARD
        .encode(links.join("\n"))
        .into_response())
}
#[tokio::main]
async fn main() -> Result<()> {
    let pool = PgPool::connect(&env::var("DATABASE_URL")?).await?;
    sqlx::migrate!().run(&pool).await?;
    let key = secret(&env::var("NP_MASTER_KEY")?)?;
    if env::args().nth(1).as_deref() == Some("restore") {
        return restore(&pool, &key, &env::args().nth(2).context("提供备份文件")?).await;
    }
    let mut data = Data::default();
    let rows: Vec<(String, Vec<u8>)> = sqlx::query_as("SELECT id,payload FROM records")
        .fetch_all(&pool)
        .await?;
    for (id, bytes) in rows {
        if id == "meta" {
            data.meta = open(&key, &bytes)?
        } else {
            let mut s: Server = open(&key, &bytes)?;
            s.seen = 0;
            data.servers.insert(id, s);
        }
    }
    if data.meta.accounts.is_empty() {
        let admin = Account {
            admin: true,
            password: password(env::var("NP_ADMIN_PASSWORD")?).await?,
            ..Default::default()
        };
        data.meta.accounts.insert("admin".into(), admin);
        sqlx::query("INSERT INTO records(id,payload) VALUES('meta',$1)")
            .bind(seal(&key, &data.meta)?)
            .execute(&pool)
            .await?;
    }
    let url = env::var("NP_URL")?.trim_end_matches('/').to_string();
    let u = url::Url::parse(&url)?;
    ensure!(
        u.origin().ascii_serialization() == url
            && !url.contains('\'')
            && (url.starts_with("https://") || url.starts_with("http://127.0.0.1:")),
        "NP_URL 需要 HTTPS 域名"
    );
    let app = App {
        pool,
        key,
        url,
        data: Arc::new(Mutex::new(data)),
        peers: Default::default(),
        waiting: Default::default(),
        sessions: Default::default(),
        limits: Default::default(),
    };
    let b = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = b.backup().await {
                eprintln!("备份失败 {e}")
            }
            tokio::time::sleep(Duration::from_secs(86400)).await;
        }
    });
    let router = Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/api/v1/login", post(login))
        .route("/api/v1/logout", post(logout))
        .route("/api/v1/state", get(state))
        .route("/api/v1/action", post(actions::action))
        .route("/agent/enroll", post(nodes::enroll))
        .route("/sub/{key}", get(sub))
        .route(
            "/install.sh",
            get(|State(a): State<App>| async move { a.script() }),
        )
        .route(
            "/agent",
            get(|State(a): State<App>, ws: WebSocketUpgrade| async move {
                ws.max_message_size(4 * 1024 * 1024)
                    .on_upgrade(move |s| async move {
                        if let Err(e) = nodes::connected(a, s).await {
                            eprintln!("Agent 已断开 {e}")
                        }
                    })
            }),
        )
        .nest_service("/packages", ServeDir::new("deploy/packages"))
        .fallback_service(ServeDir::new("web/dist"))
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        ))
        .with_state(app);
    let bind = env::var("NP_BIND").unwrap_or("127.0.0.1:8080".into());
    ensure!(!bypass_tls(&bind), "开发模式仅允许监听回环地址");
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!("NodeProxy {VERSION} on {bind}");
    axum::serve(listener, router).await?;
    Ok(())
}
fn bypass_tls(bind: &str) -> bool {
    env::var("NP_URL")
        .unwrap_or_default()
        .starts_with("http://")
        && !bind.starts_with("127.0.0.1:")
}
