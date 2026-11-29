// The War Room map for views: EarthCiv's renderer (MIT, web/site/board/js, built on Karpathy's usaciv) drawing
// the match's real country (the US built in, others fetched), with our match layers on top: who holds each state, states taken, fronts and armies.
// Same renderer and layer style as the website board (web/site/board/board.js), driven by real moment data.
import { Camera } from "../../../site/board/js/camera.js";
import { prepareWorld, applyLens } from "../../../site/board/js/world.js";
import { drawStatic, drawOverlay, OCEAN_BG } from "../../../site/board/js/render/map.js";
import { drawBanners } from "../../../site/board/js/render/banners.js";
import * as usData from "moe-data:us";
import { gunzip } from "./gz.js";
import { geoFromBoard } from "../../../site/board/js/reactions/geo.js";
import { seatColor } from "./dom.js";
import { layerStack } from "./layers.js";

const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
// The map now on show. Only the US ships in the view; another country's board data arrives through the
// app-only get_board_data tool (useCountry), and every board and export below follows the switch.
let country = null, world, cities, nation, regionInfo, w, grid, n, abbrs, bigCity, stateBox, byLower, outlines;
/** Pairs of state abbreviations that share a border on the hex grid (refilled in place on a country switch). */
export const neighbours = new Map();
/** Every region on this map, as the game names it ("us-oh-columbus"), with the board's abbreviation and its name. */
export const regions = [];
const boards = new Set(); // live boards, re-framed when the country changes
function load(slug, d, prefix) {
  country = slug; ({ world, cities, nation } = d); regionInfo = d.regions;
  w = prepareWorld(world, cities, {}); applyLens(w, null);
  ({ grid } = w); n = grid.size;
  abbrs = world.states.map((s) => s.abbr);
  bigCity = new Map(); // state abbr -> its largest city centred in it (a metro's first state)
  for (const c of cities) { const s = c.states?.[0]; if (s && (!bigCity.has(s) || bigCity.get(s).population < c.population)) bigCity.set(s, c); }
  neighbours.clear(); for (const a of abbrs) neighbours.set(a, new Set());
  for (let i = 0; i < n; i++) {
    const o = world.owner[i]; if (o < 0) continue;
    for (let d = 0; d < 6; d++) { const j = grid.neighbour(i, d); const p = j >= 0 ? world.owner[j] : -1; if (p >= 0 && p !== o) neighbours.get(abbrs[o]).add(abbrs[p]); }
  }
  byLower = new Map(world.states.map((s) => [s.name.toLowerCase(), s.name]));
  // Each state's extent in world units, for framing the map on the states a plan touches.
  stateBox = new Map();
  for (let i = 0; i < n; i++) {
    const o = world.owner[i]; if (o < 0) continue;
    const a = abbrs[o], x = grid.cx(i), y = grid.cy(i), b = stateBox.get(a);
    if (!b) stateBox.set(a, [x, y, x, y]); else { b[0] = Math.min(b[0], x); b[1] = Math.min(b[1], y); b[2] = Math.max(b[2], x); b[3] = Math.max(b[3], y); }
  }
  // Region ids carry the map's short id ("de-ni-bremen"), which regions.json holds; fall back to the slug.
  const pre = prefix || String(regionInfo?.[0]?.id || "").split("-")[0] || slug;
  regions.length = 0; regions.push(...world.states.map((s) => ({ id: pre + "-" + s.abbr.toLowerCase(), abbr: s.abbr, name: s.name })));
  outlines = new Map();
  for (const b of boards) b.reload();
}
load("us", usData, "us");
/** The country on show and its board data, for views that draw their own pictures of it (the war poster). */
export const current = () => ({ country, world, cities, nation });

const cache = new Map();
/**
 * Show `slug`'s map on every board. The US is built in; another country is fetched once with
 * call("get_board_data", {country}). Resolves true when that country is on show, false when its map can't be
 * had (an old server, an unknown country), leaving the map as it was.
 */
