#!/usr/bin/env bash
# Keeps the VPS on the newest `main`. GitHub builds the images of each commit there (images.yml); this
# looks every minute whether there is a newer one whose images are ready, and then: a backup, the new
# version, and the version before back by itself if the new one doesn't come up healthy.
#   sudo ./deploy.sh install   once: a systemd timer runs it every minute, as the user who called sudo
#   ./deploy.sh                look once, right now
#   ./deploy.sh status         what is live, what is on `main`, what failed
#   journalctl -u gallop-deploy        what it did
# Which version runs is in docker-compose.override.yml (written here, not in git), so `docker compose`
# by hand uses the same images. Don't `git pull` here: this checks out each commit itself.
# Images: ghcr.io/ngbulgaria/globegallop-{game,mail}:COMMIT (IMAGES= to use others).
#
# Read whole before it runs ({ ... }): checking out a commit may change this file.
{
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

images="${IMAGES:-ghcr.io/ngbulgaria/globegallop}"
state=.deploy # not in git: live (the commit running), failed (one that didn't come up)
compose=(docker compose --profile prod)

log() { echo "deploy: $*"; }
short() { echo "${1:0:12}"; }
read_state() { cat "$state/$1" 2>/dev/null || true; }

# Runs a command quietly; its output is shown only when it fails.
quiet() {
  local out
  if out="$("$@" 2>&1)"; then return 0; fi
  printf '%s\n' "$out" | tail -n 20
  return 1
}

# The images of commit $1, for every docker compose here.
use() {
  cat >docker-compose.override.yml.new <<YML
# Written by deploy.sh, not in git: the images of the version that is live.
services:
  game:
    image: $images-game:$1
  mail:
    image: $images-mail:$1
YML
  mv docker-compose.override.yml.new docker-compose.override.yml
}

# Starts what is checked out, coming from commit $1, and waits until it is healthy. With $2, the game
# must also say it is that version.
start() {
  local from="$1" want="${2:-}"
  [ -f docker-compose.override.yml ] && { quiet "${compose[@]}" pull game mail || return 1; }
  # The game's stop waits for races on (up to 10 minutes, stop_grace_period), then hands over.
  quiet "${compose[@]}" up -d --no-build --wait --wait-timeout 900 || return 1
  # Files mounted one by one: a container keeps seeing the old one after a checkout.
  local file service
  for pair in Caddyfile:caddy backup.sh:backup; do
    file="${pair%%:*}" service="${pair#*:}"
    if ! git diff --quiet "$from" HEAD -- "$file"; then
      quiet "${compose[@]}" up -d --wait --wait-timeout 60 --force-recreate --no-deps --no-build "$service" || return 1
    fi
  done
  [ -z "$want" ] && return 0
  local port
  port="$("${compose[@]}" port game 8080)"
  curl -fsS -m 5 "http://$port/healthz" | grep -q "\"version\":\"$want\""
}

deploy() {
  mkdir -p "$state"
  exec 9>"$state/lock"
  flock -n 9 || exit 0
  local target live
  target="$(git ls-remote origin refs/heads/main | cut -f1)"
  [ -n "$target" ] || { log "can't ask GitHub which commit is on main"; exit 1; }
  live="$(read_state live)"
  [ "$target" != "$live" ] || exit 0
  [ "$target" != "$(read_state failed)" ] || exit 0
  # Still being built (or the build failed): look again next time.
  for name in mail game; do
    docker manifest inspect "$images-$name:$target" >/dev/null 2>&1 || exit 0
  done

  log "$(short "$target") is on main: a backup first"
  quiet "${compose[@]}" exec -T backup backup now || { log "the backup failed: not updating"; exit 1; }
  local before
  before="$(git rev-parse HEAD)"
  quiet git fetch -q origin main || { log "git fetch failed"; exit 1; }
  quiet git checkout -q --detach "$target" || { log "git checkout failed (files changed by hand?)"; exit 1; }
  use "$target"
  log "$(short "$target"): starting it (the game hands over once no race is on)"
  if start "$before" "$target"; then
    echo "$target" >"$state/live"
    rm -f "$state/failed"
    log "$(short "$target") is live"
    quiet docker image prune -af --filter until=168h || true
    exit 0
  fi

  echo "$target" >"$state/failed"
  log "$(short "$target") didn't come up healthy: back to ${live:+$(short "$live")}${live:-the version before}"
  quiet git checkout -q --detach "$before"
  if [ -n "$live" ]; then use "$live"; else rm -f docker-compose.override.yml; fi
  if start "$target" "$live"; then
    log "${live:+$(short "$live")}${live:-the version before} is live again; $(short "$target") waits for a newer commit"
  else
    log "the version before didn't come up either: see docker compose ps"
  fi
  exit 1
}

status() {
  local live failed
  live="$(read_state live)" failed="$(read_state failed)"
  echo "live:   ${live:-(started by hand)}"
  echo "main:   $(git ls-remote origin refs/heads/main | cut -f1)"
  [ -n "$failed" ] && echo "failed: $failed (waits for a newer commit)"
  systemctl is-active --quiet gallop-deploy.timer && echo "timer:  on" || echo "timer:  off (sudo ./deploy.sh install)"
}

install() {
  local user="${SUDO_USER:?run it with sudo, as the user who deploys}"
  [ "$(id -u)" = 0 ] || { echo "run it with sudo" >&2; exit 1; }
  cat >/etc/systemd/system/gallop-deploy.service <<UNIT
[Unit]
Description=Globe Gallop: put the newest main live
After=docker.service network-online.target
Wants=network-online.target

[Service]
Type=oneshot
User=$user
ExecStart=$PWD/deploy.sh
# Only what it says (notice), not a line for each run every minute.
SyslogLevel=notice
LogLevelMax=notice
UNIT
  cat >/etc/systemd/system/gallop-deploy.timer <<UNIT
[Unit]
Description=Globe Gallop: look for a new version every minute

[Timer]
OnBootSec=2min
OnUnitInactiveSec=1min

[Install]
WantedBy=timers.target
UNIT
  systemctl daemon-reload
  systemctl enable --now gallop-deploy.timer
  echo "on: it looks every minute (journalctl -u gallop-deploy)"
}

case "${1:-}" in
  "") deploy ;;
  status) status ;;
  install) install ;;
  *) echo "usage: ./deploy.sh [status | install]" >&2; exit 2 ;;
esac
exit
}
