#!/usr/bin/env bash
# Postfix (sending) and OpenDKIM (signing) for the game's sign-in emails.
#   DOMAIN      the game's domain
#   MAIL_HOSTNAME how this server calls itself (unset: DOMAIN); its IP's reverse DNS must say the same, and this
#               name must point at the IP (a separate name when DOMAIN is behind a proxy such as Cloudflare)
#   MAIL_FROM   the only sender allowed, e.g. "Globe Gallop <play@example.com>"
#   MAIL_CLIENTS  networks that may send through it (the compose network)
# Mail waits in memory only, and the log shows no addresses. The signing key is made at the first start and
# kept in /keys.
set -euo pipefail

hostname="${MAIL_HOSTNAME:-${DOMAIN:-}}"
sender="$(sed -E 's/.*<([^<>]+)>.*/\1/' <<<"${MAIL_FROM:?}")"
from_domain="${sender#*@}"
if [ "$from_domain" = localhost ] || [ "${DOMAIN:?}" = localhost ]; then
  echo "mail: set DOMAIN and MAIL_FROM in .env (see .env.example)" >&2
  sleep 30 # not over and over
  exit 1
fi

if [ ! -f /keys/mail.private ]; then
  opendkim-genkey -b 2048 -s mail -d "$from_domain" -D /keys
  echo "mail: made a new signing key, its DNS record: docker compose exec mail dns"
fi
install -o opendkim -g opendkim -m 600 /keys/mail.private /run/dkim.private
cat >/run/opendkim.conf <<CONF
Mode s
Canonicalization relaxed/relaxed
Domain $from_domain
Selector mail
KeyFile /run/dkim.private
InternalHosts 0.0.0.0/0
Socket inet:8891@127.0.0.1
UserID opendkim
Syslog no
CONF

cp -r /etc/postfix.dist/. /etc/postfix/
chown postfix:postfix /var/lib/postfix
# Without chroots: there is nothing else in this container.
awk '$0 !~ /^[#[:space:]]/ && NF >= 8 { $5 = "n" } { print }' /etc/postfix.dist/master.cf >/etc/postfix/master.cf
cat >/etc/postfix/main.cf <<CONF
compatibility_level = 3.6
maillog_file = /dev/stdout
myhostname = $hostname
myorigin = $from_domain
inet_protocols = ipv4

# From the game only, as our own sender only, and never to this machine.
mynetworks = 127.0.0.0/8 ${MAIL_CLIENTS:?}
smtpd_relay_restrictions = permit_mynetworks, reject
smtpd_recipient_restrictions = permit_mynetworks, reject
smtpd_sender_restrictions = check_sender_access inline:{ $sender=OK }, reject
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
transport_maps = inline:{ $sender=discard: }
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
