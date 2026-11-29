// Replays a seeded match through the browser engine (WebAssembly, same hashes as the game server) and shapes it for the board.
// Opt-in with ?source=engine. Starts are contiguous blocs now (engine #194) but a seeded replay ends by Dominion within ~6-9 seasons
// with one house rolling the rest, so the landing board keeps the approved sample story until the balance rerun lands.
import { MandateEngine } from "../engine/mandate-engine.js";

const PRESETS = [ // the engine's own PolicyInput, one per house (same four as the EarthCiv extension)
  { weights: { invest: 0.5, found: 0.2, link: 0.2, care: 0.1 }, sector_focus: ["making", "know"] },
  { weights: { fortify: 0.4, care: 0.4, invest: 0.2 }, reserve: 0.3 },
  { weights: { link: 0.5, invest: 0.3, care: 0.2 }, sector_focus: ["trade"], fund_bid: "return" },
  { weights: { military: 0.7, invest: 0.3 }, sector_focus: ["making"] },
];

export async function engineMatch({ BLOCS, seed, seasons }) {
  const [eng, bundle] = await Promise.all([
    MandateEngine.load(new URL("../engine/mandate_engine.wasm", import.meta.url)),
    fetch(new URL("../maps/us.json", import.meta.url)).then((r) => r.json()),
  ]);
  const map = bundle.map;
  eng.loadMap(map);
  const start = eng.newMatch({ seed, blocs: BLOCS.length });
  PRESETS.forEach((p, i) => eng.setPolicy(i, p));
  const names = map.regions.map((r) => r.name);
  const abbr = map.regions.map((r) => r.id.replace(/^[a-z]+-/, "").toUpperCase());
  const who = (i) => BLOCS[i]?.name ?? `Bloc ${i}`;
  const lines = [];
  let last = start;
  for (let s = 1; s <= seasons && !last.over; s++) {
    if (s === 2) eng.apply(3, { type: "declare_war", target: 0 }); // presets alone never fight; the war house opens on its neighbour (the scripted house agents do this server side)
    const r = eng.step(); last = r.snapshot;
    for (const e of r.events) {
      const t = e.type === "assault" ? `${who(e.bloc)} ${e.won ? "took" : "failed to take"} ${names[e.region]}.`
        : e.type === "war_declared" ? `${who(e.bloc)} declared war on ${who(e.target)}.`
        : e.type === "found" ? `${who(e.bloc)} founded a ${e.hub} hub in ${names[e.region]}.` : null;
      if (t) lines.push({ s: `S${s} · ${who(e.bloc).toUpperCase()}`, h: `<b>${t}</b>` });
    }
  }
  const total = last.blocs.reduce((a, b) => a + b.output, 0) || 1;
  const blocs = BLOCS.map((b, i) => ({ ...b, score: (last.blocs[i].output / total) * 100 }));
  const STATE_BLOC = {}, TAKEN = {};
  last.regions.forEach((r, i) => { STATE_BLOC[abbr[i]] = r.owner; if (r.owner !== start.regions[i].owner) TAKEN[abbr[i]] = start.regions[i].owner; });
  return { BLOCS: blocs, STATE_BLOC, TAKEN, FRONTS: [], DISPATCHES: lines.slice(-6).reverse() };
}

// Replays a recorded scripted-house match (a `moe run --log` file: every moment input by season) through the same wasm engine.
// The log's hashes verify the replay, so what the board shows is exactly what the engine played.
export async function replayMatch({ BLOCS, url }) {
  const [eng, bundle, log] = await Promise.all([
    MandateEngine.load(new URL("../engine/mandate_engine.wasm", import.meta.url)),
    fetch(new URL("../maps/us.json", import.meta.url)).then((r) => r.json()),
    fetch(new URL(url, import.meta.url)).then((r) => r.json()),
  ]);
  const map = bundle.map;
  eng.loadMap(map);
  const start = eng.newMatch({ seed: log.seed, blocs: log.blocs });
  const names = map.regions.map((r) => r.name);
  const abbr = map.regions.map((r) => r.id.replace(/^[a-z]+-/, "").toUpperCase());
  BLOCS = BLOCS.map((b, i) => { const n = names[start.blocs[i].capital]; return { ...b, name: n, short: n.toUpperCase() }; }); // each bloc is named after its capital region
  const who = (i) => BLOCS[i]?.name ?? `Bloc ${i}`;
  const lines = [];
  let last = start, leader = null;
  const series = BLOCS.map(() => []), wars = [];
  for (let s = 0; s < log.hashes.length && !last.over; s++) {
    for (const i of log.inputs) if (i.season === s) { try { eng.apply(i.bloc, i.input); } catch { /* an illegal input is skipped as in the server */ } }
    const r = eng.step(); last = r.snapshot;
    const tag = (b) => `S${s + 1} · ${who(b).toUpperCase()}`;
    for (const e of r.events) {
      const t = e.type === "assault" ? `${who(e.bloc)} ${e.won ? "took" : "failed to take"} ${names[e.region]}.`
        : e.type === "war_declared" ? `${who(e.bloc)} declared war on ${who(e.target)}.`
        : e.type === "found" ? `${who(e.bloc)} founded a ${e.hub} hub in ${names[e.region]}.` : null;
      if (t) lines.push({ s: tag(e.bloc), h: `<b>${t}</b>` });
      if (e.type === "war_declared") wars.push([s + 1, e.bloc]);
    }
    const tot = last.standings.reduce((a, x) => a + x.score, 0) || 1;
    BLOCS.forEach((_, i) => series[i].push((last.standings.find((x) => x.bloc === i).score / tot) * 100));
    const top = last.standings.find((x) => x.place === 1)?.bloc;
    if (leader !== null && top !== leader) lines.push({ s: tag(top), h: `<b>${who(top)} takes the lead.</b>` });
    leader = top;
  }
  const score = last.standings.reduce((a, x) => a + x.score, 0) || 1;
  const blocs = BLOCS.map((b, i) => ({ ...b, score: (last.standings.find((x) => x.bloc === i).score / score) * 100 }));
  const STATE_BLOC = {}, TAKEN = {};
  last.regions.forEach((r, i) => { STATE_BLOC[abbr[i]] = r.owner; if (r.owner !== start.regions[i].owner) TAKEN[abbr[i]] = start.regions[i].owner; });
  const top = last.standings.find((x) => x.place === 1).bloc;
  if (last.over) lines.push({ s: `S${last.season} · FINAL`, h: last.outcome ? `<b>${who(last.outcome.winner)} wins by ${last.outcome.path}.</b>` : `<b>${who(top)} wins on score.</b>` });
  const lead = last.outcome ? last.outcome.winner : top;
  const META = { seed: log.seed, season: last.season, over: last.over, outcome: last.outcome, series, wars, lead, progress: last.progress[lead] };
  return { BLOCS: blocs, STATE_BLOC, TAKEN, FRONTS: [], DISPATCHES: lines.slice(-6).reverse(), META };
}
