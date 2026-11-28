#!/usr/bin/env bash
# Print the Cloudflare ranges space-separated, for CF_TRUSTED_PROXIES. Source of truth: cloudflare-ips-*.txt,
# refreshed weekly by host/update-cloudflare-ips.sh.
set -euo pipefail
cd "$(dirname "$0")"
cat cloudflare-ips-v4.txt cloudflare-ips-v6.txt | tr '\n' ' '
