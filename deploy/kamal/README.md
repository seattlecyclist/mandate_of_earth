# Kamal on the shared server

Mandate of Earth deploys the way Mike's other apps do: Kamal 2.12 from Mike's Mac, an amd64 image on ghcr.io, and the shared kamal-proxy on ports 80 and 443 with Let's Encrypt. Kamal adds our hosts to that proxy and leaves the other apps alone. The Compose, Caddy and firewall files elsewhere in `deploy/` were written before this was known; they are not used on the shared server.

Today one role ships: the static landing page (`web/site`) in nginx, read-only, no capabilities, capped at 64 MB.

## Once, on the Mac
1. `mkdir -p ~/.config/moe && echo 'MOE_HOST=<server IPv4>' > ~/.config/moe/deploy.env` (kept out of git: the repo is public).
2. `gh auth token` must have `write:packages` (it does if boop deploys).
3. DNS: `mandateofearth.com` A/AAAA to the server, `www` CNAME to the apex, DNS-only (grey cloud), so Let's Encrypt HTTP-01 works.

## Deploy
```
deploy/scripts/moe-kamal deploy
```
Always through `moe-kamal`: it loads the host and refuses `setup`, `remove`, `prune`, `upgrade` and `proxy boot|reboot|remove|...`, which would touch every app on the box. Kamal builds from a clean clone of the committed HEAD, so push first.

Other commands: `moe-kamal app details`, `moe-kamal app logs -f`, `moe-kamal rollback <version>`, `moe-kamal app remove` (stops and deletes only `moe-*` containers and our proxy routes). Plain `remove` is refused because it also tries the shared proxy.

## What a deploy touches on the server
- Pulls `ghcr.io/seattlecyclist/moe:<sha>` and starts `moe-web-<sha>` on the existing `kamal` network.
- Tells the running kamal-proxy to route `mandateofearth.com` and `www.mandateofearth.com` to it, and gets their certificates. The proxy is not restarted; other apps' routes are unchanged.
- Writes `.kamal/apps-config/moe` and a lock under the `kamal` user's home. No ports, volumes, firewall or system changes.

## The game
The game servers are a second Kamal service, `moe-game`, with its own config: see `game/README.md` (memory budget, routes, first-deploy steps). Run it with `MOE_KAMAL_CONFIG=deploy/kamal/game/deploy.yml deploy/scripts/moe-kamal ...`.

## Next services
Each game service joins as a role of the same image (one binary per role via `cmd`), with `options: memory:`. Postgres, OpenBao and pii-vault's database come in as accessories with hard memory limits; host ports 5432 to 5437 are taken, so Postgres binds `127.0.0.1:5438`. Secrets (the house agents' Anthropic key, database passwords) are commands in `deploy/kamal/secrets` reading the Keychain item `moe-secrets`, never values. All Kamal containers share one `kamal` network with the other apps, so the Compose stack's internal `app` and `pii` networks do not carry over by themselves: internal-only services should be accessories on their own network.
