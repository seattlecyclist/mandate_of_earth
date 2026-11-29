# Deploying Mandate of Earth to the Hetzner box

## Deploy with Kamal

Mandate of Earth is deployed with Kamal (decided by Mike, 2026-11-28), the same way as his other apps on the shared server: Kamal 2.12 from Mike's Mac, an amd64 image on ghcr.io, and the shared kamal-proxy on 80 and 443 with Let's Encrypt.

```
echo 'MOE_HOST=<server IPv4>' > ~/.config/moe/deploy.env   # once; never in git
deploy/scripts/moe-kamal deploy                             # after pushing: builds from the committed HEAD
```

Always go through `deploy/scripts/moe-kamal`. Never run `kamal setup`, `kamal remove` or `kamal proxy reboot|remove` on the shared server: they would affect every app on it. Details, rollback and what a deploy touches: `kamal/README.md`.

## The game servers (Kamal service `moe-game`)

Mike chose the shared server for the game (2026-11-29). The game is a second Kamal service beside the landing page. It has its own config, `kamal/game/deploy.yml`, and the full guide is in [`kamal/game/README.md`](kamal/game/README.md): memory table, routes, the Keychain fields, first-boot order and known gaps. Pass the game config to every command:

```
export MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml
deploy/scripts/moe-kamal deploy --skip-push --version <sha>   # the image is built by CI (.github/workflows/game-image.yml)
```

- **What runs**: `moe-server` is one process with the match server, house agents, sign-in, the OAuth server and `/mcp`. Accessories: `moe-game-pii-vault`, `moe-game-postgres` (`127.0.0.1:5438`) and `moe-game-openbao`. Hard memory caps are 128 + 48 + 256 + 128 = 560 MB, with swap capped to the same values. The image records its git sha (`MOE_BUILD`, set by CI and by `moe-kamal build`) in every signed match log.
- **Routes**: kamal-proxy sends `/v1`, `/oauth/register`, `/oauth/authorize`, `/oauth/token`, `/mcp` and the three OAuth `/.well-known` paths on `mandateofearth.com` to `moe-server`. Everything else stays with the landing page, including the consent page `/oauth/consent` and the sign-in page `/signin`. The game service has `ssl: false`: TLS belongs to the landing page, which owns the root path on this host. The connector URL is `https://mandateofearth.com/mcp`.
- **Secrets**: the Keychain item `moe-secrets` on Mike's Mac (one line of JSON). The fields are `oauth_signing_key`, `match_log_key` (never change it, or old replays stop verifying), `mcp_state_key`, `social_invite_key`, `pii_api_token`, `operator_token`, `postgres_password`, `db_password_app`, `db_password_pii`, `mail_api_key`, `anthropic_api_key`, `openbao_token_pii` and `admin_emails`. `kamal/game/secrets` holds only the commands that read them.
- **OpenBao**: Mike runs `deploy/kamal/game/openbao-init.sh` once from his Mac. It initialises the vault with 3 key shares and a threshold of 2, creates the transit keys and writes the pii-vault token into `moe-secrets`. If it stops part way, `openbao-init.sh finish` resumes it. The vault comes back **sealed after every restart or reboot**. Until `openbao-init.sh unseal` is run with two unseal keys, sign-in fails because pii-vault cannot reach its keys. Keep the unseal keys offline, never in the Keychain item.
- **Sign-in mail**: Postmark. `mandateofearth.com` is a verified sender domain (DKIM and the `pm-bounces` Return-Path CNAME are in Cloudflare DNS). Mail goes from `Mandate of Earth <hello@mandateofearth.com>`, the only address where replies reach Mike. `mail_api_key` holds the Postmark server token.
- **House agents** run on Mike's Anthropic key (approved 2026-11-29). The house proxy enforces $100 in total, $3 a day and $0.50 a match. The spend ledger lives in the `moe-game-data` volume, so it survives restarts. Rooms with only house agents stay off (`MOE_RUN_EMPTY` unset). A room starts one minute after its first player joins (`MOE_JOIN_WAIT_SECS`, default 60). A private room starts when its host presses Start or every seat fills, and closes unstarted after `MOE_PRIVATE_WAIT_SECS` (default 1800). Play now starts a private match against three house agents at once; at most `MOE_MAX_INSTANT` (default 5) run together, one per player, and they spend from the same house caps. To check or stop spend:
  ```
  deploy/scripts/moe-kamal app exec --reuse "/app/moe house status"
  deploy/scripts/moe-kamal app exec --reuse "/app/moe house kill on"    # house seats play scripted, no spend
  deploy/scripts/moe-kamal app exec --reuse "/app/moe house kill off"
  ```
