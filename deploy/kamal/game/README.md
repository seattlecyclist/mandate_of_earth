# The game on the shared server (Kamal)

One more Kamal service, `moe-game`, beside the landing page (`moe`) and Mike's other apps, behind the same running kamal-proxy. Nothing here touches the proxy's own settings or other apps.

| Container | What | Memory cap | Measured |
|---|---|---|---|
| `moe-game-web-<version>` | `moe-server`: match server and house seats, API gateway, OAuth server, `/mcp` | 128 MB | 20 MB peak in a full local match |
| `moe-game-pii-vault` | encrypted email store (accessory) | 48 MB | 5 MB |
| `moe-game-postgres` | Postgres 16, `shared_buffers=64MB`, 30 connections (moe_app up to 20, enough for two moe-server containers during a deploy; moe_pii 4), `127.0.0.1:5438` | 256 MB | 107 MB in the e2e run |
| `moe-game-openbao` | key-encrypting key for personal data (accessory) | 128 MB | 83 MB |

Total caps: **560 MB** (plus the landing page's 64 MB). Swap is capped to the same value, so a container that grows is restarted instead of pushing the box into swap. House-only rooms stay off (`MOE_RUN_EMPTY` unset) and at most 20 run if they are turned on.

Routing: kamal-proxy sends only `/v1`, `/oauth/register`, `/oauth/authorize`, `/oauth/token`, `/mcp`, `/.well-known/oauth-authorization-server`, `/.well-known/oauth-protected-resource` and `/.well-known/jwks.json` on `mandateofearth.com` to `moe-server` (prefix kept); every other path, including the consent page `/oauth/consent` and the site's `/.well-known/mcp`, stays with the landing page. The connector URL is `https://mandateofearth.com/mcp`.

## What a first deploy needs (Mike)

1. A yes in the Kamal deploy thread. Nothing below has run.
2. Keychain item `moe-secrets` (one line of JSON) with these fields. The random ones: `openssl rand -hex 32` unless noted.
   - `oauth_signing_key`: 32 random bytes, base64url without padding (`openssl rand 32 | basenc --base64url | tr -d '=\n'`)
   - `match_log_key`: hex; never change it, or old replays stop verifying
   - `mcp_state_key`, `social_invite_key`, `pii_api_token`, `operator_token`: hex
   - `postgres_password`, `db_password_app`, `db_password_pii`: hex
   - `mail_api_key`: the Postmark server token (from Mike's `postmark-key`); `mandateofearth.com` is verified in Postmark (DKIM, Return-Path) and mail goes from `hello@`, where replies reach Mike
   - `anthropic_api_key`: the house agents' key (Mike approved starting on it, 2026-11-29). The house proxy enforces the $100 total, $3 a day and $0.50 a match caps, and its ledger in the `moe-game-data` volume keeps spend across restarts. Setting it to `""` falls back to scripted house seats at no cost.
   - `openbao_token_pii`: printed by the OpenBao bootstrap in step 4.
   - `admin_emails`: who may open the admin console at `/v1/admin/`, comma separated. Personal data, so only here, never in git. Missing or empty turns the console off.
3. CI builds `ghcr.io/seattlecyclist/moe-game:<sha>`, or once from the Mac: `MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml deploy/scripts/moe-kamal build push`.
4. First boot, in this order (each through `moe-kamal` with `MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml`):
   - `accessory boot postgres`, `accessory boot openbao`
   - Mike, on his Mac: `deploy/kamal/game/openbao-init.sh`. It initialises and unseals OpenBao over SSH, creates the transit keys, and writes the pii-vault token straight into `moe-secrets`. Keep the three unseal keys offline: OpenBao comes up sealed after every restart, and `openbao-init.sh unseal` with two keys reopens it. If setup stops part way, `openbao-init.sh finish` resumes it.
   - Then `MOE_GAME_VERSION=<sha> ... accessory boot pii-vault`
   - `deploy --skip-push --version <sha>`
5. Check: `curl https://mandateofearth.com/.well-known/oauth-protected-resource`, sign in on the site, add the connector in Claude.

## House fund: status and kill switch

The operator listener stays on 127.0.0.1 inside the container; reach it with the `moe` CLI in the same container:
```
MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml deploy/scripts/moe-kamal app exec --reuse "/app/moe house status"
MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml deploy/scripts/moe-kamal app exec --reuse "/app/moe house kill on"    # house seats go scripted, no spend
MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml deploy/scripts/moe-kamal app exec --reuse "/app/moe house kill off"
```

## Known gaps before the first deploy

- Client IPs: kamal-proxy replaces any client `X-Forwarded-For` with the address it saw, so the gateway trusts that header. When the site goes behind Cloudflare, deploy with `MOE_BEHIND_CLOUDFLARE=1`: the gateway then takes `CF-Connecting-IP` only when that hop is a Cloudflare range (API gateway PR 193).
- The site's sign-in, consent and share pages call `/v1/*` on the same origin, which this routing serves.
