use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit},
};
use chrono::{Datelike, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use x25519_dalek::{PublicKey, StaticSecret};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const XRAY: &str = "26.12.22";
pub const DEFAULT_SITE: &str = "www.apple.com";
pub const FLOW: &str = "xtls-rprx-vision";
pub fn now() -> i64 {
    Utc::now().timestamp()
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b
}
pub fn token() -> String {
    hex::encode(random::<32>())
}
pub fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s))
}
pub fn month() -> i32 {
    let d = Utc::now();
    d.year() * 12 + d.month() as i32
}
pub fn secret(s: &str) -> Result<[u8; 32]> {
    hex::decode(s)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("需要 32 字节的十六进制密钥"))
}

pub fn seal(key: &[u8; 32], data: &impl Serialize) -> Result<Vec<u8>> {
    let nonce = random::<24>();
    let buf = XChaCha20Poly1305::new(key.into())
        .encrypt((&nonce).into(), serde_json::to_vec(data)?.as_slice())
        .map_err(|_| anyhow::anyhow!("加密失败"))?;
    Ok([nonce.as_slice(), &buf].concat())
}
pub fn open<T: serde::de::DeserializeOwned>(key: &[u8; 32], buf: &[u8]) -> Result<T> {
    ensure!(buf.len() >= 40, "密文不完整");
    let data = XChaCha20Poly1305::new(key.into())
        .decrypt(buf[..24].into(), &buf[24..])
        .map_err(|_| anyhow::anyhow!("密钥错误或数据已损坏"))?;
    Ok(serde_json::from_slice(&data)?)
}
pub fn public_ip(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(v) => {
            !v.is_private()
                && !v.is_link_local()
                && !v.is_loopback()
                && !v.is_documentation()
                && !matches!(
                    v.octets(),
                    [0, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [198, 18..=19, ..]
                        | [224..=255, ..]
                )
        }
        std::net::IpAddr::V6(v) => {
            v.segments()[0] & 0xe000 == 0x2000
                && !matches!(v.segments(), [0x2001, 0xdb8, ..] | [0x2002, ..])
        }
    }
}
pub fn normalize_site(name: &str) -> Result<String> {
    let s = name.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Ok(DEFAULT_SITE.into());
    }
    ensure!(
        s.len() <= 253
            && s.contains('.')
            && s.split('.').all(|part| !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            && matches!(url::Host::parse(&s), Ok(url::Host::Domain(_))),
        "请填写有效的公网域名，不含协议、端口和路径"
    );
    Ok(s)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Socks5 {
    #[serde(default)]
    pub order: u64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    // Random identifier for this revision, never derived from credentials.
    pub revision: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Line {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub site: String,
    pub site_port: u16,
    pub uuid: String,
    pub private: [u8; 32],
    pub sid: String,
    pub enabled: bool,
    pub expires: i64,
    pub quota: u64,
    pub monthly: bool,
    pub reset: u64,
    pub customer: String,
    pub exit_id: String,
    pub note: String,
    pub price: i64,
    pub created: i64,
}
impl Line {
    pub fn new(port: u16) -> Self {
        Self {
            id: id(),
            uuid: id(),
            port,
            site: DEFAULT_SITE.into(),
            site_port: 443,
            private: random(),
            sid: hex::encode(random::<8>()),
            created: now(),
            enabled: true,
            ..Default::default()
        }
    }
    pub fn link(&self, host: &str) -> String {
        let public = PublicKey::from(&StaticSecret::from(self.private));
        let h = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.into()
        };
        let label = url::form_urlencoded::byte_serialize(self.name.as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        format!(
            "vless://{}@{}:{}?encryption=none&flow={FLOW}&security=reality&sni={}&fp=chrome&pbk={}&sid={}&type=tcp#{}",
            self.uuid,
            h,
            self.port,
            self.site,
            B64.encode(public.as_bytes()),
            self.sid,
            label
        )
    }
    pub fn tag(&self) -> String {
        let ident = hash(&format!(
            "{}:{}:{}:{}:{}:{}:{}",
            self.uuid,
            self.port,
            self.site,
            self.site_port,
            hex::encode(self.private),
            self.sid,
            self.exit_id
        ));
        format!("np-{}-{}", self.id, &ident[..12])
    }
    pub fn state(&self, u: &Usage) -> &'static str {
        if !self.enabled {
            "已停用"
        } else if self.expires > 0 && self.expires <= now() {
            "已到期"
        } else if self.quota > 0 && u.up + u.down >= self.quota {
            "流量耗尽"
        } else {
            "正常"
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Usage {
    pub up: u64,
    pub down: u64,
    pub last: i64,
    pub ips: Vec<String>,
    pub reset: u64,
    pub month: i32,
    pub status: String,
    pub error: String,
    pub prev_up: u64,
    pub prev_down: u64,
    pub boot: i64,
}
impl Usage {
    pub fn sample(&mut self, line: &Line, up: u64, down: u64, boot: i64) {
        // Xray counters belong to an email (the stable line ID), not an inbound tag.
        let fresh = self.boot.abs_diff(boot) > 3;
        let delta = |n: u64, old: u64| if fresh || n < old { n } else { n - old };
        if self.reset != line.reset || (line.monthly && self.month != month()) {
            self.up = 0;
            self.down = 0;
            self.reset = line.reset;
        } else {
            self.up += delta(up, self.prev_up);
            self.down += delta(down, self.prev_down);
        }
        self.month = month();
        self.prev_up = up;
        self.prev_down = down;
        self.boot = boot;
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Report {
    pub exit_checks: bool,
    pub routing: bool,
    pub rev: u64,
    pub handoff: String,
    pub usage: BTreeMap<String, Usage>,
    pub version: String,
    pub xray: String,
    pub cpu: f32,
    pub memory: f32,
    pub disk: f32,
    pub error: String,
    pub uptime: u64,
    pub firewall: String,
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub exits: BTreeMap<String, Socks5>,
    pub rev: u64,
    #[serde(default)]
    pub handoff: String,
    pub lines: Vec<Line>,
    pub baseline: BTreeMap<String, Usage>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Probe {
    pub request: String,
    pub site: String,
    pub site_port: u16,
    pub start: u16,
    pub end: u16,
    pub count: usize,
    pub reserved: Vec<u16>,
}
#[derive(Serialize, Deserialize)]
pub enum Down {
    CheckExits {
        request: String,
        exits: BTreeMap<String, Socks5>,
    },
    Sync(Config),
    Routed(Config),
    Check(Probe),
}
impl Down {
    // Older agents must reject a routed configuration instead of ignoring
    // its extra fields and forwarding the corresponding traffic directly.
    pub fn sync(config: Config) -> Self {
        if config.lines.iter().any(|l| !l.exit_id.is_empty()) {
            Self::Routed(config)
        } else {
            Self::Sync(config)
        }
    }
}
#[derive(Serialize, Deserialize)]
pub enum Up {
    ExitResults {
        request: String,
        results: Vec<ExitResult>,
    },
    Heartbeat(Report),
    Checked {
        request: String,
        result: Result<Vec<u16>, String>,
    },
}
#[derive(Serialize, Deserialize)]
pub struct ExitResult {
    pub id: String,
    pub status: ExitStatus,
    pub ms: u32,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExitStatus {
    Passed,
    Failed,
    Timeout,
}
#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub id: String,
    pub key: String,
    pub token: String,
}

pub fn allocate(p: &Probe, available: impl Fn(u16) -> bool) -> Result<Vec<u16>> {
    ensure!(
        p.start >= 1024 && p.end >= p.start && (1..=100).contains(&p.count),
        "端口或数量超出范围"
    );
    let used: std::collections::HashSet<_> = p.reserved.iter().collect();
    let ports: Vec<_> = (p.start..=p.end)
        .filter(|port| !used.contains(port) && available(*port))
        .take(p.count)
        .collect();
    ensure!(
        ports.len() == p.count,
        "范围内仅剩 {} 个可用端口",
        ports.len()
    );
    Ok(ports)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ports() {
        let p = Probe {
            request: id(),
            site: String::new(),
            site_port: 443,
            start: 20000,
            end: 20004,
            count: 3,
            reserved: vec![20001],
        };
        assert_eq!(allocate(&p, |x| x != 20002).unwrap(), [20000, 20003, 20004]);
        assert!(allocate(&p, |_| false).is_err());
    }
    #[test]
    fn billing() {
        let mut l = Line::new(20000);
        let mut u = Usage::default();
        u.sample(&l, 8, 2, 100);
        u.sample(&l, 8, 2, 100);
        u.sample(&l, 3, 5, 110);
        assert_eq!((u.up, u.down), (11, 7));
        l.quota = 18;
        assert_eq!(l.state(&u), "流量耗尽");
        l.reset += 1;
        u.sample(&l, 4, 6, 110);
        assert_eq!(u.up + u.down, 0);
        l.expires = now() - 1;
        assert_eq!(l.state(&u), "已到期");
    }
    #[test]
    fn safety() {
        assert_eq!(normalize_site("  ").unwrap(), DEFAULT_SITE);
        assert!(normalize_site("http://localhost/").is_err());
        assert!(!public_ip("::ffff:127.0.0.1".parse().unwrap()));
        let data = seal(&[3; 32], &"test").unwrap();
        assert!(open::<String>(&[4; 32], &data).is_err());
        assert_eq!(open::<String>(&[3; 32], &data).unwrap(), "test");
    }
}
