use super::*;
use zeroize::Zeroizing;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Input {
    op: String,
    server: String,
    id: String,
    rid: String,
    name: String,
    note: String,
    group: String,
    host: String,
    connect_domain: Option<String>,
    lo: u16,
    hi: u16,
    count: usize,
    start: u16,
    site: String,
    site_port: u16,
    ports: Vec<u16>,
    ids: Vec<String>,
    days: i64,
    expires: i64,
    quota: u64,
    monthly: bool,
    customer: String,
    exit_id: Option<String>,
    entries: String,
    one_to_one: bool,
    passed_only: bool,
    exit_pool: Vec<String>,
    exit_plan: String,
    price: i64,
    port: u16,
    user: String,
    pin: String,
    password: String,
    private_key: bool,
    code: String,
    secret: String,
}
pub async fn action(State(app): State<App>, h: HeaderMap, Json(v): Json<Input>) -> Api {
    let (user, admin) = app.user(&h).await?;
    Ok(Json(apply(&app, user, admin, v).await?))
}
fn label(s: &str) -> Result<&str> {
    ensure!(
        !s.trim().is_empty() && s.len() <= 150 && !s.contains(['\n', '\r']),
        "名称不能为空或过长"
    );
    Ok(s.trim())
}
fn editable_host(a: &App, h: &str) -> Result<()> {
    let ip = h
        .parse::<std::net::IpAddr>()
        .context("请填写服务器公网 IP")?;
    ensure!(
        public_ip(ip) || (a.dev() && ip.is_loopback()),
        "仅允许公网地址"
    );
    Ok(())
}
fn save_exit(app: &App, s: &mut Server, v: &Input) -> Result<String> {
    let name = label(&v.name)?;
    let host = v.host.trim();
    ensure!(!host.is_empty() && v.port > 0, "请填写 SOCKS5 地址和端口");
    let host = if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        editable_host(app, host)?;
        ip.to_canonical().to_string()
    } else {
        normalize_site(host)?
    };
    let key = if v.id.is_empty() {
        id()
    } else {
        ensure!(s.exits.contains_key(&v.id), "落地不存在");
        v.id.clone()
    };
    ensure!(
        !s.exits.iter().any(|(k, e)| *k != key && e.name == name),
        "落地名称已存在"
    );
    let mut password = v.password.clone();
    if !v.user.is_empty()
        && password.is_empty()
        && let Some(old) = s.exits.get(&key)
        && (old.host.as_str(), old.port, &old.user) == (host.as_str(), v.port, &v.user)
    {
        password = old.password.clone();
    }
    ensure!(
        v.user.is_empty() == password.is_empty() && v.user.len() <= 255 && password.len() <= 255,
        "请同时填写用户名和密码，或同时留空。变更地址、端口或用户名后请重新输入密码，每项最多 255 字节"
    );
    let revision = s
        .exits
        .get(&key)
        .filter(|e| {
            e.host == host && e.port == v.port && e.user == v.user && e.password == password
        })
        .map(|e| e.revision.clone())
        .unwrap_or_else(id);
    let order = s
        .exits
        .get(&key)
        .map(|e| e.order)
        .unwrap_or_else(|| s.next_exit_order());
    if s.exits.get(&key).is_some_and(|e| e.revision != revision) {
        s.clear_health(&key);
    }
    s.exits.insert(
        key.clone(),
        Socks5 {
            order,
            name: name.into(),
            host,
            port: v.port,
            user: v.user.clone(),
            password,
            revision,
        },
    );
    Ok(key)
}
fn check_exit(s: &Server, exit: &str) -> Result<()> {
    if !exit.is_empty() {
        ensure!(s.exits.contains_key(exit), "请选择当前服务器的 SOCKS5 落地");
        ensure!(
            s.report.routing,
            "请先在节点服务器升级 Agent 和 Xray 配置，再绑定 SOCKS5"
        );
    }
    Ok(())
}
async fn apply(a: &App, user: String, admin: bool, mut v: Input) -> Result<Value> {
    let op = v.op.as_str();
    ensure!(
        v.note.len() <= 2000
            && v.price.unsigned_abs() <= 100_000_000_000
            && v.site.len() <= 253
            && v.days >= 0
            && v.days <= 36500
            && v.expires >= 0
            && v.expires < 32503680000
            && v.quota <= 9_000_000_000_000_000,
        "参数超出范围"
    );
    let ok = json!({"ok":true});
    if op == "backup" {
        ensure!(admin, "仅管理员可备份");
        return Ok(json!({"file":a.backup().await?}));
    }
    if op == "totp-start" {
        let secret = hex::encode(random::<20>());
        return Ok(json!({"url":otp(&user,&secret)?.get_url(),"secret":secret}));
    }
    let mut d = a.data.lock().await;
    if matches!(
        op,
        "account"
            | "remove-account"
            | "password"
            | "totp"
            | "subscription"
            | "remove-subscription"
            | "rotate-sub"
            | "ledger"
            | "template"
            | "remove-template"
    ) {
        let mut m = d.meta.clone();
        let mut revoke = None;
        match op {
            "account" | "password" => {
                let name = if op == "password" {
                    user.clone()
                } else {
                    ensure!(admin, "权限不足");
                    label(&v.name)?.to_string()
                };
                ensure!(
                    op == "password" || !m.accounts.contains_key(&name),
                    "账号已存在"
                );
                let pwd = password(v.password).await?;
                m.accounts.entry(name.clone()).or_default().password = pwd;
                if op == "password" {
                    revoke = Some(name);
                }
            }
            "remove-account" => {
                ensure!(
                    admin && m.accounts.get(&v.name).is_some_and(|s| !s.admin),
                    "不可删除该账号"
                );
                m.accounts.remove(&v.name);
                revoke = Some(v.name);
            }
            "totp" => {
                let acc = m.accounts.get_mut(&user).context("账号不存在")?;
                if !acc.totp.is_empty() {
                    ensure!(otp(&user, &acc.totp)?.check_current(&v.code)?, "验证码错误");
                    acc.totp.clear();
                } else {
                    ensure!(
                        v.secret.len() == 40 && otp(&user, &v.secret)?.check_current(&v.code)?,
                        "验证码错误"
                    );
                    acc.totp = v.secret;
                }
            }
            "subscription" => {
                let mut c = if v.id.is_empty() {
                    Customer {
                        id: id(),
                        sub: token(),
                        ..Default::default()
                    }
                } else {
                    m.customers.get(&v.id).context("订阅不存在")?.clone()
                };
                c.name = label(&v.name)?.into();
                m.customers.insert(c.id.clone(), c);
            }
            "remove-subscription" => {
                ensure!(
                    !d.servers
                        .values()
                        .any(|s| s.lines.iter().any(|l| l.customer == v.id)),
                    "请先移除此订阅中的节点"
                );
                m.customers.remove(&v.id);
            }
            "rotate-sub" => {
                m.customers.get_mut(&v.id).context("订阅不存在")?.sub = token();
            }
            "ledger" => {
                ensure!(admin && v.price != 0, "仅管理员可登记非零金额");
                m.ledger.insert(0,json!({"id":id(),"at":now(),"name":label(&v.name)?,"amount":v.price,"note":v.note,"customer":v.customer,"server":v.server}));
            }
            "template" => {
                let name = label(&v.name)?;
                m.templates.insert(name.into(),json!({"name":name,"days":v.days,"quota":v.quota,"monthly":v.monthly,"site":normalize_site(&v.site)?,"site_port":v.site_port,"price":v.price}));
            }
            _ => {
                m.templates.remove(&v.name);
            }
        }
        a.commit(&mut d, None, Some(m), Some((&user, op, "")))
            .await?;
        drop(d);
        if let Some(name) = revoke {
            a.sessions.lock().await.retain(|_, x| x.0 != name);
        }
        return Ok(ok);
    }
    if op == "server" {
        ensure!(admin, "仅管理员可添加服务器");
        editable_host(a, &v.host)?;
        ensure!(v.lo >= 1024 && v.hi >= v.lo, "端口范围无效");
        let mut s = if v.server.is_empty() {
            Server {
                id: id(),
                rev: 1,
                ..Default::default()
            }
        } else {
            d.servers.get(&v.server).context("服务器不存在")?.clone()
        };
        let host = v.host.parse::<std::net::IpAddr>()?.to_string();
        ensure!(
            !d.servers.values().any(|x| x.host == host && x.id != s.id),
            "该 IP 已添加"
        );
        ensure!(
            s.lines.iter().all(|l| l.port >= v.lo && l.port <= v.hi),
            "范围不能排除已有节点"
        );
        if let Some(domain) = &v.connect_domain {
            s.connect_domain = if domain.trim().is_empty() {
                String::new()
            } else {
                normalize_site(domain)?
            };
        }
        if s.host != host {
            s.pin.clear();
            s.checks.clear();
        }
        s.name = label(&v.name)?.into();
        s.host = host;
        s.note = v.note;
        s.group = v.group;
        s.lo = v.lo;
        s.hi = v.hi;
        let ret = json!({"id":s.id});
        a.commit(&mut d, Some(s), None, Some((&user, op, "")))
            .await?;
        return Ok(ret);
    }
    let mut s = d
        .servers
        .get(&v.server)
        .context("请先选择一台服务器")?
        .clone();
    if op == "domain-check" {
        ensure!(admin && !s.connect_domain.is_empty(), "请先设置连接域名");
        drop(d);
        let hosts = timeout(
            Duration::from_secs(6),
            tokio::net::lookup_host((s.connect_domain.as_str(), 443)),
        )
        .await
        .context("DNS 查询超时")?
        .context("域名未解析，请检查 DNS 记录")?;
        let expected = s.host.parse::<std::net::IpAddr>()?;
        let ips: std::collections::BTreeSet<_> = hosts.map(|a| a.ip().to_canonical()).collect();
        ensure!(
            ips.len() == 1 && ips.contains(&expected.to_canonical()),
            "解析地址与服务器 IP 不一致，请检查灰色云朵、A / AAAA 记录和 DNS 缓存"
        );
        return Ok(json!({"ip":s.host}));
    }
    if matches!(op, "ticket" | "rotate-ticket" | "pin" | "ssh") {
        ensure!(admin, "仅管理员可安装或迁移服务器");
        ensure!(
            s.key.is_empty() || matches!(op, "ticket" | "rotate-ticket"),
            "已注册服务器请使用安装命令迁移"
        );
        if op == "pin" {
            ensure!(v.port > 0, "端口无效");
            drop(d);
            let pin = nodes::fingerprint(&s.host, v.port).await?;
            ensure!(
                s.pin.is_empty() || s.pin == pin,
                "主机指纹已改变，已阻止连接"
            );
            return Ok(json!({"pin":pin}));
        }
        let ticket = s.ticket(op == "rotate-ticket");
        if op == "ssh" {
            ensure!(
                v.port > 0
                    && v.pin.starts_with("SHA256:")
                    && (s.pin.is_empty() || s.pin == v.pin)
                    && !v.password.is_empty(),
                "请先核实 SSH 指纹和认证信息"
            );
            s.pin = v.pin;
            s.install = "正在连接 SSH".into();
            let cred = nodes::Credentials {
                user: v.user,
                password: Zeroizing::new(v.password),
                key: v.private_key,
                port: v.port,
            };
            a.commit(&mut d, Some(s.clone()), None, Some((&user, op, "")))
                .await?;
            tokio::spawn(nodes::install(a.clone(), s, cred, ticket));
            return Ok(ok);
        }
        // Pass the secret on stdin, keeping it out of sudo logs and bash's argv.
        let cmd = format!(
            "(echo 'set -- --id {} --token {}'; curl -fsSL {}/install.sh || echo 'exit 1') | $([ \"$(id -u)\" = 0 ] || echo sudo) bash -s",
            s.id, ticket, a.url
        );
        a.commit(&mut d, Some(s), None, Some((&user, op, "")))
            .await?;
        return Ok(json!({"command":cmd}));
    }
    if op == "recheck" {
        s.checks.clear();
        a.commit(&mut d, Some(s), None, Some((&user, op, "")))
            .await?;
        return Ok(ok);
    }
    if op == "import-socks" {
        ensure!(admin, "仅管理员可导入 SOCKS5 落地");
        let (ids, skipped) = exits::import(&mut s, &v.entries, &v.name, a.dev())?;
        let detail = format!("新增 {} 条，跳过重复 {} 条", ids.len(), skipped);
        a.commit(&mut d, Some(s), None, Some((&user, op, &detail)))
            .await?;
        return Ok(json!({"ids":ids,"skipped":skipped}));
    }
    if op == "check-exits" {
        ensure!(admin, "仅管理员可检测 SOCKS5 落地");
        return exits::start(a, &mut d, s, &user, v.ids).await;
    }
    if matches!(op, "socks" | "remove-socks") {
        ensure!(admin, "仅管理员可管理 SOCKS5 落地");
        let key = if op == "socks" {
            save_exit(a, &mut s, &v)?
        } else {
            ensure!(
                !s.lines.iter().any(|l| l.exit_id == v.id),
                "请先更换或解除已绑定节点的落地"
            );
            s.exits.remove(&v.id).context("落地不存在")?;
            s.clear_health(&v.id);
            v.id.clone()
        };
        let items: Vec<_> = s
            .lines
            .iter()
            .filter(|l| l.exit_id == key)
            .map(|l| (l.id.clone(), l.name.clone(), "等待同步".into()))
            .collect();
        if items.is_empty() {
            a.commit(&mut d, Some(s), None, Some((&user, op, &key)))
                .await?;
            return Ok(json!({"id":key}));
        }
        s.enqueue(id(), op, items);
        a.commit(&mut d, Some(s.clone()), None, Some((&user, op, &key)))
            .await?;
        if let Some((_, peer)) = a.peers.lock().await.get(&s.id) {
            let _ = peer.try_send(Down::sync(s.config()));
        }
        return Ok(json!({"id":key}));
    }
    if op == "assign" {
        ensure!(
            v.customer.is_empty() || d.meta.customers.contains_key(&v.customer),
            "订阅不存在"
        );
    }
    if matches!(op, "bind-exit" | "create" | "preview" | "edit") {
        ensure!(op != "bind-exit" || v.exit_id.is_some(), "请选择出站方式");
        check_exit(&s, v.exit_id.as_deref().unwrap_or_default())?;
    }
    if op != "preview" {
        uuid::Uuid::parse_str(&v.rid).context("缺少请求 ID")?;
        if let Some(j) = s.jobs.iter().find(|j| j.id == v.rid) {
            return Ok(json!({"job":j.id}));
        }
    }
    let mut items = Vec::new();
    let mut meta = None;
    ensure!(
        !v.one_to_one || matches!(op, "preview" | "create"),
        "一对一绑定仅适用于批量创建"
    );
    if matches!(op, "preview" | "create" | "edit") {
        let edit = op == "edit";
        let site = normalize_site(&v.site)?;
        let prefix = label(&v.name)?;
        let start = if edit { v.port } else { v.start };
        let count = if edit { 1 } else { v.count };
        ensure!(
            (1..=100).contains(&count)
                && start >= s.lo
                && start <= s.hi
                && v.site_port != 0
                && v.price >= 0,
            "请核对创建数量、端口范围、售价和借用站点端口"
        );
        let plan = if v.one_to_one {
            ensure!(
                v.exit_id.as_deref().unwrap_or_default().is_empty(),
                "不可同时指定共享落地"
            );
            let plan = exits::plan(&s, count, &v.exit_pool, v.passed_only)?;
            ensure!(
                op == "preview" || plan.digest == v.exit_plan,
                "落地或检测结果已变化，请重新预览"
            );
            Some(plan)
        } else {
            ensure!(
                v.exit_plan.is_empty() && v.exit_pool.is_empty() && !v.passed_only,
                "请核对落地绑定方式"
            );
            None
        };
        let old = s.lines.iter().find(|l| l.id == v.id).cloned();
        if edit {
            ensure!(old.is_some(), "节点不存在")
        }
        let same_port = edit && old.as_ref().is_some_and(|l| l.port == start);
        let p = Probe {
            request: id(),
            start,
            end: if edit { start } else { s.hi },
            count,
            site: site.clone(),
            site_port: v.site_port,
            reserved: s
                .lines
                .iter()
                .filter(|l| !edit || l.id != v.id)
                .map(|l| l.port)
                .collect(),
        };
        let rev = s.rev;
        drop(d);
        let ports = if same_port
            && old
                .as_ref()
                .is_some_and(|l| l.site == site && l.site_port == v.site_port)
        {
            vec![start]
        } else {
            let mut check = p.clone();
            if same_port {
                check.count = 0;
            }
            let ports = a.probe(&s, check).await?;
            if same_port { vec![start] } else { ports }
        };
        ensure!(
            ports.len() == count
                && ports
                    .iter()
                    .all(|v| *v >= start && *v <= p.end && !p.reserved.contains(v))
                && ports.windows(2).all(|w| w[0] < w[1]),
            "节点预检结果无效"
        );
        if op == "preview" {
            return Ok(json!({"ports":ports,"site":site,"allocation":plan}));
        }
        ensure!(edit || ports == v.ports, "端口占用已改变，请重新预览");
        d = a.data.lock().await;
        s = d.servers.get(&v.server).context("服务器不存在")?.clone();
        check_exit(&s, v.exit_id.as_deref().unwrap_or_default())?;
        ensure!(
            s.rev == rev && s.lo <= start && s.hi >= *ports.last().unwrap(),
            "配置已改变，请重新预览"
        );
        if let Some(expected) = &plan {
            ensure!(
                exits::plan(&s, count, &v.exit_pool, v.passed_only)?.digest == expected.digest,
                "落地已变化，请重新预览"
            );
        }
        let mut seq = 1;
        for (index, port) in ports.into_iter().enumerate() {
            let mut l = if edit {
                s.lines
                    .iter()
                    .find(|l| l.id == v.id)
                    .context("节点不存在")?
                    .clone()
            } else {
                Line::new(port)
            };
            l.name = if edit {
                prefix.into()
            } else {
                loop {
                    let name = format!("{prefix}-{seq:03}");
                    seq += 1;
                    if !s.lines.iter().any(|l| l.name == name) {
                        break name;
                    }
                }
            };
            l.port = port;
            l.site = site.clone();
            l.site_port = v.site_port;
            l.monthly = v.monthly;
            l.quota = v.quota;
            l.note = v.note.clone();
            l.price = v.price;
            if let Some(plan) = &plan {
                l.exit_id = plan.ids[index].clone();
            } else if let Some(exit) = &v.exit_id {
                l.exit_id = exit.clone();
            }
            l.expires = if edit {
                v.expires
            } else if v.days == 0 {
                0
            } else {
                now() + v.days * 86400
            };
            items.push((l.id.clone(), l.name.clone(), "等待同步".into()));
            s.checks.remove(&l.id);
            if edit {
                s.lines.retain(|o| o.id != l.id);
            }
            s.lines.push(l);
        }
    } else {
        ensure!(
            !v.ids.is_empty()
                && v.ids.len() <= 1000
                && v.ids.iter().all(|x| s.lines.iter().any(|l| l.id == *x)),
            "请在同一台服务器内选择有效节点"
        );
        for l in s.lines.iter_mut().filter(|l| v.ids.contains(&l.id)) {
            match op {
                "enable" => l.enabled = true,
                "disable" => l.enabled = false,
                "delete" => {
                    ensure!(admin, "仅管理员可以删除节点");
                }
                "reset" => l.reset += 1,
                "uuid" => l.uuid = id(),
                "keys" => {
                    l.private = random();
                    l.sid = hex::encode(random::<8>())
                }
                "assign" => l.customer = v.customer.clone(),
                "bind-exit" => l.exit_id = v.exit_id.clone().context("请选择出站方式")?,
                "renew" => {
                    ensure!(v.days > 0 && v.price >= 0, "续期天数无效");
                    l.expires = l.expires.max(now()) + v.days * 86400;
                    l.enabled = true;
                    let m = meta.get_or_insert_with(|| d.meta.clone());
                    m.ledger.insert(0,json!({"id":id(),"at":now(),"name":l.name,"server":s.id,"customer":l.customer,"amount":v.price,"note":format!("续期 {} 天",v.days),"line":l.id}));
                }
                "retry" => {
                    ensure!(
                        s.report
                            .usage
                            .get(&l.id)
                            .is_some_and(|u| !u.error.is_empty()),
                        "只能重试失败项"
                    );
                }
                _ => bail!("未知操作"),
            }
            s.checks.remove(&l.id);
            items.push((l.id.clone(), l.name.clone(), "等待同步".into()));
        }
        if op == "delete" {
            s.lines.retain(|l| !v.ids.contains(&l.id));
        }
    }
    s.lines.sort_by_key(|l| l.port);
    let detail = format!("{} 条 · {}", items.len(), v.rid);
    s.enqueue(std::mem::take(&mut v.rid), op, items);
    let ret = json!({"job":s.jobs[0].id});
    a.commit(&mut d, Some(s.clone()), meta, Some((&user, op, &detail)))
        .await?;
    if let Some((_, peer)) = a.peers.lock().await.get(&s.id) {
        let _ = peer.try_send(Down::sync(s.config()));
    }
    Ok(ret)
}
