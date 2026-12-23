use super::*;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{StreamExt, stream};
use russh::{ChannelMsg, client, keys::*};
use zeroize::Zeroizing;

// Only the installer may propose a replacement. Regular reconnects use the
// per-machine key and cannot initiate a takeover, even after a panel restart.
pub async fn enroll(State(app): State<App>, headers: HeaderMap, Json(h): Json<Hello>) -> Api {
    let mut d = app.data.lock().await;
    let mut s = d
        .servers
        .get(&h.id)
        .filter(|s| {
            !h.token.is_empty()
                && ((!s.install_token.is_empty() && hash(&h.token) == hash(&s.install_token))
                    || (s.key.is_empty()
                        && s.install_token.is_empty()
                        && s.until > now()
                        && s.code == hash(&h.token)))
        })
        .context("安装命令无效或已重置")?
        .clone();
    secret(&h.key)?;
    let key = hash(&h.key);
    if key == s.key {
        return Ok(Json(json!({"state":"active"})));
    }
    // The bundled Caddy overwrites X-Real-IP using the TCP peer. A manually
    // configured initial IP stays authoritative, including on NAT hosts.
    let source = headers
        .get("x-real-ip")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.parse::<std::net::IpAddr>().ok())
        .map(|ip| ip.to_canonical())
        .filter(|ip| public_ip(*ip) || (app.dev() && ip.is_loopback()));
    let replacement = !s.key.is_empty();
    let host = source
        .filter(|_| replacement)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| s.host.clone());
    if d.servers
        .values()
        .any(|other| other.id != s.id && other.host == host)
    {
        return Err(anyhow!("新 IP 已关联另一台服务器").into());
    }
    s.candidate = key;
    s.until = 0;
    s.code.clear();
    s.candidate_host = host.clone();
    s.install = if replacement {
        "新机器正在接入，等待节点检查"
    } else {
        "等待 Agent 启动"
    }
    .into();
    app.commit(
        &mut d,
        Some(s),
        None,
        Some(("installer", "安装申请", &host)),
    )
    .await?;
    Ok(Json(json!({"state":"pending"})))
}

async fn prepare(socket: &mut WebSocket, s: &Server) -> Result<Report> {
    let mut config = s.config();
    let nonce = id();
    config.handoff = nonce.clone();
    socket
        .send(Message::Text(
            serde_json::to_string(&Down::sync(config))?.into(),
        ))
        .await?;
    loop {
        match socket.recv().await.context("新机器已断开")?? {
            Message::Text(t) => {
                if let Up::Heartbeat(r) = serde_json::from_str(&t)?
                    && r.handoff == nonce
                    && r.rev == s.rev
                    && r.error.is_empty()
                {
                    return Ok(r);
                }
            }
            Message::Close(_) => bail!("新机器已断开"),
            _ => {}
        }
    }
}

