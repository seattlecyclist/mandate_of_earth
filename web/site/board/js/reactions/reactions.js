// Map Reactions: what the map does when something happens in a season. Mike's picks from the Map Reactions board
// (https://claude.ai/artifact/VTBVwFg4zafdekfkD8iBWi), all drawn on canvas so the site board and the in-Claude view share it.
//
//   const r = createReactions({ geo, capital, reducedMotion, fonts, onCommit, request })
//     geo      see geo.js            capital  (seat) → its capital region id (from state.blocs), or null
//     fonts    { display, mono, sans } family names or loaded FontFace objects (optional)
//     onCommit ()  a held region was released: rebuild the bloc layer       request ()  ask the host for a frame
//   r.pushAll(reactions)   one poll's worth, from deriveReactions; queued as a beat, biggest first
//   r.replay(reaction)     play one now (a tapped dispatch)
//   r.held()               Map(region → seat it showed before): keep drawing those until the reaction releases them
//   r.focus()              { x, y, zoom } for the director camera while a beat plays (zoom × the whole-country scale), else null
//   r.shake(now)           [dx, dy] css px to offset the whole map by
//   r.draw(ctx, now, { matrix: [a, b, c, d, e, f] world → css px, pixelRatio, width, height })   after the static map
//   r.busy(), r.clear()
// Reactions are { kind, season, seat, other, region, ... } (see derive.js). Untrusted text (statements) is only drawn as text.

const ease = (t) => 1 - Math.pow(1 - t, 3);
const inout = (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);
const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
const fadeOut = (p, k = 0.15) => (p > 1 - k ? (1 - p) / k : 1);
const BRASS = "#d9b25e", INK = "#1a1410", CREAM = "#fff1d0";
const people = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? Math.round(n / 1e3) + "K" : String(Math.round(n || 0)));
const short = (name) => String(name ?? "").replace(/,\s*[A-Z]{2}$/, "");
const OFFER = { peace: "Peace", ceasefire: "Ceasefire", border_truce: "Border truce", fund_coalition: "Fund coalition", alliance: "Alliance",
  corridor_pact: "Corridor pact", aid_transfer: "Aid", tribute: "Tribute" };
const PATH = { dominion: "Dominion", ascendancy: "Ascendancy", renown: "Renown", prosperity: "Prosperity", concord: "Concord", score: "score" };
const HAZ = { storm: "Storm", flood: "Flood", quake: "Earthquake", fire: "Wildfire", drought: "Drought" };

