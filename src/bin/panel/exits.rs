use super::*;
use serde::Serialize;
use std::{collections::HashSet, net::IpAddr};

#[derive(Clone, Serialize, Deserialize)]
pub struct Health {
    pub status: ExitStatus,
    pub ms: u32,
    pub at: i64,
}

// In-flight checks belong to one live session. Never restore them from backup.
#[derive(Clone)]
pub struct Run {
    request: String,
    generation: String,
    until: i64,
    pending: HashSet<String>,
}

impl Server {
    pub fn next_exit_order(&self) -> u64 {
        self.exits.values().map(|e| e.order).max().unwrap_or(0) + 1
    }
    pub fn ordered_exits(&self) -> Vec<(&String, &Socks5)> {
        let mut list: Vec<_> = self.exits.iter().collect();
        list.sort_by(|(_, a), (_, b)| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
        list
    }
    pub fn checking(&self, key: &str) -> bool {
        self.exit_run
            .as_ref()
            .is_some_and(|run| run.until > now() && run.pending.contains(key))
    }
    pub fn clear_health(&mut self, key: &str) {
        self.exit_health.remove(key);
        if let Some(run) = &mut self.exit_run {
            run.pending.remove(key);
        }
    }
}

fn parse(row: &str, dev: bool) -> Result<(String, u16, &str, &str)> {
    let (host, rest) = if let Some(v) = row.strip_prefix('[') {
        v.split_once("]:").context("IPv6 地址请使用方括号")?
    } else {
        row.split_once(':').context("请使用 IP:端口:账号:密码")?
    };
    let ip = host
        .trim()
        .parse::<IpAddr>()
        .context("IP 格式错误，IPv6 地址请使用方括号")?
        .to_canonical();
    ensure!(public_ip(ip) || (dev && ip.is_loopback()), "仅允许公网 IP");
    // Split only the first two separators after the host. Passwords may contain colons.
    let mut parts = rest.splitn(3, ':');
    let port = parts
        .next()
        .unwrap_or_default()
        .trim()
        .parse::<u16>()
        .context("端口应在 1–65535 之间")?;
    ensure!(port != 0, "端口应在 1–65535 之间");
    let user = parts.next().context("缺少账号和密码，免认证请以 :: 结尾")?;
    let password = parts.next().context("缺少密码，免认证请以 :: 结尾")?;
    ensure!(
        user.is_empty() == password.is_empty()
            && user.len() <= 255
            && password.len() <= 255
            && !user.chars().chain(password.chars()).any(char::is_control),
        "账号和密码需同时填写或同时留空，每项最多 255 字节，不可含控制字符"
    );
    Ok((ip.to_string(), port, user, password))
}

pub fn import(
    s: &mut Server,
    entries: &str,
    prefix: &str,
    dev: bool,
) -> Result<(Vec<String>, usize)> {
    let prefix = if prefix.trim().is_empty() {
        "落地"
    } else {
        prefix.trim()
    };
    ensure!(
        prefix.len() <= 120 && !prefix.chars().any(char::is_control),
        "名称前缀无效或过长"
    );
    ensure!(entries.len() <= 512 * 1024, "内容过长，单次最多导入 500 条");
    let mut batch = Vec::new();
    let mut duplicates = 0;
    let mut names: HashSet<_> = s.exits.values().map(|e| e.name.clone()).collect();
    let mut known: HashMap<_, _> = s
        .exits
        .values()
        .map(|e| {
            (
                (e.host.clone(), e.port, e.user.as_str()),
                e.password.as_str(),
            )
        })
        .collect();
    let mut seq = 1;
    let first_order = s.next_exit_order();
    for (i, row) in entries.trim_start_matches('\u{feff}').lines().enumerate() {
        if row.trim().is_empty() {
            continue;
        }
        ensure!(batch.len() + duplicates < 500, "单次最多导入 500 条");
        let (host, port, user, password) =
            parse(row.trim_start(), dev).map_err(|e| anyhow!("第 {} 行，{}", i + 1, e))?;
        if let Some(existing) = known.insert((host.clone(), port, user), password) {
            ensure!(
                existing == password,
                "第 {} 行与已有地址和账号重复且密码不同，请单独编辑",
                i + 1
            );
            duplicates += 1;
            continue;
        }
        let name = loop {
            let value = format!("{prefix}-{seq:03}");
            seq += 1;
            if names.insert(value.clone()) {
                break value;
            }
        };
        batch.push(Socks5 {
            name,
            host,
            port,
            user: user.into(),
            password: password.into(),
            order: first_order + batch.len() as u64,
            revision: id(),
        });
    }
    ensure!(!batch.is_empty() || duplicates > 0, "请至少填写一条落地");
    let mut ids = Vec::with_capacity(batch.len());
    for exit in batch {
        let key = id();
        s.exits.insert(key.clone(), exit);
        ids.push(key);
    }
    Ok((ids, duplicates))
}

#[derive(Serialize)]
pub struct Plan {
    pub ids: Vec<String>,
    pub names: Vec<String>,
    pub digest: String,
}

pub fn plan(s: &Server, count: usize, pool: &[String], passed_only: bool) -> Result<Plan> {
    ensure!(s.report.routing, "请先升级节点服务器以支持 SOCKS5");
    let pool_set: HashSet<_> = pool.iter().collect();
    ensure!(
        pool_set.len() == pool.len() && pool.iter().all(|id| s.exits.contains_key(id)),
        "所选落地有重复或已变化，请重新选择"
    );
    let mut used: HashSet<_> = s
        .lines
        .iter()
        .filter_map(|l| s.exits.get(&l.exit_id))
        .map(|e| (&e.host, e.port, &e.user))
        .collect();
    let mut ids = Vec::new();
    let mut names = Vec::new();
    let mut revisions = Vec::new();
    for (key, e) in s.ordered_exits() {
        if (!pool.is_empty() && !pool_set.contains(key)) || s.checking(key) {
            continue;
        }
        match s.exit_health.get(key) {
            Some(h) if h.status != ExitStatus::Passed => continue,
            None if passed_only => continue,
            _ => {}
        }
        if !used.insert((&e.host, e.port, &e.user)) {
            continue;
        }
        ids.push(key.clone());
        names.push(e.name.clone());
        revisions.push(&e.revision);
        if ids.len() == count {
            break;
        }
    }
    ensure!(
        ids.len() == count,
        "需要 {count} 个不同的空闲落地，当前仅 {} 个符合条件，请补充落地或调整数量",
        ids.len()
    );
    let digest = hash(&serde_json::to_string(&(&s.id, &ids, &names, revisions))?);
    Ok(Plan { ids, names, digest })
}

pub async fn start(
    a: &App,
    d: &mut Data,
    mut s: Server,
    user: &str,
    ids: Vec<String>,
) -> Result<Value> {
    ensure!(
        s.online() && s.report.exit_checks,
        "请先让节点服务器上线并升级至 v0.1.3 或更新版本"
    );
    ensure!((1..=500).contains(&ids.len()), "一次可检测 1–500 个落地");
    let (generation, tx) = a
        .peers
        .lock()
        .await
        .get(&s.id)
        .cloned()
        .context("节点服务器未连接")?;
    ensure!(
        !s.exit_run
            .as_ref()
            .is_some_and(|r| r.generation == generation
                && r.until > now()
                && !r.pending.is_empty()),
        "当前服务器已有检测任务"
    );
    let mut exits = BTreeMap::new();
    for key in &ids {
        let exit = s.exits.get(key).context("请选择当前服务器已保存的落地")?;
        ensure!(
            exits.insert(key.clone(), exit.clone()).is_none(),
            "选择中存在重复落地"
        );
        s.exit_health.remove(key);
    }
    let permit = tx
        .try_reserve_owned()
        .map_err(|_| anyhow!("节点队列忙，请稍后重试"))?;
    let request = id();
    let count = ids.len();
    s.exit_run = Some(Run {
        request: request.clone(),
        generation,
        until: now() + count.div_ceil(6) as i64 * 8 + 30,
        pending: ids.into_iter().collect(),
    });
    a.commit(
        d,
        Some(s),
        None,
        Some((user, "check-exits", &format!("检测 {count} 个落地"))),
    )
    .await?;
    permit.send(Down::CheckExits { request, exits });
    Ok(json!({"count":count}))
}

pub async fn record(
    a: &App,
    node: &str,
    generation: &str,
    request: &str,
    results: Vec<ExitResult>,
) -> Result<()> {
    let mut d = a.data.lock().await;
    let Some(mut s) = d.servers.get(node).cloned() else {
        return Ok(());
    };
    let Some(run) = &mut s.exit_run else {
        return Ok(());
    };
    if run.request != request || run.generation != generation || run.until <= now() {
        return Ok(());
    }
    for result in results {
        if run.pending.remove(&result.id) {
            s.exit_health.insert(
                result.id,
                Health {
                    status: result.status,
                    ms: result.ms,
                    at: now(),
                },
            );
        }
    }
    if run.pending.is_empty() {
        s.exit_run = None;
    }
    a.commit(&mut d, Some(s), None, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_is_atomic_and_preserves_passwords_and_order() -> Result<()> {
        let mut s = Server::default();
        let rows = "\u{feff}127.0.0.1:1080:one:p:a:ss\r\n\r\n[::1]:1081::\n";
        assert!(import(&mut s, &format!("{rows}invalid"), "test", true).is_err());
        assert!(s.exits.is_empty());
        assert!(import(&mut s, rows, "", false).is_err());
        let (ids, skipped) = import(&mut s, rows, "test", true)?;
        assert_eq!((ids.len(), skipped), (2, 0));
        assert_eq!(s.exits[&ids[0]].password, "p:a:ss");
        assert!(s.exits[&ids[1]].user.is_empty());
        assert_eq!(import(&mut s, rows, "", true)?.1, 2);
        assert!(import(&mut s, "127.0.0.1:1080:one:changed", "", true).is_err());
        let restored: Server = open(&[1; 32], &seal(&[1; 32], &s)?)?;
        assert_eq!(restored.ordered_exits()[0].0, &ids[0]);
        assert!(!serde_json::to_string(&restored.exit_views(true))?.contains("p:a:ss"));
        assert!(restored.config().exits.is_empty());
        Ok(())
    }

    #[test]
    fn allocation_excludes_bound_failed_and_pending_and_detects_changes() -> Result<()> {
        let mut s = Server::default();
        s.report.routing = true;
        let entries = (1..=6)
            .map(|n| format!("127.0.0.1:108{n}::"))
            .collect::<Vec<_>>()
            .join("\n");
        let (ids, _) = import(&mut s, &entries, "test", true)?;
        let mut line = Line::new(20000);
        line.enabled = false;
        line.exit_id = ids[0].clone();
        s.lines.push(line);
        s.exit_health.insert(
            ids[1].clone(),
            Health {
                status: ExitStatus::Timeout,
                ms: 7000,
                at: now(),
            },
        );
        s.exit_health.insert(
            ids[4].clone(),
            Health {
                status: ExitStatus::Passed,
                ms: 10,
                at: now(),
            },
        );
        s.exit_run = Some(Run {
            request: id(),
            generation: id(),
            until: now() + 30,
            pending: HashSet::from([ids[2].clone()]),
        });
        let a = plan(&s, 3, &[], false)?;
        assert_eq!(a.ids, ids[3..]);
        assert_eq!(plan(&s, 1, &[], true)?.ids, ids[4..5]);
        assert!(plan(&s, 4, &[], false).is_err());
        assert!(plan(&s, 2, &ids[4..5], false).is_err());
        s.exits.get_mut(&ids[3]).unwrap().revision = id();
        assert_ne!(a.digest, plan(&s, 3, &[], false)?.digest);
        Ok(())
    }
}
