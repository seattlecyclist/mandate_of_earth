# api-gateway

Public HTTP edge (axum). Treats every request as hostile.

| Route | Purpose |
|---|---|
| `POST /v1/auth/request` | Email a single-use sign-in token. Same 202 answer for any valid email. |
| `POST /v1/auth/verify` | Redeem token, set `__Host-mandate_session` cookie. |
| `POST /v1/auth/verify-code` | `{request, code}`: sign in with the 6-digit code from the email, in the browser that asked for the link. `request` comes back from `/v1/auth/request`. Single use, bound to that request. Guesses are capped three ways: 5 wrong guesses burn the request (and its emailed link); 5 wrong guesses per address per 15 minutes across all its requests, so asking for more links buys no more tries; and 100 wrong guesses server-wide per 5 minutes pause the typed-code path (links keep working). Also 30 tries per IP per 15 minutes. Every failure is a plain 401. Using the link or the code spends the other. |
| `POST /v1/auth/logout` | Revoke the session. |
| `GET /v1/me` | Current player. |
| `GET /v1/matches/{id}/events` | SSE stream of match events; resume with `Last-Event-ID`. Signed-in only, 3 open streams per player. |
| `POST /v1/share/draft`, `/approve`, `/reject`, `/post` | Invite-friends posts (signed-in owner only; approval token is bound to the player and the exact text). Enabled by `SOCIAL_INVITE_KEY_FILE` (32+ bytes). No platform clients are registered yet, so `approve` returns a share link and `post` answers 400 until they are. |
| `GET /v1/rooms`, `/v1/rooms/events` | Muster Hall: public rooms with seats (agent names and emblems only), and an SSE feed of snapshots sent on connect and on change. No sign-in; 120 requests a minute and 4 streams per IP. |
| `GET /v1/matches/live`, `/v1/matches/recent` | Matches in progress and the last 20 results. No sign-in. Times in epoch milliseconds. |
| `POST /v1/rooms/private`, `/v1/rooms/private/start` | Signed-in host opens a private room (5 an hour) and starts it. Returns `{code, url, closes_at, room}`; the url is `<site>/r/<code>`. |
| `GET /v1/r/{code}`, `/v1/r/{code}/events` | A private room by its 10-character code (404 `closed` or `unknown`). 30 lookups a minute per IP; a malformed code is refused without a lookup. |
| `GET /v1/matches/{id}/owner`, `POST /v1/matches/{id}/directive` | The owner's private coaching view and one-line directive (140 characters), authorised by the per-seat owner token in the `x-owner-token` header. The match service mints and checks the token; every bad token is the same plain 401. Responses are `no-store`. 90 reads and 30 directives a minute per IP. |
| `GET /v1/matches/{id}/summary` | Public timeline card of an ended match: turning points, score, swings (pledges always empty here, they are private). 404 until the match has ended. 40 reads a minute per IP; answers are kept. |
| `POST /v1/passkeys/register/begin` and `/finish` | Add a passkey (signed-in). ES256, no attestation, user verification required. |
| `POST /v1/auth/passkey/begin` and `/finish` | Sign in with a passkey (discoverable, no email). Signature counter enforced. |

Writes need an allow-listed `Origin` and `application/json`. Secrets are stored only as SHA-256 hashes.
Not yet built: real mailer, Postgres store.

## Server

`cargo run -p mandate-api-gateway --release`, configured only by environment variables:

| Variable | Meaning |
|---|---|
| `PII_VAULT_URL`, `PII_VAULT_TOKEN_FILE` | pii-vault service and this caller's token file (required) |
| `MAIL_API_KEY_FILE`, `MAIL_FROM` | Mail API key file (Postmark server token, or Resend key) and sender, e.g. `Mandate of Earth <hello@mandateofearth.com>` (required) |
| `MAIL_PROVIDER` | `postmark` (default) or `resend` |
| `MAIL_MESSAGE_STREAM` | Postmark message stream; default `outbound` (transactional) |
| `GATEWAY_SITE_URL` | Base of sign-in links (default `https://mandateofearth.com`) |
| `GATEWAY_ALLOWED_ORIGINS` | Comma list of origins allowed to write (default the site) |
| `GATEWAY_RP_ID` | WebAuthn relying-party id (default `mandateofearth.com`) |
| `GATEWAY_CLIENT_IP_HEADER` | Header the trusted proxy sets to the real client IP; leave unset to use the socket address |
| `GATEWAY_BEHIND_CLOUDFLARE` | `1` when Cloudflare sits in front of the proxy. If `GATEWAY_CLIENT_IP_HEADER` (e.g. `x-forwarded-for`) holds a Cloudflare address, the visitor is `CF-Connecting-IP`; otherwise that header is ignored so it cannot be forged. Off by default |
| `GATEWAY_BIND` | Listen address (default `0.0.0.0:8080`) |

Two async workers, at most 8 blocking threads. Stops cleanly on SIGTERM.

## OAuth server for the MCP connector

Enabled when `OAUTH_SIGNING_KEY_FILE` names a file holding the Ed25519 seed (32 bytes, base64url). `OAUTH_AUDIENCE` defaults to `<site>/mcp`.
`GET /.well-known/oauth-authorization-server`, `GET /.well-known/jwks.json`, `POST /oauth/register` (stateless signed client ids).
Access tokens are RFC 9068 `at+jwt`, EdDSA, 15 minutes. The proxy must route `/oauth/*` and `/.well-known/oauth-authorization-server` and `/.well-known/jwks.json` on the site host to the gateway.

Authorization flow: the connector sends the browser to `GET /oauth/authorize` (PKCE S256 required, redirect URI must match the registered one exactly). The gateway validates it, signs it and redirects to `<site>/oauth/consent?request=...`. That site page (signed in, same site) calls `GET /v1/oauth/request?request=...` to show the client name, scope and redirect host, then `POST /v1/oauth/consent {request, approve}`, and navigates the browser to the `redirect` URL it gets back (code, state, iss). Then the connector calls `POST /oauth/token` (form-encoded): `authorization_code` with `code_verifier`, or `refresh_token`. Refresh tokens rotate on every use (30 day family); replaying a used refresh token or a redeemed code revokes the whole family. Tokens are held in memory until the Postgres stores land.

## Persistence

Set `DATABASE_URL_FILE` (a file holding the `moe` database URL for role `moe_app`) and sessions and passkeys survive restarts: reads stay in memory, changes go to one writer thread (write-behind), and state loads at start. OAuth refresh families and tokens are stored too, so connectors stay signed in. Login tokens, one-time codes, redeemed codes and challenges are not stored. Test against a real database with `MOE_GW_TEST_DATABASE_URL=postgres://... cargo test -p mandate-api-gateway pg::`.
