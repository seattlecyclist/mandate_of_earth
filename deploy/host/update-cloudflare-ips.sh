#!/usr/bin/env bash
# Refresh Cloudflare ranges used by caddy (trusted proxies) and the firewall. Weekly via moe-cf-ips.timer.
set -euo pipefail
d="$(cd "$(dirname "$0")/../caddy" && pwd)"
for v in 4 6; do
  curl -fsS --max-time 20 "https://www.cloudflare.com/ips-v$v" > "$d/cloudflare-ips-v$v.txt.new"
  grep -Eq '^[0-9a-fA-F:.]+/[0-9]+$' "$d/cloudflare-ips-v$v.txt.new" || { echo "unexpected content" >&2; exit 1; }
  mv "$d/cloudflare-ips-v$v.txt.new" "$d/cloudflare-ips-v$v.txt"
done
"$(dirname "$0")/firewall.sh" apply --quiet && echo "firewall sets updated"