export function createReactions({ geo, capital = () => null, reducedMotion = false, fonts = {}, onCommit = () => {}, request = () => {} }) {
  const fam = (f, d) => (f && typeof f === "object" ? `"${f.family}"` : f ? `"${String(f).replace(/"/g, "")}"` : "") + (f ? "," : "") + d;
  const F = { display: fam(fonts.display, '"Barlow Condensed","Arial Narrow",sans-serif'), mono: fam(fonts.mono, '"IBM Plex Mono",ui-monospace,monospace'), sans: fam(fonts.sans, '"IBM Plex Sans",system-ui,sans-serif') };
  let FX = [], queue = [], beat = null, shakeUntil = 0, shakeAmp = 0, focusNow = null, idleSince = 0, gen = 0;
  const holds = new Map(); // region → { seat (shown before), until (ms) }
  const now0 = () => performance.now();
  const add = (f) => { f.t0 = now0() + (f.delay || 0); f.gen = gen; FX.push(f); request(); return f; };
  const at = (ms, fn) => add({ delay: ms, dur: 1, end: fn });
  const shake = (ms, amp) => { if (!reducedMotion) { shakeUntil = now0() + ms; shakeAmp = amp; request(); } };
  const cap = (s) => capital(s) ?? geo.biggest(s, 1)[0] ?? null;
  const capPt = (s) => { const c = cap(s); return c ? geo.centroid(c) : null; };
  const col = (s) => geo.color(s);
  const name = (s) => short(geo.seatName(s));

  // ---------------- holds: the old owner shows until the reaction takes the region ----------------
  function hold(region, seat, ms) { holds.set(region, { seat, until: now0() + ms }); }
  function release(region) { if (holds.delete(region)) onCommit(); }

  // ---------------- screen text: lower third, stamp, card ----------------
  function textBox(c, x, y, w, lines) { c.fillStyle = "rgba(14,22,18,.94)"; c.fillRect(x, y, w, lines); }
  let lt = null; // one lower third at a time: a newer one replaces the last
  function lowerThird(kicker, title, sub, color = BRASS, { delay = 0, dur = 4200, quote = false } = {}) {
    const f = add({ delay, dur, layer: "screen", screen(c, p, v) {
      if (lt !== f) { if (lt && lt.t0 < f.t0) lt.fired = true; lt = f; }
      const a = Math.min(clamp(p * 10), fadeOut(p, 0.1)), w = Math.min(460, v.width - 80), x = 16, y = 52 + 8 * (1 - ease(clamp(p * 6)));
      c.globalAlpha = a; textBox(c, x, y, w, 96); c.fillStyle = color; c.fillRect(x, y, 4, 96);
      c.textBaseline = "alphabetic"; c.textAlign = "left";
      c.font = `600 10.5px ${F.mono}`; c.fillStyle = color; c.fillText(kicker.toUpperCase(), x + 16, y + 22, w - 28);
      c.font = `700 26px ${F.display}`; c.fillStyle = "#f1ece0"; c.fillText(title, x + 16, y + 52, w - 28);
      c.font = `${quote ? "italic " : ""}400 13px ${F.sans}`; c.fillStyle = "#c9d3c4"; wrap(c, sub, x + 16, y + 74, w - 28, 16, 2);
    } });
  }
  function stamp(kicker, big, sub, color, { delay = 0, dur = 2800 } = {}) {
    at(delay, () => shake(220, 5));
    add({ delay, dur, layer: "screen", screen(c, p, v) {
      const k = p < 0.12 ? 1.6 - 0.6 * ease(p / 0.12) : 1, a = Math.min(clamp(p * 8), fadeOut(p, 0.15));
      c.save(); c.globalAlpha = a; c.translate(v.width / 2, v.height * 0.42); c.rotate(-0.06); c.scale(k, k);
      c.font = `800 44px ${F.display}`; const tw = Math.max(c.measureText(big.toUpperCase()).width, 240) + 56;
      c.fillStyle = "rgba(14,10,8,.86)"; c.fillRect(-tw / 2, -58, tw, 112); c.strokeStyle = color; c.lineWidth = 4; c.strokeRect(-tw / 2, -58, tw, 112); c.lineWidth = 1; c.strokeRect(-tw / 2 + 7, -51, tw - 14, 98);
      c.textAlign = "center"; c.fillStyle = color; c.font = `600 11px ${F.mono}`; c.fillText(kicker.toUpperCase(), 0, -30);
      c.font = `800 44px ${F.display}`; c.fillText(big.toUpperCase(), 0, 14); c.font = `600 11px ${F.mono}`; c.fillStyle = "#f1ece0"; c.fillText(sub.toUpperCase(), 0, 38);
      c.restore();
    } });
  }
  // A card pinned to a world point. text(p) gives the body so far (typewriter); result appears at resolveAt.
  function card(pt, kicker, text, color, { delay = 0, dur = 4000, result = null, resultColor = BRASS, resolveAt = 0.45 } = {}) {
    add({ delay, dur, layer: "screen", screen(c, p, v) {
      const [sx, sy] = v.toScreen(pt[0], pt[1]), w = Math.min(280, v.width - 24), a = Math.min(clamp(p * 8), fadeOut(p, 0.12));
      const x = clamp(sx - w / 2, 12, v.width - w - 12), y = clamp(sy - 128, 12, v.height - 140);
      c.globalAlpha = a; c.fillStyle = "#e9e1c8"; c.fillRect(x, y, w, 96); c.strokeStyle = INK; c.lineWidth = 1.5; c.strokeRect(x, y, w, 96);
      c.fillStyle = color; c.fillRect(x, y, w, 4); c.beginPath(); c.arc(x + w / 2, y + 4, 5, 0, 7); c.fillStyle = "#6e1f14"; c.fill(); // pin
      c.beginPath(); c.moveTo(x + w / 2, y + 96); c.lineTo(sx, sy); c.strokeStyle = "rgba(233,225,200,.6)"; c.setLineDash([3, 4]); c.stroke(); c.setLineDash([]);
      c.textAlign = "left"; c.textBaseline = "alphabetic"; c.font = `600 10px ${F.mono}`; c.fillStyle = "#6e1f14"; c.fillText(kicker.toUpperCase(), x + 12, y + 22, w - 24);
      c.font = `500 14px ${F.sans}`; c.fillStyle = "#14233a"; wrap(c, text(p), x + 12, y + 44, w - 24, 18, 3);
      if (result && p > resolveAt) { const q = clamp((p - resolveAt) / 0.08), k = 1.8 - 0.8 * ease(q);
        c.save(); c.translate(x + w - 62, y + 74); c.rotate(-0.16); c.scale(k, k); c.globalAlpha = a * q; c.font = `800 22px ${F.display}`; c.textAlign = "center";
        c.lineWidth = 2.5; c.strokeStyle = resultColor; c.strokeRect(-56, -20, 112, 28); c.fillStyle = resultColor; c.fillText(result.toUpperCase(), 0, 2); c.restore(); }
    } });
  }
  function wrap(c, text, x, y, w, lh, max) {
    const words = String(text ?? "").split(/\s+/); let line = "", n = 0;
    for (const wd of words) { const t = line ? line + " " + wd : wd; if (c.measureText(t).width > w && line) { c.fillText(n === max - 1 ? line + "…" : line, x, y + n * lh); if (++n >= max) return; line = wd; } else line = t; }
    if (line) c.fillText(line, x, y + n * lh);
  }
  function floater(text, pt, color, { delay = 0, dur = 2400, size = 20 } = {}) {
    add({ delay, dur, layer: "screen", screen(c, p, v) { const [sx, sy] = v.toScreen(pt[0], pt[1]), y = sy - 18 - 34 * ease(p);
      c.globalAlpha = Math.min(clamp(p * 6), fadeOut(p, 0.25)); c.font = `800 ${size}px ${F.display}`; c.textAlign = "center"; c.lineJoin = "round";
      c.lineWidth = 5; c.strokeStyle = "rgba(8,12,10,.9)"; c.strokeText(text, sx, y); c.fillStyle = color; c.fillText(text, sx, y); } });
  }

  // ---------------- world primitives ----------------
  function flood(region, color, from, { delay = 0, dur = 1400 } = {}) {
    const cs = geo.cells(region).map((i) => [i, Math.hypot(geo.cellX(i) - from[0], geo.cellY(i) - from[1])]).sort((a, b) => a[1] - b[1]);
    if (!cs.length) return; const md = cs[cs.length - 1][1] || 1, band = md * 0.14 + geo.R;
    add({ delay, dur, world(c, p) { const r = ease(p) * (md + band);
      c.fillStyle = color; c.globalAlpha = 0.62; c.beginPath(); for (const [i, d] of cs) if (d <= r - band) geo.hex(c, i); c.fill();
      c.globalAlpha = 0.92; c.fillStyle = CREAM; c.beginPath(); for (const [i, d] of cs) if (d > r - band && d <= r) geo.hex(c, i, 0.9); c.fill(); },
      end() { release(region); settle(region, color); } });
  }
  function settle(region, color) { const p = geo.regionPath(region); add({ dur: 700, world(c, q) { c.globalAlpha = 0.34 * (1 - q); c.fillStyle = color; c.fill(p); } }); }
  function ring(pt, color, { delay = 0, dur = 1000, r0 = 6, r1 = 80, width = 3, count = 1, gap = 260 } = {}) {
    for (let k = 0; k < count; k++) add({ delay: delay + k * gap, dur, world(c, p, s) { c.beginPath(); c.arc(pt[0], pt[1], (r0 + (r1 - r0) * ease(p)) / s, 0, 7); c.strokeStyle = color; c.globalAlpha = 1 - p; c.lineWidth = width / s; c.stroke(); } });
  }
  function curve(a, b, lift) { const mx = (a[0] + b[0]) / 2 + (b[1] - a[1]) * lift, my = (a[1] + b[1]) / 2 - (b[0] - a[0]) * lift; return (t) => [(1 - t) * (1 - t) * a[0] + 2 * (1 - t) * t * mx + t * t * b[0], (1 - t) * (1 - t) * a[1] + 2 * (1 - t) * t * my + t * t * b[1]]; }
  function arc(a, b, color, { delay = 0, dur = 1000, lift = 0.22, width = 5, head = false, hold: hl = 0, dashed = false } = {}) {
    const f = curve(a, b, lift);
    add({ delay, dur: dur + hl, world(c, p, s) { const t = clamp((p * (dur + hl)) / dur), N = 40, end = Math.max(1, Math.round(ease(t) * N)), pts = [];
      for (let k = 0; k <= end; k++) pts.push(f(k / N));
      c.globalAlpha = fadeOut(p); c.lineCap = "round"; c.lineJoin = "round";
      const path = () => { c.beginPath(); pts.forEach((q, k) => c[k ? "lineTo" : "moveTo"](q[0], q[1])); };
      path(); c.strokeStyle = "rgba(10,8,6,.8)"; c.lineWidth = (width + 4) / s; c.stroke();
      path(); c.strokeStyle = color; c.lineWidth = width / s; if (dashed) c.setLineDash([10 / s, 8 / s]); c.stroke(); c.setLineDash([]);
      if (head) { const q = pts[pts.length - 1], q0 = pts[Math.max(0, pts.length - 3)], an = Math.atan2(q[1] - q0[1], q[0] - q0[0]), h = 18 / s;
        c.beginPath(); c.moveTo(q[0] + Math.cos(an) * h * 0.4, q[1] + Math.sin(an) * h * 0.4); c.lineTo(q[0] - Math.cos(an - 0.45) * h, q[1] - Math.sin(an - 0.45) * h); c.lineTo(q[0] - Math.cos(an + 0.45) * h, q[1] - Math.sin(an + 0.45) * h); c.closePath();
        c.fillStyle = color; c.fill(); c.strokeStyle = "rgba(10,8,6,.85)"; c.lineWidth = 1.5 / s; c.stroke(); } } });
    return f;
  }
  function traveller(a, b, paint, { delay = 0, dur = 1400, lift = 0.22, back = false } = {}) {
    const f = curve(a, b, lift);
    add({ delay, dur, layer: "screen", screen(c, p, v) { const t = back ? 1 - inout(p) : inout(p), [x, y] = f(t), [sx, sy] = v.toScreen(x, y); paint(c, sx, sy, p); } });
  }
  const segPath = (c, segs) => { c.beginPath(); for (const g of segs) { c.moveTo(g[0], g[1]); c.lineTo(g[2], g[3]); } };
  const segMid = (segs) => { let x = 0, y = 0; segs.forEach((g) => { x += g[0] + g[2]; y += g[1] + g[3]; }); return [x / (2 * segs.length), y / (2 * segs.length)]; };
  function fire(segs, { delay = 0, dur = 3400 } = {}) {
    const embers = Array.from({ length: 70 }, () => ({ g: segs[(Math.random() * segs.length) | 0], o: Math.random(), v: 0.4 + Math.random() * 0.8 }));
    add({ delay, dur, world(c, p, s, now) { const fade = Math.min(fadeOut(p), clamp(p * 6)); c.globalAlpha = fade; c.lineCap = "round";
      segPath(c, segs); c.strokeStyle = "rgba(60,8,4,.8)"; c.lineWidth = 12 / s; c.stroke();
      c.strokeStyle = "#f0503b"; c.lineWidth = (6 + 2 * Math.sin(now / 70)) / s; c.stroke();
      c.strokeStyle = "#ffd27a"; c.lineWidth = 2 / s; c.setLineDash([5 / s, 9 / s]); c.lineDashOffset = -now / 30 / s; c.stroke(); c.setLineDash([]);
      for (const e of embers) { const q = ((now / 1000) * e.v + e.o) % 1, x = (e.g[0] + e.g[2]) / 2, y = (e.g[1] + e.g[3]) / 2 - (q * 34) / s;
        c.globalAlpha = fade * (1 - q); c.fillStyle = q < 0.5 ? "#ffd27a" : "#f0503b"; c.beginPath(); c.arc(x + (Math.sin(q * 9 + e.o * 7) * 4) / s, y, (2.4 * (1 - q) + 0.6) / s, 0, 7); c.fill(); } } });
  }
  function stitch(segs, color, { delay = 0, dur = 2800 } = {}) {
    const sorted = [...segs].sort((u, w) => u[1] + u[3] - (w[1] + w[3]));
    add({ delay, dur, world(c, p, s) { c.globalAlpha = fadeOut(p); c.lineCap = "round"; const m = Math.floor(sorted.length * clamp(p / 0.6));
      segPath(c, sorted.slice(0, m)); c.strokeStyle = "rgba(10,8,6,.8)"; c.lineWidth = 9 / s; c.stroke(); c.strokeStyle = color; c.lineWidth = 5 / s; c.stroke();
      c.strokeStyle = "#fff6dc"; c.lineWidth = 1.6 / s; c.setLineDash([3 / s, 6 / s]); c.stroke(); c.setLineDash([]); } });
  }
  function tint(seat, color, { delay = 0, dur = 1800, alpha = 0.45, pulses = 2 } = {}) {
    add({ delay, dur, world(c, p) { c.globalAlpha = alpha * Math.abs(Math.sin(p * pulses * Math.PI)); c.fillStyle = color; c.fill(geo.seatPath(seat)); } });
  }
  // Grey out (and darken) everything except `keep` (a Path2D), or only `only`.
  function desat({ keep = null, only = null, delay = 0, dur = 2600, dark = 0.35 } = {}) {
    add({ delay, dur, world(c, p) { const a = p < 0.15 ? p / 0.15 : fadeOut(p); const [x0, y0, x1, y1] = geo.bounds, path = new Path2D();
      if (!only) path.rect(x0 - 2000, y0 - 2000, x1 - x0 + 4000, y1 - y0 + 4000); if (keep) path.addPath(keep); if (only) path.addPath(only);
      c.globalCompositeOperation = "saturation"; c.globalAlpha = a; c.fillStyle = "#808080"; c.fill(path, "evenodd");
      c.globalCompositeOperation = "source-over"; c.globalAlpha = a * dark; c.fillStyle = "#0b1410"; c.fill(path, "evenodd"); } });
  }
  function particles(srcs, dst, color, { delay = 0, dur = 2600, per = 5, size = 3, lift = 0.18 } = {}) {
    const ps = []; srcs.forEach((s0) => { for (let k = 0; k < per; k++) ps.push({ f: curve(s0, dst, lift * (Math.random() < 0.5 ? 1 : -1)), o: Math.random() * 0.6 }); });
    add({ delay, dur, world(c, p, s) { c.fillStyle = color; for (const q of ps) { const t = clamp((p - q.o) / 0.4); if (t <= 0 || t >= 1) continue; const [x, y] = q.f(inout(t)); c.globalAlpha = Math.sin(t * Math.PI); c.beginPath(); c.arc(x, y, size / s, 0, 7); c.fill(); } } });
  }
  function crown(c, x, y, k = 1) { c.save(); c.translate(x, y); c.scale(k, k); c.beginPath(); c.moveTo(-14, 6); c.lineTo(-16, -10); c.lineTo(-7, -2); c.lineTo(0, -14); c.lineTo(7, -2); c.lineTo(16, -10); c.lineTo(14, 6); c.closePath(); c.fillStyle = BRASS; c.fill(); c.strokeStyle = INK; c.lineWidth = 1.6; c.stroke(); c.fillStyle = INK; c.fillRect(-14, 6, 28, 4); c.restore(); }
  function cracks(origin, clip, { delay = 0, dur = 1400, count = 9 } = {}) {
    const lines = Array.from({ length: count }, (_, k) => { const an = (k / count) * Math.PI * 2 + Math.random() * 0.5, L = 180 + Math.random() * 260, pts = [[0, 0]];
      for (let j = 1; j <= 7; j++) { const r = (L * j) / 7, a2 = an + (Math.random() - 0.5) * 0.5; pts.push([Math.cos(a2) * r, Math.sin(a2) * r]); } return pts; });
    add({ delay, dur, world(c, p, s) { c.save(); if (clip) c.clip(clip); c.globalAlpha = fadeOut(p, 0.2); c.lineJoin = "miter";
      for (const pts of lines) { const m = Math.max(1, Math.round(ease(clamp(p / 0.5)) * (pts.length - 1))); c.beginPath(); for (let k = 0; k <= m; k++) c[k ? "lineTo" : "moveTo"](origin[0] + pts[k][0] * geo.R / 40, origin[1] + pts[k][1] * geo.R / 40);
        c.strokeStyle = "rgba(255,245,225,.95)"; c.lineWidth = 3 / s; c.stroke(); c.strokeStyle = "rgba(10,6,4,.9)"; c.lineWidth = 1.2 / s; c.stroke(); } c.restore(); } });
  }

  // ---------------- the fifteen reactions ----------------
  // Each returns { focus: [x, y, zoom] | null, dur } and schedules its effects from `D` ms. `lite` = a supporting event in a
  // busy beat: no lower third, shorter.
  const R = {
    capture(e, D, lite) { // Strike: arrow from the region it attacked from, impact, flood outward from the target
      const to = geo.centroid(e.region), via = e.via ? geo.centroid(e.via) : null, color = col(e.seat), pop = geo.population(e.region);
      hold(e.region, e.other, 30000);
      if (via && !e.ceded) { arc(via, to, color, { delay: D, dur: 700, width: lite ? 5 : 8, head: true, hold: 700, lift: 0.12 }); ring(to, CREAM, { delay: D + 700, r1: lite ? 70 : 120, width: 5 }); if (!lite) at(D + 700, () => shake(320, 8)); }
      flood(e.region, color, via && !e.ceded ? to : capPt(e.seat) ?? to, { delay: D + (via ? 750 : 0), dur: lite ? 700 : 900 });
      if (!lite) {
        floater(`+ ${short(geo.regionName(e.region)).toUpperCase()}`, to, "#ffd9cf", { delay: D + 1000 });
        lowerThird(`S${e.season} · ${name(e.seat)}${e.ceded ? " · treaty" : via ? " strikes" : ""}`, `${name(e.seat)} takes ${geo.regionName(e.region)}`, `${people(pop)} people${e.other ? ` change hands from ${name(e.other)}` : " join"}.`, color, { delay: D + 900 });
      }
      return { focus: [...to, 2.6], dur: lite ? 1600 : 3600 };
    },
    season(e, D) { // What changed glows: everything else dims while the changed regions flood in
      const keep = new Path2D(); e.changed.forEach((c) => keep.addPath(geo.regionPath(c.region)));
      add({ delay: D, dur: 3600, world(c, p) { const a = p < 0.1 ? p / 0.1 : fadeOut(p); const [x0, y0, x1, y1] = geo.bounds, pp = new Path2D(); pp.rect(x0 - 2000, y0 - 2000, x1 - x0 + 4000, y1 - y0 + 4000); pp.addPath(keep); c.globalAlpha = 0.55 * a; c.fillStyle = "#06100b"; c.fill(pp, "evenodd"); } });
      e.changed.slice(0, 8).forEach((c, k) => { const pt = geo.centroid(c.region); ring(pt, col(c.seat), { delay: D + 600 + k * 150, count: 2 }); if (k < 4) floater(`${short(geo.regionName(c.region)).toUpperCase()} → ${name(c.seat).toUpperCase()}`, pt, col(c.seat), { delay: D + 700 + k * 200, size: 16 }); });
      const total = e.changed.reduce((a, c) => a + geo.population(c.region), 0);
      lowerThird(`Season ${e.season}`, `${e.changed.length} regions changed hands`, `${people(total)} people. Everything else holds; the map dims what stayed the same.`, BRASS, { delay: D + 300 });
      const xs = e.changed.map((c) => geo.centroid(c.region)), cx = xs.reduce((a, q) => a + q[0], 0) / xs.length, cy = xs.reduce((a, q) => a + q[1], 0) / xs.length;
      const spread = Math.max(...xs.map((q) => Math.hypot(q[0] - cx, q[1] - cy)), 1);
      return { focus: [cx, cy, clamp((geo.bounds[2] * 0.22) / spread, 1, 2.4)], dur: 3800 };
    },
    capital(e, D) { // Stamp: the capital floods, CAPITAL FALLS, the loser goes grey
      const pt = geo.centroid(e.region); hold(e.region, e.other, 30000);
      flood(e.region, col(e.seat), capPt(e.seat) ?? pt, { delay: D, dur: 1300 });
      stamp(`${name(e.other)} capital`, `${short(geo.regionName(e.region))} has fallen`, `${people(geo.population(e.region))} people · season ${e.season}`, col(e.seat), { delay: D + 1100 });
      desat({ only: geo.seatPath(e.other), delay: D + 1500, dur: 2400, dark: 0.5 });
      return { focus: [...pt, 3], dur: 4200 };
    },
    eliminated(e, D) { // Ash: the bloc goes grey and dark, then stamped out
      const pt = geo.centroid(e.last ?? cap(e.seat) ?? geo.regionsOf(e.seat)[0]);
      desat({ only: geo.seatPath(e.seat), delay: D, dur: 2600, dark: 0.65 });
      stamp(`Season ${e.season}`, `${name(e.seat)} is out`, e.last ? `Last region: ${geo.regionName(e.last)}` : "No land left", col(e.seat), { delay: D + 900, dur: 2200 });
      return { focus: [...pt, 2], dur: 3400 };
    },
    war(e, D) { // The shared border ignites
      const segs = geo.border(e.seat, e.other), a = capPt(e.seat), b = capPt(e.other);
      let mid;
      if (segs.length) { fire(segs, { delay: D, dur: 3600 }); mid = segMid(segs); }
      else if (a && b) { arc(a, b, "#ff8a6a", { delay: D, dur: 700, width: 4, lift: 0.1, hold: 1800 }); mid = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]; }
      lowerThird(`S${e.season} · ${e.broke ? "Pact broken" : "War"}`, `${name(e.seat)} declares war on ${name(e.other)}`, e.broke ? `${name(e.seat)} walked out of their ${OFFER[e.broke] ?? e.broke}. The border is a front now.` : `The border is a front now. ${name(e.other)} gets an extra moment to answer.`, "#f0503b", { delay: D + 300 });
      return { focus: mid ? [...mid, 2.2] : null, dur: 3800 };
    },
    peace(e, D) { // The border cools: fire dies to a brass stitch
      const segs = geo.border(e.seat, e.other), a = capPt(e.seat), b = capPt(e.other);
      let mid = a && b ? [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2] : null;
      if (segs.length) { fire(segs, { delay: D, dur: 900 }); stitch(segs, BRASS, { delay: D + 700, dur: 2800 }); mid = segMid(segs); }
      else if (a && b) arc(a, b, BRASS, { delay: D, dur: 1200, width: 4, lift: 0.25, hold: 1800, dashed: true });
      lowerThird(`S${e.season} · ${OFFER[e.offer] ?? "Peace"}`, `${name(e.seat)} and ${name(e.other)} make peace`, `${OFFER[e.offer] ?? "Peace"} signed. The front goes quiet.`, BRASS, { delay: D + 800 });
      return { focus: mid ? [...mid, 2.2] : null, dur: 3800 };
    },
    offer(e, D, lite) { // Courier envelope flies capital to capital, then the offer is pinned and stamped
      const a = capPt(e.seat), b = capPt(e.other); if (!a || !b) return { focus: null, dur: 0 };
      arc(a, b, "rgba(217,178,94,.7)", { delay: D, dur: 1200, width: 2, lift: 0.18, dashed: true, hold: lite ? 600 : 2600 });
      traveller(a, b, (c, x, y) => { c.fillStyle = "#e9e1c8"; c.strokeStyle = INK; c.lineWidth = 1.5; c.fillRect(x - 11, y - 7, 22, 14); c.strokeRect(x - 11, y - 7, 22, 14); c.beginPath(); c.moveTo(x - 11, y - 7); c.lineTo(x, y + 1); c.lineTo(x + 11, y - 7); c.stroke(); c.fillStyle = "#6e1f14"; c.beginPath(); c.arc(x, y + 1, 2.6, 0, 7); c.fill(); }, { delay: D, dur: 1200, lift: 0.18 });
      if (lite) return { focus: null, dur: 1800 };
      const res = e.accepted == null ? null : e.accepted ? "Accepted" : "Declined";
      card(b, `From ${name(e.seat)} · to ${name(e.other)}`, () => `${OFFER[e.offer] ?? "An offer"}${e.offer === "alliance" ? ": stand together in war" : e.offer === "fund_coalition" ? ": bid for the fund together" : e.offer === "tribute" ? ": payments for peace" : e.offer === "border_truce" ? ": no border pressure" : ""}.`, col(e.seat),
        { delay: D + 1250, dur: 3200, result: res, resultColor: e.accepted ? "#2f7d4f" : "#c62f1e", resolveAt: 0.45 });
      if (e.accepted === false) traveller(a, b, (c, x, y, p) => { c.globalAlpha = 1 - p; c.fillStyle = "#93a898"; c.fillRect(x - 9, y - 6, 18, 12); }, { delay: D + 3200, dur: 1000, lift: 0.18, back: true });
      return { focus: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, 1.2], dur: 4500 };
    },
    statement(e, D, lite) { // A speech card typed out at the speaker's capital
      const pt = capPt(e.seat); if (!pt || lite) return { focus: null, dur: 0 };
      const txt = `“${String(e.text).slice(0, 180)}”`;
      card(pt, `${name(e.seat)} · public statement`, (p) => txt.slice(0, Math.round(txt.length * clamp(p / 0.55))), col(e.seat), { delay: D, dur: 4400 });
      tint(e.seat, col(e.seat), { delay: D, dur: 2400, alpha: 0.28, pulses: 2 });
      return { focus: [pt[0], pt[1] - 60, 1.8], dur: 4400 };
    },
    shock(e, D, lite) { // Living weather: each hazard has its own motion
      const pt = geo.centroid(e.region), path = geo.regionPath(e.region), held = e.avoided >= 0.6;
      const weather = {
        storm() { const from = [pt[0] + geo.R * 18, pt[1] + geo.R * 20];
          add({ delay: D, dur: 2600, world(c, p, s, now) { const t = inout(clamp(p / 0.7)), x = from[0] + (pt[0] - from[0]) * t, y = from[1] + (pt[1] - from[1]) * t, Rr = (110 - 30 * clamp((p - 0.7) / 0.3)) / s;
            c.save(); c.translate(x, y); c.rotate(-now / 260); for (let k = 0; k < 4; k++) { c.rotate(Math.PI / 2); c.beginPath(); for (let j = 0; j <= 20; j++) { const r = (Rr * j) / 20, a = j * 0.16; c[j ? "lineTo" : "moveTo"](Math.cos(a) * r, Math.sin(a) * r); } c.strokeStyle = `rgba(220,236,255,${0.75 * fadeOut(p)})`; c.lineWidth = 9 / s; c.stroke(); } c.restore(); } }); },
        flood() { add({ delay: D, dur: 2800, world(c, p, s, now) { c.save(); c.clip(path); c.globalAlpha = 0.55 * Math.sin(p * Math.PI); c.fillStyle = "#0e3a70"; c.fill(path);
          c.strokeStyle = "rgba(200,225,255,.6)"; c.lineWidth = 2 / s; for (let k = 0; k < 6; k++) { c.beginPath(); const y = pt[1] - geo.R * 6 + k * geo.R * 2.4; for (let x = -10; x <= 10; x++) c.lineTo(pt[0] + x * geo.R, y + Math.sin(x + now / 300 + k) * geo.R * 0.4); c.stroke(); } c.restore(); } }); },
        quake() { ring(pt, "#f0e0c0", { delay: D, count: 5, gap: 180, r1: 220, width: 3, dur: 1400 }); cracks(pt, path, { delay: D + 100, dur: 2200, count: 7 }); at(D, () => !lite && shake(900, 9)); },
        fire() { const em = Array.from({ length: 50 }, () => ({ i: geo.cells(e.region)[(Math.random() * geo.cells(e.region).length) | 0], o: Math.random(), v: 0.5 + Math.random() })).filter((q) => q.i != null);
          add({ delay: D, dur: 3000, world(c, p, s, now) { c.globalAlpha = 0.45 * Math.sin(p * Math.PI); c.fillStyle = "#ff7a2e"; c.fill(path);
            for (const q of em) { const t = ((now / 1000) * q.v + q.o) % 1; c.globalAlpha = fadeOut(p) * (1 - t); c.fillStyle = t < 0.4 ? "#ffd27a" : "#f0503b"; c.beginPath(); c.arc(geo.cellX(q.i), geo.cellY(q.i) - (t * 30) / s, (2.6 * (1 - t) + 0.6) / s, 0, 7); c.fill(); } } }); },
        drought() { add({ delay: D, dur: 3000, world(c, p, s, now) { c.save(); c.clip(path); c.globalAlpha = 0.5 * Math.sin(p * Math.PI); c.fillStyle = "#b88a3a"; c.fill(path);
          c.strokeStyle = "rgba(255,230,170,.5)"; c.lineWidth = 1.5 / s; for (let k = 0; k < 7; k++) { c.beginPath(); const y = pt[1] - geo.R * 5 + k * geo.R * 1.6 - ((now / 40) % (geo.R * 1.6)); for (let x = -10; x <= 10; x++) c.lineTo(pt[0] + x * geo.R, y + Math.sin(x * 1.7 + now / 200) * geo.R * 0.25); c.stroke(); } c.restore(); } }); },
      };
      (weather[e.hazard] ?? weather.storm)();
      if (!lite) {
        floater(held ? "DEFENCES HELD" : `${(HAZ[e.hazard] ?? "Hazard").toUpperCase()} HITS`, pt, held ? "#cfe3ff" : "#ffcf9a", { delay: D + 1700 });
        lowerThird(`S${e.season} · Hazard`, `${HAZ[e.hazard] ?? "Hazard"} hits ${geo.regionName(e.region)}`, held ? `Defences held: ${Math.round(e.avoided * 100)}% of the damage avoided.` : `${Math.round(e.avoided * 100)}% of the damage avoided. Output falls this season.`, "#5b93e6", { delay: D + 1500 });
      }
      return { focus: [...pt, 2.6], dur: lite ? 2600 : 3800 };
    },
    overtaken(e, D) { // The crown hops from the old leader to the new one
      const a = capPt(e.other), b = capPt(e.seat); if (!a || !b) return { focus: null, dur: 0 };
      add({ delay: D, dur: 900, layer: "screen", screen(c, p, v) { const [sx, sy] = v.toScreen(a[0], a[1]); crown(c, sx, sy - 34, 1.2); } });
      traveller(a, b, (c, x, y) => crown(c, x, y - 34, 1.3), { delay: D + 900, dur: 1300, lift: 0.3 });
      add({ delay: D + 2200, dur: 1800, layer: "screen", screen(c, p, v, now) { const [sx, sy] = v.toScreen(b[0], b[1]); c.globalAlpha = fadeOut(p); crown(c, sx, sy - 34 + Math.sin(now / 300) * 2, 1.3 + (p < 0.15 ? 0.6 * (1 - p / 0.15) : 0)); } });
      ring(b, BRASS, { delay: D + 2200, count: 2, r1: 70 });
      lowerThird(`S${e.season} · Lead change`, `${name(e.seat)} overtakes ${name(e.other)}`, `Score ${e.scores?.[0] ?? "?"} to ${e.scores?.[1] ?? "?"}. ${name(e.other)} gets an extra moment.`, col(e.seat), { delay: D + 2100 });
      return { focus: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, 1.3], dur: 4200 };
    },
    stage(e, D) { // Research: a beam from the capital and five pips, the new one pulsing
      const pt = capPt(e.seat); if (!pt) return { focus: null, dur: 0 };
      add({ delay: D, dur: 3600, layer: "screen", screen(c, p, v, now) { const [sx, sy] = v.toScreen(pt[0], pt[1]), h = sy * ease(clamp(p / 0.3)); c.globalAlpha = fadeOut(p);
        const g = c.createLinearGradient(0, sy - h, 0, sy); g.addColorStop(0, "rgba(183,131,224,0)"); g.addColorStop(1, "rgba(230,210,255,.75)"); c.fillStyle = g; c.fillRect(sx - 9, sy - h, 18, h); c.fillStyle = "rgba(255,255,255,.9)"; c.fillRect(sx - 2, sy - h, 4, h);
        for (let k = 0; k < (e.of ?? 5); k++) { const now1 = k === e.stage - 1, lit = k < e.stage - 1 || (now1 && p > 0.45), y = sy - 50 - k * 26; c.save(); c.translate(sx + 30, y); c.rotate(Math.PI / 4); const pul = now1 && p > 0.45 ? 1 + 0.3 * Math.sin(now / 120) : 1; c.scale(pul, pul);
          c.fillStyle = lit ? "#e6d2ff" : "rgba(20,14,30,.8)"; c.strokeStyle = "#b783e0"; c.lineWidth = 2; c.fillRect(-7, -7, 14, 14); c.strokeRect(-7, -7, 14, 14); c.restore(); } } });
      lowerThird(`S${e.season} · Ascendancy`, `${name(e.seat)} reaches Frontier stage ${e.stage} of ${e.of ?? 5}`, e.stage >= (e.of ?? 5) ? "Every stage done: a science victory." : `${(e.of ?? 5) - e.stage} more for a science victory.`, "#b783e0", { delay: D + 1400 });
      return { focus: [pt[0], pt[1] - 60, 2.2], dur: 3800 };
    },
    renown(e, D) { // Migration: people stream in from every rival
      const pt = capPt(e.seat); if (!pt) return { focus: null, dur: 0 };
      const rivals = [...new Set(geo.regionsOf(e.seat).length ? [] : [])];
      const srcs = []; for (const s of seatsShown()) if (s !== e.seat) geo.biggest(s, 3).forEach((r) => srcs.push(geo.centroid(r)));
      particles(srcs.length ? srcs : rivals, pt, "#ffe7a8", { delay: D, dur: 3400, per: 6, size: 3.2 });
      ring(pt, "#ffe7a8", { delay: D + 1600, count: 3, r1: 70 });
      lowerThird(`S${e.season} · Renown`, `People are moving to ${name(e.seat)}`, `Renown path ${Math.round((e.permille ?? 0) / 10)}% of the way to a culture victory.`, BRASS, { delay: D + 900 });
      return { focus: [pt[0], pt[1], 1.2], dur: 3800 };
    },
    prosperity(e, D) { // The prosperity clock: one segment per season held, lit in turn
      const pt = capPt(e.seat); if (!pt) return { focus: null, dur: 0 };
      const need = Math.max(e.need ?? 3, e.streak);
      add({ delay: D, dur: 3800, layer: "screen", screen(c, p, v) { const [sx, sy] = v.toScreen(pt[0], pt[1]), Rr = 46, seg = (Math.PI * 2) / need; c.globalAlpha = fadeOut(p, 0.12);
        for (let k = 0; k < need; k++) { const a0 = -Math.PI / 2 + k * seg + 0.08, a1 = a0 + seg - 0.16; c.beginPath(); c.arc(sx, sy, Rr, a0, a1); c.strokeStyle = "rgba(20,14,10,.85)"; c.lineWidth = 12; c.stroke();
          const lit = k < e.streak - 1 ? 1 : k === e.streak - 1 ? ease(clamp((p - 0.25) / 0.3)) : 0; if (lit > 0) { c.beginPath(); c.arc(sx, sy, Rr, a0, a0 + (a1 - a0) * lit); c.strokeStyle = "#ffd36b"; c.lineWidth = 8; c.stroke(); } }
        c.font = `800 20px ${F.display}`; c.textAlign = "center"; c.lineWidth = 4; c.strokeStyle = "rgba(8,12,10,.9)"; c.strokeText(`${e.streak} / ${need}`, sx, sy + Rr + 26); c.fillStyle = "#ffd36b"; c.fillText(`${e.streak} / ${need}`, sx, sy + Rr + 26); } });
      lowerThird(`S${e.season} · Prosperity clock`, `${name(e.seat)}: ${e.streak} of ${need} seasons`, e.streak >= need ? "The clock is full." : `${need - e.streak} more season${need - e.streak > 1 ? "s" : ""} like this wins it. Rivals must break their economy.`, BRASS, { delay: D + 900 });
      return { focus: [...pt, 1.8], dur: 4000 };
    },
    victory(e, D) { // Colour wash: the winner's colour sweeps the map, then MANDATE GRANTED
      const pt = capPt(e.seat) ?? [geo.bounds[2] / 2, geo.bounds[3] / 2], color = col(e.seat), maxD = Math.hypot(geo.bounds[2], geo.bounds[3]);
      add({ delay: D, dur: 2400, keep: true, world(c, p) { const r = ease(clamp(p)) * maxD; const [x0, y0, x1, y1] = geo.bounds; c.save(); c.beginPath(); c.arc(pt[0], pt[1], r, 0, 7); c.clip(); c.globalAlpha = 0.32; c.fillStyle = color; c.fillRect(x0, y0, x1 - x0, y1 - y0); c.restore(); } });
      ring(pt, color, { delay: D, count: 4, r1: 160, width: 4 });
      stamp(`Season ${e.season} · ${PATH[e.path] ?? e.path}`, "Mandate granted", `${name(e.seat)} ${e.path === "score" ? "wins on score" : "wins by " + (PATH[e.path] ?? e.path)}`, BRASS, { delay: D + 1800, dur: 4200 });
      return { focus: null, dur: 6200 };
    },
    threat(e, D) { // A rival is close to winning: the alarm the player needs before the end, not after
      const pt = capPt(e.seat); if (!pt) return { focus: null, dur: 0 };
      const pct = Math.round((e.value ?? 0) * 100), PN = PATH[e.path] ?? e.path, color = "#f0503b";
      tint(e.seat, color, { delay: D, dur: 3000, alpha: 0.32, pulses: 3 });
      ring(pt, color, { delay: D, count: 4, gap: 420, r1: 140, width: 4, dur: 1300 });
      add({ delay: D + 300, dur: 3800, layer: "screen", screen(c, p, v, now) { const [sx, sy] = v.toScreen(pt[0], pt[1]); c.globalAlpha = Math.min(clamp(p * 6), fadeOut(p));
        const R0 = 30, fill = clamp(p / 0.5) * (e.value ?? 0);
        c.beginPath(); c.arc(sx, sy - 44, R0, 0, 7); c.fillStyle = "rgba(14,10,8,.88)"; c.fill(); c.lineWidth = 6; c.strokeStyle = "rgba(240,80,59,.25)"; c.stroke();
        c.beginPath(); c.arc(sx, sy - 44, R0, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * fill); c.strokeStyle = color; c.stroke();
        c.font = `800 18px ${F.display}`; c.textAlign = "center"; c.fillStyle = "#ffd9cf"; c.fillText(`${Math.round(fill * 100)}%`, sx, sy - 38);
        c.font = `600 9px ${F.mono}`; c.fillStyle = color; c.globalAlpha *= 0.6 + 0.4 * Math.sin(now / 160); c.fillText(PN.toUpperCase(), sx, sy - 2); } });
      lowerThird(`S${e.season} · Threat`, `${name(e.seat)} is ${pct >= 90 ? "on the brink of" : "closing in on"} ${PN}`, `${pct}% of the way to a ${PN} victory. Every rival should be asking how to stop it.`, color, { delay: D + 400, dur: 4400 });
      return { focus: [...pt, 1.6], dur: 4600 };
    },
    moment(e, D) { // Calm: a brass halo breathes around the deciding seat while its player chooses. No alarm.
      const pt = capPt(e.seat); const inset = geo.seatInset(e.seat), secs = e.secs ?? 30;
      add({ delay: D, dur: 4200, world(c, p, s, now) { c.globalAlpha = Math.min(clamp(p * 4), fadeOut(p, 0.2)) * (0.45 + 0.25 * Math.sin(now / 700)); c.strokeStyle = BRASS; c.lineWidth = 4 / s; c.lineJoin = "round"; c.stroke(inset); } });
      if (pt) add({ delay: D, dur: 4200, layer: "screen", screen(c, p, v) { const [sx, sy] = v.toScreen(pt[0], pt[1]); c.globalAlpha = Math.min(clamp(p * 4), fadeOut(p, 0.2));
        c.beginPath(); c.arc(sx, sy - 34, 15, 0, 7); c.fillStyle = "rgba(14,22,18,.9)"; c.fill(); c.strokeStyle = "rgba(217,178,94,.35)"; c.lineWidth = 3; c.stroke();
        c.beginPath(); c.arc(sx, sy - 34, 15, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * (1 - p)); c.strokeStyle = BRASS; c.stroke();
        c.fillStyle = BRASS; c.beginPath(); c.moveTo(sx - 5, sy - 41); c.lineTo(sx + 5, sy - 41); c.lineTo(sx, sy - 34); c.lineTo(sx + 5, sy - 27); c.lineTo(sx - 5, sy - 27); c.lineTo(sx, sy - 34); c.closePath(); c.fill(); } });
      lowerThird(`S${e.season} · The Red Phone`, `${name(e.seat)}'s player is deciding`, `Their agent has drafted options. The map waits up to ${secs} seconds.`, BRASS, { delay: D + 300, dur: 3800 });
      return { focus: pt ? [...pt, 1.5] : null, dur: 4200 };
    },
  };
  R.eliminated.kind = "eliminated";
  let seatsShown = () => [];

  // ---------------- queue ----------------
  // One beat per poll: the biggest reaction leads (lower third, camera), up to four others play lite under it.
  // Captures always play so their regions are released. A backlog plays lite and fast so the map keeps up with the match.
  function startBeat(list, solo = false) {
    const backlog = queue.length > 0;
    const lead = list[0], rest = list.slice(1);
    const captures = rest.filter((e) => e.kind === "capture");
    let D = 0, dur = 0, focus = null;
    if (lead) {
      const leadLite = backlog && lead.kind !== "victory";
      const covered = lead.kind === "season" ? new Set(lead.changed.map((c) => c.region)) : new Set();
      const out = (R[lead.kind] ?? (() => ({ dur: 0 })))(lead, D, leadLite);
      dur = out.dur; focus = out.focus;
      if (lead.kind === "season") lead.changed.forEach((c, k) => R.capture({ ...c, kind: "capture", season: lead.season }, 500 + k * 120, true));
      if (!solo) {
        captures.filter((c) => !covered.has(c.region)).forEach((c, k) => { if (!covered.size) R.capture(c, 300 + k * 140, true); });
        rest.filter((e) => e.kind !== "capture" && e.kind !== "statement").slice(0, backlog ? 1 : 3).forEach((e, k) => { const o = R[e.kind]?.(e, 1600 + k * 700, true); if (o) dur = Math.max(dur, 1600 + k * 700 + o.dur * 0.6); });
      }
    }
    // Statements without a bigger story get their own short beat afterwards.
    const later = solo ? [] : rest.filter((e) => e.kind === "statement").slice(0, 1);
    if (later.length) queue.unshift(later);
    beat = { until: now0() + Math.max(dur, 1200) * (backlog ? 0.6 : 1), focus };
    focusNow = focus ? { x: focus[0], y: focus[1], zoom: focus[2] } : null;
    request();
  }
  function tick(now) {
    if (beat && now >= beat.until) { beat = null; focusNow = null; idleSince = now; }
    if (!beat && queue.length) startBeat(queue.shift());
    for (const [r, h] of holds) if (now >= h.until) release(r);
    for (const f of FX) if (!f.fired && now >= f.t0 + f.dur && !f.keep) { f.fired = true; try { f.end?.(); } catch (err) { console.error(err); } }
    FX = FX.filter((f) => !f.fired);
  }
  function run(ctx, now, layer, s, v) {
    for (const f of FX) { if (f.fired || !f[layer]) continue; const p = (now - f.t0) / f.dur; if (p < 0 || (p > 1 && !f.keep)) continue;
      ctx.save(); try { f[layer](ctx, reducedMotion ? Math.min(1, Math.max(p, 0.999)) : Math.min(1, p), layer === "world" ? s : v, now); } catch (err) { console.error(err); } ctx.restore(); }
  }

  return {
    setSeats(fn) { seatsShown = fn; },
    pushAll(list) { const l = (list ?? []).filter((e) => R[e.kind]); if (!l.length) return; for (const e of l) if (e.kind === "capture" || e.kind === "capital") hold(e.region, e.other, 30000); queue.push(l); if (queue.length > 4) { const drop = queue.splice(0, queue.length - 4); drop.flat().forEach((e) => e.region && release(e.region)); } request(); },
    push(e) { this.pushAll([e]); },
    replay(e) { for (const f of FX) f.fired = true; FX = []; beat = null; startBeat([e], true); },
    held() { const m = new Map(); for (const [r, h] of holds) m.set(r, h.seat); return m; },
    focus: () => focusNow,
    idleFor: (now) => (beat || queue.length ? 0 : now - idleSince),
    busy: () => !!beat || queue.length > 0 || FX.length > 0,
    shake(now) { return now < shakeUntil && !reducedMotion ? [(Math.random() - 0.5) * shakeAmp, (Math.random() - 0.5) * shakeAmp] : [0, 0]; },
    clear() { FX = []; queue = []; beat = null; focusNow = null; gen++; const had = holds.size; holds.clear(); if (had) onCommit(); },
    draw(ctx, now, { matrix, pixelRatio = 1, width, height }) {
      tick(now);
      const [a, b, c, d, e, f] = matrix, toScreen = (x, y) => [a * x + c * y + e, b * x + d * y + f];
      ctx.save(); ctx.setTransform(pixelRatio * a, pixelRatio * b, pixelRatio * c, pixelRatio * d, pixelRatio * e, pixelRatio * f); run(ctx, now, "world", a, null); ctx.restore();
      ctx.save(); ctx.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0); run(ctx, now, "screen", a, { toScreen, width, height }); ctx.restore();
      if (FX.length || queue.length || beat || holds.size) request();
    },
  };
}
