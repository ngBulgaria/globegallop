#!/usr/bin/env bash
# Tests backup.sh against a throwaway Postgres: ./check.sh copies both and the migrations into
# /backup-test of its Postgres container and runs this there.
set -euo pipefail
cd "$(dirname "$0")"
export BACKUP_DIR=/tmp/backups PGHOST=127.0.0.1 PGUSER=gallop PGPASSWORD=gallop PGDATABASE=backup_test

fail() { echo "backup test: $*" >&2; exit 1; }
sql() { psql -X -q -At -v ON_ERROR_STOP=1 "$@"; }
backup() { ./backup.sh "$@" 2>>/tmp/backup.log; }
refused() { if backup "$@"; then fail "should refuse: $*"; fi; }
accounts() { sql -c "SELECT string_agg(a::text, ',' ORDER BY id) FROM accounts a"; }

sql -d postgres -c "CREATE DATABASE $PGDATABASE"
for f in migrations/*.sql; do sql -f "$f"; done
sql -c "INSERT INTO accounts (email_hash, display_name, name_key, settings, created_at, progress_m)
        SELECT int4send(k), 'Rider ' || k, 'rider' || k, '{\"keys\": {}}', now(), k * 1000.5
        FROM generate_series(1, 50) k"
# How people rode a race is kept for a day only, so it stays out of backups.
sql -c "WITH race AS (INSERT INTO featured_races (starts_at, laps, lap_km, seed) VALUES (now(), 1, 3, 1) RETURNING id),
        summary AS (INSERT INTO featured_summaries SELECT id, '{}' FROM race)
        INSERT INTO featured_recordings SELECT id, 1, 'how they rode' FROM race"
before="$(accounts)"
backup now
file="$(backup list | cut -d' ' -f1)"
backup latest >/tmp/copy.dump

# Since then: accounts gone, and a newer migration made a table.
sql -c "DELETE FROM accounts WHERE id > 10" -c "CREATE TABLE newer (id BIGINT)"
after="$(accounts)"

echo "no backup" >/tmp/bad.dump
head -c 3000 /tmp/copy.dump >/tmp/cut.dump
head -c -300 /tmp/copy.dump >/tmp/cut_late.dump # its list is whole, its data not
pg_restore --list /tmp/cut_late.dump >/dev/null || fail "cut too much"
refused restore /tmp/bad.dump
refused restore /tmp/cut.dump
refused restore /tmp/cut_late.dump
refused restore daily/none.dump
[ "$(accounts)" = "$after" ] || fail "a bad file changed the database"

PGAPPNAME=gallop psql -X -q -c "SELECT pg_sleep(60)" >/dev/null 2>&1 &
sleep 1
refused restore "$file"
kill $! && sql -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = 'gallop'" >/dev/null

backup restore "$file"
[ "$(accounts)" = "$before" ] || fail "the accounts are not the same"
kept="$(sql -c "SELECT (SELECT count(*) FROM featured_summaries), (SELECT count(*) FROM featured_recordings)")"
[ "$kept" = "1|0" ] || fail "of a race its summary belongs in a backup, its recording doesn't: $kept"
[ -z "$(sql -c "SELECT to_regclass('newer')")" ] || fail "a newer table stayed"
sql -c "INSERT INTO accounts (email_hash, created_at) VALUES ('new', now())" # ids go on
# The newest backup is of what is there now; what it replaced was kept, and goes back in too.
[ "$(backup list | wc -l)" = 3 ] || fail "not the first, the replaced and the new one"
cmp -s <(backup latest) "$BACKUP_DIR/$(backup list | tail -n 1 | cut -d' ' -f1)" || fail "not the newest"
replaced="$(backup list | sed -n 2p | cut -d' ' -f1)"
backup restore - <"$BACKUP_DIR/$replaced"
[ "$(accounts)" = "$after" ] || fail "what was replaced is not the same"

# A database without tables yet isn't worth a backup.
sql -d postgres -c "CREATE DATABASE empty"
PGDATABASE=empty timeout 2 ./backup.sh daily 2>>/tmp/backup.log || true
refused check

# By itself: one a day and one a week, old ones go.
mkdir -p $BACKUP_DIR/daily $BACKUP_DIR/weekly
touch -d '8 days ago' $BACKUP_DIR/daily/old.dump
touch -d '6 days ago' $BACKUP_DIR/daily/young.dump
touch -d '29 days ago' $BACKUP_DIR/weekly/old.dump
touch -d '8 days ago' $BACKUP_DIR/weekly/young.dump
# While it fails, nothing goes.
PGDATABASE=missing BACKUP_CHECK_S=1 timeout 3 ./backup.sh daily 2>>/tmp/backup.log || true
[ -f $BACKUP_DIR/daily/old.dump ] || fail "an old backup went without a new one"
BACKUP_CHECK_S=1 timeout 4 ./backup.sh daily 2>>/tmp/backup.log || true
backup check || fail "no daily backup"
for d in daily weekly; do
  [ ! -f $BACKUP_DIR/$d/old.dump ] || fail "$d: the old one stayed"
  [ -f $BACKUP_DIR/$d/young.dump ] || fail "$d: the young one went"
  [ "$(find $BACKUP_DIR/$d -name '*.dump' | wc -l)" = 2 ] || fail "$d: not exactly one new"
done
echo "backups: all good"
