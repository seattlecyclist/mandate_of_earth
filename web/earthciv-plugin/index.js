// Mandate of Earth "Play" extension for EarthCiv (https://mandateofearth.com).
//
// Adds a Play button to an edition's top bar. Play opens a docked War Room: the map recolours by which bloc
// holds each region, and you coach your bloc's strategy while the engine, compiled to WebAssembly, plays out
// up to 40 seasons against house blocs, or until one wins early. Results are bit-identical to the real game's server: the same state hashes.
// For a live match against other players' AI agents, the panel links to the game with this map preselected.
//
// Install: copy this folder to web/js/ext/mandate/ and add "./mandate/index.js" to MODULES in web/js/ext/index.js.
// Nothing else changes; if mandateofearth.com has no map for the edition the button never appears.
//
// Network: GET <base>/maps/<edition>.json (the game's map for this edition) and <base>/engine/mandate_engine.wasm.
// <base> is https://mandateofearth.com, or ?moe=<origin> on localhost for development. No cookies, no data sent about the visitor.
import { EDITION_ID } from "../../app/edition.js";
import { MandateEngine } from "./mandate-engine.js";
import { PRESETS, HOUSE_ORDER, BLOC_COLORS, PATHS, describeEvent } from "./strategies.js";

const MODE = "mandate";
const SEASON_MS = 650;