pub async fn connected(app: App, mut socket: WebSocket) -> Result<()> {
    let Some(Ok(Message::Text(text))) = timeout(Duration::from_secs(10), socket.recv()).await?
    else {
        bail!("需要认证")
    };
    let h: Hello = serde_json::from_str(&text)?;
    let _ = secret(&h.key)?;
    let node = h.id;
    let (tx, mut rx) = mpsc::channel(10);
    let generation = id();
    {
        let mut d = app.data.lock().await;
        let mut s = d.servers.get(&node).context("服务器不存在")?.clone();
        let device = hash(&h.key);
        if device == s.candidate {
            drop(d);
            // Keep the old connection active until the new core has actually
            // bound the requested ports. Never wait on network I/O under the lock.
            let mut report = timeout(Duration::from_secs(45), prepare(&mut socket, &s)).await??;
            d = app.data.lock().await;
            let current = d.servers.get(&node).context("服务器已移除")?;
            ensure!(
                current.candidate == device && current.rev == s.rev,
                "安装申请或配置已变更"
            );
            // Include any final samples that arrived from the original host
            // while the candidate was binding its ports.
            for (id, u) in &mut report.usage {
                if let (Some(before), Some(latest)) =
                    (s.report.usage.get(id), current.report.usage.get(id))
                    && (u.reset, u.month) == (latest.reset, latest.month)
                    && (before.reset, before.month) == (latest.reset, latest.month)
                {
                    u.up += latest.up.saturating_sub(before.up);
                    u.down += latest.down.saturating_sub(before.down);
                    u.last = u.last.max(latest.last);
                }
            }
            s = current.clone();
            let failed = s.lines.iter().any(|l| {
                report
                    .usage
                    .get(&l.id)
                    .is_none_or(|u| !u.error.is_empty() || u.status != l.state(u))
            });
            if failed {
                s.install = "接入失败，请检查新机端口和核心配置，原机器保持不变".into();
                s.candidate.clear();
                s.candidate_host.clear();
                app.commit(
                    &mut d,
                    Some(s),
                    None,
                    Some(("agent", "接入失败", "端口或配置异常")),
                )
                .await?;
                bail!("新机未就绪")
            }
            ensure!(
                !d.servers
                    .values()
                    .any(|other| other.id != node && other.host == s.candidate_host),
                "目标地址已使用"
            );
            let event = if s.key.is_empty() { "注册" } else { "迁移" };
            let detail = format!("{} → {}", s.host, s.candidate_host);
            s.host = std::mem::take(&mut s.candidate_host);
            s.key = std::mem::take(&mut s.candidate);
            s.code.clear();
            s.until = 0;
            if event == "迁移" {
                s.pin.clear();
            }
            s.checks.clear();
            s.exit_run = None;
            s.exit_health.clear();
            s.install = format!("已{event}");
            report.handoff.clear();
            s.update(report);
            app.commit(
                &mut d,
                Some(s.clone()),
                None,
                Some(("agent", event, &detail)),
            )
            .await?;
        } else if s.key.is_empty() {
            // Allow an already-issued, unexpired legacy installer to finish once.
            ensure!(
                s.install_token.is_empty()
                    && s.until > now()
                    && !h.token.is_empty()
                    && s.code == hash(&h.token),
                "令牌失效"
            );
            s.key = hash(&h.key);
            s.code.clear();
            s.until = 0;
            s.install = "已注册".into();
            app.commit(&mut d, Some(s.clone()), None, Some(("agent", "注册", "")))
                .await?;
        } else {
            ensure!(s.key == device, "身份无效")
        }
        tx.try_send(Down::sync(s.config()))
            .map_err(|_| anyhow!("队列繁忙"))?;
        if let Some(current) = d.servers.get_mut(&node) {
            current.exit_run = None;
        }
        app.peers
            .lock()
            .await
            .insert(node.clone(), (generation.clone(), tx));
    }
    let result = exchange(&app, &node, &generation, &mut socket, &mut rx).await;
    let mut d = app.data.lock().await;
    let mut peers = app.peers.lock().await;
    if peers.get(&node).is_some_and(|p| p.0 == generation) {
        peers.remove(&node);
        if let Some(s) = d.servers.get_mut(&node) {
            s.seen = s.seen.min(now() - 36);
            s.exit_run = None;
        }
    }
    result
}
async fn exchange(
    app: &App,
    node: &str,
    generation: &str,
    socket: &mut WebSocket,
    rx: &mut mpsc::Receiver<Down>,
) -> Result<()> {
    let mut ping = tokio::time::interval(Duration::from_secs(15));
    let mut last = now();
    loop {
        let outbound = tokio::select! {
            _ = ping.tick() => {
                ensure!(now() - last < 45, "心跳超时");
                Message::Ping(vec![].into())
            }
            cmd = rx.recv() => {
                let command = cmd.context("连接被替换")?;
                Message::Text(serde_json::to_string(&command)?.into())
            }
            msg = socket.recv() => {
                let msg = msg.context("断线")??;
                let Message::Text(text) = msg else {
                    if matches!(msg, Message::Close(_)) { break; }
                    continue
                };
                match serde_json::from_str::<Up>(&text)? {
                    Up::ExitResults {request, results} => {
                        exits::record(app,node,generation,&request,results).await?;
                        continue
                    }
                    Up::Checked { request, result } => {
                        let mut map = app.waiting.lock().await;
                        if map.get(&request).is_some_and(|v| v.0 == node) {
                            let _ = map.remove(&request).unwrap().1.send(result);
                        }
                        continue
                    }
                    Up::Heartbeat(report) => {
                        last = now();
                        let Some(sync) = heartbeat(app, node, generation, report).await? else { continue };
                        Message::Text(serde_json::to_string(&sync)?.into())
                    }
                }
            }
        };
        timeout(Duration::from_secs(10), socket.send(outbound)).await??;
    }
    Ok(())
}