export async function useCountry(slug, call) {
  slug = String(slug || "us").toLowerCase();
  if (slug === country) return true;
  if (slug === "us") { load("us", usData, "us"); return true; }
  if (!call) return false;
  if (!cache.has(slug)) cache.set(slug, (async () => {
    const r = await call("get_board_data", { country: slug });
    const sc = r?.structuredContent;
    if (r?.isError || !sc?.world_gz) throw new Error("no board data");
    return { world: await gunzip(sc.world_gz).json(), cities: await gunzip(sc.cities_gz).json(), nation: sc.nation || {}, regions: sc.regions || [] };
  })());
  try { const d = await cache.get(slug); load(slug, d); return true; } catch { cache.delete(slug); return false; }
}
export const stateName = (abbr) => world.states[abbrs.indexOf(abbr)]?.name || abbr;
/** Engine text names places in lower case ("storm hit west virginia"); give them their proper names. */
export const properNames = (t) => { const m = /^(.*? (?:hit|took) )(.+)$/.exec(t); const s = m && byLower.get(m[2].toLowerCase()); return (s ? m[1] + s : t).replace(/^./, (c) => c.toUpperCase()); };

function outlineOf(a) {
  if (outlines.has(a)) return outlines.get(a);
  const k = abbrs.indexOf(a); if (k < 0) return null;
  const p = new Path2D();
  for (let i = 0; i < n; i++) {
    if (world.owner[i] !== k) continue;
    const cx = grid.cx(i), cy = grid.cy(i);
    for (let d = 0; d < 6; d++) {
      const j = grid.neighbour(i, d); if (j >= 0 && world.owner[j] === k) continue;
      const [ax, ay] = grid.corners[d], [bx, by] = grid.corners[(d + 1) % 6];
      p.moveTo(cx + ax, cy + ay); p.lineTo(cx + bx, cy + by);
    }
  }
  outlines.set(a, p); return p;
}

/** Draw the map into `canvas`; `onHover(abbr, x, y)` as the pointer moves, `onSelect(abbr)` on a tap. Returns { set(match), home() }.
 * match: { owners: {AB: seat}, me, taken: [AB], fronts: [{from, to, seat}], forces: {AB: n}, spot (light your land), capital (AB, for your pennant), meName }. */
