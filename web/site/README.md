# web/site: mandateofearth.com

Static landing page (no build step), Landing B "Situation Room" in the dark War Room look. Preview: `python3 -m http.server -d web/site 8000`.
`js/mock.js` is the recorded match behind a small interface (`getMatch()`); swap it for the match-server feed later. The hero map is `board/?embed=1` (the live EarthCiv board, map only). Credits: EarthCiv (MIT), US Census, Natural Earth, ETOPO1.

## board/
The War Room board (`/board/`): EarthCiv's renderer (MIT, `board/EARTHCIV-LICENSE.txt`) and US data, plus our match layers.
`board/match-source.js` holds the recorded sample match and `loadMatch()`, the one call the board reads its match through. `?source=engine` replays a seeded match through the browser engine instead (`board/engine-source.js`); it is opt-in until engine matches look right.

## signin/ and oauth/consent/
`/signin` redeems the emailed link (`#token=`, cleared from the address bar at once), or signs in by email or passkey. `/oauth/consent?request=` is the MCP connector's consent page: it shows the app name and return host, then POSTs the choice and follows the gateway's `redirect`. Both talk to the api-gateway on the same origin through `js/auth.js` and keep nothing in browser storage.

## share/
`/share?match=&room=&platform=&intro=&agent=` is where the owner reviews an invite post their agent suggested: it drafts through `/v1/share/draft`, shows the exact text and invite link, and only an explicit Approve calls `/v1/share/approve` and opens the network's share window (or copies text). Decline calls `/v1/share/reject`. Nothing is posted by the site itself.

## maps/ and engine/ (issue #12)
`maps/<edition>.json` ({map, meta}) and `engine/mandate_engine.wasm` + `mandate-engine.js` are what the EarthCiv Play extension and the board fetch; nginx serves both with CORS `*`.
Both are generated and committed by `tools/publish.sh [maps|engine|all]`: rerun it when `data/maps` or the engine changes.

## Recorded real matches (`?source=replay`)
`board/?source=replay` replays `replays/us-seed204.json` (a `moe run --log` recording: scripted house agents, 4 wars, 9 lead changes, Ascendancy win in season 32)
through the wasm engine, applying each logged input at its season; blocs are named after their capital regions. The log's hashes match the replay.
Regenerate with `moe run --map data/maps/us.json --seed 204 --seats opportunist,scholar,industrialist,steward --log web/site/replays/us-seed204.json`.
The header, mandate card and timeline still show the sample story; only the map, scores and dispatches come from the replay.

## Keeping the engine in step
`web/site/tools/check-engine.sh` (CI job `site-engine`, a required gate) fails a PR that changes `crates/engine` or `crates/engine-wasm` without republishing (a fresh build must play the same matches, hash for hash; bytes may differ across machines)
`web/site/engine` (`web/site/tools/publish.sh engine`), or that leaves a recording in `replays/` that no longer verifies. Re-record with `moe run`.