async fn heartbeat(app: &App, node: &str, generation: &str, r: Report) -> Result<Option<Down>> {
    let mut d = app.data.lock().await;
    ensure!(
        app.peers
            .lock()
            .await
            .get(node)
            .is_some_and(|p| p.0 == generation),
        "会话失效"
    );
    let mut s = d.servers.get(node).context("已移除")?.clone();
    if !r.handoff.is_empty() {
        return Ok(None);
    }
    if r.rev != s.rev && r.error.is_empty() {
        return Ok(Some(Down::sync(s.config())));
    }
    let ports: Vec<_> = s
        .lines
        .iter()
        .filter(|l| {
            !s.checks.contains_key(&l.id) && r.usage.get(&l.id).is_some_and(|u| u.status == "正常")
        })
        .map(|l| (l.id.clone(), l.port))
        .collect();
    let host = s.host.clone();
    s.update(r);
    let rev = s.rev;
    app.commit(&mut d, Some(s), None, None).await?;
    drop(d);
    if !ports.is_empty() {
        tokio::spawn(check_ports(app.clone(), node.to_owned(), host, rev, ports));
    }
    Ok(None)
}

async fn check_ports(app: App, node: String, host: String, rev: u64, ports: Vec<(String, u16)>) {
    let Ok(ip) = host.parse::<std::net::IpAddr>() else {
        return;
    };
    if !public_ip(ip) {
        return;
    }
    let results = stream::iter(ports)
        .map(|(id, port)| async move {
            let ok = matches!(
                timeout(
                    Duration::from_secs(2),
                    tokio::net::TcpStream::connect((ip, port))
                )
                .await,
                Ok(Ok(_))
            );
            (id, ok)
        })
        .buffer_unordered(25)
        .collect::<Vec<_>>()
        .await;
    let mut d = app.data.lock().await;
    if let Some(mut s) = d
        .servers
        .get(&node)
        .cloned()
        .filter(|s| s.rev == rev && s.host == host)
    {
        s.checks.extend(results);
        let _ = app.commit(&mut d, Some(s), None, None).await;
    }
}
impl App {
    pub async fn probe(&self, s: &Server, p: Probe) -> Result<Vec<u16>> {
        let (tx, rx) = oneshot::channel();
        let request = p.request.clone();
        let peers = self.peers.lock().await;
        let (_, peer) = peers.get(&s.id).context("节点离线，无法预检")?;
        self.waiting
            .lock()
            .await
            .insert(request.clone(), (s.id.clone(), tx));
        let sent = peer.try_send(Down::Check(p)).is_ok();
        drop(peers);
        let result = if sent {
            timeout(Duration::from_secs(12), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
        } else {
            None
        };
        self.waiting.lock().await.remove(&request);
        result.context("节点预检超时")?.map_err(|e| anyhow!(e))
    }
}
struct Verify {
    expected: String,
    seen: Arc<std::sync::Mutex<String>>,
}
impl client::Handler for Verify {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fp = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        *self.seen.lock().unwrap() = fp.clone();
        Ok(fp == self.expected)
    }
}
pub async fn fingerprint(host: &str, port: u16) -> Result<String> {
    let seen = Arc::new(std::sync::Mutex::new(String::new()));
    let handler = Verify {
        expected: String::new(),
        seen: seen.clone(),
    };
    let _ = timeout(
        Duration::from_secs(10),
        client::connect(Arc::new(client::Config::default()), (host, port), handler),
    )
    .await?;
    let fp = seen.lock().unwrap().clone();
    ensure!(!fp.is_empty(), "无法读取主机指纹，请检查 SSH 端口");
    Ok(fp)
}
async fn progress(app: &App, node: &str, msg: &str) -> Result<()> {
    let mut d = app.data.lock().await;
    let mut s = d.servers.get(node).context("机器不存在")?.clone();
    if s.key.is_empty() {
        s.install = msg.into();
        app.commit(&mut d, Some(s), None, Some(("ssh", "安装", msg)))
            .await?;
    }
    Ok(())
}
pub struct Credentials {
    pub user: String,
    pub password: Zeroizing<String>,
    pub key: bool,
    pub port: u16,
}
pub async fn install(app: App, s: Server, cred: Credentials, code: String) {
    let work = async {
        let handler = Verify {
            expected: s.pin.clone(),
            seen: Default::default(),
        };
        let mut session = client::connect(
            Arc::new(client::Config::default()),
            (s.host.as_str(), cred.port),
            handler,
        )
        .await
        .context("SSH 连接失败或指纹已改变")?;
        let auth = if cred.key {
            let private = decode_secret_key(&cred.password, None).context("无法解析私钥")?;
            let alg = session.best_supported_rsa_hash().await?.flatten();
            session
                .authenticate_publickey(
                    cred.user,
                    PrivateKeyWithHashAlg::new(Arc::new(private), alg),
                )
                .await?
        } else {
            session
                .authenticate_password(cred.user, cred.password.to_string())
                .await?
        };
        drop(cred.password);
        ensure!(auth.success(), "SSH 认证失败");
        progress(&app, &s.id, "已连接，开始安装").await?;
        let mut channel = session.channel_open_session().await?;
        channel
            .exec(
                true,
                "if [ \"$(id -u)\" = 0 ]; then bash -s; else sudo -n bash -s; fi",
            )
            .await?;
        let script = format!(
            "set -eu\nset -- --id '{}' --token '{}'\n{}",
            s.id,
            code,
            app.script()
        );
        channel.data(script.as_bytes()).await?;
        channel.eof().await?;
        let mut exit = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::ExitStatus { exit_status } => exit = Some(exit_status),
                ChannelMsg::Data { data } => {
                    for (marker, msg) in [
                        ("NP_CHECK", "正在检查系统"),
                        ("NP_FETCH", "正在下载并校验安装包"),
                        ("NP_START", "正在启动服务"),
                    ] {
                        if String::from_utf8_lossy(&data).contains(marker) {
                            progress(&app, &s.id, msg).await?
                        }
                    }
                }
                _ => {}
            }
        }
        match exit {
            Some(0) => Ok("已安装，等待注册"),
            Some(20) => bail!("已有 Xray 或 3x-ui，已跳过"),
            Some(21) => bail!("系统或架构不支持"),
            Some(23) => bail!("节点包下载失败，请检查节点到主控的网络"),
            _ => bail!("安装失败，检查权限、网络或安装包"),
        }
    };
    let status = match timeout(Duration::from_secs(600), work).await {
        Ok(Ok(v)) => v.to_string(),
        Ok(Err(e)) => format!("失败 · {e}"),
        Err(_) => "失败 · 安装超时".into(),
    };
    let _ = progress(&app, &s.id, &status).await;
}
