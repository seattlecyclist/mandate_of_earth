#!/usr/bin/env bash
# One-time (and re-runnable) host setup, as root, from a checkout at /opt/moe. Does NOT start the stack or open the firewall.
set -euo pipefail
[ "$(id -u)" = 0 ] || { echo "run as root" >&2; exit 1; }
repo="$(cd "$(dirname "$0")/../.." && pwd)"; [ "$repo" = /opt/moe ] || echo "warning: units expect the checkout at /opt/moe (found $repo)" >&2
id moe >/dev/null 2>&1 || useradd --system --uid 10001 --user-group --no-create-home --shell /usr/sbin/nologin moe
install -d -m 0750 -o root -g moe /etc/moe /etc/moe/tls /etc/moe/backup.d
install -d -m 0755 /srv/moe/site /var/lib/moe /var/backups/moe
ln -sf /opt/moe/deploy/scripts/moe /usr/local/bin/moe; ln -sf /opt/moe/deploy/scripts/moe-secrets /usr/local/bin/moe-secrets
[ -f /etc/moe/tls/cloudflare-origin-pull-ca.pem ] || curl -fsS https://developers.cloudflare.com/ssl/static/authenticated_origin_pull_ca.pem -o /etc/moe/tls/cloudflare-origin-pull-ca.pem
moe-secrets init
install -m 0644 "$repo"/deploy/host/systemd/* /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now moe-backup.timer moe-restore-test.timer moe-cf-ips.timer moe-healthcheck.timer
echo "next: see deploy/RUNBOOK.md step 3 (Postgres), 4 (TLS cert), 5 (firewall), 6 (start)"
