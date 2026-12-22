#!/usr/bin/env bash
# Backups of the accounts database. Runs inside the `backup` container (prod profile), which makes
# one a day by itself; the files are in ./backups on the host. By hand:
#   docker compose exec backup backup now               one more, right away (before an update)
#   docker compose exec backup backup list              what there is
#   docker compose stop game                            go back to one:
#   docker compose exec backup backup restore daily/gallop-2026-12-11_0300.dump
#   docker compose start game
# From and to another machine:
#   docker compose exec -T backup backup latest > gallop.dump
#   docker compose exec -T backup backup restore - < gallop.dump
# Kept: daily ones 7 days, weekly and by hand 28 days. Old ones go only after a new one
# was made, so when backups fail the last good ones stay.
# Where the database is: the usual PGHOST, PGUSER, PGPASSWORD, PGDATABASE.
set -euo pipefail

dir="${BACKUP_DIR:-/backups}"
db="${PGDATABASE:?}"

log() { printf '%s backup: %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }

# Makes one in $1 (daily, weekly, manual) and drops those there older than $2 days.
# It gets its name only once it is complete and readable.
make() {
  local to="$dir/$1" keep_days="$2" name
  name="gallop-$(date -u +%F_%H%M%S).dump"
  mkdir -p "$to"
  # Seat reminders hold email addresses for minutes, hand-offs sign-ins for a minute, recordings how people rode for a
  # day: never in a backup.
  if ! pg_dump -Fc --exclude-table-data=seat_reminders --exclude-table-data=handoffs \
    --exclude-table-data=featured_recordings -f "$to/.part" || ! pg_restore --list "$to/.part" >/dev/null; then
    rm -f "$to/.part"
    log "FAILED ($1)"
    return 1
  fi
  while [ -e "$to/$name" ]; do # two in one second
    sleep 1
    name="gallop-$(date -u +%F_%H%M%S).dump"
  done
  mv "$to/.part" "$to/$name"
  find "$to" -name '*.dump' -mmin "+$((keep_days * 24 * 60))" -delete
  log "made $1/$name ($(stat -c %s "$to/$name") bytes)"
}

# Is there one in $1 from the last $2 minutes?
recent() { [ -n "$(find "$dir/$1" -name '*.dump' -mmin "-$2" 2>/dev/null)" ]; }

# Is the database there but still empty (a new server, the game hasn't made its tables)?
empty() {
  local tables
  tables="$(psql -X -At -c "SELECT to_regclass('accounts') IS NULL" 2>/dev/null)" && [ "$tables" = t ]
}

daily() {
  while true; do
    if empty; then
      sleep 5
      continue
    fi
    # A failed one is tried again at the next round.
    recent daily $((24 * 60)) || make daily 7 || true
    recent weekly $((7 * 24 * 60)) || make weekly 28 || true
    sleep "${BACKUP_CHECK_S:-600}"
  done
}

list() { (cd "$dir" && find . -name '*.dump' -printf '%P  %s bytes\n' | sort); }

# The newest of all, whichever way it was made.
latest() { find "$dir" -name '*.dump' -printf '%T@ %p\n' | sort -n | tail -n 1 | cut -d' ' -f2-; }

admin() { PGOPTIONS="-c client_min_messages=warning" psql -X -q -v ON_ERROR_STOP=1 -d postgres "$@"; }

# Fills a new database next to the old one and swaps them only when that
# worked, so a bad file changes nothing.
restore() {
  local file="$1" anyway="${2:-}" new="${db}_restoring" players
  if [ "$file" = - ]; then
    file="$dir/.incoming"
    # shellcheck disable=SC2064  # the name as it is now
    trap "rm -f '$file'" EXIT
    cat >"$file"
  elif [ -f "$dir/$file" ]; then
    file="$dir/$file"
  fi
  if ! pg_restore --list "$file" >/dev/null; then
    log "not a backup: $1 (see: backup list)"
    return 1
  fi
  players="$(admin -At -c "SELECT count(*) FROM pg_stat_activity WHERE datname = '$db' AND application_name = 'gallop'")"
  if [ "$players" != 0 ]; then
    log "the game is using the database: stop it first (docker compose stop game)"
    return 1
  fi
  admin -c "DROP DATABASE IF EXISTS $new WITH (FORCE)" -c "CREATE DATABASE $new TEMPLATE template0"
  if ! pg_restore --no-owner --exit-on-error --single-transaction -d "$new" "$file"; then
    admin -c "DROP DATABASE $new WITH (FORCE)"
    log "could not restore $1, nothing changed"
    return 1
  fi
  # What is there now is kept like any backup made by hand.
  if ! make manual 28 && [ "$anyway" != --anyway ]; then
    admin -c "DROP DATABASE $new WITH (FORCE)"
    log "nothing changed: the present database can't be backed up first (add --anyway to replace it all the same)"
    return 1
  fi
  admin -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" -c "ALTER DATABASE $new RENAME TO $db"
  log "restored $1"
  # So the newest backup is what is there now, not what was replaced.
  make manual 28
}

case "${1:-}" in
  daily) daily ;;
  now) make manual 28 ;;
  list) list ;;
  latest)
    newest="$(latest)"
    [ -n "$newest" ] || { log "there is none yet"; exit 1; }
    cat "$newest"
    ;;
  restore) restore "${2:?which one? (see: backup list)}" "${3:-}" ;;
  check) recent daily $((26 * 60)) ;; # the container's health
  *)
    echo "usage: backup now | list | latest | restore FILE|- [--anyway]" >&2
    exit 2
    ;;
esac
