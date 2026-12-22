#!/usr/bin/env bash
set -Eeuo pipefail
cd "$(dirname "$0")"
umask 077
domain=${1:-}
if [[ ! -e .env ]]; then
 [[ "$domain" =~ ^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$ ]] || { echo "用法：sudo bash deploy.sh panel.example.com"; exit 1; }
 command -v openssl >/dev/null
 cat >.env <<EOF
DOMAIN=${domain,,}
NP_MASTER_KEY=$(openssl rand -hex 32)
NP_ADMIN_PASSWORD=$(openssl rand -hex 18)
DB_PASSWORD=$(openssl rand -hex 32)
EOF
 fresh=1
fi
docker compose version >/dev/null
if [[ ! -x bin/amd64/panel || ! -x bin/arm64/panel || ! -s deploy/packages/arm64/nodeproxy.tar.gz || ! -s deploy/packages/amd64/nodeproxy.tar.gz || ! -e web/dist/index.html ]]; then
 bash deploy/build.sh
fi
install -d -m 700 -o 10001 -g 10001 backups
docker compose up -d --build --wait
echo "NodeProxy https://$(sed -n 's/^DOMAIN=//p' .env)"
if [[ ${fresh:-} ]]; then echo "初始账号 admin   密码 $(sed -n 's/^NP_ADMIN_PASSWORD=//p' .env)"; fi
echo '请妥善保管 .env 与异地备份，首次登录后修改密码并开启两步验证。'
