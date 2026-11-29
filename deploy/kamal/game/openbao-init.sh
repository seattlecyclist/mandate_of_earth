#!/usr/bin/env bash
# One-time OpenBao setup for the Kamal game stack, run by Mike on his Mac after
# `accessory boot openbao`. Unseal keys and the root token show only in this
# terminal; the pii-vault token goes straight into the moe-secrets Keychain item.
#   deploy/kamal/game/openbao-init.sh          initialise, unseal, keys, token
#   deploy/kamal/game/openbao-init.sh unseal   after any restart of moe-game-openbao
set -euo pipefail
env_file=${MOE_DEPLOY_ENV:-$HOME/.config/moe/deploy.env}
[ -f "$env_file" ] && set -a && . "$env_file" && set +a
: "${MOE_HOST:?set MOE_HOST in $env_file}"
# Secrets travel on stdin, never on a command line the server's process list would show.
remote() { ssh -o BatchMode=yes "${MOE_SSH_USER:-kamal}@$MOE_HOST" "docker exec -i -e BAO_ADDR=http://127.0.0.1:8200 moe-game-openbao $(printf '%q ' "$@")"; }
bao() { printf '%s\n' "${BAO_TOKEN:-}" | remote sh -c 'read -r BAO_TOKEN; export BAO_TOKEN; exec bao "$@"' sh "$@"; }
unseal() {
  read -rsp "Unseal key 1: " k1; echo; printf '%s' "$k1" | remote bao write sys/unseal key=- >/dev/null
  read -rsp "Unseal key 2: " k2; echo; printf '%s' "$k2" | remote bao write sys/unseal key=- >/dev/null
  remote bao status | grep -E '^Sealed'
}
if [ "${1:-}" = unseal ]; then unseal; exit; fi
if [ "${1:-}" = finish ]; then
  echo "== finishing setup on an initialised vault: two unseal keys, then the root token =="
elif remote bao status -format=json 2>/dev/null | grep -q '"initialized": true'; then
  echo "already initialised; use: $0 unseal (after a restart) or $0 finish (if setup stopped part way)" >&2; exit 1
else
  echo "== 3 unseal key shares, any 2 unseal. Write them down offline NOW; they are shown once. =="
  remote bao operator init -key-shares=3 -key-threshold=2
fi
if remote bao status 2>/dev/null | grep -qE '^Sealed +true'; then echo; unseal; fi
read -rsp "Initial root token: " BAO_TOKEN; echo; export BAO_TOKEN
bao secrets list | grep -q '^transit/' || bao secrets enable transit
bao write -f transit/keys/pii-kek type=aes256-gcm96 exportable=false
bao write transit/keys/pii-kek/config deletion_allowed=false
bao write -f transit/keys/pii-blind-index type=hmac key_size=32 exportable=false
bao write transit/keys/pii-blind-index/config deletion_allowed=false
bao policy write pii-vault /openbao/policy/pii-vault.hcl
token=$(bao token create -policy=pii-vault -period=768h -orphan -field=token)
python3 - "$token" <<'PY'
import json, os, subprocess, sys
item = os.environ.get("MOE_KEYCHAIN_ITEM", "moe-secrets")
get = ["security", "find-generic-password", "-s", item, "-w"]
d = json.loads(subprocess.check_output(get).decode())
d["openbao_token_pii"] = sys.argv[1]
subprocess.check_call(["security", "add-generic-password", "-U", "-a", os.environ["USER"], "-s", item, "-w", json.dumps(d, separators=(",", ":"))])
PY
unset token
bao token revoke -self
echo "done: transit keys created, pii-vault token stored in Keychain (moe-secrets), root token revoked."
