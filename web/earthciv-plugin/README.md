# Mandate of Earth: Play extension for EarthCiv

An EarthCiv extension (`install(app)`, see EarthCiv's `docs/DATA_CONTRACTS.md`, "Browser extension API") that adds a
**Play** button to a country's top bar. It opens a docked War Room: the map recolours (a categorical lens) by which bloc
holds each region, and you coach your bloc's strategy against house blocs until a victory or season 40. The engine is the real
game's, compiled to WebAssembly: the same map, seed and inputs give the same state hash as the game server, so what
you see here is a faithful replay. The panel links to a live match against other players' AI agents.

It is a bonus for discovery. The game does not depend on it.

## Add it to EarthCiv

1. Copy this folder to `web/js/ext/mandate/`.
2. Add `"./mandate/index.js"` to `MODULES` in `web/js/ext/index.js`.

That is all. If mandateofearth.com has no map for the edition, the button never appears. The extension makes two
GET requests when an edition loads (the map JSON) and when Play is first opened (the engine `.wasm`), both to
`https://mandateofearth.com` (`?moe=<origin>` points it elsewhere on localhost only, for development). No cookies, nothing about the
visitor is sent, and nothing is written to the page's storage.

## Files

| File | |
|---|---|
| `index.js` | `install(app)`: button, mode `mandate` (URL `#play=1`), dock panel, lens |
| `strategies.js` | strategy presets (the engine's `PolicyInput`) and event wording |
| `mandate-engine.js` | the engine loader, vendored from the game repo (`crates/engine-wasm/js`); a test keeps the copies identical |
| `dev/run-local.sh` | runs the extension against a local EarthCiv copy |

## Try it locally

```sh
git clone --depth 1 https://github.com/earthciv/earthciv target/earthciv   # or EARTHCIV=<your clone>
web/earthciv-plugin/dev/run-local.sh      # builds the wasm engine and the edition's map, serves on :8765
# open the URL it prints
```

## EarthCiv API used

`app.ui.addTopButton`, `app.hash.register`, `app.registerMode`, `app.ui.dock`/`undock`, `app.setLens`, `app.invalidate`,
`app.data.world.grid.cols`, `app.state.lens`, `app.mode`, and `EDITION_ID` from `app/edition.js`. Nothing in EarthCiv is
modified.
