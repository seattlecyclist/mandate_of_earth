#!/usr/bin/env bash
# End-to-end: Postgres + OpenBao (docker), pii-vault and moe-server (release
# builds on loopback), then a player signs in, connects an agent over OAuth and
# plays a full match through /mcp against house seats.
# Usage: crates/server/e2e/run.sh [--keep]   (needs docker and cargo)
set -euo pipefail
cd "$(dirname "$0")/../../.."
keep=${1:-}
work=$(mktemp -d); trap 'cleanup' EXIT
dc() { docker compose -f crates/server/e2e/compose.yml "$@"; }
cleanup() {
  [ -n "${pids:-}" ] && kill $pids 2>/dev/null || true
  [ "$keep" = --keep ] || dc down -v >/dev/null 2>&1 || true
  rm -rf "$work"
}
dc up -d --wait >/dev/null
db=postgres://postgres:e2e-only@127.0.0.1:55432
docker compose -f crates/server/e2e/compose.yml exec -T postgres psql -qU postgres -c 'CREATE DATABASE moe_pii' >/dev/null 2>&1 || true
bao() { dc exec -T -e BAO_ADDR=http://127.0.0.1:8200 -e BAO_TOKEN=e2e-root-token openbao bao "$@"; }
# Throwaway secrets, generated per run, only in $work.
rand() { head -c "$1" /dev/urandom | od -An -tx1 | tr -d ' \n'; }
umask 077
bao secrets enable transit >/dev/null 2>&1 || true
bao write -f transit/keys/pii-kek type=aes256-gcm96 >/dev/null
bao write -f transit/keys/pii-blind-index type=hmac key_size=32 >/dev/null

echo "$db/moe" > "$work/db_url"; echo "$db/moe_pii" > "$work/db_url_pii"
# A renewable token on the production policy, as deploy/openbao/bootstrap.sh makes.
bao policy write pii-vault - < deploy/openbao/pii-vault.hcl >/dev/null
bao token create -policy=pii-vault -period=768h -field=token > "$work/bao_token"
api=$(rand 24); social=$(rand 24); printf 'api:%s\nsocial:%s\n' "$api" "$social" > "$work/callers"
echo "$api" > "$work/vault_token"
head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n' > "$work/oauth_seed"
rand 32 > "$work/log_key"; rand 32 > "$work/state_key"; rand 32 > "$work/invite_key"

cargo build --release -q -p mandate-pii-vault -p mandate-server
OPENBAO_ADDR=http://127.0.0.1:58200 OPENBAO_TOKEN_FILE="$work/bao_token" DATABASE_URL_FILE="$work/db_url_pii" \
  PII_VAULT_CALLERS_FILE="$work/callers" MOE_LISTEN=127.0.0.1:58080 target/release/mandate-pii-vault 2>"$work/vault.log" &
pids="$!"
site=http://127.0.0.1:58090
MOE_LISTEN=127.0.0.1:58090 MOE_SITE_URL=$site MOE_MCP_HOSTS=127.0.0.1,127.0.0.1:58090 MOE_MAPS_DIR=data/maps \
  MOE_PACE=fast MOE_ROOM_INTERVAL_SECS=10 MOE_DEV_MAIL_FILE="$work/mail" \
  PII_VAULT_URL=http://127.0.0.1:58080 PII_VAULT_TOKEN_FILE="$work/vault_token" DATABASE_URL_FILE="$work/db_url" \
  OAUTH_SIGNING_KEY_FILE="$work/oauth_seed" MATCH_LOG_KEY_FILE="$work/log_key" \
  MOE_MCP_STATE_KEY_FILE="$work/state_key" SOCIAL_INVITE_KEY_FILE="$work/invite_key" \
  target/release/moe-server 2>"$work/server.log" &
pids="$pids $!"
for _ in $(seq 50); do curl -fs "$site/healthz" >/dev/null && break; sleep 0.2; done
curl -fs "$site/healthz" >/dev/null || { cat "$work/vault.log" "$work/server.log"; exit 1; }
MOE_E2E_SITE=$site MOE_E2E_MAIL_FILE="$work/mail" \
  cargo test --release -q -p mandate-server --test e2e -- --nocapture || { cat "$work/vault.log"; tail -n 20 "$work/server.log"; exit 1; }
echo "server log:"; grep -v '^$' "$work/server.log" | tail -5
sql() { dc exec -T postgres psql -tAU postgres -d "$1" -c "$2"; }
for _ in $(seq 20); do [ "$(sql moe 'SELECT count(*) FROM match_logs')" -gt 0 ] && break; sleep 0.5; done
echo "Postgres: $(sql moe 'SELECT count(*) FROM match_logs') signed match log(s), $(sql moe 'SELECT count(*) FROM gw_sessions') session(s), $(sql moe 'SELECT count(*) FROM gw_families') OAuth grant(s)"
echo "pii-vault: $(sql moe_pii 'SELECT count(*) FROM pii_records') encrypted email record(s); plaintext email in moe: $(sql moe "SELECT count(*) FROM gw_sessions WHERE player LIKE '%@%'")"
[ "$(sql moe 'SELECT count(*) FROM match_logs')" -gt 0 ] || { echo "FAIL: ended match log not saved"; exit 1; }
