# moe-server

The whole game in one process: match server and house seats, API gateway (`/v1/*`, sign-in, share routes), the OAuth authorization server for the connector (`/oauth/*`, `/.well-known/oauth-authorization-server`, `/.well-known/jwks.json`) and the MCP connector (`/mcp`, `/.well-known/oauth-protected-resource`), all on one listener. They share one `MatchServer` in memory, and `/mcp` checks tokens against the in-process authorization server's key, so no JWKS file is needed. Personal data stays in the separate `mandate-pii-vault` service; this process holds only its caller token.

One process instead of five keeps the footprint small on the shared server and lets the connector and the site see the same live matches without an internal RPC hop.

| Variable | Meaning |
|---|---|
| `MOE_LISTEN` | Listen address (default `0.0.0.0:8080`) |
| `MOE_SITE_URL` | Public origin, OAuth issuer (default `https://mandateofearth.com`) |
| `MOE_MCP_HOSTS` | Host headers `/mcp` accepts (default `mandateofearth.com`) |
| `MOE_MCP_RESOURCE` | Token audience (default `<site>/mcp`) |
| `GATEWAY_ALLOWED_ORIGINS`, `GATEWAY_RP_ID`, `GATEWAY_CLIENT_IP_HEADER`, `GATEWAY_BEHIND_CLOUDFLARE` | As in `crates/api-gateway/README.md` |
| `PII_VAULT_URL`, `PII_VAULT_TOKEN_FILE` | pii-vault service and this caller's token (required) |
| `OAUTH_SIGNING_KEY_FILE` | Ed25519 seed, 32 bytes base64url (required) |
| `MATCH_LOG_KEY_FILE` | Ed25519 seed, 64 hex digits, signs match logs (required; keep it stable or old replays stop verifying) |
| `MOE_MCP_STATE_KEY_FILE` | 32+ random bytes sealing MCP consent state (required) |
| `MAIL_API_KEY_FILE`, `MAIL_FROM` | Mail provider token and sender, e.g. `Mandate of Earth <hello@mandateofearth.com>` (required outside dev) |
| `MAIL_PROVIDER`, `MAIL_MESSAGE_STREAM` | `postmark` (default) or `resend`; Postmark stream (default `outbound`) |
| `DATABASE_URL_FILE` | Postgres URL: sessions, OAuth grants, match logs, feedback, running-match snapshots and the handover lock (`src/handover.rs`). Unset: memory only, and a restart loses running matches |
| `SOCIAL_INVITE_KEY_FILE` | Turns on `/v1/share/*` and `share_invite` |
| `MOE_ANTHROPIC_API_KEY` | House seats on the model through the house proxy. Unset: scripted house seats, no spend |
| `MOE_HOUSE_LEDGER` | House fund ledger file (default `/data/house-ledger.json`, needs a volume) |
| `MOE_OPERATOR_TOKEN_FILE`, `MOE_OPERATOR_ADDR` | House fund status and kill switch on loopback (see house-proxy) |
| `MOE_MAPS_DIR`, `MOE_COUNTRIES` | Map folder (`<country>.json`, default `/app/maps`) and countries (default `us`) |
| `MOE_ROOM_INTERVAL_SECS`, `MOE_PACE`, `MOE_RUN_EMPTY` | Room spacing (1800), `live` or `fast`, run house-only rooms (`1`; off to protect the fund) |
| `MOE_MCP_VIEWS` | Folder of built MCP App views |
| `MOE_MAX_LIVE` | Most house-only matches running at once (default 20); player rooms always start |
| `MOE_JOIN_WAIT_SECS` | Seconds from a room's first join to its start (default 60); a full room starts at once |
| `MOE_MAX_INSTANT` | Most play-now matches running at once (default 5, one per player) |
| `MOE_WORKERS` | Async worker threads (default 2) |
| `MOE_ADMIN_EMAILS_FILE` | Admin console emails, comma separated (a secret: personal data). Unset: no console. See "Admin console" |
| `MOE_LOG` | `off` silences the operations logs below (default on) |
| `MOE_DEV_MAIL_FILE` | Dev only, loopback only: write sign-in tokens to this file instead of mailing |

