# Sends the game's sign-in emails straight to the players' mail servers. It only sends: nothing
# from outside reaches it. See start.sh; dns.sh prints the DNS records it needs.
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      postfix opendkim opendkim-tools ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && mv /etc/postfix /etc/postfix.dist && mkdir /etc/postfix
COPY start.sh /usr/local/bin/start
COPY dns.sh /usr/local/bin/dns
EXPOSE 25
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --start-interval=1s CMD ["bash", "-c", \
  "kill -0 $(cat /var/spool/postfix/pid/master.pid) && exec 3<>/dev/tcp/127.0.0.1/8891"]
CMD ["start"]
