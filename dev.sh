#!/usr/bin/env bash
# Local dev without Docker: build the client WASM package, then run the server.
#   ./dev.sh            -> http://localhost:8080 (debug builds: quick to build, slow to run)
#   ./dev.sh --release  -> optimized server and WASM: use this when friends play on your
#                          machine (e.g. through a tunnel); debug builds lag with a few players
#   PORT=9000 ./dev.sh
# Needs Docker for Postgres (accounts, in the postgres_data volume) and Mailpit
# (sign-in emails: read them at http://localhost:8025). Without Docker, set
# DATABASE_URL to a Postgres of your own.
# Empty the accounts: docker compose down, then docker volume rm gallop_postgres_data
set -euo pipefail
cd "$(dirname "$0")"

release=false
for arg in "$@"; do
  case "$arg" in
    --release) release=true ;;
    *) echo "usage: $0 [--release]" >&2; exit 2 ;;
  esac
done

if [ -z "${DATABASE_URL:-}" ]; then
  if ! docker compose up -d --wait postgres; then
    echo "The game needs Postgres: start Docker (sudo systemctl start docker), or set DATABASE_URL" >&2
    exit 1
  fi
  export DATABASE_URL="postgres://gallop:${POSTGRES_PASSWORD:-gallop}@127.0.0.1:${POSTGRES_PORT:-5432}/gallop"
fi

if [ -z "${SMTP_HOST:-}" ]; then
  if command -v docker >/dev/null && docker compose --profile dev up -d mailpit; then
    export SMTP_HOST=127.0.0.1 SMTP_PORT=1025 SMTP_TLS=none
    echo "Sign-in emails: http://localhost:8025"
  else
    echo "No Docker for Mailpit: sign-in is off (or set SMTP_HOST yourself)"
  fi
fi

# Ctrl+C and start again: your ride carries on (in target/, not in git).
export HANDOVER_FILE="${HANDOVER_FILE:-target/handover.json}"

if $release; then
  wasm-pack build shared --profile wasm --target web --out-dir ../client/pkg --no-pack -- --features wasm
  exec cargo run --release -p gallop-server
else
  wasm-pack build shared --dev --target web --out-dir ../client/pkg --no-pack -- --features wasm
  exec cargo run -p gallop-server
fi