- **Client IPs**: kamal-proxy replaces any client `X-Forwarded-For` with the address it saw, so the gateway uses `GATEWAY_CLIENT_IP_HEADER=x-forwarded-for`. When `mandateofearth.com` goes behind Cloudflare (orange cloud), deploy with `MOE_BEHIND_CLOUDFLARE=1`. The gateway then takes `CF-Connecting-IP` only when that hop is a Cloudflare range.
- **Logs**: moe-server writes one `info http ...` line per request and one `info mcp ...` line per MCP call, with the tool, match, seat, outcome and duration. `info moment ...` lines show each player moment opening and closing, answered (`source=player after_s=`), decided by the human's Red Phone pick (`source=commander`) or missed (`source=deadline`), and `event=extended` when the Red Phone moves a deadline. `info house ...` lines give each house model call's latency, cost and tokens. `info match ...` lines mark the start, every season and the end, with the winner, path and how each seat's moments were decided. No tokens, emails, IPs or player text. The fields are listed in `crates/server/README.md` ("Logs"). To read them (with `MOE_KAMAL_CONFIG` set as above):
  ```
  deploy/scripts/moe-kamal app logs -f                         # follow everything
  deploy/scripts/moe-kamal app logs --grep "info mcp" -n 200   # the last 200 MCP calls
  deploy/scripts/moe-kamal app logs --grep "outcome=tool_error\|outcome=rpc_error"
  deploy/scripts/moe-kamal app logs --grep "source=deadline"    # moments a player's agent missed
  deploy/scripts/moe-kamal app logs --grep "info house"         # house calls: ms, usd, tokens
  deploy/scripts/moe-kamal app logs --grep "event=end"          # finished matches
  ```
- **Admin console**: `https://mandateofearth.com/v1/admin/` (served by `moe-server` under the existing `/v1` route, so no proxy change). Only players whose email is in the Keychain field `admin_emails` get in; the server checks the sign-in session on every request and everyone else gets a 404. Sign in on the site first (`/signin`), then open the console. To add or change admins, edit the field and redeploy the game:
  ```
  s=$(security find-generic-password -s moe-secrets -w | jq -c --arg a '<email>[,<email>]' '.admin_emails=$a') && security add-generic-password -U -a "$USER" -s moe-secrets -w "$s"; unset s
  ```
  Refused attempts show as `info admin outcome=denied` in the logs. The console shows AI spend against the caps and the kill switch state, sign-ups, games played per day, moments answered or missed, the victory path mix, recent matches with a replay view, connector (MCP) calls and errors, feedback and server health. Counters marked "since boot" reset when the game redeploys; everything else comes from Postgres.
- **Agent names**: each account has one public agent name (the civilization name), set at `/account/` (a landing page that calls `POST /v1/me/agent`), on the consent page or through the connector. It is stored in Postgres table `world_civs`. On start, `moe-server` adds the `name_key` and `renamed_at` columns and fills in keys for old rows, then builds a unique index on `name_key`. If old names collide by key, the log says `agent name keys collide; unique index skipped` and saves still check in their transaction. To free an abusive name (the player must pick a new one before their next match):
  ```
  deploy/scripts/moe-kamal accessory exec postgres --reuse "psql -U postgres -d moe -c \"DELETE FROM world_civs WHERE name_key = '<key>'\""
  ```
  The key is the name in lowercase with only letters and digits, where 0→o, 1 and i→l, 3→e, 4→a, 5→s and 7→t.
