#!/usr/bin/env bash
# A deploy with matches running, on the real binary: process A starts on
# Postgres, takes ownership and runs house-only matches; process B starts as
# Kamal's new container would, asks A to hand over, and carries the same
# matches on. Checks the live-matches page answers 200 on both (it panicked on
# a blocking Postgres call in f402041) and that B resumes A's matches.
# Usage: crates/server/e2e/handover.sh   (cargo; Postgres from docker compose,
# or set MOE_HANDOVER_DATABASE_URL to an empty test database)
set -euo pipefail
cd "$(dirname "$0")/../../.."
work=$(mktemp -d)
pids=""
cleanup() {
  [ -n "$pids" ] && kill $pids 2>/dev/null || true
  [ -z "${MOE_HANDOVER_DATABASE_URL:-}" ] && docker compose -f crates/server/e2e/compose.yml down -v >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
db=${MOE_HANDOVER_DATABASE_URL:-}
if [ -z "$db" ]; then
  docker compose -f crates/server/e2e/compose.yml up -d --wait postgres >/dev/null
  db=postgres://postgres:e2e-only@127.0.0.1:55432/moe
fi
umask 077
rand() { head -c "$1" /dev/urandom | od -An -tx1 | tr -d ' \n'; }
echo "$db" > "$work/db_url"
head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n' > "$work/oauth_seed"
rand 32 > "$work/log_key"; rand 32 > "$work/state_key"; rand 24 > "$work/vault_token"

cargo build --release -q -p mandate-server
start() { # name port
  MOE_LISTEN=127.0.0.1:$2 MOE_SITE_URL=http://127.0.0.1:$2 MOE_MCP_HOSTS=127.0.0.1:$2 MOE_MAPS_DIR=data/maps \
    MOE_COUNTRIES=us MOE_RUN_EMPTY=1 MOE_ROOM_INTERVAL_SECS=10 MOE_JOIN_WAIT_SECS=5 MOE_DEV_MAIL_FILE="$work/mail" \
    PII_VAULT_URL=http://127.0.0.1:9 PII_VAULT_TOKEN_FILE="$work/vault_token" DATABASE_URL_FILE="$work/db_url" \
    OAUTH_SIGNING_KEY_FILE="$work/oauth_seed" MATCH_LOG_KEY_FILE="$work/log_key" MOE_MCP_STATE_KEY_FILE="$work/state_key" \
    target/release/moe-server 2>"$work/$1.log" &
  pids="$pids $!"
}
wait_for() { # file pattern seconds
  for _ in $(seq $(($3 * 5))); do grep -q "$2" "$1" && return 0; sleep 0.2; done
  echo "FAIL: no '$2' in $1:"; tail -n 30 "$1"; exit 1
}
live() { curl -s -o "$work/live.json" -w '%{http_code}' "http://127.0.0.1:$1/v1/matches/live"; }

start a 58091
wait_for "$work/a.log" "handover event=owner" 20
wait_for "$work/a.log" "match event=start" 90
code=$(live 58091); [ "$code" = 200 ] || { echo "FAIL: A /v1/matches/live $code"; tail -n 20 "$work/a.log"; exit 1; }
running=$(grep -o '"match_id":"[^"]*"' "$work/live.json" | head -1 | cut -d'"' -f4)
[ -n "$running" ] || { echo "FAIL: no live match on A"; exit 1; }
echo "A owns, running $running"

start b 58092
wait_for "$work/a.log" "handover event=released" 30
wait_for "$work/b.log" "handover event=owner" 30
grep -q "match event=resume match=$running" "$work/b.log" || { echo "FAIL: B did not resume $running"; tail -n 20 "$work/b.log"; exit 1; }
code=$(live 58092); [ "$code" = 200 ] || { echo "FAIL: B /v1/matches/live $code"; tail -n 20 "$work/b.log"; exit 1; }
grep -q "\"$running\"" "$work/live.json" || { echo "FAIL: $running not live on B"; cat "$work/live.json"; exit 1; }
if grep -q "panicked" "$work/a.log" "$work/b.log"; then echo "FAIL: a panic in the logs"; grep -h panicked "$work"/*.log; exit 1; fi
echo "PASS: B resumed $running after A handed over; /v1/matches/live 200 on both"
grep -h "handover event" "$work/a.log" "$work/b.log"
