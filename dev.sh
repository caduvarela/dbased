#!/usr/bin/env bash
# Starts the dev databases and runs DBased. Usage: ./dev.sh [--fake]
set -euo pipefail
cd "$(dirname "$0")"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if [ "${1:-}" = "--fake" ]; then
  exec cargo run -p dbased-app --features fake-core
fi
docker compose up -d --wait
exec cargo run -p dbased-app