- **Deploys during a match**: a game redeploy no longer needs a gap between matches. Every running match saves a signed snapshot to Postgres table `match_live` after each season (deleted once its signed log is in `match_logs`). One process owns the matches at a time, through a Postgres advisory lock and the one-row table `moe_handover`. The new container serves (and passes `/healthz`) at once, stamps a handover request and waits for the lock. The old container sees the request (or SIGTERM), freezes each open moment with its time left, the agent's answer and the player's call, waits for house calls in flight (none is paid twice), saves, and releases the lock. The new one reloads the house ledger, resumes the matches and starts ticking rooms. Players see a pause of a few seconds: tool calls answer "the game server is restarting; try again in a few seconds", then everything carries on with the same seats, events and watch-page cursors, and every frozen window gets its time back plus 10 s. The old container keeps answering "try again" until Kamal stops it (drain at most 20 s of Kamal's 30 s stop wait). During the swap both containers run (128 MB each). Log lines: `info handover event=owner resumed= refused=` on the new one (if it is missing after a deploy, the matches did not come over: look for `resume FAILED` or a panic; `event=owner resume=failed` means rooms still tick but the saved matches stayed in `match_live`), `info handover event=drained why= matches= saved=` and `event=released` on the old one, and `info match event=resume match=` per match. A crash instead of a deploy resumes from the last season (an open moment reopens with a full window; that moment's house calls are made again). `refused=` above 0 means a snapshot failed its signature or version check; it stays in `match_live` for a look and nobody resumes it. Rooms waiting to start (public and private, with their codes and seats) and running play-now matches move too, in the `~lobby` row of `match_live`. Before deploying a change to this path, run `crates/server/e2e/handover.sh` (two real `moe-server` processes on Postgres; the second takes over the first's running match). Each moe-server holds up to 6 Postgres connections (the live snapshots share the match-log connection), so a deploy overlap needs 12 of `moe_app`'s 20. To see what is saved:
  ```
  deploy/scripts/moe-kamal accessory exec postgres --reuse "psql -U postgres -d moe -c 'SELECT match_id, updated_at, length(sealed) FROM match_live'"
  ```
- **Checks**: `deploy/kamal/game/smoke.sh` rehearses the whole layout locally, and CI runs it on every image it builds. The nightly `e2e` job plays a full match through `/mcp` on Postgres, OpenBao and pii-vault (`crates/server/e2e/run.sh`).
- Every deploy of a new service needs Mike's own go in the Kamal deploy thread.

## Starting cuts on the real maps

Each country map stores five vetted, even-strength cuts for 4-bloc matches (`cuts` in `data/maps/<map>.json`; Mike's choice, 2026-11-29). A match picks one of them by its seed. For other bloc counts the engine cuts the map itself. **Regenerate the cuts after any balance rule change, and after the adapter rebuilds a map.** A changed cut changes the map hash, so it also needs a site republish and a new board replay:

```
cargo build --release -p mandate-cli
for m in us brazil canada germany france italy poland turkey thailand peru; do target/release/moe cuts --map data/maps/$m.json --candidates 800 --matches 150 --keep 5 --write 1; done
target/release/moe balance --matches 1000 --seed 5000000 --maps data/maps/us.json    # check on fresh seeds: "Starting capital"
web/site/tools/publish.sh all
target/release/moe pick --map data/maps/us.json    # pick a lively seed for the board replay, then record it and point web/site/board/match-source.js at it (see "The site engine")
```

`moe cuts` tries the engine's own cuts plus cuts grown around random populous centres. It scores each cut by scripted house-persona matches and plays the closest ones again for longer. It then refines each finalist (`--refine 20`): it hands one border region at a time from the bloc that wins most to its weakest neighbour and keeps the move when the gap shrinks. It keeps the cuts with the smallest gap between the best and worst bloc's win rate. It takes about three minutes for the US.

**Per-country balance.** A map can also carry `balance` in its JSON: multipliers on the victory bars for that country only (`dominion` on the rival land share Dominion needs, `ascendancy` on each Frontier stage's cost, `renown` on how far Renown must outshine the next rival, `prosperity` on the gain Prosperity needs; 1 = the tuned default, the field is left out when all are 1). Matches apply it at start, so `moe balance` and `moe cuts` see it. To calibrate one country, try values with `moe balance --maps data/maps/<map>.json --set dominion_share=...` (the global knob scaled by the multiplier you want), write the multiplier into the map's `balance`, and then regenerate that map's cuts. As of 2026-11-29: Canada, Germany, Peru, Poland, France, Turkey, Italy and the US (prosperity 0.6) are tuned; Brazil and Thailand use the defaults. A rebuild by the adapter drops `balance` along with the cuts, so copy it back.

## Rebuilding the real maps

`crates/adapter/tools/build_maps.sh` rebuilds `data/maps/{us,brazil}.json` from pinned upstream commits. The US map is not split by state: `crates/adapter/tools/subdivide_us.py` groups whole counties into about 140 regions inside each state (Mike's choice, 2026-11-29), each named after its main city ("Seattle, WA"; a state with one region keeps the state's name). It downloads public county tables (ACS 5-year 2023, BEA county GDP, the Census Gazetteer) and scales every state's totals to the earthciv state row, so the country's totals stay the same. It also writes the site board's `web/site/board/data/us/world.json`, whose hexes then carry the regions. After a rebuild, run the steps in "Starting cuts on the real maps" above. Region ids change when the split changes, so live matches on the server should finish before the new map is deployed.

`crates/adapter/tools/build_world_maps.sh [country ...]` rebuilds the other eight countries (Canada, Germany, France, Italy, Poland, Turkey, Thailand, Peru; 2026-11-29) from pinned commits of their EarthCiv community ports (all MIT; SHAs at the top of the script, sources in `data/maps/SOURCES.txt`). `crates/adapter/tools/subdivide.py` groups each port's own counties into finer regions: about N regions around the largest cities (`--target`, Canada, Germany, Poland, Peru), one per county (`--units counties`, France's 96 metropolitan departements; the overseas regions are left out because they border nothing), one per province (`--units cities`, Italy) or one per first-level area (`--units states`, Turkey, Thailand). Any region over 6% of the country's people is cut in two while its counties allow it. Islands (Sicily, Sardinia, Corsica) are joined to the nearest region across the water by the adapter, so every region is reachable. The script also writes each country's site board data, `web/site/board/data/<country>/` (world, cities, regions, nation, meta; Brazil's too); `BOARD_ONLY=1` refreshes only that and leaves the maps and their cuts alone. Rebuilding a map drops its cuts: run "Starting cuts on the real maps" after it. A country goes live only when it is in `MOE_COUNTRIES` (deploy.yml, smoke.sh) and its map is copied in the Dockerfile; both list all ten now. Known gaps: these maps have no hazard data yet (no storms, floods or quakes), and jobs by sector use each first-level area's mix.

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

## The site engine (CI guard `site-engine`)
The website runs the game engine in the browser from `web/site/engine/` (built wasm) and replays recorded matches from `web/site/replays/`. The required CI job `site-engine` (`web/site/tools/check-engine.sh`) fails a PR that changes `crates/engine` or `crates/engine-wasm` when the committed wasm plays differently from a fresh build or a recording no longer verifies. It skips PRs that touch none of those paths. To fix a failure:
1. `web/site/tools/publish.sh engine` and commit `web/site/engine/`. Commit it from the same tree you push: the bytes can shift when other workspace crates change, and the check compares behaviour, not bytes.
2. `node web/site/tools/verify-replays.mjs`. If a recording fails, re-record one: `moe pick` lists good seeds, then `moe run --map data/maps/us.json --seed N --seats a,b,c,d --log web/site/replays/us-seedN.json`, and point `web/site/board/match-source.js` at it. The landing page keeps the approved sample story until the replay is made the default.
3. Merging does not deploy. The landing page is redeployed from Mike's Mac with `deploy/scripts/moe-kamal`, on request to the deploy thread, so ask for a redeploy after a site or engine change lands.

## Shared 443
If another proxy already owns 80/443, set `MOE_HTTPS_BIND=127.0.0.1:8443` in `/etc/moe/moe.env` and have the existing proxy pass `mandateofearth.com` through to it at the TCP/SNI level (not as an HTTP vhost), because Cloudflare's client certificate check must terminate at our caddy. Then set `MOE_FW_PORTS` to the ports Cloudflare actually reaches (the existing proxy's), or leave the firewall step out.

## Security notes
- Containers: non-root 10001, read-only, no capabilities, no host network, only caddy publishes a port.
- `pii` and `app` networks have no internet route. Only house-proxy, api-gateway and social-gateway have egress, and the firewall blocks them from private ranges and the metadata address.
- Secrets are root:moe files outside the repo, bind-mounted read-only per service. `tests/check.sh` fails the build if a service asks for a secret it should not hold.
- OpenBao unsealing is manual after a reboot and belongs to workstream H.


## Private room links on the landing site

`/r/<code>` is served by one static page (`web/site/r/index.html`) through a location rule in `deploy/kamal/site/default.conf`; it is not routed to the game server. `/lobby/` is also static. Both call `/v1/...` on the same host, which kamal-proxy already routes to the game server. Changing the nginx rule needs a landing redeploy.

## Compression on the landing site

The landing nginx (`deploy/kamal/site/default.conf`) gzips JSON, JavaScript, CSS, SVG, wasm and HTML. The board's map data drops from about 1.6 MB to 0.4 MB on the wire, which is most of a phone's first load. Check after a landing redeploy: `curl -sI -H 'Accept-Encoding: gzip' https://mandateofearth.com/board/data/us/cities.json | grep -i content-encoding` should print `gzip`.
