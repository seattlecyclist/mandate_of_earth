// Builds board/mock/spectate-us.json: a short war match flattened into per-season owner frames, so the board's live mode
// (`/board/?match=demo&feed=mock`) can be tried without a server. Usage: node web/site/tools/make-mock-feed.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MandateEngine } from "../engine/mandate-engine.js";
const site = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
// Replays and scripted-house matches rarely change hands yet, so the mock plays the engine's war scenario instead:
// four preset policies, and the military house (bloc 3) declares war on bloc 0 in season 2, so land actually moves.
const PRESETS = [{ weights: { invest: .5, found: .2, link: .2, care: .1 } }, { weights: { fortify: .4, care: .4, invest: .2 }, reserve: .3 },
  { weights: { link: .5, invest: .3, care: .2 }, sector_focus: ["trade"] }, { weights: { military: .7, invest: .3 } }];
const eng = await MandateEngine.load(fs.readFileSync(path.join(site, "engine/mandate_engine.wasm")));
const map = JSON.parse(fs.readFileSync(path.join(site, "maps", "us.json"))).map;
eng.loadMap(map);
let snap = eng.newMatch({ seed: 4471, blocs: 4 });
PRESETS.forEach((p, i) => eng.setPolicy(i, p));
const frames = [snap.regions.map((r) => r.owner)];
for (let s = 1; s <= 40 && !snap.over; s++) {
  if (s === 2) eng.apply(3, { type: "declare_war", target: 0 });
  snap = eng.step().snapshot; frames.push(snap.regions.map((r) => r.owner));
}
const log = { map_id: "us", blocs: 4 };
const out = { map: log.map_id, regions: map.regions.map((r) => r.id), seats: [["red", "house"], ["blue", "house"], ["yellow", "house"], ["purple", "house"]].slice(0, log.blocs), over: !!snap.over, outcome: snap.over ? snap.outcome : null, frames };
fs.writeFileSync(path.join(site, "board/mock/spectate-us.json"), JSON.stringify(out));
console.log(`${frames.length} frames, ${out.regions.length} regions`);
