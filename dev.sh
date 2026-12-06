#!/usr/bin/env bash
# Starts the dev databases and runs DBased. Usage: ./dev.sh [--fake]
set -euo pipefail
cd "$(dirname "$0")"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
# @NOTE: reuse the main checkout's build cache when it exists, to avoid a cold build.
shared="$(cd .. && pwd)/../dbased/target"
if [ -z "${CARGO_TARGET_DIR:-}" ] && [ -d "$shared" ]; then
  export CARGO_TARGET_DIR="$(cd "$shared" && pwd)"
fi
if [ "${1:-}" = "--fake" ]; then
  exec cargo run -p dbased-app --features fake-core
fi
docker compose up -d --wait
exec cargo run -p dbased-app
