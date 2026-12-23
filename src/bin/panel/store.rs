use super::*;
use serde::Serialize;
use sqlx::PgPool;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub connect_domain: String,
    pub group: String,
    pub note: String,
    pub lo: u16,
    pub hi: u16,
    // Older backups may contain an unredeemed v0.1.0 ticket hash.
    pub code: String,
    pub until: i64,
    // Stored only inside the encrypted record. Never included in summaries or node configs.
    pub install_token: String,
    pub candidate: String,
    pub candidate_host: String,
    pub key: String,
    pub pin: String,
    pub install: String,
    pub rev: u64,
    pub lines: Vec<Line>,
    pub exits: BTreeMap<String, Socks5>,
    pub exit_health: BTreeMap<String, exits::Health>,
    #[serde(skip)]
    pub exit_run: Option<exits::Run>,
    pub jobs: Vec<Job>,
    pub report: Report,
    pub seen: i64,
    pub trend: Vec<(i64, u64)>,
    pub checks: BTreeMap<String, bool>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub at: i64,
    pub title: String,
    pub rev: u64,
    pub items: Vec<(String, String, String)>,
}
impl Server {
    pub fn config(&self) -> Config {
        Config {
            exits: self
                .exits
                .iter()
                .filter(|(id, _)| self.lines.iter().any(|l| &l.exit_id == *id))
                .map(|(id, exit)| (id.clone(), exit.clone()))
                .collect(),
            rev: self.rev,
            handoff: String::new(),
            lines: self.lines.clone(),
            baseline: self.report.usage.clone(),
        }
    }
    pub fn exit_views(&self, admin: bool) -> Vec<Value> {
        self.ordered_exits()
            .into_iter()
            .map(|(id, exit)| {
                let mut item = json!({"id":id,"name":exit.name,
                "checking":self.checking(id), "health":self.exit_health.get(id),
                "count":self.lines.iter().filter(|l| l.exit_id==*id).count()});
                if admin {
                    item["host"] = json!(exit.host);
                    item["port"] = json!(exit.port);
                    item["user"] = json!(exit.user);
                }
                item
            })
            .collect()
    }
    pub fn online(&self) -> bool {
        self.seen > now() - 35
    }
    pub fn endpoint(&self) -> &str {
        if self.connect_domain.is_empty() {
            &self.host
        } else {
            &self.connect_domain
        }
    }
    pub fn ticket(&mut self, rotate: bool) -> String {
        if rotate || self.install_token.is_empty() {
            self.install_token = token();
            self.code.clear();
            self.until = 0;
            self.candidate.clear();
            self.candidate_host.clear();
            self.install = if self.key.is_empty() {
                "待注册"
            } else {
                "已注册"
            }
            .into();
        }
        self.install_token.clone()
    }
    pub fn summary(&self) -> Value {
        let usage = &self.report.usage;
        let used: u64 = usage.values().map(|x| x.up + x.down).sum();
        let online = self.online();
        let users = if online {
            usage.values().filter(|u| !u.ips.is_empty()).count()
        } else {
            0
        };
        let alerts: Vec<_> = self
            .lines
            .iter()
            .filter_map(|l| {
                let u = usage.get(&l.id).cloned().unwrap_or_default();
                let msg = if !u.error.is_empty() {
                    u.error.clone()
                } else if self.checks.get(&l.id) == Some(&false) {
                    "公网端口不可达".into()
                } else if l.state(&u) != "正常" {
                    l.state(&u).into()
                } else if l.expires > 0 && l.expires - now() <= 604800 {
                    let days = (l.expires - now() + 86399) / 86400;
                    format!(
                        "{} 天内到期",
                        if days <= 1 {
                            1
                        } else if days <= 3 {
                            3
                        } else {
                            7
                        }
                    )
                } else {
                    return None;
                };
                Some(json!({"name":l.name,"message":msg}))
            })
            .collect();
        json!({"id":self.id,"name":self.name,"host":self.host,"connect_domain":self.connect_domain,"group":self.group,"note":self.note,"lo":self.lo,"hi":self.hi,
 "online":online,"seen":self.seen,"registered":!self.key.is_empty(),"install":self.install,"count":self.lines.len(),
 "users":users,"used":used,"cpu":self.report.cpu,"disk":self.report.disk,"ram":self.report.memory,"error":self.report.error,
 "version":self.report.version,"routing":self.report.routing,"exit_checks":self.report.exit_checks,"xray":self.report.xray,"firewall":self.report.firewall,"uptime":self.report.uptime,
 "alerts":alerts,"trend":self.trend,"pending":self.rev!=self.report.rev})
    }
    pub fn views(&self) -> Vec<Value> {
        self.lines.iter().map(|l|{
 let u=self.report.usage.get(&l.id).cloned().unwrap_or_default();
 let state=if !self.online(){"离线"}else if !self.report.error.is_empty(){"核心异常"}else if self.report.rev!=self.rev{"同步中"}else{&u.status};
 json!({"id":l.id,"name":l.name,"port":l.port,"site":l.site,"site_port":l.site_port,"enabled":l.enabled,
 "expires":l.expires,"quota":l.quota,"monthly":l.monthly,"customer":l.customer,"exit_id":l.exit_id,"note":l.note,"created":l.created,
 "price":l.price,"up":u.up,"down":u.down,"last":u.last,"ips":u.ips,"status":state,"error":u.error,
 "link":l.link(self.endpoint()),"reachable":self.checks.get(&l.id)})
 }).collect()
    }
    pub fn update(&mut self, r: Report) {
        self.seen = now();
        if self.trend.last().is_none_or(|x| now() - x.0 >= 600) {
            self.trend
                .push((now(), r.usage.values().map(|u| u.up + u.down).sum()));
            self.trend.retain(|x| x.0 >= now() - 86400);
        }
        for j in &mut self.jobs {
            if j.rev > r.rev || !r.error.is_empty() {
                continue;
            }
            for (line, _, status) in &mut j.items {
                if status == "等待同步" {
                    *status = r
                        .usage
                        .get(line)
                        .map(|u| {
                            if u.error.is_empty() {
                                "成功".to_string()
                            } else {
                                u.error.clone()
                            }
                        })
                        .unwrap_or("已删除".into());
                }
            }
        }
        self.report = r;
    }
    pub fn enqueue(&mut self, rid: String, title: &str, items: Vec<(String, String, String)>) {
        self.rev += 1;
        self.jobs.insert(
            0,
            Job {
                id: rid,
                at: now(),
                title: title.into(),
                rev: self.rev,
                items,
            },
        );
        self.jobs.truncate(100);
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Account {
    pub password: String,
    pub admin: bool,
    pub totp: String,
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Customer {
    pub id: String,
    pub name: String,
    pub contact: String,
    pub note: String,
    pub sub: String,
    pub last: i64,
    pub hits: u64,
}
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Meta {
    pub accounts: BTreeMap<String, Account>,
    pub customers: BTreeMap<String, Customer>,
    pub ledger: Vec<Value>,
    pub templates: BTreeMap<String, Value>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Data {
    pub meta: Meta,
    pub servers: BTreeMap<String, Server>,
}
#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct Audit {
    pub at: i64,
    pub actor: String,
    pub action: String,
    pub server: String,
    pub detail: String,
}

impl App {
    pub async fn commit(
        &self,
        d: &mut Data,
        s: Option<Server>,
        m: Option<Meta>,
        log: Option<(&str, &str, &str)>,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let mut records = Vec::new();
        if let Some(s) = &s {
            records.push((s.id.as_str(), seal(&self.key, s)?))
        }
        if let Some(m) = &m {
            records.push(("meta", seal(&self.key, m)?))
        }
        for (key, value) in records {
            sqlx::query("INSERT INTO records(id,payload) VALUES($1,$2) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload,updated_at=now()").bind(key).bind(value).execute(&mut *tx).await?;
        }
        if let Some((user, action, details)) = log {
            sqlx::query("INSERT INTO audit(at,actor,action,server,detail) VALUES($1,$2,$3,$4,$5)")
                .bind(now())
                .bind(user)
                .bind(action)
                .bind(s.as_ref().map(|x| x.name.as_str()).unwrap_or(""))
                .bind(details)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        if let Some(s) = s {
            d.servers.insert(s.id.clone(), s);
        }
        if let Some(m) = m {
            d.meta = m;
        }
        Ok(())
    }
    pub async fn backup(&self) -> Result<String> {
        let dir = std::path::Path::new("backups");
        tokio::fs::create_dir_all(dir).await?;
        let data = self.data.lock().await;
        let logs = sqlx::query_as::<_, Audit>(
            "SELECT at,actor,action,server,detail FROM audit ORDER BY seq",
        )
        .fetch_all(&self.pool)
        .await?;
        let buf = seal(&self.key, &(&*data, logs))?;
        drop(data);
        let file = format!("nodeproxy-{}-{}.np", now(), &id()[..8]);
        tokio::fs::write(dir.join(format!("{file}.part")), buf).await?;
        tokio::fs::rename(dir.join(format!("{file}.part")), dir.join(&file)).await?;
        let mut entries = tokio::fs::read_dir(dir).await?;
        while let Some(e) = entries.next_entry().await? {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("nodeproxy-")
                && n.ends_with(".np")
                && e.metadata()
                    .await?
                    .modified()?
                    .elapsed()
                    .unwrap_or_default()
                    .as_secs()
                    > 604800
            {
                tokio::fs::remove_file(e.path()).await?;
            }
        }
        Ok(file)
    }
}
pub async fn restore(pool: &PgPool, key: &[u8; 32], file: &str) -> Result<()> {
    let (d, logs): (Data, Vec<Audit>) = open(key, &tokio::fs::read(file).await?)?;
    ensure!(d.meta.accounts.values().any(|a| a.admin), "备份不完整");
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM records").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM audit").execute(&mut *tx).await?;
    let mut rows = vec![("meta".to_string(), seal(key, &d.meta)?)];
    for (id, s) in &d.servers {
        rows.push((id.clone(), seal(key, s)?))
    }
    for (id, v) in rows {
        sqlx::query("INSERT INTO records(id,payload) VALUES($1,$2)")
            .bind(id)
            .bind(v)
            .execute(&mut *tx)
            .await?;
    }
    for l in logs {
        sqlx::query("INSERT INTO audit(at,actor,action,server,detail) VALUES($1,$2,$3,$4,$5)")
            .bind(l.at)
            .bind(l.actor)
            .bind(l.action)
            .bind(l.server)
            .bind(l.detail)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_server_gets_a_reusable_ticket_without_losing_its_identity() -> Result<()> {
        let mut server: Server = serde_json::from_value(json!({
            "host": "192.0.2.1", "key": "existing-device", "code": "old-code", "until": 1
        }))?;
        assert_eq!(server.endpoint(), "192.0.2.1");
        let ticket = server.ticket(false);
        assert!(!ticket.is_empty());
        assert!(server.code.is_empty());
        assert_eq!(server.until, 0);
        let key = [7; 32];
        let mut restored: Server = open(&key, &seal(&key, &server)?)?;
        assert_eq!(restored.ticket(false), ticket);
        assert!(!restored.summary().to_string().contains(&ticket));
        assert!(!serde_json::to_string(&restored.config())?.contains(&ticket));
        restored.candidate = "pending-device".into();
        restored.candidate_host = "192.0.2.2".into();
        assert_ne!(restored.ticket(true), ticket);
        assert!(restored.candidate.is_empty() && restored.candidate_host.is_empty());
        assert_eq!(restored.key, "existing-device");
        Ok(())
    }

    #[test]
    fn fixed_domain_keeps_the_link_identical_when_the_host_changes() {
        let mut server = Server {
            host: "192.0.2.1".into(),
            connect_domain: "hk01.example.com".into(),
            lines: vec![Line::new(20001)],
            ..Default::default()
        };
        let before = server.views()[0]["link"].clone();
        assert!(
            before
                .as_str()
                .unwrap()
                .contains("@hk01.example.com:20001?")
        );
        server.host = "2001:db8::1".into();
        assert_eq!(server.views()[0]["link"], before);
        server.connect_domain.clear();
        assert!(
            server.views()[0]["link"]
                .as_str()
                .unwrap()
                .contains("@[2001:db8::1]:20001?")
        );
    }
}