export function board(canvas, { onHover, onSelect } = {}) {
  const ctx = canvas.getContext("2d");
  let cam = new Camera(world.width, world.height);
  const state = { cities, lens: null, band: null, hoverCell: -1, selectedCity: null, selectedState: null, showResources: false, highlight: null, resourceFilter: null };
  const layers = layerStack(() => request());
  let held = false, geo = null;
  let match = { owners: {}, me: null, taken: [], fronts: [], forces: {} }, paths = null, sig = 0, dpr = 1, queued = false, touched = false, focusBox = null;

  function build() {
    const seats = [...new Set(Object.values(match.owners))].filter(Boolean);
    const cellSeat = new Array(n).fill(null);
    for (let i = 0; i < n; i++) { const o = world.owner[i]; if (o >= 0) cellSeat[i] = match.owners[abbrs[o]] || null; }
    const fill = Object.fromEntries(seats.map((s) => [s, new Path2D()])), edge = Object.fromEntries(seats.map((s) => [s, new Path2D()]));
    const outer = new Path2D(), taken = new Path2D(), takenSet = new Set(match.taken);
    const hex = (p, i, f = 1) => { const x = grid.cx(i), y = grid.cy(i); p.moveTo(x + grid.corners[0][0] * f, y + grid.corners[0][1] * f); for (let k = 1; k < 6; k++) p.lineTo(x + grid.corners[k][0] * f, y + grid.corners[k][1] * f); p.closePath(); };
    for (let i = 0; i < n; i++) {
      const s = cellSeat[i]; if (!s) continue;
      hex(fill[s], i); if (takenSet.has(abbrs[world.owner[i]])) hex(taken, i);
      const cx = grid.cx(i), cy = grid.cy(i);
      for (let d = 0; d < 6; d++) {
        const j = grid.neighbour(i, d); if (j < 0 || cellSeat[j] === s || !cellSeat[j]) continue;
        const [ax, ay] = grid.corners[d], [bx, by] = grid.corners[(d + 1) % 6], f = 0.8;
        if (j > i) { outer.moveTo(cx + ax, cy + ay); outer.lineTo(cx + bx, cy + by); }
        edge[s].moveTo(cx + ax * f, cy + ay * f); edge[s].lineTo(cx + bx * f, cy + by * f);
      }
    }
    paths = { seats, fill, edge, outer, taken }; sig++;
  }
  const layer = {
    id: "mandate-seats", z: 55, visible: () => !!paths, sig: () => "m" + sig,
    draw(c, vp, _w, o) {
      const s = o.s; c.save();
      const spot = match.spot && match.me && paths.fill[match.me]; // C: your land lit, rivals dimmed under a veil
      for (const k of paths.seats) { c.globalAlpha = spot ? (k === match.me ? 0.36 : 0.2) : k === match.me ? 0.34 : 0.26; c.fillStyle = seatColor(k); c.fill(paths.fill[k]); }
      if (spot) { c.globalAlpha = 0.22; c.fillStyle = "#0b1410"; for (const k of paths.seats) if (k !== match.me) c.fill(paths.fill[k]); }
      c.globalAlpha = 1; c.save(); c.clip(paths.taken);
      c.strokeStyle = "rgba(255,240,220,.18)"; c.lineWidth = 1.2 / s; c.beginPath();
      for (let x = vp.x0 - (vp.y1 - vp.y0); x < vp.x1; x += 9 / s) { c.moveTo(x, vp.y0); c.lineTo(x + (vp.y1 - vp.y0), vp.y1); }
      c.stroke(); c.restore();
      c.lineJoin = c.lineCap = "round";
      c.strokeStyle = "rgba(8,10,8,.75)"; c.lineWidth = Math.max(3.2 / s, grid.R * 0.13); c.stroke(paths.outer);
      for (const k of paths.seats) { c.strokeStyle = seatColor(k); c.globalAlpha = spot && k !== match.me ? .55 : .95; c.lineWidth = Math.max(2.4 / s, grid.R * 0.09); c.stroke(paths.edge[k]); }
      if (spot) { c.globalAlpha = 1; c.strokeStyle = "#f1ece0"; c.lineWidth = Math.max(4.5 / s, grid.R * 0.2); c.stroke(paths.edge[match.me]); }
      c.restore();
    },
  };
  // ---- static cache, as on the website board ----
  const cache = { cv: document.createElement("canvas"), vp: null, key: "" }, cctx = cache.cv.getContext("2d"), MARGIN = 160;
  const keyNow = () => `${sig}|${dpr}|${cam.w}x${cam.h}`;
  function renderStatic() {
    const s = cam.scale, v = cam.view(), m = MARGIN / s;
    const vp = { x0: v.x0 - m, y0: v.y0 - m, x1: v.x1 + m, y1: v.y1 + m, s, dpr, cssW: cam.w + 2 * MARGIN, cssH: cam.h + 2 * MARGIN };
    // Keep under Safari's 16.7M-pixel canvas cap: a bigger canvas silently draws nothing.
    const k = Math.min(dpr, Math.sqrt(16e6 / (vp.cssW * vp.cssH))); vp.dpr = k;
    const W = Math.ceil(vp.cssW * k), H = Math.ceil(vp.cssH * k);
    if (cache.cv.width !== W || cache.cv.height !== H) { cache.cv.width = W; cache.cv.height = H; }
    drawStatic(cctx, vp, w, { lens: null, showResources: false, resourceFilter: null, selectedCity: null, layers: [layer], hits: {} });
    cache.vp = vp; cache.key = keyNow();
  }
  function home(animate) {
    const M = world.margin || 200;
    let [x0, y0, x1, y1] = [M * 0.6, M * 0.7, world.width - M * 0.6, world.height - M * 0.5];
    if (focusBox) [x0, y0, x1, y1] = focusBox;
    if (animate && !reduced) cam.flyTo((x0 + x1) / 2, (y0 + y1) / 2, Math.min(cam.w / (x1 - x0), cam.h / (y1 - y0)), 600); else cam.fit(x0, y0, x1, y1, 6);
    cam.minScale = cam.fitScale * 0.8; cam.maxScale = cam.fitScale * 14; request();
  }
  function resize() {
    const r = canvas.getBoundingClientRect(); dpr = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.max(1, Math.round(r.width * dpr)); canvas.height = Math.max(1, Math.round(r.height * dpr));
    cam.resize(r.width, r.height); if (!touched) home(false); request();
  }
  const front = (f) => { const a = bigCity.get(f.from), b = bigCity.get(f.to); if (!a || !b) return null; return { a, b, mx: (a.x + b.x) / 2 + (b.y - a.y) * 0.22, my: (a.y + b.y) / 2 - (b.x - a.x) * 0.22 }; };
  function drawFronts(now) {
    const s = cam.scale;
    for (const f of match.fronts) {
      const g = front(f); if (!g) continue;
      const { a, b, mx, my } = g, col = seatColor(f.seat), you = f.seat === match.me, ang = Math.atan2(b.y - my, b.x - mx), head = 16 / s;
      ctx.lineCap = "round"; ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.quadraticCurveTo(mx, my, b.x - Math.cos(ang) * head * 0.6, b.y - Math.sin(ang) * head * 0.6);
      ctx.strokeStyle = "rgba(10,8,6,.8)"; ctx.lineWidth = (you ? 13 : 10) / s; ctx.stroke();
      ctx.strokeStyle = col; ctx.lineWidth = (you ? 8 : 5.5) / s; ctx.stroke();
      ctx.strokeStyle = "rgba(255,250,235,.85)"; ctx.lineWidth = 1.4 / s; ctx.setLineDash([6 / s, 10 / s]); ctx.lineDashOffset = reduced ? 0 : -(now / 1000) * 26 / s; ctx.stroke(); ctx.setLineDash([]);
      ctx.beginPath(); ctx.moveTo(b.x, b.y); ctx.lineTo(b.x - Math.cos(ang - .42) * head, b.y - Math.sin(ang - .42) * head); ctx.lineTo(b.x - Math.cos(ang + .42) * head, b.y - Math.sin(ang + .42) * head); ctx.closePath();
      ctx.fillStyle = col; ctx.fill(); ctx.strokeStyle = "rgba(10,8,6,.85)"; ctx.lineWidth = 1.6 / s; ctx.stroke();
    }
  }
  function drawArmies() {
    ctx.font = '600 11px "IBM Plex Mono",monospace'; ctx.textAlign = "center"; ctx.textBaseline = "middle";
    for (const [ab, k] of Object.entries(match.forces)) {
      const c = bigCity.get(ab); if (!c || !k) continue;
      const [sx, sy] = cam.toScreen(c.x, c.y + 40), col = seatColor(match.owners[ab]);
      ctx.beginPath(); ctx.moveTo(sx - 11, sy - 11); ctx.lineTo(sx + 11, sy - 11); ctx.lineTo(sx + 11, sy + 2); ctx.quadraticCurveTo(sx + 11, sy + 10, sx, sy + 15); ctx.quadraticCurveTo(sx - 11, sy + 10, sx - 11, sy + 2); ctx.closePath();
      ctx.fillStyle = "rgba(12,14,12,.92)"; ctx.fill(); ctx.strokeStyle = col; ctx.lineWidth = 2; ctx.stroke(); ctx.fillStyle = "#f4efe2"; ctx.fillText("×" + k, sx, sy);
    }
    ctx.textAlign = "start"; ctx.textBaseline = "alphabetic";
  }
  const spotOn = () => !!(match.spot && match.me && paths?.edge[match.me]);
  // A slow brass pulse along your border (steady under reduced motion).
  function drawPulse(now) {
    if (!spotOn()) return;
    ctx.save(); ctx.lineJoin = ctx.lineCap = "round"; ctx.strokeStyle = "#d9b25e";
    ctx.globalAlpha = reduced ? 0.5 : 0.25 + 0.4 * (0.5 + 0.5 * Math.sin(now / 650));
    ctx.lineWidth = Math.max(7 / cam.scale, grid.R * 0.3); ctx.stroke(paths.edge[match.me]); ctx.restore();
  }
  // A pennant on your capital: your name on your colour, YOU above it.
  function drawPennant(now) {
    const box = spotOn() && match.capital && stateBox.get(match.capital);
    const c = spotOn() && match.capital && (bigCity.get(match.capital) || (box && { x: (box[0] + box[2]) / 2, y: (box[1] + box[3]) / 2 }));
    if (!c) return;
    const [x, y] = cam.toScreen(c.x, c.y), h = 58, wv = reduced ? 0 : Math.sin(now / 300) * 2, nm = String(match.meName || match.me).toUpperCase();
    ctx.save();
    ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 4; ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x, y - h); ctx.stroke();
    ctx.strokeStyle = "#d9b25e"; ctx.lineWidth = 2; ctx.stroke();
    ctx.font = '800 16px "Barlow Condensed","Arial Narrow",sans-serif'; const tw = Math.max(ctx.measureText(nm).width, 30) + 22;
    ctx.beginPath(); ctx.moveTo(x, y - h); ctx.lineTo(x + tw, y - h + wv); ctx.lineTo(x + tw - 8, y - h + 15 + wv / 2); ctx.lineTo(x + tw, y - h + 30 + wv); ctx.lineTo(x, y - h + 30); ctx.closePath();
    ctx.fillStyle = seatColor(match.me); ctx.fill(); ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 1.5; ctx.stroke();
    ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"; ctx.fillStyle = "#0e1612"; ctx.fillText(nm, x + 7, y - h + 21 + wv / 2);
    ctx.font = '700 10px "IBM Plex Mono",monospace'; const kw = ctx.measureText("YOU").width + 10;
    ctx.fillStyle = "#f1ece0"; ctx.fillRect(x, y - h - 15, kw, 14); ctx.fillStyle = "#17241c"; ctx.fillText("YOU", x + 5, y - h - 4.5);
    ctx.fillStyle = "#d9b25e"; ctx.beginPath(); ctx.arc(x, y, 5, 0, 7); ctx.fill(); ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 1.5; ctx.stroke();
    ctx.restore();
  }
  // No map for this country in this version: say so on the board instead of drawing another country.
  let note = null;
  function drawNote() {
    ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.fillStyle = OCEAN_BG; ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.textAlign = "center"; ctx.textBaseline = "middle";
    ctx.fillStyle = "#d9b25e"; ctx.font = '700 22px "Barlow Condensed","Arial Narrow",sans-serif';
    ctx.fillText(note.toUpperCase(), cam.w / 2, cam.h / 2 - 12);
    ctx.fillStyle = "#a9b3a6"; ctx.font = '400 12px "IBM Plex Mono",monospace';
    ctx.fillText("This map arrives with the next update. Standings below are live.", cam.w / 2, cam.h / 2 + 14);
    ctx.textAlign = "start"; ctx.textBaseline = "alphabetic";
  }
  let last = 0;
  function request() { if (!queued && !gone) { queued = true; requestAnimationFrame(frame); } }
  function frame(now) {
    queued = false; if (gone) return; // released while this frame was queued: its canvases are 0×0 now
    if (note) { drawNote(); return; }
    let busy = false; const dt = last ? Math.min(0.1, (now - last) / 1000) : 1 / 60; last = now;
    const moving = cam.step(dt);
    if (cam.w > 1) {
      const v = cam.view(), c = cache.vp, ratio = c ? cam.scale / c.s : 1;
      const covers = c && cache.key === keyNow() && v.x0 >= c.x0 && v.y0 >= c.y0 && v.x1 <= c.x1 && v.y1 <= c.y1;
      if (!covers || (!moving && Math.abs(ratio - 1) > 1e-3) || ratio > 2) renderStatic();
      const vp = cache.vp, k = cam.scale / vp.s;
      ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.fillStyle = OCEAN_BG; ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0); const [dx, dy] = cam.toScreen(vp.x0, vp.y0); if (cache.cv.width && cache.cv.height) ctx.drawImage(cache.cv, dx, dy, vp.cssW * k, vp.cssH * k);
      const s = cam.scale; ctx.setTransform(dpr * s, 0, 0, dpr * s, dpr * (cam.w / 2 - cam.x * s), dpr * (cam.h / 2 - cam.y * s));
      drawOverlay(ctx, cam, w, state); drawPulse(now); drawFronts(now);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0); state.bannerBounds = { x0: 0, x1: cam.w, y0: 30, y1: cam.h - 30 };
      drawBanners(ctx, cam, w, state, nation.yields, nation); drawArmies(); drawPennant(now);
      busy = layers.draw(ctx, now, { matrix: [dpr * s, 0, 0, dpr * s, dpr * (cam.w / 2 - cam.x * s), dpr * (cam.h / 2 - cam.y * s)], pixelRatio: dpr, width: cam.w, height: cam.h });
    }
    if (moving || busy || (!reduced && (match.fronts.length || spotOn()))) request();
  }
  // ---- input: drag to pan, wheel or buttons to zoom ----
  let drag = null;
  let down = null; // where a press started, so a tap (not a drag) selects the state under it
  const stateAt = (e) => { const r = canvas.getBoundingClientRect(), [wx, wy] = cam.toWorld(e.clientX - r.left, e.clientY - r.top), i = grid.cellAt(wx, wy); return i >= 0 && world.owner[i] >= 0 ? abbrs[world.owner[i]] : null; };
  canvas.addEventListener("pointerdown", (e) => { touched = true; canvas.setPointerCapture(e.pointerId); drag = { x: e.clientX, y: e.clientY }; down = drag; });
  canvas.addEventListener("pointermove", (e) => {
    if (drag) { cam.panBy(e.clientX - drag.x, e.clientY - drag.y); drag = { x: e.clientX, y: e.clientY }; request(); return; }
    const r = canvas.getBoundingClientRect();
    onHover?.(stateAt(e), e.clientX - r.left, e.clientY - r.top);
  });
  canvas.addEventListener("pointerup", (e) => { drag = null; if (down && Math.hypot(e.clientX - down.x, e.clientY - down.y) < 6) { const a = stateAt(e); if (a) onSelect?.(a); } down = null; });
  canvas.addEventListener("pointerleave", () => onHover?.(null));
  canvas.addEventListener("wheel", (e) => { e.preventDefault(); touched = true; const r = canvas.getBoundingClientRect(); cam.zoomBy(e.clientX - r.left, e.clientY - r.top, Math.exp(-e.deltaY * 0.0022)); request(); }, { passive: false });
  const ro = new ResizeObserver(resize); ro.observe(canvas);
  let gone = false;
  const self = {
    /** A new country is on show (useCountry): new camera, new seat paths, no reactions geo until asked again. */
    reload() {
      note = null; cam = new Camera(world.width, world.height); state.cities = cities; geo = null; touched = held = false; focusBox = null;
      match = { owners: {}, me: match.me, taken: [], fronts: [], forces: {} }; build(); cache.vp = null; resize();
    },
    /** Show `name` with no map (its board data couldn't be had); the next country switch clears it. */
    missing(name) { note = `Map of ${name}`; request(); },
    set(m) { match = { owners: {}, taken: [], fronts: [], forces: {}, ...m }; build(); geo?.invalidate(); request(); },
    /** The Map Reactions geo adapter (web/site/board/js/reactions/geo.js) over this board's displayed owners. */
    geo(seatInfo) {
      geo ??= geoFromBoard({ world, grid, regions: regionInfo, seatInfo, seatOfCell: (i) => (world.owner[i] >= 0 ? match.owners[abbrs[world.owner[i]]] ?? null : null) });
      return geo;
    },
    /** The director camera: fly to {x, y, zoom} (zoom x the whole-country scale), or home on null. Never once the person has moved the map. */
    look(f) {
      if (touched || held) return;
      if (!f) { home(true); return; }
      cam.flyTo(f.x, f.y, cam.fitScale * f.zoom, 900); request();
    },
    zoom(f) { touched = true; cam.zoomBy(cam.w / 2, cam.h / 2, f); request(); },
    home() { touched = false; home(true); },
    /**
     * Draw over the map: fn(ctx, now, {matrix, pixelRatio, width, height}) runs after the map draws, every frame.
     * ctx arrives in CSS pixels (0,0 top left, width x height); ctx.setTransform(...matrix) switches it to world
     * units (the units of anchor() and outline()). Return truthy while animating to keep frames coming.
     * Returns a function that removes the layer.
     */
    addLayer: (fn) => layers.add(fn),
    /** Ask for a frame, for a layer whose content changed while the map was idle. */
    redraw: () => request(),
    /** A state's anchor in world units (its largest city), or null. */
    anchor(a) { const c = bigCity.get(a); if (c) return { x: c.x, y: c.y }; const b = stateBox.get(a); return b ? { x: (b[0] + b[2]) / 2, y: (b[1] + b[3]) / 2 } : null; },
    /** A state's border as a Path2D in world units, or null. */
    outline: (a) => outlineOf(a),
    /**
     * Frame these states (the whole map when empty), unless the person has moved the map themselves. `force`
     * (Claude's focus_regions) frames them anyway and holds that framing against later unforced calls until a
     * forced call with an empty list.
     */
    focus(list, force) {
      if (force) { touched = false; held = !!list?.length; } else if (held) return;
      const boxes = (list || []).map((a) => stateBox.get(a)).filter(Boolean), pad = grid.R * 3;
      const next = boxes.length ? [Math.min(...boxes.map((b) => b[0])) - pad, Math.min(...boxes.map((b) => b[1])) - pad, Math.max(...boxes.map((b) => b[2])) + pad, Math.max(...boxes.map((b) => b[3])) + pad] : null;
      if (!force && String(next) === String(focusBox)) return;
      focusBox = next; if (!touched) home(true);
    },
    /** Free the canvases. A chat can hold many boards, and browsers cap total canvas memory: past it, new
     * canvases silently draw nothing (the land layer goes missing), so a board that's no longer needed lets go. */
    release() { gone = true; boards.delete(self); ro.disconnect(); canvas.width = canvas.height = 0; cache.cv.width = cache.cv.height = 0; },
  };
  boards.add(self);
  return self;
}
