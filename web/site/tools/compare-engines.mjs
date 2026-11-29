// Behavioural check: the committed browser engine and a fresh build must play the same matches (same state hash after every season).
// Byte equality across machines is not guaranteed (different CI images link slightly different wasm), play is: that is what the site depends on.
// Usage: node compare-engines.mjs <fresh.wasm> <committed.wasm>
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MandateEngine } from "../engine/mandate-engine.js";
const site = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const [fresh, committed] = await Promise.all(process.argv.slice(2, 4).map((f) => MandateEngine.load(fs.readFileSync(f))));
const PRESETS = [{ weights: { invest: .5, found: .2, link: .2, care: .1 } }, { weights: { fortify: .4, care: .4, invest: .2 }, reserve: .3 },
  { weights: { link: .5, invest: .3, care: .2 }, sector_focus: ["trade"] }, { weights: { military: .7, invest: .3 } }];
function play(eng, map, seed, war) {
  eng.loadMap(map);
  let snap = eng.newMatch({ seed, blocs: 4 });
  PRESETS.forEach((p, i) => eng.setPolicy(i, p));
  const hashes = [snap.hash];
  for (let s = 1; s <= 40 && !snap.over; s++) {
    if (war && s === 2) { try { eng.apply(3, { type: "declare_war", target: 0 }); } catch { /* illegal here */ } }
    snap = eng.step().snapshot; hashes.push(snap.hash);
  }
  return hashes.join(",");
}
let bad = 0, n = 0;
for (const ed of ["us", "brazil"]) {
  const map = JSON.parse(fs.readFileSync(path.join(site, "maps", `${ed}.json`))).map;
  for (const seed of [1, 2, 3, 4471]) for (const war of [false, true]) {
    n++;
    if (play(fresh, map, seed, war) !== play(committed, map, seed, war)) { bad++; console.error(`DIVERGES: ${ed} seed ${seed}${war ? " with war" : ""}`); }
  }
}
if (bad) { console.error(`${bad} of ${n} matches differ between a fresh build and web/site/engine`); process.exit(1); }
console.log(`fresh build and committed engine agree on ${n} matches`);
