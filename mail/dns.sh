#!/usr/bin/env bash
# Prints the DNS records the mail server needs (docker compose exec mail dns), for each site's sender
# (MAIL_FROM, and AIRACE_MAIL_FROM when set).
set -euo pipefail
address() { sed -E 's/.*<([^<>]+)>.*/\1/' <<<"$1"; }
senders=("$(address "$MAIL_FROM")")
[ -z "${AIRACE_MAIL_FROM:-}" ] || senders+=("$(address "$AIRACE_MAIL_FROM")")
first_domain="${senders[0]#*@}"
for sender in "${senders[@]}"; do
  domain="${sender#*@}"
  dir=/keys
  [ "$domain" = "$first_domain" ] || dir="/keys/$domain"
  key="$(grep -o '"[^"]*"' "$dir/mail.txt" | tr -d '"\n')"
  cat <<TEXT
Three TXT records for $domain (name, then value):

@
v=spf1 ip4:YOUR_VPS_IP -all

mail._domainkey
$key

_dmarc
v=DMARC1; p=quarantine

TEXT
done
cat <<TEXT
An A record for ${MAIL_HOSTNAME:-$DOMAIN}: the VPS's IPv4 address (with Cloudflare: DNS only, not proxied)

And in the VPS provider's panel, the reverse DNS (PTR) of that address: ${MAIL_HOSTNAME:-$DOMAIN}
(one name for the server, whichever site's mail it sends)
TEXT
