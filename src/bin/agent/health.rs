use crate::core::exit_address;
use anyhow::{Result, ensure};
use futures_util::{StreamExt, stream};
use nodeproxy::{ExitResult, ExitStatus, Socks5, Up};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

// The destination is always the agent's own configured controller. The
// operator can select saved egress profiles but cannot supply a test URL.
fn health_url(agent: &str) -> Result<url::Url> {
    let base = if let Some(rest) = agent.strip_prefix("wss://") {
        format!("https://{rest}")
    } else {
        ensure!(agent.starts_with("ws://127.0.0.1:"), "仅本地测试允许 HTTP");
        agent.replacen("ws://", "http://", 1)
    };
    Ok(url::Url::parse(&base)?.join("/health")?)
}

async fn check(exit: &Socks5, url: &url::Url) -> Result<()> {
    let target = SocketAddr::new(exit_address(exit).await?, exit.port);
    let mut proxy = reqwest::Proxy::all(format!("socks5h://{target}"))?;
    if !exit.user.is_empty() {
        proxy = proxy.basic_auth(&exit.user, &exit.password);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()?;
    let mut response = client.get(url.clone()).send().await?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "主控健康检查未通过"
    );
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(body.len() + chunk.len() <= 2, "返回内容异常");
        body.extend_from_slice(&chunk);
    }
    ensure!(body == b"OK", "主控健康检查未通过");
    Ok(())
}

pub async fn run(
    agent: String,
    request: String,
    exits: BTreeMap<String, Socks5>,
    reply: mpsc::Sender<Up>,
) {
    let Ok(url) = health_url(&agent) else { return };
    let mut batches = stream::iter(exits)
        .map(|(id, exit)| {
            let url = url.clone();
            async move {
                let start = Instant::now();
                // Never return raw network errors or proxy credentials to the UI.
                let status =
                    match tokio::time::timeout(Duration::from_secs(7), check(&exit, &url)).await {
                        Ok(Ok(())) => ExitStatus::Passed,
                        Ok(Err(_)) => ExitStatus::Failed,
                        Err(_) => ExitStatus::Timeout,
                    };
                ExitResult {
                    id,
                    status,
                    ms: start.elapsed().as_millis().max(1) as u32,
                }
            }
        })
        .buffer_unordered(6)
        .chunks(6);
    loop {
        let results = tokio::select! {
            _=reply.closed()=>break,
            values=batches.next()=>match values{Some(v)=>v,None=>break},
        };
        if reply
            .send(Up::ExitResults {
                request: request.clone(),
                results,
            })
            .await
            .is_err()
        {
            break;
        }
    }
}
