// Runs scenarios in WebAssembly and prints their hashes as JSON, for tests/parity.rs to compare
// against the native engine. Usage: node runner.mjs <engine.wasm> <scenarios.json>
import { readFileSync } from "node:fs";
import { MandateEngine } from "../js/mandate-engine.js";

const [wasm, file] = process.argv.slice(2);
const { map, logs, persona_seats: seats, persona_seed: seed } = JSON.parse(readFileSync(file, "utf8"));
const eng = await MandateEngine.load(wasm);
const info = eng.loadMap(map);
const out = { map_hash: info.hash, scenarios: [] };

for (const log of logs) {
  // 1. The replay op verifies every season's hash inside wasm.
  const replayed = eng.replay(log);

  // 2. Drive the live API with the same inputs and collect each season's hash.
  eng.newMatch({ seed: log.seed, blocs: log.blocs });
  const live = [];
  for (let season = 0; season < log.hashes.length; season++) {
    for (const li of log.inputs.filter((i) => i.season === season)) eng.apply(li.bloc, li.input);
    live.push(eng.step().snapshot.hash);
  }
  const logBack = eng.log();
  out.scenarios.push({
    replay_hashes: replayed.hashes,
    replay_final: replayed.snapshot.hash,
    live_hashes: live,
    log_equal: JSON.stringify(logBack) === JSON.stringify(log),
  });
}

// Scripted personas playing every seat through the wasm API, as `moe run` plays them natively.
{
  eng.newMatch({ seed, blocs: seats.length });
  const hashes = [];
  let s = eng.snapshot();
  while (!s.over) {
    for (const phase of ["propose", "respond"]) seats.forEach((p, b) => eng.personaMoment(b, p, phase));
    s = eng.step().snapshot;
    hashes.push(s.hash);
  }
  out.persona_hashes = hashes;
}

// A tampered log must be rejected inside wasm with the same message the native engine gives.
const bad = structuredClone(logs[0]);
bad.hashes[3] = "0000000000000000";
try { eng.replay(bad); out.tamper_error = null; } catch (e) { out.tamper_error = e.message; }
console.log(JSON.stringify(out));
