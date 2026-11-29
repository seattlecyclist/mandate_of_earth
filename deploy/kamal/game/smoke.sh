#!/usr/bin/env bash
# Rehearse the Kamal layout locally: the game image and its accessories with the
# same names, caps and read-only options as deploy.yml, throwaway secrets, a
# dev OpenBao. Checks health, routes and memory, then removes everything.
# Usage: deploy/kamal/game/smoke.sh [image]   (default moe-game:local; build it
# first with docker build -f deploy/kamal/game/Dockerfile -t moe-game:local .)
set -euo pipefail
cd "$(dirname "$0")/../../.."
img=${1:-moe-game:local}; net=moe-smoke; work=$(mktemp -d)
names="moe-game-web moe-game-pii-vault moe-game-openbao moe-game-postgres"
cleanup() { docker rm -f $names >/dev/null 2>&1 || true; docker volume rm moe-smoke-data >/dev/null 2>&1 || true
            docker network rm $net >/dev/null 2>&1 || true; rm -rf "$work"; }
trap cleanup EXIT; cleanup; mkdir -p "$work"
r() { head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
pg=$(r); app=$(r); pii=$(r); api=$(r)
lock=(--read-only --cap-drop ALL --security-opt no-new-privileges:true)
docker network create $net >/dev/null
docker run -d --name moe-game-postgres --network $net --memory 256m --memory-swap 256m --shm-size 64m \
  -e POSTGRES_PASSWORD="$pg" -e MOE_APP_DB_PASSWORD="$app" -e MOE_PII_DB_PASSWORD="$pii" \
  -v "$PWD/deploy/kamal/game/postgres-init.sh:/docker-entrypoint-initdb.d/10-moe.sh:ro" postgres:16-alpine \
  postgres -c shared_buffers=64MB -c max_connections=30 -c work_mem=2MB -c password_encryption=scram-sha-256 >/dev/null
docker run -d --name moe-game-openbao --network $net --memory 128m --memory-swap 128m --cap-add IPC_LOCK \
  openbao/openbao:2.4.1 server -dev -dev-root-token-id=smoke-root -dev-listen-address=0.0.0.0:8200 >/dev/null
until docker exec moe-game-postgres pg_isready -qU postgres -d moe 2>/dev/null; do sleep 0.5; done
bao() { docker exec -i -e BAO_ADDR=http://127.0.0.1:8200 -e BAO_TOKEN=smoke-root moe-game-openbao bao "$@"; }
bao secrets enable transit >/dev/null; bao write -f transit/keys/pii-kek type=aes256-gcm96 >/dev/null
bao write -f transit/keys/pii-blind-index type=hmac key_size=32 >/dev/null
bao policy write pii-vault - < deploy/openbao/pii-vault.hcl >/dev/null
token=$(bao token create -policy=pii-vault -period=768h -field=token)
docker run -d --name moe-game-pii-vault --network $net --memory 48m --memory-swap 48m "${lock[@]}" \
  -e OPENBAO_ADDR=http://moe-game-openbao:8200 -e OPENBAO_TOKEN="$token" -e MOE_LISTEN=0.0.0.0:8080 \
  -e DATABASE_URL="postgres://moe_pii:$pii@moe-game-postgres:5432/moe_pii" -e PII_VAULT_CALLERS="api:$api" \
  "$img" /app/pii-vault >/dev/null
seed=$(head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n')
docker run -d --name moe-game-web --network $net -p 127.0.0.1:58095:8080 --memory 128m --memory-swap 128m \
  --pids-limit 256 "${lock[@]}" --tmpfs /tmp:size=16m,noexec,nosuid -v moe-smoke-data:/data \
  -e MOE_SITE_URL=https://mandateofearth.com -e MOE_MCP_HOSTS=mandateofearth.com -e MOE_COUNTRIES=us,brazil,canada,germany,france,italy,poland,turkey,thailand,peru \
  -e "MAIL_FROM=Mandate of Earth <hello@mandateofearth.com>" -e PII_VAULT_URL=http://moe-game-pii-vault:8080 \
  -e GATEWAY_CLIENT_IP_HEADER=x-forwarded-for -e OAUTH_SIGNING_KEY="$seed" -e MATCH_LOG_KEY="$(r)" \
  -e MOE_MCP_STATE_KEY="$(r)" -e SOCIAL_INVITE_KEY="$(r)" -e MAIL_API_KEY=re_smoke_placeholder -e PII_VAULT_TOKEN="$api" \
  -e DATABASE_URL="postgres://moe_app:$app@moe-game-postgres:5432/moe" "$img" >/dev/null
for _ in $(seq 40); do curl -fs 127.0.0.1:58095/healthz >/dev/null && break; sleep 0.25; done
docker logs moe-game-pii-vault 2>&1 | tail -1; docker logs moe-game-web 2>&1 | tail -2
for n in $names; do [ "$(docker inspect -f '{{.State.Running}}' "$n")" = true ] || { echo "FAIL: $n is not running"; exit 1; }; done
h=(-H 'host: mandateofearth.com')
echo "healthz: $(curl -s 127.0.0.1:58095/healthz)"
echo "resource: $(curl -s "${h[@]}" 127.0.0.1:58095/.well-known/oauth-protected-resource | head -c 120)..."
echo "/mcp without a token: $(curl -s -o /dev/null -w '%{http_code}' -X POST "${h[@]}" 127.0.0.1:58095/mcp)"
echo "tables in moe: $(docker exec moe-game-postgres psql -tAU postgres -d moe -c "SELECT string_agg(tablename, ' ' ORDER BY tablename) FROM pg_tables WHERE tableowner = 'moe_app'")"
docker stats --no-stream --format '{{.Name}}: {{.MemUsage}}' $names
