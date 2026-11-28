#!/usr/bin/env bash
# One-time OpenBao setup. Run on the server as root after `moe up -d`:
#   sudo /opt/moe/deploy/openbao/bootstrap.sh
# Prints the unseal keys and root token ONCE to the terminal. Write them down
# offline (see README.md), then this script revokes the root token.
set -euo pipefail
bao() { docker exec -i -e BAO_TOKEN="${BAO_TOKEN:-}" moe-openbao-1 bao "$@"; }

if bao status -format=json 2>/dev/null | grep -q '"initialized": true'; then
  echo "already initialized; nothing to do" >&2; exit 1
fi

echo "== Initializing: 3 unseal key shares, any 2 unseal. Record them offline NOW. =="
bao operator init -key-shares=3 -key-threshold=2
echo
read -rsp "Unseal key 1: " k1; echo; bao operator unseal "$k1" >/dev/null
read -rsp "Unseal key 2: " k2; echo; bao operator unseal "$k2" >/dev/null
read -rsp "Initial root token: " BAO_TOKEN; echo; export BAO_TOKEN

bao secrets enable transit
# Wraps data keys. Not exportable, cannot be deleted by accident.
bao write -f transit/keys/pii-kek type=aes256-gcm96 exportable=false
bao write transit/keys/pii-kek/config deletion_allowed=false
# Blind-index HMAC key. Separate from the KEK. Never rotate without a reindex.
bao write -f transit/keys/pii-blind-index type=hmac key_size=32 exportable=false
bao write transit/keys/pii-blind-index/config deletion_allowed=false

bao policy write pii-vault /openbao/policy/pii-vault.hcl
# Periodic token: never expires while pii-vault renews it; usable only with that policy.
bao token create -policy=pii-vault -period=768h -orphan -field=token \
  | /opt/moe/deploy/scripts/moe-secrets set openbao_token_pii

bao token revoke -self
echo "done: transit keys created, pii-vault token stored, root token revoked."
echo "restart pii-vault: moe restart pii-vault"
