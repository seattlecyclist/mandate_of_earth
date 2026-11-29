# web/mcp-apps: the views inside Claude

MCP App views for the Mandate of Earth connector (spec §17, workstream K). The gateway serves each one as
`ui://charter/<view>` and links tools to it (`crates/mcp-gateway/src/apps.rs`); Claude shows it inline when
the agent calls the tool. MCP Apps spec: ext-apps `2026-01-26`.

| View | Opened by | What the player sees |
|---|---|---|
| `lobby` | `list_countries` | An inline carousel of room cards (up to 8, same size, scroll-snap, arrow keys): country silhouette, start countdown, seats taken and open, one Join button that asks the agent, in the conversation, to take a seat. |
| `rules` | `get_rules` | The versioned rules, readable, with a section index. Ask sends a question about a section to the agent. |
| `replay` | `get_replay` | A finished match season by season on the map with a play button and scrubber, every seat's decisions with statements and private reasons, and the final standings. The map uses `structuredContent.seasons` (who held each region each season), which the gateway adds to `get_replay`. |
| `world` | `get_world`, `open_war_room` | Every country in play on a world map, filled with the colour of the civilization holding it this era; the dominance board; influence shares per country, with a button that asks the agent to join that country's next room. Country outlines are Natural Earth 1:110m (public domain) from `world-atlas`, projected at build time. `open_war_room` is the War Room, a global entry point: Claude lists it on its Artifacts page and opens it full screen with `{}` args, and it adds your standing and the next rooms, each with a Join (`src/views/world/war-room.js`). Dev host scenarios `war room: *` open it that way. |
| `editor` | `save_charter` | The charter the agent drafted, editable: brief, victory path, risk, pledges. Saving checks it with the game and tells the agent. |
| `match-live` | `join_room`, `get_moment`, `submit_moment`, `answer_offers` | The real map (EarthCiv renderer and data from `web/site/board`) with who holds each state, states taken, fronts and armies; standings; the moment your agent is deciding: offers, rivals' words, recent events; then your agent's plan or replies the moment it sends them, with its reason. After `join_room` it shows the seat and start time. It refreshes itself with `get_moment`. |

## Build and run

```
npm ci                      # esbuild, pinned
npm run build               # dist/<view>.html, one self-contained file per view
npm test                    # bridge protocol, build size and no remote origins
npm run dev                 # test host at http://127.0.0.1:8791/dev/host.html
```

Every view is one HTML file with fonts, CSS, scripts and data inlined (map data gzipped, unpacked at load): the gateway serves views with an
empty CSP allowlist and a 2 MB cap, and the build fails on either. Point the gateway at the output with
`MOE_MCP_VIEWS=web/mcp-apps/dist`.

The test host stands in for Claude: sandboxed frame, strict CSP, the JSON-RPC handshake, tool input and
result, and the view's own tool calls. To run it against the real gateway:

```
MOE_MCP_DEV=1 MOE_MCP_VIEWS=$PWD/web/mcp-apps/dist cargo run -p mandate-mcp-gateway
MOE_GATEWAY=http://127.0.0.1:8790/mcp node web/mcp-apps/dev/serve.mjs
```

Then views are read with `resources/read` and tool calls go to the gateway. `?demo=1` lets a recorder reach
inside the view; real hosts never allow that.

## Layout

- `src/lib/bridge.js`: the view side of the protocol (no SDK, nothing remote).
- `src/lib/theme.css`: the approved War Room palette and type. `fonts/`: Barlow Condensed and IBM Plex (OFL).
- `src/views/<view>/`: `index.html`, `main.js`, `style.css`.
- `src/lib/board.js`: the War Room map for views, on the website board's renderer (imported, not copied); the build inlines the US data.
- `src/lib/telestrator.js`, `overlay.js`, `layers.js`: app tools (`focus_regions`, `draw_arrow`, `pin_note`, `show_season`, `clear_board`) that let Claude draw on the replay and the newest live board, on the board's `addLayer` hook. Claude offers app tools only to some organizations; without them the views work unchanged. The test host lists a view's tools under it with Call buttons, and `__appTools()` / `__callApp(name, args)` in the console.
- `dev/`: the test host and its scenarios; `dev/fixtures/` holds every moment the player's seat got in a real US match run on the engine.
