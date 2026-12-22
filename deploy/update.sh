#!/usr/bin/env bash
# Runs on a registered node. No SSH credential is retained by the panel.
set -Eeuo pipefail
cd /opt/nodeproxy
[[ $EUID -eq 0 ]]
base=$(sed -n 's|^NP_URL=wss://\(.*\)/agent$|https://\1|p' /etc/nodeproxy/agent.env)
[[ "$base" == https://* ]]
case "$(uname -m)" in x86_64) arch=amd64 ;; aarch64) arch=arm64 ;; *) exit 21 ;; esac
dir=$(mktemp -d)
trap 'rm -f "$dir/nodeproxy.tar.gz" "$dir/nodeproxy.sha256"; rmdir "$dir" || true' EXIT
archive=/opt/nodeproxy/previous.tar.gz
apply_package(){
 tar xzf "$1" --no-same-owner || return 1
 chmod 755 xray agent || return 1
 chmod 644 xray.json || return 1
 ./xray run -test -c xray.json || return 1
 install -m 644 nodeproxy-*.service /etc/systemd/system/ || return 1
 systemctl daemon-reload
 systemctl restart nodeproxy-xray nodeproxy-agent || return 1
 sleep 6
 systemctl is-active --quiet nodeproxy-xray && systemctl is-active --quiet nodeproxy-agent
}
if [[ ${1:-} == rollback ]]; then apply_package "$archive"; exit; fi
(
 cd "$dir"
 for name in nodeproxy.tar.gz nodeproxy.sha256; do curl -fsSL --retry 3 "$base/packages/$arch/$name" -o "$name"; done
 sha256sum -c --strict nodeproxy.sha256
)
tar czf "$archive" agent xray xray.json update.sh nodeproxy-*.service
if ! apply_package "$dir/nodeproxy.tar.gz"; then
 echo "升级失败，正在恢复上一个版本" >&2
 apply_package "$archive"
 exit 1
fi
echo "本机服务已启动，请核对主控心跳。"
