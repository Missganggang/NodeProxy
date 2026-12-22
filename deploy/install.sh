#!/usr/bin/env bash
set -Eeuo pipefail
umask 077
base='@BASE@'
[[ $EUID -eq 0 && $1 == --id && $2 =~ ^[0-9a-f-]{36}$ && $3 == --token && $4 =~ ^[0-9a-f]{64}$ ]] || exit 2
id=$2
ticket=$4
echo NP_CHECK
source /etc/os-release
case "$ID:$VERSION_ID" in debian:12|debian:13|ubuntu:22.04|ubuntu:24.04) ;; *) exit 21;; esac
case "$(uname -m)" in
 x86_64) arch=amd64 ;;
 aarch64) arch=arm64 ;;
 *) exit 21 ;;
esac
if [[ -f /etc/nodeproxy/agent.env ]] && grep -Fxq "NP_ID=$id" /etc/nodeproxy/agent.env && grep -Fxq "NP_URL=${base/https:/wss:}/agent" /etc/nodeproxy/agent.env; then
 sed -i "s/^NP_TOKEN=.*/NP_TOKEN=$ticket/" /etc/nodeproxy/agent.env
 install -m 644 /opt/nodeproxy/nodeproxy-*.service /etc/systemd/system/
 systemctl daemon-reload
 systemctl enable --now nodeproxy-xray.service nodeproxy-agent.service
 systemctl restart nodeproxy-agent.service
 exit 0
fi
if systemctl list-unit-files --no-legend | grep -E '^(x-ui|3x-ui|xray)(@[^ ]*)?\.service ' >/dev/null ||
   [[ -e /usr/local/x-ui || -e /etc/x-ui || -e /etc/nodeproxy/agent.env ]] || pgrep -x xray >/dev/null || command -v xray >/dev/null; then
 echo '检测到已有服务，未进行更改' >&2; exit 20
fi
if ! command -v curl >/dev/null || ! command -v openssl >/dev/null || ! command -v ss >/dev/null; then
 apt-get update -qq
 DEBIAN_FRONTEND=noninteractive apt-get install -y curl ca-certificates openssl iproute2
fi
if [[ -n "$(ss -lntH 'sport = :10085')" ]]; then echo '10085 端口已占用' >&2; exit 20; fi
echo NP_FETCH
tmp=$(mktemp -d)
trap 'rm -f "$tmp/nodeproxy.tar.gz" "$tmp/nodeproxy.sha256"; rmdir "$tmp" || true' EXIT
cd "$tmp"
curl -fsSL --retry 3 "$base/packages/$arch/nodeproxy.tar.gz" -o nodeproxy.tar.gz
curl -fsSL --retry 3 "$base/packages/$arch/nodeproxy.sha256" -o nodeproxy.sha256
sha256sum --check --strict nodeproxy.sha256
install -d -m 755 /opt/nodeproxy /etc/nodeproxy
tar xzf nodeproxy.tar.gz -C /opt/nodeproxy --no-same-owner
cd /opt/nodeproxy
chmod 755 agent xray
chmod 644 xray.json
./xray run -test -c xray.json
./xray version
echo NP_START
cat > /etc/nodeproxy/agent.env <<EOF
NP_URL=${base/https:/wss:}/agent
NP_ID=$id
NP_TOKEN=$ticket
NP_KEY=$(openssl rand -hex 32)
NP_DB=/var/lib/nodeproxy-agent/agent.db
XRAY_BIN=/opt/nodeproxy/xray
EOF
if command -v ufw >/dev/null; then
 if LC_ALL=C ufw status | grep -q '^Status: active'; then
   echo NP_UFW=active >> /etc/nodeproxy/agent.env
 else
   echo NP_UFW=inactive >> /etc/nodeproxy/agent.env
 fi
fi
install -m 644 nodeproxy-*.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now nodeproxy-xray.service nodeproxy-agent.service
sleep 2
systemctl is-active --quiet nodeproxy-xray.service
systemctl is-active --quiet nodeproxy-agent.service
echo 'NodeProxy 已安装，请在面板核对注册状态和云防火墙。'