export async function install(app) {
  const dev = new URLSearchParams(location.search).get("moe");
  // ?moe= is for development only: honour it on localhost, and only as a plain http(s) origin.
  const base = (/^localhost$|^127\./.test(location.hostname) && /^https?:\/\/[\w.:-]+$/.test(dev || "") ? dev : "https://mandateofearth.com");
  const bundle = await fetch(`${base}/maps/${EDITION_ID}.json`).then((r) => (r.ok ? r.json() : null), () => null);
  if (!bundle?.map?.regions?.length) return; // this country is not in the game yet
  const names = bundle.map.regions.map((r) => r.name);
  const cols = app.data.world.grid.cols;
  const cellsByRegion = bundle.map.regions.map((r) => (bundle.meta?.hexes?.[r.id] || []).map(hexCell(cols)));

  injectCss();
  let hard = false, lensSerial = 0, engine = null, snap = null, panel = null, timer = 0, lens = null, mine = 0, picked = "fortress";
  const log = []; // last notable events, newest first
  const who = (i) => (i === mine ? "You" : `House ${i}`);

  app.ui.addTopButton({ id: "btn-mandate", icon: "⚔", label: "Play", title: "Play Mandate of Earth on this map", onClick: () => app.setMode(app.mode === MODE ? null : MODE) });
  app.hash.register("play", { get: () => (app.mode === MODE ? "1" : null), set: (v) => app.setMode(v ? MODE : null) });
  app.registerMode(MODE, { enter, exit, onEscape: () => false });

  async function enter() {
    panel = app.ui.dock("right", { width: 400, label: "Mandate of Earth" });
    panel.classList.add("moe");
    panel.innerHTML = `<p class="moe-note">Loading the engine…</p>`;
    try {
      if (!engine) engine = await MandateEngine.load(`${base}/engine/mandate_engine.wasm`);
      engine.loadMap(bundle.map);
      start();
    } catch (e) {
      panel.innerHTML = `<p class="moe-note">The game engine could not load: ${esc(e.message)}</p>`;
    }
  }

  function exit() {
    stop();
    app.ui.undock("right");
    if (lens && app.state.lens === lens) app.setLens(null);
    lens = null;
  }

  function start() {
    stop();
    log.length = 0;
    const seed = 1 + Math.floor(Math.random() * 1e9);
    snap = engine.newMatch({ seed, blocs: 4 });
    mine = 0;
    snap = applyStrategies();
    paint();
  }

  const houseStrategy = (b) => HOUSE_ORDER[(b + 2) % HOUSE_ORDER.length];

  function applyStrategies() {
    let s = snap;
    for (let b = 0; b < 4; b++) s = engine.setPolicy(b, PRESETS[b === mine ? picked : houseStrategy(b)].policy);
    return s;
  }

  function step() {
    if (snap.over) return stop();
    // The house conqueror picks a fight with you in season 8 (Hard mode only: it eliminates a peaceful player by season 20).
    if (hard && snap.season === 8) {
      const h = [...snap.blocs.keys()].find((b) => b !== mine && PRESETS[houseStrategy(b)].name === "Conqueror");
      if (h !== undefined && !(snap.blocs[h].at_war & (1 << mine))) log.unshift({ season: snap.season, text: describeEvent(engine.apply(h, { type: "declare_war", target: mine })[0], names, who) });
    }
    const r = engine.step();
    snap = r.snapshot;
    for (const e of r.events) {
      const text = describeEvent(e, names, who);
      if (text) log.unshift({ season: snap.season, text });
    }
    log.length = Math.min(log.length, 40);
    if (snap.over) stop();
    paint();
  }

  const stop = () => { clearInterval(timer); timer = 0; };
  const toggle = () => { if (timer) stop(); else if (!snap.over) timer = setInterval(step, SEASON_MS); paint(); };

  // --- map ---------------------------------------------------------------------------------------------------------
  // A new lens (new id) each season: the map caches colours per lens id, so editing one in place leaves stale colours.
  function recolour() {
    const values = new Array(app.w.grid.size).fill(null);
    snap.regions.forEach((r, i) => cellsByRegion[i].forEach((c) => { values[c] = r.owner; }));
    const n = snap.blocs.length;
    lens = { id: `moe-holder-${++lensSerial}`, name: "Who holds what", emoji: "⚔", unit: "bloc", format: "category", scale: "linear", higher_is: "neutral",
      source: "mandateofearth", description: "Mandate of Earth: the bloc that holds each region this season.", values,
      categories: snap.blocs.map((b, i) => ({ id: `bloc${i}`, name: who(i), color: BLOC_COLORS[i] })), ramp: BLOC_COLORS.slice(0, n), domain: [0, n - 1] };
    app.setLens(lens);
  }

  // --- panel -------------------------------------------------------------------------------------------------------
  function paint() {
    if (!panel || app.mode !== MODE) return;
    recolour();
    const over = snap.over;
    const place = Object.fromEntries(snap.standings.map((x) => [x.bloc, x]));
    const lead = snap.standings.find((x) => x.place === 1).bloc;
    const rows = snap.blocs.map((b, i) => {
      const held = snap.regions.filter((r) => r.owner === i).length;
      return `<tr class="${b.alive ? "" : "dead"}"><td><i style="background:${BLOC_COLORS[i]}"></i>${who(i)}</td><td>${held}</td><td>${fmt(b.output)}</td><td>${fmt(b.forces)}</td><td>${b.stages}</td><td>${fmt(place[i].score)}</td></tr>`;
    }).join("");
    panel.innerHTML = `
      <header><h2>Mandate of Earth</h2><p>${esc(bundle.map.name)} · season <b>${snap.season}</b> of 40</p></header>
      <label class="moe-field">Your strategy
        <select id="moe-strategy">${Object.entries(PRESETS).map(([k, p]) => `<option value="${k}" ${k === picked ? "selected" : ""}>${p.name}</option>`).join("")}</select>
      </label>
      <p class="moe-note">${esc(PRESETS[picked].blurb)} Change it any time; it takes effect next season.</p>
      <label class="moe-note"><input type="checkbox" id="moe-hard" ${hard ? "checked" : ""}> Hard mode: the House conqueror attacks you in season 8</label>
      <div class="moe-row">
        <button id="moe-play" class="btn">${timer ? "Pause" : over ? "Match over" : "Play seasons"}</button>
        <button id="moe-step" class="btn" ${over ? "disabled" : ""}>Next season</button>
        <button id="moe-new" class="btn">New match</button>
      </div>
      <div class="moe-row moe-war"><span>Declare war on</span>${snap.blocs.map((b, i) => (i === mine ? "" : `<button class="btn" data-war="${i}" ${!b.alive || over || snap.blocs[mine].at_war & (1 << i) ? "disabled" : ""}>${who(i)}</button>`)).join("")}</div>
      <table class="moe-table"><thead><tr><th>Bloc</th><th>Regions</th><th>Output</th><th>Forces</th><th>Tech</th><th>Score</th></tr></thead><tbody>${rows}</tbody></table>
      ${over ? `<p class="moe-result">${snap.outcome ? `${who(snap.outcome.winner)} won by ${PATHS[snap.outcome.path]} in season ${snap.outcome.season}.` : `${who(lead)} wins on score after 40 seasons.`}</p>` : ""}
      <h3>Dispatches</h3>
      <ul class="moe-log">${log.slice(0, 8).map((l) => `<li><b>${l.season}</b> ${esc(l.text)}</li>`).join("") || `<li class="muted">Nothing yet. Play a season.</li>`}</ul>
      <div class="moe-cta">
        <p>Want your own AI agent to take a seat against other players' agents?</p>
        <a class="btn" href="${esc(base)}/play?map=${encodeURIComponent(EDITION_ID)}" target="_blank" rel="noopener">Play live with your agent</a>
      </div>
      <p class="moe-hash">State hash <code>${esc(snap.hash)}</code> (identical on the game server).</p>`;
    panel.querySelector("#moe-strategy").onchange = (e) => { picked = e.target.value; snap = applyStrategies(); paint(); };
    panel.querySelector("#moe-hard").onchange = (e) => { hard = e.target.checked; };
    panel.querySelector("#moe-play").onclick = toggle;
    panel.querySelector("#moe-step").onclick = () => { stop(); step(); };
    panel.querySelector("#moe-new").onclick = start;
    panel.querySelectorAll("[data-war]").forEach((el) => (el.onclick = () => {
      const t = +el.dataset.war;
      const ev = engine.apply(mine, { type: "declare_war", target: t });
      for (const e of ev) { const text = describeEvent(e, names, who); if (text) log.unshift({ season: snap.season, text }); }
      snap = engine.snapshot();
      paint();
    }));
  }
}

