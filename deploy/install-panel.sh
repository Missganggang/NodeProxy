#!/usr/bin/env bash
# NodeProxy v0.1.3 · panel host only
set -Eeuo pipefail

fail() { printf 'NodeProxy 安装停止，%s\n' "$*" >&2; exit 1; }
fetch() {
  curl --proto '=https' --proto-redir '=https' -fLsS --retry 3 --connect-timeout 20 -o "$2" "$1"
}
valid_domain() {
  local domain=$1 label
  [[ ${#domain} -le 253 && $domain == *.* && $domain =~ ^[a-z0-9.-]+$ && $domain =~ \.[a-z][a-z0-9-]*$ ]] || return 1
  local parts
  IFS=. read -r -a parts <<< "$domain"
  for label in "${parts[@]}"; do
    [[ $label =~ ^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$ ]] || return 1
  done
}

ensure_docker() {
  export DEBIAN_FRONTEND=noninteractive
  local distro=$1 suite=$2 arch=$3 packages=()
  for tool in openssl tar gzip; do
    command -v "$tool" >/dev/null || packages+=("$tool")
  done
  [[ -f /etc/ssl/certs/ca-certificates.crt ]] || packages+=(ca-certificates)
  if (( ${#packages[@]} )); then
    apt-get update
    apt-get install -y --no-remove "${packages[@]}"
  fi
  if ! command -v docker >/dev/null; then
    printf '正在通过 Docker 官方软件源安装 Docker Engine 和 Compose。\n'
    if ! grep -qsE "download[.]docker[.]com/linux/$distro" /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; then
      install -d -m 0755 /etc/apt/keyrings
      fetch "https://download.docker.com/linux/$distro/gpg" "$tmp/docker.asc"
      install -m 0644 "$tmp/docker.asc" /etc/apt/keyrings/nodeproxy-docker.asc
      cat >"$tmp/docker.sources" <<EOF
Types: deb
URIs: https://download.docker.com/linux/$distro
Suites: $suite
Components: stable
Architectures: $arch
Signed-By: /etc/apt/keyrings/nodeproxy-docker.asc
EOF
      install -m 0644 "$tmp/docker.sources" /etc/apt/sources.list.d/nodeproxy-docker.sources
    fi
    apt-get update
    apt-get install -y --no-remove docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin ||
      fail 'Docker 安装失败。若存在冲突，请先检查已有容器运行环境。'
  elif ! docker compose version >/dev/null 2>&1; then
    apt-get update
    apt-get install -y --no-remove docker-compose-plugin ||
      apt-get install -y --no-remove docker-compose-v2 ||
      fail '当前 Docker 缺少 Compose v2，请先安装与它匹配的 Compose 插件。'
  fi
  if ! docker info >/dev/null 2>&1; then
    systemctl enable --now docker
    docker info >/dev/null || fail 'Docker 引擎未启动。'
  fi
  local help
  help=$(docker compose up --help)
  [[ $help == *--wait* ]] || fail '请升级 Docker Compose 至支持 up --wait 的版本。'
}

main() {
  [[ $EUID -eq 0 ]] || fail '请使用 root，或把命令末尾的 bash 改成 sudo bash。'
  [[ $# -le 1 ]] || fail '只需输入一个面板域名。'
  umask 022
  local dest=/opt/nodeproxy-panel version=0.1.3
  file=NodeProxy-$version-linux.tar.gz
  local digest=a13bdba2ad2a6b35eb216c5922855b758d65d79be0ff775462092254552488ae
  local base=https://github.com/Missganggang/NodeProxy/releases/download/v$version
  local domain=${1:-} stored='' arch first=1 upgrading=0
  [[ -f /etc/os-release ]] || fail '无法识别系统。'
  . /etc/os-release
  case "$ID:${VERSION_ID:-}" in
    debian:12|debian:13|ubuntu:22.04|ubuntu:24.04) ;;
    *) fail '支持 Debian 12/13、Ubuntu 22.04/24.04。' ;;
  esac
  arch=$(dpkg --print-architecture)
  [[ $arch == amd64 || $arch == arm64 ]] || fail '仅支持 AMD64 和 ARM64。'
  [[ -z ${DOCKER_HOST:-} && -z ${DOCKER_CONTEXT:-} ]] || fail '请使用本机默认 Docker 环境。'
  command -v curl >/dev/null || fail '请先安装 curl。'
  exec 9>/run/nodeproxy-panel-install.lock
  flock -n 9 || fail '已有另一项安装正在执行。'
  if [[ -e $dest || -L $dest ]]; then
    [[ ! -L $dest && -f $dest/.nodeproxy-release && ! -L $dest/.nodeproxy-release && ! -L $dest/.env ]] ||
      fail "$dest 并非受支持的一键安装目录，已保留原文件。"
    local installed
    installed=$(cat "$dest/.nodeproxy-release")
    case "$installed" in
      "$version") ;;
      0.1.0|0.1.1|0.1.2)
        [[ -f $dest/.env ]] || fail '找不到上一版 .env，请先找回原始配置和密钥。'
        upgrading=1
        ;;
      *) fail '不支持自动升级该版本，已保留原文件。' ;;
    esac
    if [[ -e $dest/.env ]]; then
      stored=$(sed -n 's/^DOMAIN=//p' "$dest/.env")
      [[ -n $stored ]] || fail '已有 .env 未设置 DOMAIN。'
      first=0
    fi
  fi
  if [[ -z $domain ]]; then
    domain=$stored
    if [[ -z $domain ]]; then
      printf '输入已解析到服务器 A 的面板域名，例如 panel.example.com（不含 https://）\n'
      read -r domain </dev/tty || fail '无交互终端，请使用 bash -s -- 面板域名。'
    fi
  fi
  domain=${domain,,}
  valid_domain "$domain" || fail '需要完整的域名，不要带协议、路径、IP 或端口。'
  [[ -z $stored || $stored == "$domain" ]] || fail "已有面板配置为 $stored，已保留原配置。"
  if (( first )); then
    if awk '$4=="0A" && $2 ~ /:(0050|01BB)$/ {busy=1} END {exit !busy}' /proc/net/tcp /proc/net/tcp6 2>/dev/null; then
      fail 'TCP 80 或 443 已被占用，请先规划现有网站和面板的端口。'
    fi
  fi

  install -d -m 0755 /opt
  tmp=$(mktemp -d /opt/.nodeproxy.XXXXXXXX)
  trap 'rm -f -- "$tmp/$file" "$tmp/docker.asc" "$tmp/docker.sources"; rmdir "$tmp" 2>/dev/null || true' EXIT
  if [[ ! -e $dest || $upgrading == 1 ]]; then
    printf '正在下载 NodeProxy v%s，架构 %s。\n' "$version" "$arch"
    fetch "$base/$file" "$tmp/$file"
    printf '%s  %s\n' "$digest" "$tmp/$file" | sha256sum --check --strict - ||
      fail '校验未通过，请勿执行下载的文件。'
  fi
  ensure_docker "$ID" "${UBUNTU_CODENAME:-$VERSION_CODENAME}" "$arch"
  if (( first )) && docker volume inspect nodeproxy_pg >/dev/null 2>&1; then
    fail '检测到旧的 NodeProxy 数据卷。请先找回原始 .env 和密钥。'
  fi
  if (( upgrading )); then
    docker volume inspect nodeproxy_pg >/dev/null 2>&1 ||
      fail '未找到原有数据库卷 nodeproxy_pg，请核对本机 Docker 环境和备份。'
    local backup item
    local files=(.dockerignore deploy.sh Caddyfile Dockerfile compose.yaml README.md proto/LICENSE bin web/dist deploy/packages .nodeproxy-release)
    for item in web proto deploy "${files[@]}"; do
      [[ ! -L $dest/$item ]] || fail "检测到符号链接 $item，请手动升级。"
    done
    backup=$(mktemp "/opt/nodeproxy-panel-v$installed.XXXXXXXX.tar.gz")
    tar -C "$dest" -czf "$backup" "${files[@]}"
    printf '旧版程序已保存到 %s。将保留原配置和数据。\n' "$backup"
    # The pinned release archive contains program files only. Keep .env,
    # backups/ and the existing Compose project and database volume in place.
    tar --no-same-owner --strip-components=1 -C "$dest" -xzf "$tmp/$file"
  elif [[ ! -e $dest ]]; then
    tar --no-same-owner -xzf "$tmp/$file" -C "$tmp"
    [[ -x "$tmp/NodeProxy/bin/$arch/panel" && -f "$tmp/NodeProxy/web/dist/index.html" ]] || fail '部署包不完整。'
    printf '%s\n' "$version" > "$tmp/NodeProxy/.nodeproxy-release"
    mv -T "$tmp/NodeProxy" "$dest"
  fi
  cd "$dest"
  unset DOMAIN DB_PASSWORD NP_MASTER_KEY NP_ADMIN_PASSWORD COMPOSE_FILE COMPOSE_PROJECT_NAME
  bash ./deploy.sh "$domain"
  if (( upgrading )); then
    printf '%s\n' "$version" > .nodeproxy-release
  fi
  printf '已安装到 %s。正在等待 HTTPS 证书。\n' "$dest"
  for attempt in {1..20}; do
    if [[ $(curl -fs --noproxy '*' --connect-timeout 3 --max-time 5 --resolve "$domain:443:127.0.0.1" "https://$domain/health" || true) == OK ]]; then
      printf '面板已就绪   https://%s\n' "$domain"
      return 0
    fi
    sleep 3
  done
  printf '容器已启动，HTTPS 暂未就绪。请检查域名和 80/443 端口，查看日志可运行 cd %s && docker compose logs --tail 80 caddy panel\n' "$dest" >&2
  return 1
}

main "$@"
