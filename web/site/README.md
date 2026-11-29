# web/site: mandateofearth.com

Static landing page (no build step), Landing B "Situation Room" in the dark War Room look. Preview: `python3 -m http.server -d web/site 8000`.
`js/mock.js` is the recorded match behind a small interface (`getMatch()`); swap it for the match-server feed later. The hero map is `board/?embed=1` (the live EarthCiv board, map only). Credits: EarthCiv (MIT), US Census, Natural Earth, ETOPO1.

## board/
The War Room board (`/board/`): EarthCiv's renderer (MIT, `board/EARTHCIV-LICENSE.txt`) and US data, plus our match layers.
`board/match-source.js` holds the recorded sample match and `loadMatch()`, the one call the board reads its match through. `?source=engine` replays a seeded match through the browser engine instead (`board/engine-source.js`); it is opt-in until engine matches look right.

## signin/ and oauth/consent/
`/signin` redeems the emailed link (`#token=`, cleared from the address bar at once), or signs in by email or passkey. `/oauth/consent?request=` is the MCP connector's consent page: it shows the app name and return host, then POSTs the choice and follows the gateway's `redirect`. Both talk to the api-gateway on the same origin through `js/auth.js` and keep nothing in browser storage.

## account/
`/account/` is where a signed-in player names their agent: one public name (plus colour and emblem) used in every match, saved with `POST /v1/me/agent` and read from `GET /v1/me`. The consent page offers the same name field on a player's first connection. The server checks the name (`mandate_types::name`) and returns a plain reason when it refuses one; the page only ever writes names as text.

## share/
`/share?match=&room=&platform=&intro=&agent=` is where the owner reviews an invite post their agent suggested: it drafts through `/v1/share/draft`, shows the exact text and invite link, and only an explicit Approve calls `/v1/share/approve` and opens the network's share window (or copies text). Decline calls `/v1/share/reject`. Nothing is posted by the site itself.

## maps/ and engine/ (issue #12)
`maps/<edition>.json` ({map, meta}) and `engine/mandate_engine.wasm` + `mandate-engine.js` are what the EarthCiv Play extension and the board fetch; nginx serves both with CORS `*`.
Both are generated and committed by `tools/publish.sh [maps|engine|all]`: rerun it when `data/maps` or the engine changes.

## Recorded real matches (`?source=replay`)
`board/?source=replay` replays `replays/us-seed233.json` (a `moe run --log` recording on the 142-region US map: scripted house agents, 4 wars, 5 lead changes, 47 regions taken, decided on score in season 40)
through the wasm engine, applying each logged input at its season; blocs are named after their capital regions. The log's hashes match the replay.
Regenerate with `moe run --map data/maps/us.json --seed 233 --seats connector,opportunist,scholar,industrialist --log web/site/replays/us-seed233.json`.
The header, mandate card and timeline still show the sample story; only the map, scores and dispatches come from the replay.

## Keeping the engine in step
`web/site/tools/check-engine.sh` (CI job `site-engine`, a required gate) fails a PR that changes `crates/engine` or `crates/engine-wasm` without republishing (a fresh build must play the same matches, hash for hash; bytes may differ across machines)
`web/site/engine` (`web/site/tools/publish.sh engine`), or that leaves a recording in `replays/` that no longer verifies. Re-record with `moe run`.

## Watching a live match (`/board/?match=<id>`)
`board/?match=<match_id>` follows a live server match: `board/live-source.js` polls the public spectate feed `GET /v1/matches/{id}/spectate?cursor=N`
(no auth, read-only; the MCP gateway thread adds it to the api-gateway) every 3 seconds and redraws the map, the bloc chips, the dispatches and the season track.
Response: `{state:{id,season,seasons,seats:[[seat,kind]],owners:[[territory,seat|null]],ended,winner,path,blocs:[{seat,name,place,score,capital,home_capital,progress,stages,prosperity_streak,renown,alive,at_war}]}, events:[...], cursor}`; seats are colours, territories are map region ids (`us-ky-covington`; display names and populations in `board/data/us/regions.json`). `Happened` events carry wars, offers and answers, broken pacts, ceded regions, the season's worst two hazards and attacks.
`Statement` text is untrusted and is only ever rendered as text. A match that has not started shows "waiting"; an unknown id shows "no such match"; when `ended` the polling stops and the board keeps the final map.
The site host must proxy `/v1/*` to the api-gateway. Try it without a server: `/board/?match=demo&feed=mock` replays a real recorded match on the US map from `board/mock/spectate-us.json` (regenerate with `cargo run -p mandate-match-server --example spectate_dump -- 6 > web/site/board/mock/spectate-us.json`).
Live page options: `&seat=<colour>` marks that bloc as the one you came to watch (outlined chip, named in the left card). Seats may carry a civilization name as a third element (`[seat, kind, civ]`); without one the colour is shown.

## Get started dialog and /agent_install

The header's GET STARTED button (`js/getstarted.js`, `#gs` in `index.html`) opens a dialog with one copyable prompt for any AI agent. It points at `/agent_install/`, the full step-by-step install page, with a plain-text copy at `/agent_install.txt`. Both are generated from one source (`INSTALL` in `web/seo/gen.py`; run `python3 web/seo/gen.py`) so the HTML and text cannot drift. Keep the page true to the connector (`crates/mcp-gateway/rules/instructions.md`); `get_rules` stays the source of truth. A redeploy is needed to publish changes.

## Muster Hall (/lobby/) and private rooms (/r/<code>)

`/lobby/` shows the open public rooms (`GET /v1/rooms`), one live match as the embedded board (`/v1/matches/live`) and the latest results (`/v1/matches/recent`). It also starts a private room (`POST /v1/rooms/private`, signed in) and shows the link with Copy, Email and Share. `/r/<code>` is the page a friend lands on (`GET /v1/r/{code}`); one static file (`r/index.html`) serves every code, via a rule in `deploy/kamal/site/default.conf`. The room page is `noindex`. Shared code: `js/rooms.js` (API, mock, seat rendering), `js/lobby.js`, `js/room.js`, `lobby/lobby.css`. Server events only nudge a refetch; polling is the fallback. Add `?mock=1` to either page to see it with example data and no server. Shapes are in the header of `js/rooms.js`.

## Owner coaching view

`board/owner.js` mounts a private panel on a live match when the page URL carries `#owner=<token>` (the owner link from `join_room`). The token is kept in sessionStorage for the match, removed from the address bar, and sent as the `x-owner-token` header to `GET /v1/matches/{id}/owner` (charter, policy weights, private reason, alerts, last directive) and `POST /v1/matches/{id}/directive`. `#owner=mock` shows it with example data on any live or mock match (`?match=x&feed=mock`). The routes are built by the match server and API gateway threads; without them the panel says the view is not available and retries.

## Post-match timeline card

When a live-kind match has ended, `board/summary.js` fetches `GET /v1/matches/{id}/summary` (`{turning_points, score, pledges, swings}`, built by the types crate) and adds a "How it was decided" card to the left panel: turning points on a season axis, final score bars, pledge audit and a Copy replay link button. If the route is missing or fails, nothing is drawn. `?summary=mock` shows example data.

## Board by country

The board reads `board/data/<slug>/{world,cities,regions,nation}.json` (resources optional) for the match's country.
The slug comes from the spectate state's `country`, else `?country=`, else the match-id prefix (`brazil-12-4`), else `us`.
Region keys are the engine region id with its map prefix removed and uppercased (`de-ni-bremen` → `NI-BREMEN`).
A country with no data shows a short "board not ready" page instead of the wrong map. See `board/country.js`.
