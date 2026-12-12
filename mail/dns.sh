#!/usr/bin/env bash
# Prints the DNS records the mail server needs (docker compose exec mail dns).
set -euo pipefail
sender="$(sed -E 's/.*<([^<>]+)>.*/\1/' <<<"$MAIL_FROM")"
key="$(grep -o '"[^"]*"' /keys/mail.txt | tr -d '"\n')"
cat <<TEXT
Three TXT records for ${sender#*@} (name, then value):

@
v=spf1 ip4:YOUR_VPS_IP -all

mail._domainkey
$key

_dmarc
v=DMARC1; p=quarantine

An A record for ${MAIL_HOSTNAME:-$DOMAIN}: the VPS's IPv4 address (with Cloudflare: DNS only, not proxied)

And in the VPS provider's panel, the reverse DNS (PTR) of that address: ${MAIL_HOSTNAME:-$DOMAIN}
TEXT
