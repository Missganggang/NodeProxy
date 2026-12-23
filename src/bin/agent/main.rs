mod core;
mod health;
use anyhow::{Context, Result, ensure};
use futures_util::{SinkExt, StreamExt};
use nodeproxy::*;
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use std::{env, net::TcpListener, sync::Arc, time::Duration};
use sysinfo::{Disks, System};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};

async fn probe(p: &Probe) -> Result<Vec<u16>> {
    let name = normalize_site(&p.site)?;
    let addrs: Vec<_> = tokio::net::lookup_host((name.as_str(), p.site_port))
        .await?
        .collect();
    ensure!(
        !addrs.is_empty() && addrs.iter().all(|a| public_ip(a.ip())),
        "借用站点必须解析到公网地址"
    );
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[allow(deprecated)] // Use the same provider as the WebSocket client.
    let mut cfg = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&tokio_rustls::rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let socket = tokio::net::TcpStream::connect(addrs.as_slice())
        .await
        .context("节点无法连接借用站点")?;
    TlsConnector::from(Arc::new(cfg))
        .connect(name.try_into()?, socket)
        .await
        .context("借用站点 TLS 1.3 或证书检查失败")?;
    if p.count == 0 {
        return Ok(vec![]);
    }
    let listen = core::local_bind().unwrap_or(std::net::Ipv4Addr::UNSPECIFIED);
    allocate(p, |port| TcpListener::bind((listen, port)).is_ok())
}
// Old agents understand only the tuple format. They must never interpret
// saved SOCKS5 bindings as direct connections after a binary rollback.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Cache<C, R> {
    Direct(C, R),
    Routed { config: C, report: R },
}
fn cache<'a>(c: &'a Config, r: &'a Report) -> Cache<&'a Config, &'a Report> {
    if c.lines.iter().any(|l| !l.exit_id.is_empty()) {
        Cache::Routed {
            config: c,
            report: r,
        }
    } else {
        Cache::Direct(c, r)
    }
}
#[test]
fn old_cache_format_cannot_downgrade_routed_nodes() {
    let mut c = Config::default();
    let r = Report::default();
    c.lines.push(Line::new(12345));
    let key = [7; 32];
    let direct = seal(&key, &cache(&c, &r)).unwrap();
    assert!(open::<(Config, Report)>(&key, &direct).is_ok());
    c.lines[0].exit_id = id();
    let routed = seal(&key, &cache(&c, &r)).unwrap();
    assert!(open::<(Config, Report)>(&key, &routed).is_err());
    assert!(matches!(
        open::<Cache<Config, Report>>(&key, &routed),
        Ok(Cache::Routed { .. })
    ));
    assert!(matches!(Down::sync(c), Down::Routed(_)));
}
async fn save(db: &SqlitePool, key: &[u8; 32], c: &Config, r: &Report) -> Result<()> {
    sqlx::query("INSERT OR REPLACE INTO local_state(id,body) VALUES(1,?)")
        .bind(seal(key, &cache(c, r))?)
        .execute(db)
        .await?;
    Ok(())
}
fn inspect_firewall() -> String {
    if let Ok(state) = env::var("NP_UFW") {
        return if state == "active" {
            "安装时 UFW 已开启，请核对放行端口"
        } else {
            "安装时 UFW 未开启"
        }
        .into();
    }
    let Ok(res) = std::process::Command::new("ufw")
        .arg("status")
        .env("LC_ALL", "C")
        .output()
    else {
        return "未检测到 UFW".into();
    };
    let text = String::from_utf8_lossy(&res.stdout);
    if text.starts_with("Status: active") {
        "UFW 已开启，请核对放行端口"
    } else if text.starts_with("Status: inactive") {
        "UFW 未开启"
    } else {
        "无法读取 UFW"
    }
    .into()
}

