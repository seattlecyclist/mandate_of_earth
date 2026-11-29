# deploy/

Packaging for the shared Hetzner box. **Deploys use Kamal: see `kamal/README.md`.** The Compose, Caddy and firewall pieces below predate that and are not used on the shared server. Nothing here is run by CI against a real server, and no secret is ever stored in git.

| Path | What |
|---|---|
| `kamal/` | Kamal config, secrets commands and the landing page image; run with `scripts/moe-kamal` |
| `Dockerfile` | One multi-stage build for every Rust service (`--build-arg PACKAGE=mandate-<crate>`), distroless, non-root, plus `moe-probe` for health checks |
| `compose.yml` | The stack: caddy edge, 6 services, 5 isolated networks, file-based secrets, everything hardened |
| `caddy/` | Edge proxy config; only Cloudflare can connect (mTLS authenticated origin pulls) |
| `probe/` | 40-line health probe binary (distroless has no curl) |
| `scripts/moe` | `moe up/down/ps/logs/deploy <tag>/rollback` wrapper |
| `scripts/moe-secrets` | Generates and sets secret files under `/etc/moe/secrets` |
| `tests/check.sh` | Fast offline policy checks (about 0.1 s): run it before every deploy PR |

## Contract for service authors (workstreams C to I)
- Listen on `0.0.0.0:$PORT` (8080 in the stack). Answer `GET /healthz` with 200 when ready.
- Read each secret from the file named by `<NAME>_FILE` (for example `DATABASE_URL_FILE`), or else from `<NAME>` itself: Kamal passes secrets to containers only as variables (see `kamal/game/`). The file wins when both are set.
  Files available per service are listed in `compose.yml`; ask for a new one by editing that file in a small PR.
- Binary name equals the cargo package name (`mandate-api-gateway`) or add `--build-arg BIN=`.
- Reach other services by compose name (`http://pii-vault:8080`). Only api-gateway, social-gateway and pii-vault share the `pii` network; only house-proxy holds the model key.
- Postgres is the host's, at `172.29.0.1:5432`, database `moe` (and `moe_pii` for pii-vault only).
