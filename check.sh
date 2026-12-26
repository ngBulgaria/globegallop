#!/usr/bin/env bash
# Every check a change must pass, in one go:
#   formatting, both clippy runs, the Rust tests, backups and deploy.sh, the WASM build, a syntax
#   check of every client script, the client's Node tests, and `cargo audit` when installed.
#   ./check.sh          everything, before a commit; stops at the first failing step and names it
#   ./check.sh shared   only the parts named, while you work: shared, server, client, deploy
#   ./check.sh horse 03 the riding test of one horse (or `example`), on new roads; then maybe --seed N --only rocks,mud
# Needs: rustup (it installs the Rust of rust-toolchain.toml), wasm-pack, Node 22+, and Docker
# for a throwaway Postgres (or TEST_DATABASE_URL, a Postgres the tests may make databases in; skips the backup tests).
# Optional: cargo-audit (`cargo install cargo-audit --locked`), for known advisories.
set -euo pipefail
cd "$(dirname "$0")"

if [ "${1:-}" = horse ]; then
  shift
  horse="${1:?which horse? ./check.sh horse 03}"
  shift
  exec cargo run --release --quiet -p gallop-riding-test -- "${horse#0}" "$@"
fi

parts=" ${*:-shared server client deploy} "
for part in $parts; do
  case "$part" in
    shared | server | client | deploy) ;;
    *) echo "no part '$part': shared, server, client, deploy (none: everything)" >&2; exit 2 ;;
  esac
done
has() { [[ "$parts" == *" $1 "* ]]; }

# Other programs go first.
renice -n 10 -p $$ >/dev/null 2>&1 || true

step() {
  local name="$1"
  shift
  printf '\n== %s\n' "$name"
  if ! "$@"; then
    printf '\nFAILED: %s\n' "$name" >&2
    exit 1
  fi
}

# An empty Postgres in memory for the tests, gone when this script ends.
postgres_id=""
start_postgres() {
  [ -z "${TEST_DATABASE_URL:-}" ] || return 0
  local id port
  id="$(docker run --rm -d --tmpfs /var/lib/postgresql -p 127.0.0.1::5432 \
    -e POSTGRES_USER=gallop -e POSTGRES_PASSWORD=gallop \
    postgres:18 -c fsync=off -c full_page_writes=off)" || return 1
  # shellcheck disable=SC2064  # the id as it is now
  trap "docker stop -t 1 $id >/dev/null" EXIT
  postgres_id="$id"
  port="$(docker port "$id" 5432/tcp | head -n 1)" || return 1
  for _ in $(seq 60); do
    if docker exec "$id" pg_isready -q -h 127.0.0.1 -U gallop; then
      export TEST_DATABASE_URL="postgres://gallop:gallop@$port/gallop"
      return 0
    fi
    sleep 0.5
  done
  return 1
}

# backup.sh inside that Postgres' container, which has the tools it needs.
test_backups() {
  docker exec "$postgres_id" mkdir /backup-test || return 1
  docker cp -q server/migrations "$postgres_id:/backup-test/" || return 1
  docker cp -q backup.sh "$postgres_id:/backup-test/" || return 1
  docker cp -q tests/backup_test.sh "$postgres_id:/backup-test/" || return 1
  docker exec "$postgres_id" /backup-test/backup_test.sh && return 0
  docker exec "$postgres_id" cat /tmp/backup.log >&2
  return 1
}

# rust-toolchain.toml and the Dockerfile's `rust:` image name the same Rust.
rust_pinned() {
  local toolchain image
  toolchain="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  image="$(sed -n 's/^FROM rust:\([0-9.]*\)-.*/\1/p' Dockerfile)"
  [ -n "$toolchain" ] && [ "$toolchain" = "$image" ] && return 0
  echo "rust-toolchain.toml has Rust '$toolchain', the Dockerfile's image '$image': make them the same" >&2
  return 1
}

node_check() {
  local f
  for f in client/*.js client/js/*.js client/airace/*.js client/handoff/*.js agent/*.mjs; do
    node --check "$f" || return 1
  done
}

step "Rust version (rust-toolchain.toml = Dockerfile)" rust_pinned
step "format (cargo fmt --check)" cargo fmt --all -- --check

if has shared; then
  step "clippy (shared, horse-code, riding-test)" cargo clippy -p gallop-shared -p gallop-horse-api -p gallop-horse-code -p gallop-riding-test --all-targets -- -D warnings
  step "clippy (shared, wasm)" cargo clippy -p gallop-shared --features wasm --target wasm32-unknown-unknown -- -D warnings
  step "tests (shared, horse-code, riding-test)" cargo test -p gallop-shared -p gallop-horse-code -p gallop-riding-test
fi

if has server; then
  step "clippy (server, loadtest)" cargo clippy -p gallop-server -p gallop-loadtest --all-targets -- -D warnings
  step "Postgres for the tests" start_postgres
  step "tests (server, loadtest)" cargo test -p gallop-server -p gallop-loadtest
  if [ -n "$postgres_id" ]; then
    step "backups (tests/backup_test.sh)" test_backups
  else
    printf '\n== backups: skipped (TEST_DATABASE_URL is set; they need the throwaway Postgres)\n'
  fi
fi

if has client; then
  step "WASM build (client/pkg)" wasm-pack build shared --profile wasm --target web --out-dir ../client/pkg --no-pack -- --features wasm
  step "client syntax (node --check)" node_check
  step "client and agent tests (node --test)" node --test 'tests/client/*.test.mjs' 'tests/agent/*.test.mjs'
fi

if has deploy; then
  step "deploying (tests/deploy_test.sh)" tests/deploy_test.sh
  if cargo audit --version >/dev/null 2>&1; then
    step "advisories (cargo audit)" cargo audit
  else
    printf '\n== advisories: skipped (cargo-audit not installed: cargo install cargo-audit --locked)\n'
  fi
fi

printf '\nAll checks passed (%s).\n' "$(echo $parts)"
