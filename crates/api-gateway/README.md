# api-gateway

Public HTTP edge (axum). Treats every request as hostile.

| Route | Purpose |
|---|---|
| `POST /v1/auth/request` | Email a single-use sign-in token. Same 202 answer for any valid email. |
| `POST /v1/auth/verify` | Redeem token, set `__Host-mandate_session` cookie. |
| `POST /v1/auth/logout` | Revoke the session. |
| `GET /v1/me` | Current player. |
| `GET /v1/matches/{id}/events` | SSE stream of match events; resume with `Last-Event-ID`. Signed-in only, 3 open streams per player. |

Writes need an allow-listed `Origin` and `application/json`. Secrets are stored only as SHA-256 hashes.
Not yet built: passkeys, real mailer, Postgres store.
