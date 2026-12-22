#!/usr/bin/env bash
# Tests deploy.sh with a stand-in for docker and curl and a git "origin" in a temporary folder:
# a new commit goes live once its images are there, a broken one is rolled back and not tried
# again, a changed Caddyfile restarts Caddy. Run by check.sh.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
stub="$tmp/stub" # what the stand-ins know and did
mkdir -p "$stub/bin"
export STUB="$stub" PATH="$stub/bin:$PATH" IMAGES=registry/gallop
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost

fail() { echo "FAIL: $*" >&2; exit 1; }

# docker: images "exist" when listed in $STUB/images; a version listed in $STUB/broken doesn't
# come up; every call is written to $STUB/calls.
cat >"$stub/bin/docker" <<'SH'
#!/usr/bin/env bash
echo "docker $*" >>"$STUB/calls"
case "$*" in
  "manifest inspect "*) grep -qxF "${3##*:}" "$STUB/images" 2>/dev/null; exit ;;
  *" port game 8080") echo 127.0.0.1:8080 ;;
  *" up -d "*)
    version=dev
    [ -f docker-compose.override.yml ] && version="$(sed -n 's/.*-game:\(.*\)$/\1/p' docker-compose.override.yml)"
    if grep -qxF "$version" "$STUB/broken" 2>/dev/null; then exit 1; fi
    echo "$version" >"$STUB/running"
    ;;
esac
exit 0
SH
cat >"$stub/bin/curl" <<'SH'
#!/usr/bin/env bash
printf '{"ok":true,"version":"%s"}' "$(cat "$STUB/running")"
SH
chmod +x "$stub/bin/docker" "$stub/bin/curl"

# origin, and the VPS's folder cloned from it
git init -q -b main "$tmp/work"
cd "$tmp/work"
cp "$root/deploy.sh" .
echo "caddy 1" >Caddyfile
echo "backup 1" >backup.sh
printf '/.deploy\n/docker-compose.override.yml\n' >.gitignore
git add -A && git commit -qm one
git clone -q --bare . "$tmp/origin.git"
git clone -q "$tmp/origin.git" "$tmp/vps"
vps="$tmp/vps"

commit() { # a new commit on origin's main; prints its id
  (cd "$tmp/work" && echo "$1" >>"${2:-notes}" && git add -A && git commit -qm "$1" && git push -q "$tmp/origin.git" main && git rev-parse HEAD)
}
run() { (cd "$vps" && ./deploy.sh) >"$stub/out" 2>&1; }
live() { cat "$vps/.deploy/live" 2>/dev/null || true; }
calls() { cat "$stub/calls" 2>/dev/null || true; }

# 1. A commit whose images aren't built yet: nothing happens.
two="$(commit two)"
run || fail "no images yet: $(cat "$stub/out")"
[ -z "$(live)" ] || fail "deployed without images"
! calls | grep -q "backup now" || fail "backed up for nothing"

# 2. Its images are there: backup, checkout, the new version live.
echo "$two" >>"$stub/images"
run || fail "deploy: $(cat "$stub/out")"
[ "$(live)" = "$two" ] || fail "live is $(live), not two"
[ "$(git -C "$vps" rev-parse HEAD)" = "$two" ] || fail "not checked out"
grep -q "registry/gallop-game:$two" "$vps/docker-compose.override.yml" || fail "override"
calls | grep -q "backup now" || fail "no backup before the update"
grep -q "is live" "$stub/out" || fail "says nothing: $(cat "$stub/out")"
! calls | grep -q "force-recreate" || fail "restarted Caddy for nothing"

# 3. Nothing new: nothing happens.
: >"$stub/calls"
run || fail "idle run: $(cat "$stub/out")"
[ "$(calls | grep -vc '^docker manifest')" = 0 ] || fail "did something: $(calls)"

# 4. A broken version: back to the one before, and not tried again.
three="$(commit three)"
echo "$three" >>"$stub/images"
echo "$three" >>"$stub/broken"
if run; then fail "a broken version counted as live"; fi
[ "$(live)" = "$two" ] || fail "live is $(live) after the rollback"
[ "$(cat "$vps/.deploy/failed")" = "$three" ] || fail "failed not noted"
[ "$(git -C "$vps" rev-parse HEAD)" = "$two" ] || fail "files not rolled back"
grep -q "registry/gallop-game:$two" "$vps/docker-compose.override.yml" || fail "images not rolled back"
[ "$(cat "$stub/running")" = "$two" ] || fail "the version before isn't running"
grep -q "back to ${two:0:12}$" "$stub/out" || fail "rollback not told: $(cat "$stub/out")"
grep -q " ${two:0:12} is live again" "$stub/out" || fail "rollback's end not told: $(cat "$stub/out")"
: >"$stub/calls"
run || fail "after a failure: $(cat "$stub/out")"
! calls | grep -q "backup now" || fail "tried the broken version again"

# 5. A fix with a new Caddyfile: live, and Caddy restarted (its file is mounted on its own).
four="$(commit "caddy 2" Caddyfile)"
echo "$four" >>"$stub/images"
: >"$stub/calls"
run || fail "the fix: $(cat "$stub/out")"
[ "$(live)" = "$four" ] || fail "the fix isn't live"
[ ! -e "$vps/.deploy/failed" ] || fail "the old failure is still noted"
calls | grep -q -- "--force-recreate --no-deps --no-build caddy" || fail "Caddy not restarted: $(calls)"
! calls | grep -q -- "--force-recreate --no-deps --no-build backup" || fail "backup restarted for nothing"

echo "deploy.sh: all good"
