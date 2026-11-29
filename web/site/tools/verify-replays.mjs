// Replays every recorded match in web/site/replays through the committed browser engine and checks the logged hash after each season.
// Fails when the engine changed and the recordings no longer match (re-record with `moe run ... --log`, see web/site/README.md).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MandateEngine } from "../engine/mandate-engine.js";
const site = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const eng = await MandateEngine.load(fs.readFileSync(path.join(site, "engine/mandate_engine.wasm")));
let bad = 0;
for (const f of fs.readdirSync(path.join(site, "replays")).filter((n) => n.endsWith(".json"))) {
  const log = JSON.parse(fs.readFileSync(path.join(site, "replays", f)));
  eng.loadMap(JSON.parse(fs.readFileSync(path.join(site, "maps", `${log.map_id}.json`))).map);
  eng.newMatch({ seed: log.seed, blocs: log.blocs });
  let ok = 0;
  for (let s = 0; s < log.hashes.length; s++) {
    for (const i of log.inputs) if (i.season === s) { try { eng.apply(i.bloc, i.input); } catch { /* skipped as on the server */ } }
    const snap = eng.step().snapshot;
    if (snap.hash === log.hashes[s]) ok++; else break;
    if (snap.over) break;
  }
  const pass = ok === log.hashes.length;
  console.log(`${pass ? "ok  " : "FAIL"} ${f}: ${ok}/${log.hashes.length} season hashes match`);
  if (!pass) bad++;
}
if (bad) { console.error("recorded replays no longer match the engine: re-record them"); process.exit(1); }