async fn worker(
    db: SqlitePool,
    key: [u8; 32],
    mut c: Config,
    mut r: Report,
    mut changes: mpsc::Receiver<Config>,
    output: watch::Sender<Report>,
) -> Result<()> {
    let mut sys = System::new();
    let mut timer = tokio::time::interval(Duration::from_secs(10));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let api = env::var("XRAY_PORT")
        .unwrap_or("10085".into())
        .parse::<u16>()?
        .to_string();
    r.version = VERSION.into();
    r.exit_checks = true;
    r.firewall = inspect_firewall();
    r.xray = std::process::Command::new(env::var("XRAY_BIN").unwrap_or("xray".into()))
        .arg("version")
        .output()
        .ok()
        .and_then(|v| String::from_utf8(v.stdout).ok())
        .and_then(|s| s.split_whitespace().nth(1).map(String::from))
        .unwrap_or_default();
    let mut staging = None::<tokio::time::Instant>;
    loop {
        tokio::select! {
        _=timer.tick()=>{
            // An interrupted or superseded installation may not keep serving.
            if staging.is_some_and(|at|at.elapsed() > Duration::from_secs(50)) {
                c = Config::default();
                staging = None;
            }
        },
        Some(new) = changes.recv() => {
            // Only an explicit installation imports the panel's billing baseline.
            // A normal reconnect must keep locally collected offline traffic.
            if !new.handoff.is_empty() || staging.is_some() {
                for (id, baseline) in &new.baseline {
                    let local = r.usage.entry(id.clone()).or_default();
                    local.up = baseline.up;
                    local.down = baseline.down;
                    local.last = baseline.last;
                    local.reset = baseline.reset;
                    local.month = baseline.month;
                }
            }
            c = new;
            staging = (!c.handoff.is_empty()).then(tokio::time::Instant::now);
            if staging.is_none() {save(&db,&key,&c,&r).await?;}
        }
        }
        sys.refresh_memory();
        sys.refresh_cpu_all();
        r.cpu = sys.global_cpu_usage();
        r.memory = 100. * sys.used_memory() as f32 / sys.total_memory().max(1) as f32;
        r.disk = Disks::new_with_refreshed_list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| 100. - 100. * d.available_space() as f32 / d.total_space() as f32)
            .fold(0., f32::max);
        r.uptime = System::uptime();
        r.error = match core::reconcile(&c, &mut r, &api).await {
            Ok(()) => String::new(),
            Err(e) => format!("Xray 同步失败 {e}"),
        };
        r.handoff = c.handoff.clone();
        if staging.is_some() && r.usage.values().any(|u| !u.error.is_empty()) {
            // Undo partial port creation before reporting a rejected migration.
            c = Config::default();
            let _ = core::reconcile(&c, &mut Report::default(), &api).await;
            staging = None;
        } else if staging.is_none() {
            save(&db, &key, &c, &r).await?;
        }
        output.send_replace(r.clone());
    }
}

async fn session(
    url: &str,
    hello: &Hello,
    changes: &mpsc::Sender<Config>,
    mut reports: watch::Receiver<Report>,
) -> Result<()> {
    let (mut socket, _) = timeout(Duration::from_secs(15), connect_async(url)).await??;
    socket
        .send(Message::text(serde_json::to_string(hello)?))
        .await?;
    let (tx, mut rx) = mpsc::channel(4);
    let mut last = tokio::time::Instant::now();
    loop {
        let data = tokio::select! {
            msg = socket.next() => {
                let msg = msg.context("断开")??;
                last = tokio::time::Instant::now();
                match msg {
                    Message::Text(t) => match serde_json::from_str::<Down>(&t)? {
                        Down::Sync(c) | Down::Routed(c) => changes.send(c).await?,
                        Down::CheckExits {request,exits} => {
                            tokio::spawn(health::run(url.to_owned(),request,exits,tx.clone()));
                        }
                        Down::Check(p) => {
                            let reply = tx.clone();
                            tokio::spawn(async move {
                                let result = match timeout(Duration::from_secs(9), probe(&p)).await {
                                    Ok(r) => r.map_err(|e| e.to_string()),
                                    Err(_) => Err("站点检测超时".into()),
                                };
                                let _ = reply.send(Up::Checked { request:p.request, result }).await;
                            });
                        }
                    },
                    Message::Close(_) => anyhow::bail!("连接已关闭"),
                    _ => {}
                }
                continue
            }
            Some(msg) = rx.recv() => msg,
            changed = reports.changed() => {
                changed?;
                Up::Heartbeat(reports.borrow_and_update().clone())
            }
        };
        ensure!(last.elapsed() < Duration::from_secs(55), "主控超时");
        timeout(
            Duration::from_secs(10),
            socket.send(Message::text(serde_json::to_string(&data)?)),
        )
        .await??;
    }
}
#[tokio::main]
async fn main() -> Result<()> {
    let url = env::var("NP_URL")?;
    ensure!(
        url.starts_with("wss://") || url.starts_with("ws://127.0.0.1:"),
        "需使用 WSS"
    );
    let hello = Hello {
        id: env::var("NP_ID")?,
        key: env::var("NP_KEY")?,
        token: env::var("NP_TOKEN").unwrap_or_default(),
    };
    let key = secret(&hello.key)?;
    let db = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(env::var("NP_DB").unwrap_or("agent.db".into()))
            .create_if_missing(true),
    )
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS local_state(id INTEGER PRIMARY KEY,body BLOB NOT NULL)",
    )
    .execute(&db)
    .await?;
    let buf: Option<Vec<u8>> = sqlx::query_scalar("SELECT body FROM local_state WHERE id=1")
        .fetch_optional(&db)
        .await?;
    let (c, r) = match buf
        .map(|b| open::<Cache<Config, Report>>(&key, &b))
        .transpose()?
    {
        Some(
            Cache::Direct(c, r)
            | Cache::Routed {
                config: c,
                report: r,
            },
        ) => (c, r),
        None => (Config::default(), Report::default()),
    };
    let (changes, rx) = mpsc::channel(4);
    let (output, reports) = watch::channel(r.clone());
    let mut job = tokio::spawn(worker(db, key, c, r, rx, output));
    loop {
        tokio::select! {
        result=&mut job=>return result?,
        result=session(&url,&hello,&changes,reports.clone())=>if let Err(e)=result{eprintln!("主控连接中断 {e}")}
        }
        tokio::time::sleep(Duration::from_secs(4)).await;
    }
}
