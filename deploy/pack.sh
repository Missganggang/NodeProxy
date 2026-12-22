#!/usr/bin/env bash
set -Eeuo pipefail
cd "$(dirname "$0")/.."
for arch in amd64 arm64; do
 if [[ $arch = amd64 ]]; then
   triple=x86_64; asset=64; digest=70d9c5eaee8950b117c1a00ee118ae1e65d3bfd4217c7447a4b37b0cb9d7d34e
 else
   triple=aarch64; asset=arm64-v8a; digest=8285bb6947cd549abdee391ec022860bdf1230a410b4fc57bd2ecbedbe9c4bd6
 fi
 out="deploy/packages/$arch"
 release="target/$triple-unknown-linux-musl/release"
 mkdir -p "bin/$arch" "$out" "target/pack-$arch"
 install -m755 "$release/panel" "bin/$arch/"
 install -m755 "$release/agent" "target/pack-$arch/"
 cp deploy/{xray.json,update.sh,nodeproxy-*.service} proto/LICENSE "target/pack-$arch/"
 (
  cd "target/pack-$arch"
  curl --retry 3 -fsSL "https://github.com/XTLS/Xray-core/releases/download/v26.12.22/Xray-linux-$asset.zip" -o core.zip
  echo "$digest  core.zip" | sha256sum --check --strict
  python3 -m zipfile -e core.zip extracted
  install -m755 extracted/xray .
  tar czf "../../$out/nodeproxy.tar.gz" agent xray LICENSE xray.json update.sh nodeproxy-*.service
 )
 (cd "$out" && sha256sum nodeproxy.tar.gz > nodeproxy.sha256)
done
