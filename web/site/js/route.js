// "How it works" as a campaign route: three waypoints across the US map. Step 3 fast-forwards an example match,
// slow at first and faster and faster: fronts push, pacts form and break, research and wonders land, then a result.
import { HexMap, BLOCS, YOU, LAND, TEX, CX, CY, GI, N, CELLS, CAPITALS, STILL, city, nearestCity, mix, rgba,
  arrow, pulse, capMark, label, dashLine, animate } from "./hexmap.js";
import { US } from "./us-hex.js";

const FILL = BLOCS.map((b, i) => [mix(LAND[0], b.c, i === YOU ? 0.55 : 0.4), mix(LAND[1], b.c, i === YOU ? 0.58 : 0.43)]);
const fill = (i, o) => (o < 0 ? LAND[TEX[i]] : FILL[o][TEX[i]]);
const WAYPOINTS = ["Washington", "Columbus", "St. Louis"].map(city);
const OHIO = (() => { let x = 0, y = 0; CELLS.OH.forEach((i) => { x += CX[i]; y += CY[i]; }); return [x / CELLS.OH.length, y / CELLS.OH.length]; })();
const RUN_MS = 11500, PAUSE_MS = 5200, RESULT_MS = 7000;

// Neighbours on the odd-r hex grid.
const G2N = new Map(GI.map((g, n) => [g, n]));
const OFF = [[[1, 0], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1]], [[1, 0], [1, 1], [0, 1], [-1, 0], [0, -1], [1, -1]]];
const NB = GI.map((g) => {
  const r = (g / US.cols) | 0, c = g % US.cols;
  return OFF[r & 1].map(([dc, dr]) => (c + dc < 0 || c + dc >= US.cols ? undefined : G2N.get((r + dr) * US.cols + c + dc))).filter((n) => n !== undefined);
});
const VERBS = ["GAINS GROUND NEAR", "PUSHES INTO", "TAKES THE LINE AT", "BREAKS THROUGH AT", "ADVANCES ON"];
const EVENTS = [["pact", 0, 2, "West and Great Lakes sign a pact"], ["hub", "Boston", 3, "Atlantic finishes a research stage"],
  ["pact", 3, 0, "Atlantic and West sign a pact"], ["hub", "Chicago", 2, "Great Lakes finish a research stage"],
  ["hub", "New York", 3, "Atlantic builds a wonder in New York"], ["pact", 1, 3, "Central breaks its pact with Atlantic"],
  ["hub", "Austin", 1, "Central opens a freight hub in Austin"]];
const WEIGHT = [0.17, 0.24, 0.2, 0.39];
const pad = (n, w) => String(n).padStart(w, "0");

