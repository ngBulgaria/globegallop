#!/usr/bin/env bash
# Postfix (sending) and OpenDKIM (signing) for the game's emails, for both sites (M30 C).
#   DOMAIN      the game's domain
#   MAIL_HOSTNAME how this server calls itself (unset: DOMAIN); its IP's reverse DNS must say the same, and this
#               name must point at the IP (a separate name when DOMAIN is behind a proxy such as Cloudflare)
#   MAIL_FROM   the game's sender, e.g. "Globe Gallop <play@example.com>"
#   AIRACE_MAIL_FROM  airace.fun's sender, e.g. "airace.fun <play@airace.fun>" (optional): signed with a key
#               of its own domain
#   MAIL_CLIENTS  networks that may send through it (the compose network)
# Only these senders are allowed. Mail waits in memory only, and the log shows no addresses. Each sender's
# domain gets a signing key at the first start, kept in /keys (the first one's in /keys itself, as before).
set -euo pipefail

hostname="${MAIL_HOSTNAME:-${DOMAIN:-}}"
address() { sed -E 's/.*<([^<>]+)>.*/\1/' <<<"$1"; }
senders=("$(address "${MAIL_FROM:?}")")
[ -z "${AIRACE_MAIL_FROM:-}" ] || senders+=("$(address "$AIRACE_MAIL_FROM")")
first_domain="${senders[0]#*@}"
for sender in "${senders[@]}"; do
  if [ "${sender#*@}" = localhost ] || [ "${sender#*@}" = airace.localhost ] || [ "${DOMAIN:?}" = localhost ]; then
    echo "mail: set DOMAIN, MAIL_FROM (and AIRACE_MAIL_FROM) in .env (see .env.example)" >&2
    sleep 30 # not over and over
    exit 1
  fi
done

# Where a domain's key is kept: the game's (the first) in /keys, as before there were two.
keys_of() { if [ "$1" = "$first_domain" ]; then echo /keys; else echo "/keys/$1"; fi; }

mkdir -p /run/dkim
: >/run/dkim/keytable
: >/run/dkim/signingtable
allowed=()
for sender in "${senders[@]}"; do
  domain="${sender#*@}"
  dir="$(keys_of "$domain")"
  if [ ! -f "$dir/mail.private" ]; then
    mkdir -p "$dir"
    opendkim-genkey -b 2048 -s mail -d "$domain" -D "$dir"
    echo "mail: made a new signing key for $domain, its DNS record: docker compose exec mail dns"
  fi
  install -o opendkim -g opendkim -m 600 "$dir/mail.private" "/run/dkim/$domain.private"
  echo "mail._domainkey.$domain $domain:mail:/run/dkim/$domain.private" >>/run/dkim/keytable
  echo "*@$domain mail._domainkey.$domain" >>/run/dkim/signingtable
  allowed+=("$sender")
done
cat >/run/opendkim.conf <<CONF
Mode s
Canonicalization relaxed/relaxed
KeyTable file:/run/dkim/keytable
SigningTable refile:/run/dkim/signingtable
InternalHosts 0.0.0.0/0
Socket inet:8891@127.0.0.1
UserID opendkim
Syslog no
CONF

# Postfix lookup tables of our senders: "a=OK, b=OK".
table() { local IFS=,; local out=("${allowed[@]/%/=$1}"); echo "${out[*]}"; }

cp -r /etc/postfix.dist/. /etc/postfix/
chown postfix:postfix /var/lib/postfix
# Without chroots: there is nothing else in this container.
awk '$0 !~ /^[#[:space:]]/ && NF >= 8 { $5 = "n" } { print }' /etc/postfix.dist/master.cf >/etc/postfix/master.cf
cat >/etc/postfix/main.cf <<CONF
compatibility_level = 3.6
maillog_file = /dev/stdout
myhostname = $hostname
myorigin = $first_domain
inet_protocols = ipv4

# From the game only, as our own sender only, and never to this machine.
mynetworks = 127.0.0.0/8 ${MAIL_CLIENTS:?}
smtpd_relay_restrictions = permit_mynetworks, reject
smtpd_recipient_restrictions = permit_mynetworks, reject
smtpd_sender_restrictions = check_sender_access inline:{ $(table OK) }, reject
mydestination =
alias_maps =
message_size_limit = 20000
always_add_missing_headers = yes
disable_vrfy_command = yes

# Signed, or not sent at all.
smtpd_milters = inet:127.0.0.1:8891
milter_default_action = tempfail
# How the game's container is called is nobody's business.
header_checks = regexp:{ { /^Received:/ IGNORE } }

# Encrypted whenever the other side can (nearly all).
smtp_tls_security_level = may
smtp_tls_CAfile = /etc/ssl/certs/ca-certificates.crt

# A code works for 10 minutes: try often, then forget the email. Nobody reads what comes back.
queue_run_delay = 60s
minimal_backoff_time = 60s
maximal_backoff_time = 120s
maximal_queue_lifetime = 15m
bounce_queue_lifetime = 0
notify_classes =
transport_maps = inline:{ $(table discard:) }
CONF

# No addresses in the log, also not in what other servers answer ("no such user ada").
mask() {
  sed -u -E \
    -e 's/(5\.1\.[0-9]+) .*/\1 (no such address)/' \
    -e 's/[^][ <>=,;:"()]+@[^][ <>=,;:"()]+/***/g'
}

opendkim -f -x /run/opendkim.conf &
postfix start-fg > >(mask) 2>&1 &
trap 'postfix stop >/dev/null 2>&1; exit 0' TERM INT
# Either of them ending ends the container, and Docker starts it again.
wait -n || true
echo "mail: stopped by itself" >&2
exit 1