Secrets are read from files (`X_FILE`), or else from the variable `X` itself, which is how Kamal passes secrets to app roles. The server refuses to start when a required one is missing.

## Logs

One `logfmt` line on stderr per event, starting `info <kind>`:

- `info http method= path= status= ms= bytes=`: every request except `/healthz`. `/mcp` requests that pass the token check get an `mcp` line instead. `path` never has the query string, and `bytes` is `stream` when the size is unknown.
- `info mcp method= tool= match= seat= status= outcome= ms= bytes=`: every MCP request. `outcome` is `ok`, `tool_error` (the tool answered `isError`), `rpc_error` or `refused`. `seat` is the caller's seat in `match`. `ms` runs until the last byte is sent.

- `info tools_list client= protocol= tools= schema=`: every tools/list fetch, with a hash of the schemas sent. A client whose tool calls lack a new field but that has no `tools_list` line since the deploy is using a cached tool list. `info mcp_client client= protocol= ui=` appears once per client kind, and `info view_event` lines come from the in-Claude views.
- `info match event=start|season|end match= ...`: `start` lists `seats=red:player,blue:house,...`. `end` is read from the signed match log: `winner`, `path`, `season`, `moments=<seat>:<source><count>/...` (sources as in the log: `player`, `model`, `scripted`, `failed`, `deadline`), house `personas`, `house_usd` and `build`.
- `info match event=resume match=`: a match carried on from the previous process's snapshot. `info handover event=owner resumed= refused=` when this process takes the matches over; `event=drained why=requested|sigterm|interrupt matches= saved=` and `event=released` when it hands them on.
- `info moment event=open|closed match= seat= round= ...`: a player seat's moment. `open` gives the `season` and `deadline_s`. `closed` gives `source=player` with `after_s` (seconds from open to the agent's answer), `source=commander` (no agent answer, but the human picked or ordered on the Red Phone) or `source=deadline` (neither before the window closed). `extended` means a Red Phone draft or order moved the deadline: `deadline_s` is the new window from open, `left_s` the time left. These lines are written live, about a quarter second after the event.
- `info house match= seat= persona= outcome= ms= usd= in= out= cache_read= cache_write=`: one line per house model call. `outcome` is `model`, or `scripted:<reason>` when a fund cap, the kill switch or a backend error sent the seat to its scripted persona. The token counts come from the model's reported usage.

Lines never carry tokens, emails, client addresses, tool arguments other than `match_id`, or player text.

## Admin console

`/v1/admin/` is the operator console (`src/admin.rs`); `/v1/admin/api/metrics` is its JSON. Every admin route checks on the server, per request, that the session cookie from the normal email sign-in belongs to a player whose email is in `MOE_ADMIN_EMAILS` (resolved through the pii-vault's blind index, at most once a minute while someone unknown knocks). Signed-out visitors and other players get the same bare 404 as an unknown path, and each refusal writes `info admin outcome=denied`. Admin routes allow 60 requests a minute per client address and send a strict CSP (own-origin scripts only, no framing, `no-store`). The console shows pseudonymous ids and aggregates, never emails.

What the metrics read: live counters since boot are fed by the same operations log lines (`src/stats.rs`, 48 hours of hourly series); durable figures come from Postgres on the console's own connection (`src/insights.rs`): sign-ups (table `admin_signups`, filled at each new account and backfilled from sessions), live sessions and OAuth grants, civilizations, feedback, the cross-match player links, and every finished match log, parsed once and kept as a small summary. The house fund comes from the ledger. `/v1/admin/api/matches/{id}` returns one finished match's seats, outcome and moments with their public statements (no pseudonyms, no private reasons).

## End-to-end test

`crates/server/e2e/run.sh` (needs docker and cargo) starts Postgres and a dev OpenBao in docker, runs `mandate-pii-vault` and `moe-server` on loopback with throwaway secrets, and runs `tests/e2e.rs`: a player signs in by email, connects an agent the way Claude's connector does (registration, PKCE, consent, token), and the agent plays a full match over `/mcp` against three house seats. It then checks the signed match log, session and OAuth grant are in Postgres and the email is only in the vault. Without the stack the test skips.
