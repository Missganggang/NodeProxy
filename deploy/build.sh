#!/usr/bin/env bash
set -Eeuo pipefail
cd "$(dirname "$0")/.."
umask 022
docker buildx build -f deploy/build.Dockerfile --output type=local,dest=. .
