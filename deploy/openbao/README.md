# OpenBao key service (workstream H)

OpenBao's transit engine holds the two keys that protect personal data:

| Transit key | Used for | Rotate? |
|---|---|---|
| `pii-kek` | Wraps each record's own AES-256-GCM data key | Yearly, or at once on suspicion. Then run the rewrap job. |
| `pii-blind-index` | HMAC for email lookups | Never without a full reindex. pii-vault pins version 1. |

Neither key can be exported, and the pii-vault token (policy `pii-vault.hcl`) can only
create, unwrap and rewrap data keys and compute HMACs. A dump of the PII database alone
decrypts nothing. OpenBao runs only on the internal `moe-pii` network with no published port.

## First setup
1. `moe up -d` (the `moe` script layers `deploy/openbao/compose.yml` on automatically).
2. `sudo /opt/moe/deploy/openbao/bootstrap.sh`. It prints 3 unseal key shares and a root token once.
3. Store the shares **offline and apart**: for example one in a password manager, one on paper in a safe,
   one with a trusted person. Any 2 unseal. Never store them on the server or in git.
4. The script creates the transit keys, writes the policy, stores the pii-vault token with
   `moe-secrets set openbao_token_pii`, and revokes the root token.
5. `moe restart pii-vault`.

## After every restart or reboot (manual unseal)
OpenBao starts sealed, and pii-vault returns "vault unavailable" until it is unsealed. Sign-in and
email lookups fail closed; matches keep running.
```
docker exec -it moe-openbao-1 bao operator unseal   # paste share 1
docker exec -it moe-openbao-1 bao operator unseal   # paste share 2
```
The healthcheck alert (moe-healthcheck) fires while it is sealed.

## Backups
- `docker exec moe-openbao-1 bao operator raft snapshot save /tmp/bao.snap` with a short-lived
  admin token, then copy it off the server, encrypted, to the offline backup location.
  A snapshot is useless without the unseal shares, which are never stored with it.
- PII database backups expire after 30 days, so a deleted player's wrapped data keys are gone
  from every backup within that window (pending Mike's decision in the spec inbox).

## Rotating the KEK
```
docker exec -it -e BAO_TOKEN=<admin> moe-openbao-1 bao write -f transit/keys/pii-kek/rotate
```
Old versions keep decrypting. The rewrap job (issue #8, H3) moves stored keys to the new version;
afterwards set `min_decryption_version` to retire the old one.

## Token renewal
The pii-vault token is periodic (32 days). pii-vault renews it; if it ever lapses, create a new one
with an admin token: `bao token create -policy=pii-vault -period=768h -orphan -field=token | moe-secrets set openbao_token_pii`.
