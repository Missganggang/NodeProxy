use super::{HandlerServiceClient, pack, proto::xray};
use anyhow::{Context, Result, ensure};
use nodeproxy::{Config, Report, Socks5, public_ip};
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    time::Duration,
};
use tonic::transport::Channel;
use xray::{
    app::{
        proxyman::{
            SenderConfig,
            command::{AddOutboundRequest, ListOutboundsRequest, RemoveOutboundRequest},
        },
        router::{
            self, RoutingRule,
            command::{
                AddRuleRequest, ListRuleRequest, RemoveRuleRequest,
                routing_service_client::RoutingServiceClient,
            },
        },
    },
    common::{
        net::{IpOrDomain, ip_or_domain::Address},
        protocol::{ServerEndpoint, User},
    },
    core::OutboundHandlerConfig,
    proxy::socks,
};

pub(crate) async fn exit_address(e: &Socks5) -> Result<IpAddr> {
    // Resolve on the node. Pin the validated IP to avoid a second DNS lookup.
    let mut ips = tokio::time::timeout(
        Duration::from_secs(4),
        tokio::net::lookup_host((e.host.as_str(), e.port)),
    )
    .await??
    .map(|addr| addr.ip().to_canonical());
    let ip = ips.next().context("SOCKS5 地址未解析")?;
    let allowed = |ip: IpAddr| public_ip(ip) || (super::local_bind().is_some() && ip.is_loopback());
    ensure!(
        allowed(ip) && ips.all(allowed),
        "SOCKS5 地址必须解析到公网 IP"
    );
    Ok(ip)
}

async fn outbound(e: &Socks5, tag: &str) -> Result<AddOutboundRequest> {
    let address = match exit_address(e).await? {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    };
    let user = (!e.user.is_empty()).then(|| User {
        account: pack(socks::Account {
            username: e.user.clone(),
            password: e.password.clone(),
        }),
        ..Default::default()
    });
    let proxy = socks::ClientConfig {
        server: Some(ServerEndpoint {
            address: Some(IpOrDomain {
                address: Some(Address::Ip(address)),
            }),
            port: e.port.into(),
            user,
        }),
    };
    Ok(AddOutboundRequest {
        outbound: Some(OutboundHandlerConfig {
            tag: tag.to_owned(),
            sender_settings: pack(SenderConfig::default()),
            proxy_settings: pack(proxy),
            ..Default::default()
        }),
    })
}

pub(super) async fn sync(
    c: &Config,
    report: &mut Report,
    wanted: &mut HashSet<String>,
    handler: &mut HandlerServiceClient<Channel>,
    conn: Channel,
) -> Result<()> {
    let mut router = RoutingServiceClient::new(conn);
    let rules = router
        .list_rule(ListRuleRequest {})
        .await
        .context("请更新节点 Xray 配置以启用 RoutingService")?
        .into_inner()
        .rules;
    let existing = handler
        .list_outbounds(ListOutboundsRequest {})
        .await?
        .into_inner()
        .outbounds;
    ensure!(
        existing.iter().any(|o| o.tag == "unrouted") && existing.iter().any(|o| o.tag == "direct"),
        "请使用新版节点的 Xray 配置"
    );
    report.routing = true;
    let installed: HashSet<_> = existing
        .into_iter()
        .map(|e| e.tag)
        .filter(|t| t.starts_with("np-socks-"))
        .collect();
    let mut active = HashSet::new();
    let mut failed = HashSet::new();
    let mut targets = HashMap::new();
    for l in &c.lines {
        let tag = l.tag();
        if !wanted.contains(&tag) {
            continue;
        }
        let target = if l.exit_id.is_empty() {
            "direct".to_owned()
        } else {
            let e = c
                .exits
                .get(&l.exit_id)
                .context("节点绑定的 SOCKS5 落地不存在")?;
            let out = format!("np-socks-{}", e.revision);
            if active.insert(out.clone()) && !installed.contains(&out) {
                let ok = match outbound(e, &out).await {
                    Ok(req) => handler.add_outbound(req).await.is_ok(),
                    Err(_) => false,
                };
                if !ok {
                    failed.insert(out.clone());
                }
            }
            if failed.contains(&out) {
                wanted.remove(&tag);
                let u = report.usage.get_mut(&l.id).context("缺少用量信息")?;
                u.status = "失败".into();
                u.error = "SOCKS5 落地配置失败，请检查公网地址、解析及核心版本".into();
                continue;
            }
            out
        };
        targets.insert(format!("np-rule-{tag}"), (tag, target));
    }
    // The static default blocks unmatched traffic. Install explicit routes
    // for both direct and SOCKS5 before opening any new inbound ports.
    for rule in rules {
        if !rule.rule_tag.starts_with("np-rule-") {
            continue;
        }
        if targets
            .get(&rule.rule_tag)
            .is_some_and(|(_, target)| *target == rule.tag)
        {
            targets.remove(&rule.rule_tag);
        } else {
            router
                .remove_rule(RemoveRuleRequest {
                    rule_tag: rule.rule_tag,
                })
                .await?;
        }
    }
    if !targets.is_empty() {
        let rule = targets
            .into_iter()
            .map(|(rule_tag, (tag, out))| RoutingRule {
                rule_tag,
                inbound_tag: vec![tag],
                target_tag: Some(router::routing_rule::TargetTag::Tag(out)),
                ..Default::default()
            })
            .collect();
        router
            .add_rule(AddRuleRequest {
                config: pack(router::Config {
                    rule,
                    ..Default::default()
                }),
                should_append: true,
            })
            .await?;
    }
    for tag in installed.difference(&active) {
        handler
            .remove_outbound(RemoveOutboundRequest { tag: tag.clone() })
            .await?;
    }
    Ok(())
}
