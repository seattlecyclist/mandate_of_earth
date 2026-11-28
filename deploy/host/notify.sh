#!/usr/bin/env bash
# Send an alert: notify.sh "text". Webhook URL (ntfy, Slack, Discord-compatible JSON) lives in /etc/moe/secrets/alert_webhook_url.
set -euo pipefail
url="$(cat /etc/moe/secrets/alert_webhook_url 2>/dev/null || true)"
msg="[mandateofearth $(hostname)] ${1:-alert}"
echo "$msg" >&2
[ -n "$url" ] || exit 0
curl -fsS --max-time 15 -H 'Content-Type: application/json' -d "$(jq -nc --arg t "$msg" '{text:$t,content:$t}')" "$url" >/dev/null || true