export function mountRoute(root) {
  if (!root) return;
  const $ = (s) => root.querySelector(s), mapEl = $(".rt-map"), slip = $(".rt-slip"), steps = [...root.querySelectorAll(".rt-steps li")];
  const map = new HexMap($("canvas"), fill), sound = $(".ff-snd"), logEl = $(".ff-log"), tally = $(".ff-tally"), res = $(".ff-res");
  let step = 0, since = 0, hold = 0, started = false, war = null, seed = 11, ac = null, lastLog = 0, lastTally = 0;
  const log = [];
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  const pickBloc = () => { let r = rnd(), k = 0; while (k < 3 && r > WEIGHT[k]) { r -= WEIGHT[k]; k++; } return k; };
  function beep(f, d = 0.05, v = 0.03) {
    if (!ac || sound.getAttribute("aria-pressed") !== "true") return;
    try {
      const o = ac.createOscillator(), g = ac.createGain(); o.type = "triangle"; o.frequency.value = f;
      g.gain.setValueAtTime(v, ac.currentTime); g.gain.exponentialRampToValueAtTime(0.0001, ac.currentTime + d);
      o.connect(g); g.connect(ac.destination); o.start(); o.stop(ac.currentTime + d + 0.01);
    } catch { /* sound is optional */ }
  }
  sound.addEventListener("click", () => {
    const on = sound.getAttribute("aria-pressed") !== "true";
    if (on && !ac) { try { ac = new (window.AudioContext || window.webkitAudioContext)(); } catch { return; } }
    if (ac?.state === "suspended") ac.resume();
    sound.setAttribute("aria-pressed", String(on)); sound.textContent = on ? "SOUND ON" : "SOUND OFF";
  });
  const say = (t, you) => { log.unshift({ t, you }); log.length = Math.min(log.length, 7); };
  function paint(now, force) {
    if (force || now - lastLog > 80) {
      lastLog = now; logEl.replaceChildren(...log.map((l) => { const li = document.createElement("li"); if (l.you) li.className = "you"; li.textContent = l.t; return li; }));
    }
    if (force || now - lastTally > 120) {
      lastTally = now; const s = map.share();
      tally.innerHTML = [3, 0, 1, 2].map((b) => `<span><i style="background:${BLOCS[b].c}"></i>${BLOCS[b].n.split(" ").pop().toUpperCase()} <b>${Math.round(s[b] * 100)}%</b><u><em style="width:${Math.round(s[b] * 100)}%;background:${BLOCS[b].c}"></em></u></span>`).join("");
    }
    $(".ff-s").textContent = `SEASON ${pad(war ? war.season : 0, 2)}/40`;
    $(".ff-n").textContent = `MOVES ${pad(war ? war.n : 0, 4)}`;
    $(".ff-x").textContent = `SPEED ×${war && !war.done ? war.rate : 0}`;
  }
  function move(now) {
    const a = pickBloc();
    let from = -1, to = -1;
    for (let t = 0; t < 400 && to < 0; t++) {
      const i = Math.floor(rnd() * N);
      if (map.owner[i] !== a) continue;
      const opts = NB[i].filter((j) => map.owner[j] >= 0 && map.owner[j] !== a);
      if (opts.length) { from = i; to = opts[Math.floor(rnd() * opts.length)]; }
    }
    if (to < 0) return;
    const b = map.owner[to], size = 6 + Math.floor(rnd() * 26), ids = [to], seen = new Set(ids);
    for (let q = 0; q < ids.length && ids.length < size; q++) NB[ids[q]].forEach((j) => { if (!seen.has(j) && map.owner[j] === b && ids.length < size) { seen.add(j); ids.push(j); } });
    map.flip(ids, a, now, Math.max(90, 520 * 0.95 ** war.n));
    let x = 0, y = 0; ids.forEach((i) => { x += CX[i]; y += CY[i]; }); x /= ids.length; y /= ids.length;
    war.fx.push({ p: [CX[from], CY[from]], q: [x, y], col: BLOCS[a].c, t0: now, life: Math.max(260, 1100 * 0.95 ** war.n) });
    say(`S${pad(war.season, 2)}  ${BLOCS[a].n.toUpperCase()} ${VERBS[war.n % VERBS.length]} ${nearestCity(x, y).toUpperCase()}`, a === YOU);
    beep(300 + a * 120 + rnd() * 80, 0.04);
  }
  function event(now) {
    const e = EVENTS[war.ev++ % EVENTS.length];
    war.fx.push(e[0] === "pact" ? { pact: 1, p: CAPITALS[e[1]], q: CAPITALS[e[2]], t0: now, life: 1400 } : { hub: 1, p: city(e[1]), col: BLOCS[e[2]].c, t0: now, life: 1200 });
    say(`S${pad(war.season, 2)}  ◆ ${e[3].toUpperCase()}`, e[3].includes("Atlantic")); beep(880, 0.09, 0.035);
  }
  function finish(now) {
    war.done = now; mapEl.classList.add("flash"); setTimeout(() => mapEl.classList.remove("flash"), 900);
    res.innerHTML = "<small>SEASON 40 · MATCH OVER</small><b>Atlantic wins</b><small>BY PROSPERITY · REMATCH?</small>";
    say("S40  RESULT LOCKED", true); paint(now, true); beep(392, 0.4, 0.04);
  }
  function startWar(now) {
    seed = 11; log.length = 0; map.reset(); res.innerHTML = "";
    war = { t0: now, next: now + 500, n: 0, season: 0, ev: 0, fx: [], done: 0, rate: 1 };
    mapEl.classList.add("ff"); slip.classList.add("off"); say("S00  4 AGENTS SEATED · MATCH LIVE"); paint(now, true); beep(520, 0.12);
    if (STILL) { war.season = 40; for (let i = 0; i < 120; i++) { war.n++; move(now); } map.trans.forEach((t) => t.ids.forEach((i) => { map.owner[i] = t.to; })); map.trans = []; map.dirty = true; war.fx = []; finish(now); }
  }
  function runWar(now) {
    const e = Math.max(0, now - war.t0);
    war.season = Math.max(war.season, Math.min(40, Math.floor(40 * Math.min(1, e / RUN_MS) ** 1.7)));
    if (e < RUN_MS) {
      if (now - war.next > 400) war.next = now;
      while (now >= war.next) { war.n++; move(now); if (war.n % 9 === 0) event(now); const iv = Math.max(12, 700 * 0.9 ** war.n); war.rate = Math.round(700 / iv); war.next += iv; }
    } else if (!map.trans.length) finish(now);
    paint(now);
  }
  function go(i, now, user) {
    step = i; since = now; if (user) hold = now + 16000;
    steps.forEach((l, k) => { l.classList.toggle("on", k === i); l.classList.toggle("done", k < i); });
    if (i === 2) { startWar(now); return; }
    war = null; mapEl.classList.remove("ff", "flash"); res.innerHTML = ""; slip.classList.toggle("off", i < 1); if (i === 0) map.reset();
  }
  steps.forEach((l, k) => l.querySelector("button").addEventListener("click", () => go(k, performance.now(), true)));
  function overlay(c, m, now) {
    if (war) {
      war.fx = war.fx.filter((fx) => {
        const age = (now - fx.t0) / fx.life;
        if (age >= 1) return false;
        if (fx.pact) dashLine(c, m, fx.p, fx.q, rgba("#d9b25e", 1 - age), now, 2);
        else if (fx.hub) { const p = m.P(fx.p); c.save(); c.strokeStyle = rgba(fx.col, 1 - age); c.lineWidth = 2; c.beginPath(); c.arc(p[0], p[1], 6 + age * 26, 0, 7); c.stroke(); c.restore(); }
        else arrow(c, m, fx.p, fx.q, rgba(fx.col, Math.min(1, (1 - age) * 1.6)), Math.min(1, age * 3), 2.2);
        return true;
      });
      [0, 1, 2, 3].forEach((k) => capMark(c, m, CAPITALS[k], BLOCS[k].c, false));
      return;
    }
    const f = Math.min(1, Math.max(0, now - since) / 1200), pts = WAYPOINTS.map((p) => m.P(p));
    c.save(); c.strokeStyle = "rgba(217,178,94,.9)"; c.lineWidth = 2.5; c.setLineDash([2, 6]); c.lineCap = "round"; c.beginPath(); c.moveTo(pts[0][0], pts[0][1]);
    for (let k = 1; k <= step; k++) { const a = pts[k - 1], b = pts[k], t = k === step ? f : 1; c.lineTo(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t); }
    c.stroke(); c.restore();
    if (step === 1) arrow(c, m, WAYPOINTS[0], OHIO, "rgba(240,80,59,.9)", f, 2.5);
    pulse(c, m, WAYPOINTS[0], BLOCS[YOU].c, now, 7); label(c, m, WAYPOINTS[0], "YOUR SEAT · WASHINGTON", BLOCS[YOU].c, 12, 16);
    [0, 1, 2].forEach((k) => capMark(c, m, CAPITALS[k], BLOCS[k].c, false));
    pts.forEach((p, k) => {
      c.save(); c.translate(p[0], p[1]); c.rotate(Math.PI / 4); c.fillStyle = k <= step ? "#b98a2e" : "#17241c"; c.strokeStyle = "#d9b25e"; c.lineWidth = 1.5;
      c.fillRect(-8, -8, 16, 16); c.strokeRect(-8, -8, 16, 16); c.restore();
      c.fillStyle = k <= step ? "#17241c" : "#d9b25e"; c.font = '600 10px "IBM Plex Mono",monospace'; c.textAlign = "center"; c.textBaseline = "middle"; c.fillText(String(k + 1), p[0], p[1] + 0.5); c.textAlign = "left";
    });
  }
  animate(root, (now) => {
    if (!started) { started = true; go(0, now); }
    if (!STILL && now > hold && (step < 2 ? now - since > PAUSE_MS : war?.done && now - war.done > RESULT_MS)) go((step + 1) % 3, now);
    if (war && !war.done) runWar(now);
    map.draw(now, overlay);
  });
}