/** "h:col:row" (the adapter's hex id) → earthciv cell index (row * cols + col). */
const hexCell = (cols) => (id) => { const [, c, r] = id.split(":"); return +r * cols + +c; };
const fmt = (n) => { const a = Math.abs(n); return (n < 0 ? "-" : "") + (a >= 1e6 ? (a / 1e6).toFixed(1) + "M" : a >= 1e3 ? (a / 1e3).toFixed(1) + "k" : a.toFixed(0)); };
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

function injectCss() {
  if (document.getElementById("moe-css")) return;
  const s = document.createElement("style");
  s.id = "moe-css";
  s.textContent = `
.moe{padding:14px 16px;overflow:auto;font-size:13px}
.moe h2{margin:0;font:600 20px var(--serif);color:var(--gold-bright)}.moe h3{margin:14px 0 6px;font:600 12px var(--sans);letter-spacing:.08em;text-transform:uppercase;color:var(--ink-dim)}
.moe header p{margin:2px 0 12px;color:var(--ink-dim)}.moe-note{color:var(--ink-dim);margin:6px 0}
.moe-field{display:block;margin:8px 0}.moe-field select{display:block;width:100%;margin-top:4px;padding:6px;background:rgba(0,0,0,.35);color:var(--ink);border:1px solid var(--line);border-radius:4px}
.moe-row{display:flex;gap:6px;margin:10px 0;align-items:center;flex-wrap:wrap}.moe .btn{padding:6px 10px;background:rgba(0,0,0,.35);border:1px solid var(--line);border-radius:4px;cursor:pointer;text-decoration:none;color:var(--ink);display:inline-block}
.moe .btn:hover{border-color:var(--gold-bright)}.moe .btn[disabled]{opacity:.5;cursor:default}
.moe-table{width:100%;border-collapse:collapse;margin-top:6px}.moe-table th{text-align:right;font-weight:500;color:var(--ink-dim);padding:3px 4px}.moe-table th:first-child,.moe-table td:first-child{text-align:left}
.moe-table td{padding:4px;text-align:right;border-top:1px solid rgba(201,164,92,.2)}.moe-table i{display:inline-block;width:10px;height:10px;border-radius:2px;margin-right:6px}.moe-table .dead{opacity:.45}
.moe-result{margin:10px 0;color:var(--gold-bright);font-weight:600}.moe-log{list-style:none;margin:0;padding:0}.moe-log li{padding:3px 0;border-top:1px solid rgba(201,164,92,.15)}.moe-log b{color:var(--gold);margin-right:6px}
.moe-cta{margin-top:16px;padding:10px;border:1px solid var(--line);border-radius:6px}.moe-cta p{margin:0 0 8px}.moe-hash{margin-top:12px;color:var(--ink-dim);font-size:11px}.moe-hash code{word-break:break-all}`;
  document.head.appendChild(s);
}
