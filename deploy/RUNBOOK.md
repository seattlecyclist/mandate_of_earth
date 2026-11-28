# Deploying Mandate of Earth to the Hetzner box

## Deploy with Kamal

Mandate of Earth is deployed with Kamal (decided by Mike, 2026-11-28), the same way as his other apps on the shared server: Kamal 2.12 from Mike's Mac, an amd64 image on ghcr.io, and the shared kamal-proxy on 80 and 443 with Let's Encrypt.

```
echo 'MOE_HOST=<server IPv4>' > ~/.config/moe/deploy.env   # once; never in git
deploy/scripts/moe-kamal deploy                             # after pushing: builds from the committed HEAD
```

Always go through `deploy/scripts/moe-kamal`. Never run `kamal setup`, `kamal remove` or `kamal proxy reboot|remove` on the shared server: they would affect every app on it. Details, rollback and what a deploy touches: `kamal/README.md`.

## Legacy: Docker Compose (not used)

The Compose, Caddy and firewall steps below predate the Kamal decision and are not used on the shared server. They are kept only for reference.

Everything below is run by a human (or Claude with server access) once the server is reachable. Nothing is deployed automatically.

## What Mike must provide
1. The server's **public IPv4 (and IPv6)** and an SSH login with sudo. (Open item in the decisions inbox.)
2. **Cloudflare access**, either way works: (a) an API token (Zone DNS edit, Zone Settings edit, Zone Firewall Services edit) for `cloudflare/apply.sh`, or (b) no token: someone signed in to the dashboard applies `cloudflare/MANUAL.md` by hand.
3. A **Cloudflare Origin Certificate**. Preferred, with no key transfer: run `host/make-origin-csr.sh` on the server, paste the CSR into Cloudflare (Origin Server, use my own CSR) and save the result as `/etc/moe/tls/origin.pem`. The key stays on the server as `origin.key` (root:moe, 0640).
4. Whether the server already serves other sites on ports 80/443. If yes, set `MOE_HTTPS_BIND=127.0.0.1:8443` and `MOE_FW_PORTS` accordingly, and add a vhost in the existing proxy that forwards `mandateofearth.com` to 8443 (see "Shared 443" below). Default assumes 443 is free.
5. A **Hetzner Storage Box** sub-account and its SSH key (backups). Plus an age key pair made on Mike's own machine (`age-keygen`); only the public key goes on the server.
6. The **Anthropic API key** for house agents (the $100 fund). Entered with `moe-secrets set anthropic_api_key`; never pasted into chat or git.
7. Admin IPs allowed to SSH (optional): `MOE_FW_SSH_ALLOW`. Left empty, SSH rules are untouched.

## Steps
1. **Host**: `git clone https://github.com/seattlecyclist/mandate_of_earth /opt/moe && sudo /opt/moe/deploy/host/install.sh` (needs docker with the compose plugin already installed; creates user `moe`, secret files, systemd units).
2. **Secrets**: `moe-secrets status`. Set `anthropic_api_key` and later `openbao_token_pii` and `alert_webhook_url` (ntfy or Slack URL) with `moe-secrets set <name>`.
3. **Postgres** on the existing server: first `moe build && moe up -d` creates the `172.29.0.1` bridge; then `sudo /opt/moe/deploy/host/postgres-setup.sh` creates roles `moe_app` (db `moe`) and `moe_pii` (db `moe_pii`, reachable only by pii-vault), with CONNECT revoked from everyone else. Apply the two printed config lines, reload Postgres.
4. **TLS**: place the origin certificate (above). Authenticated origin pulls CA is fetched by the installer.
5. **Firewall** (additive table, other rules untouched): `sudo /opt/moe/deploy/host/firewall.sh apply`, confirm SSH still works, then `firewall.sh confirm` within 90 s or it reverts itself. Persist with `systemctl enable moe-firewall`.
6. **Start**: `systemctl enable --now moe`. `moe ps` shows every service healthy.
7. **Cloudflare**: no token? follow `cloudflare/MANUAL.md` instead. With a token: `CLOUDFLARE_API_TOKEN=... MOE_ORIGIN_IPV4=... deploy/cloudflare/apply.sh` (dry run), then again with `--go`. The WAF custom-rule and rate-limit phases are replaced as a whole, which is fine on a fresh zone.
8. **Backups**: write `/etc/moe/backup.env` (see `host/backup.sh` header) and the age public keys in `/etc/moe/backup-recipients.txt`: Mike's offline key plus a server-side restore-test key whose identity is `/etc/moe/restore-test.key`. Run `systemctl start moe-backup` and `moe-restore-test` once by hand.
9. **Alerts**: `moe-secrets set alert_webhook_url`, then `systemctl start moe-healthcheck`. Also add an external uptime check on `https://mandateofearth.com/healthz` (Cloudflare health check or any pinger) so a dead server is noticed.

## Deploying a release
`moe deploy <tag>` pulls `ghcr.io/seattlecyclist/moe-<service>:<tag>` (or `moe build` builds on the box), restarts, waits for health and rolls back automatically on failure. `moe rollback` returns to the last good tag.

## Shared 443
If another proxy already owns 80/443, set `MOE_HTTPS_BIND=127.0.0.1:8443` in `/etc/moe/moe.env` and have the existing proxy pass `mandateofearth.com` through to it at the TCP/SNI level (not as an HTTP vhost), because Cloudflare's client certificate check must terminate at our caddy. Then set `MOE_FW_PORTS` to the ports Cloudflare actually reaches (the existing proxy's), or leave the firewall step out.

## Security notes
- Containers: non-root 10001, read-only, no capabilities, no host network, only caddy publishes a port.
- `pii` and `app` networks have no internet route. Only house-proxy, api-gateway and social-gateway have egress, and the firewall blocks them from private ranges and the metadata address.
- Secrets are root:moe files outside the repo, bind-mounted read-only per service. `tests/check.sh` fails the build if a service asks for a secret it should not hold.
- OpenBao unsealing is manual after a reboot and belongs to workstream H.
