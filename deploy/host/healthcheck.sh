#!/usr/bin/env bash
# Every minute: alert when a container is unhealthy or the public site stops answering. Alerts on change only.
set -uo pipefail
state=/var/lib/moe/health-state; mkdir -p "$(dirname "$state")"
problems=""
while read -r name status; do
  case "$status" in *unhealthy*|*Restarting*|*Exited*) problems+="$name: $status; ";; esac
done < <(docker ps -a --filter label=com.docker.compose.project=moe --format '{{.Names}} {{.Status}}')
curl -fsS --max-time 10 -o /dev/null "${MOE_PUBLIC_URL:-https://mandateofearth.com}/healthz" || problems+="public /healthz failed; "
prev="$(cat "$state" 2>/dev/null || true)"
if [ "$problems" != "$prev" ]; then
  echo -n "$problems" > "$state"
  "$(dirname "$0")/notify.sh" "${problems:-recovered, all healthy}"
fi
