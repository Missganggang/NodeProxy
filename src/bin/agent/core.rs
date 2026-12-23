use anyhow::Result;
use nodeproxy::*;
use prost::Name;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tonic::transport::Endpoint;
mod routes;
pub(crate) use routes::exit_address;
#[allow(clippy::all, dead_code)]
mod proto {
    include!(concat!(env!("OUT_DIR"), "/xray.rs"));
}
use proto::xray::{
    app::{
        proxyman::{
            ReceiverConfig,
            command::{handler_service_client::HandlerServiceClient, *},
        },
        stats::command::{stats_service_client::StatsServiceClient, *},
    },
    common::{
        net::{PortList, PortRange},
        protocol::User,
        serial::TypedMessage,
    },
    core::InboundHandlerConfig,
    proxy::vless::{Account, inbound},
    transport::internet::{StreamConfig, reality},
};

fn pack<T: Name>(m: T) -> Option<TypedMessage> {
    Some(TypedMessage {
        r#type: T::full_name(),
        value: m.encode_to_vec(),
    })
}
pub fn local_bind() -> Option<std::net::Ipv4Addr> {
    std::env::var("NP_URL")
        .unwrap_or_default()
        .starts_with("ws://127.0.0.1:")
        .then(|| {
            std::env::var("NP_LOOPBACK")
                .ok()
                .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
                .filter(|ip| ip.is_loopback())
                .unwrap_or(std::net::Ipv4Addr::LOCALHOST)
        })
}
fn inbound(l: &Line) -> Result<AddInboundRequest> {
    let target = reality::Config {
        dest: format!("{}:{}", l.site, l.site_port),
        r#type: "tcp".into(),
        server_names: vec![l.site.clone()],
        private_key: l.private.to_vec(),
        short_ids: vec![hex::decode(&l.sid)?],
        ..Default::default()
    };
    let stream = StreamConfig {
        protocol_name: "raw".into(),
        security_type: reality::Config::full_name(),
        security_settings: vec![pack(target).unwrap()],
        ..Default::default()
    };
    let port = l.port as u32;
    let listen = if let Some(bind) = local_bind() {
        use proto::xray::common::net::{IpOrDomain, ip_or_domain::Address};
        Some(IpOrDomain {
            address: Some(Address::Ip(bind.octets().to_vec())),
        })
    } else {
        None
    };
    let receiver = ReceiverConfig {
        listen,
        port_list: Some(PortList {
            range: vec![PortRange {
                from: port,
                to: port,
            }],
        }),
        stream_settings: Some(stream),
        ..Default::default()
    };
    let account = Account {
        id: l.uuid.clone(),
        flow: FLOW.into(),
        ..Default::default()
    };
    let proxy = inbound::Config {
        users: vec![User {
            email: l.id.clone(),
            account: pack(account),
            level: 0,
        }],
        decryption: "none".into(),
        ..Default::default()
    };
    Ok(AddInboundRequest {
        inbound: Some(InboundHandlerConfig {
            tag: l.tag(),
            receiver_settings: pack(receiver),
            proxy_settings: pack(proxy),
        }),
    })
}

pub async fn reconcile(c: &nodeproxy::Config, r: &mut Report, api: &str) -> Result<()> {
    r.routing = false;
    let conn = Endpoint::from_shared(format!("http://127.0.0.1:{api}"))?
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .connect()
        .await?;
    let mut handler = HandlerServiceClient::new(conn.clone());
    let mut stats = StatsServiceClient::new(conn.clone());
    let running: HashSet<_> = handler
        .list_inbounds(ListInboundsRequest { is_only_tags: true })
        .await?
        .into_inner()
        .inbounds
        .into_iter()
        .map(|i| i.tag)
        .filter(|t| t.starts_with("np-"))
        .collect();
    let boot = now()
        - stats
            .get_sys_stats(SysStatsRequest {})
            .await?
            .into_inner()
            .uptime as i64;
    let counters: HashMap<_, _> = stats
        .query_stats(QueryStatsRequest {
            pattern: "user>>>".into(),
            reset: false,
        })
        .await?
        .into_inner()
        .stat
        .into_iter()
        .map(|s| (s.name, s.value.max(0) as u64))
        .collect();
    let online: HashMap<_, _> = stats
        .get_users_stats(GetUsersStatsRequest {
            include_traffic: false,
            reset: false,
        })
        .await?
        .into_inner()
        .users
        .into_iter()
        .map(|s| (s.email, s.ips))
        .collect();
    let mut wanted = HashSet::new();
    let mut known = HashSet::new();
    for l in &c.lines {
        known.insert(&l.id);
        let u = r
            .usage
            .entry(l.id.clone())
            .or_insert_with(|| c.baseline.get(&l.id).cloned().unwrap_or_default());
        let value = |dir: &str| {
            *counters
                .get(&format!("user>>>{}>>>traffic>>>{dir}", l.id))
                .unwrap_or(&0)
        };
        let prev = u.up + u.down;
        u.sample(l, value("uplink"), value("downlink"), boot);
        u.ips = online
            .get(&l.id)
            .into_iter()
            .flatten()
            .map(|x| x.ip.clone())
            .collect();
        if !u.ips.is_empty() || u.up + u.down > prev {
            u.last = now()
        }
        u.status = l.state(u).into();
        u.error.clear();
        if u.status == "正常" {
            wanted.insert(l.tag());
        }
    }
    r.usage.retain(|k, _| known.contains(k));
    for tag in running.difference(&wanted) {
        handler
            .remove_inbound(RemoveInboundRequest { tag: tag.clone() })
            .await?;
    }
    routes::sync(c, r, &mut wanted, &mut handler, conn).await?;
    for l in &c.lines {
        let tag = l.tag();
        if wanted.contains(&tag)
            && !running.contains(&tag)
            && let Err(e) = handler.add_inbound(inbound(l)?).await
        {
            let u = r.usage.get_mut(&l.id).unwrap();
            u.status = "失败".into();
            u.error = format!(
                "无法监听 {}，请检查端口占用及核心配置 ({})",
                l.port,
                e.code()
            );
        }
    }
    r.rev = c.rev;
    Ok(())
}
