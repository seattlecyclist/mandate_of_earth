// Mandate of Earth · live board prototype.
// The map itself is EarthCiv's renderer (MIT, built on Karpathy's usaciv) drawing the real United States data.
// This file adds the match on top: four blocs of real states, fronts, armies, the moment clock and the panels.
import { Camera } from "./js/camera.js";
import { prepareWorld, applyLens } from "./js/world.js";
import { drawStatic, drawOverlay, OCEAN_BG } from "./js/render/map.js";
import { drawBanners, clearBannerSprites } from "./js/render/banners.js";
import { clearSprites } from "./js/render/art/sprites.js";
import { clearCitySprites } from "./js/render/art/city.js";
import { clearIconCache } from "./js/icons.js";
import { mountOwner } from "./owner.js";
import { loadSummary, renderSummary } from "./summary.js";
import { createReactions } from "./js/reactions/reactions.js";
import { deriveReactions, closest } from "./js/reactions/derive.js";
import { geoFromBoard } from "./js/reactions/geo.js";

const $ = (id) => document.getElementById(id);
import { countryName, guessCountry } from "./country.js";
const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;

// ---------------- seals ----------------
function seal(svg) {
  const txt = svg.getAttribute("data-seal") || "MANDATE OF EARTH · ";
  const id = "s" + Math.random().toString(36).slice(2, 8);
  let t = ""; for (let i = 0; i < Math.max(1, Math.round(44 / txt.length)); i++) t += txt;
  let hex = ""; for (let k = 0; k < 6; k++) { const a = Math.PI / 180 * (60 * k - 90); hex += (k ? "L" : "M") + (100 + 38 * Math.cos(a)).toFixed(1) + " " + (100 + 38 * Math.sin(a)).toFixed(1); }
  const inner = svg.getAttribute("data-center") === "granted"
    ? '<text x="100" y="96" text-anchor="middle" font-family="Bodoni Moda,Georgia,serif" font-weight="700" font-size="22" fill="currentColor">MANDATE</text><text x="100" y="120" text-anchor="middle" font-family="IBM Plex Mono,monospace" font-weight="600" font-size="13" fill="currentColor" letter-spacing="3">GRANTED</text>'
    : `<path d="${hex}Z" fill="none" stroke="currentColor" stroke-width="5"/><path d="M62 100H138M100 62C84 80 84 120 100 138M100 62C116 80 116 120 100 138" fill="none" stroke="currentColor" stroke-width="3"/><circle cx="100" cy="100" r="7" fill="currentColor"/>`;
  svg.innerHTML = `<defs><path id="${id}" d="M100 100m-74 0a74 74 0 1 1 148 0a74 74 0 1 1 -148 0"/></defs><circle cx="100" cy="100" r="96" fill="none" stroke="currentColor" stroke-width="6"/><circle cx="100" cy="100" r="86" fill="none" stroke="currentColor" stroke-width="1.5"/><circle cx="100" cy="100" r="58" fill="none" stroke="currentColor" stroke-width="1.5"/><text font-family="IBM Plex Mono,monospace" font-weight="600" font-size="15" fill="currentColor" letter-spacing="2.2"><textPath href="#${id}">${t}</textPath></text>${inner}`;
}
document.querySelectorAll("svg[data-seal]").forEach(seal);

// ---------------- the match (sample data behind match-source.js) ----------------
import { loadMatch } from "./match-source.js";
const MATCH = await loadMatch();
const { BLOCS, STATE_BLOC, TAKEN, FRONTS, DISPATCHES, META } = MATCH;
const COUNTRY = META?.country ?? guessCountry(), CNAME = countryName(COUNTRY);
const DATA = new URL(`./data/${COUNTRY}/`, import.meta.url);
const get = (n) => fetch(new URL(n + ".json", DATA)).then((r) => { if (!r.ok) throw new Error(n + ".json " + r.status); return r.json(); });

// header chips + dispatches
$("chips").innerHTML = BLOCS.map((b) => `<span class="chip${b.you ? " you" : ""}"><i style="background:${b.color}"></i>${b.short} <b>${b.score.toFixed(1)}</b></span>`).join("");
function renderDispatches() {
  $("p-disp").innerHTML = DISPATCHES.map((d, i) => `<div class="disp${d.you ? " you" : ""}${d.ev ? " tap" : ""}"${d.ev ? ` data-i="${i}" role="button" tabindex="0" title="Show this on the map"` : ""}><div class="s">${d.s}${d.ev ? ' <span class="play">▶ REPLAY</span>' : ""}</div>${d.h}${d.q ? `<q>${d.q}</q>` : ""}</div>`).join("");
}
renderDispatches();

// ---------------- load the real map ----------------
let boardData;
try { boardData = await Promise.all([get("world"), get("cities"), get("nation"), get("resources").catch(() => null)]); }
catch {
  document.body.innerHTML = `<main style="font:16px/1.5 'IBM Plex Sans',sans-serif;color:#e9e4d2;background:#17241c;min-height:100vh;display:grid;place-content:center;text-align:center;padding:24px"><h1 style="font:800 28px 'Barlow Condensed',sans-serif;letter-spacing:.06em;text-transform:uppercase;margin:0 0 8px">The ${CNAME} board is not ready yet</h1><p style="margin:0">This map has no board drawing yet. The match itself is unaffected.</p><p><a style="color:#d9b25e" href="/lobby/">Back to Muster Hall</a></p></main>`;
  throw new Error("no board data for " + COUNTRY);
}
const [world, cities, nation, resources] = boardData;
const w = prepareWorld(world, cities, { resources });
applyLens(w, null);
const { grid } = w;
const n = grid.size;
const abbrOf = world.states.map((s) => s.abbr);
// Regions are keyed "WA-SEATTLE"; the recorded sample story is keyed by whole state ("WA").
const keyed = (m, ab) => m[ab] ?? m[ab.split("-")[0]];
const cellBloc = new Int8Array(n).fill(-1);
const cityById = new Map(cities.map((c) => [c.id, c]));
const bigCity = cities.reduce((a, c) => (!a || (c.population || 0) > (a.population || 0) ? c : a), null);

// bloc border segments (outer edge + inset copy), like the engine's own state bands
const INSET = 0.2;
const segPath = (arr) => { const p = new Path2D(); for (let k = 0; k < arr.length; k += 4) { p.moveTo(arr[k], arr[k + 1]); p.lineTo(arr[k + 2], arr[k + 3]); } return p; };
const hexFill = (cellsOfBloc) => { const p = new Path2D(); for (const i of cellsOfBloc) { const x = grid.cx(i), y = grid.cy(i); p.moveTo(x + grid.corners[0][0], y + grid.corners[0][1]); for (let k = 1; k < 6; k++) p.lineTo(x + grid.corners[k][0], y + grid.corners[k][1]); p.closePath(); } return p; };
let blocEdges, blocInset, allEdges, insetPaths, blocCells, takenCells, fillPaths, takenPath;
// Derive every bloc layer from STATE_BLOC and TAKEN; a live match calls this again each time the feed changes.
function buildBlocs() {
  const held = heldByAbbr();
  for (let i = 0; i < n; i++) { const o = world.owner[i]; cellBloc[i] = o >= 0 ? (held.get(abbrOf[o]) ?? keyed(STATE_BLOC, abbrOf[o]) ?? -1) : -1; }
  blocEdges = BLOCS.map(() => []); blocInset = BLOCS.map(() => []);
for (let i = 0; i < n; i++) {
  const b = cellBloc[i]; if (b < 0) continue;
  const cx = grid.cx(i), cy = grid.cy(i);
  for (let d = 0; d < 6; d++) {
    const j = grid.neighbour(i, d);
    if (j >= 0 && cellBloc[j] === b) continue;
    const landOther = j >= 0 && cellBloc[j] >= 0;
    const [ax, ay] = grid.corners[d], [bx, by] = grid.corners[(d + 1) % 6];
    if (landOther && j > i) blocEdges[b].push(cx + ax, cy + ay, cx + bx, cy + by);
    if (landOther) blocInset[b].push(cx + ax * (1 - INSET), cy + ay * (1 - INSET), cx + bx * (1 - INSET), cy + by * (1 - INSET));
  }
}
allEdges = segPath(blocEdges.flat());
insetPaths = blocInset.map(segPath);
blocCells = BLOCS.map(() => []);
takenCells = [];
for (let i = 0; i < n; i++) { const b = cellBloc[i]; if (b < 0) continue; blocCells[b].push(i); if (keyed(TAKEN, abbrOf[world.owner[i]]) != null) takenCells.push(i); }
fillPaths = blocCells.map(hexFill);
takenPath = hexFill(takenCells);
geo?.invalidate();
}
// Map Reactions (live matches): regions an animation is about to take keep their old owner until it does.
let geo = null, reactions = null;
const regionKey = (id) => String(id).replace(/^[a-z]+-/, "").toUpperCase();
function heldByAbbr() {
  const out = new Map(); if (!reactions) return out;
  for (const [region, seat] of reactions.held()) { const b = BLOCS.findIndex((x) => x.seat === seat); out.set(regionKey(region), b); }
  return out;
}
buildBlocs();

const ui = { territory: true, fronts: true, resources: false, director: true };
// ---------------- which bloc is mine (live matches) ----------------
// The viewer's own seat comes from the watch link (`&seat=`); a viewer without one can pick a bloc to follow.
const isLive = () => !!(META && META.kind === "live");
let followK = -1;
const focusK = () => { const y = BLOCS.findIndex((b) => b.you); return y >= 0 ? y : isLive() ? followK : -1; };
const spotOn = () => isLive() && focusK() >= 0 && ui.territory;
const capPts = new Map();
function capitalPoint(k) { // centre of the seat's capital region, else of its land
  const id = BLOCS[k]?.capital; const key = id ? String(id).replace(/^[a-z]+-/, "").toUpperCase() : null;
  if (key && capPts.has(key)) return capPts.get(key);
  let x = 0, y = 0, c = 0;
  if (key) for (let i = 0; i < n; i++) { const o = world.owner[i]; if (o >= 0 && abbrOf[o] === key) { x += grid.cx(i); y += grid.cy(i); c++; } }
  if (c) { const p = [x / c, y / c]; capPts.set(key, p); return p; }
  const cs = blocCells[k] ?? []; cs.forEach((i) => { x += grid.cx(i); y += grid.cy(i); }); return cs.length ? [x / cs.length, y / cs.length] : null;
}
function spotPulse(now, s) {
  if (!spotOn()) return; const f = focusK(); if (!insetPaths[f]) return;
  ctx.save(); ctx.globalAlpha = reduced ? 0.5 : 0.32 + 0.28 * Math.sin(now / 520); ctx.strokeStyle = "#d9b25e"; ctx.lineJoin = "round"; ctx.lineWidth = 12 / s; ctx.stroke(insetPaths[f]); ctx.restore();
}
function pennant(now) {
  if (!spotOn()) return; const k = focusK(), p = capitalPoint(k); if (!p) return;
  const [x, y] = cam.toScreen(p[0], p[1]); if (x < -50 || y < -50 || x > cam.w + 200 || y > cam.h + 100) return;
  const B = BLOCS[k], top = B.you ? "YOU" : "FOLLOWING", h = 62, wv = reduced ? 0 : Math.sin(now / 300) * 2;
  ctx.save();
  ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 4; ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x, y - h); ctx.stroke(); ctx.strokeStyle = "#d9b25e"; ctx.lineWidth = 2; ctx.stroke();
  ctx.font = '800 17px "Barlow Condensed","Arial Narrow",sans-serif'; const nm = String(B.name).toUpperCase(), tw = Math.max(ctx.measureText(nm).width, 30) + 22;
  ctx.beginPath(); ctx.moveTo(x, y - h); ctx.lineTo(x + tw, y - h + wv); ctx.lineTo(x + tw - 8, y - h + 16 + wv / 2); ctx.lineTo(x + tw, y - h + 32 + wv); ctx.lineTo(x, y - h + 32); ctx.closePath();
  ctx.fillStyle = B.color; ctx.fill(); ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 1.5; ctx.stroke();
  ctx.textAlign = "left"; ctx.fillStyle = "#0e1612"; ctx.fillText(nm, x + 7, y - h + 22 + wv / 2);
  ctx.font = '700 10px "IBM Plex Mono",monospace'; const kw = ctx.measureText(top).width + 10;
  ctx.fillStyle = "#f1ece0"; ctx.fillRect(x, y - h - 15, kw, 14); ctx.fillStyle = "#17241c"; ctx.fillText(top, x + 5, y - h - 4.5);
  ctx.fillStyle = "#d9b25e"; ctx.beginPath(); ctx.arc(x, y, 5, 0, 7); ctx.fill(); ctx.strokeStyle = "#1a1410"; ctx.lineWidth = 1.5; ctx.stroke();
  ctx.restore();
}
function flyToBloc(k) {
  const cs = blocCells[k]; if (!cs || !cs.length) return;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity; cs.forEach((i) => { const x = grid.cx(i), y = grid.cy(i); x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); });
  const sc = Math.min(cam.w / (x1 - x0 + 160), cam.h / (y1 - y0 + 160)) * 0.9; touch(); cam.flyTo((x0 + x1) / 2, (y0 + y1) / 2, cam.clampScale(Math.min(sc, cam.fitScale * 4)), 900); request();
}
const blocLayer = {
  id: "mandate-blocs", z: 55,
  visible: () => ui.territory,
  sig: () => "v1",
  draw(ctx, vp, _w, o) {
    const s = o.s;
    ctx.save();
    const f = focusK(), spot = f >= 0 && isLive();
    BLOCS.forEach((b, k) => { ctx.globalAlpha = !spot ? 0.28 : k === f ? 0.36 : 0.14; ctx.fillStyle = b.color; ctx.fill(fillPaths[k]); });
    if (spot) { ctx.globalAlpha = 0.34; ctx.fillStyle = "#0b1410"; BLOCS.forEach((_, k) => { if (k !== f) ctx.fill(fillPaths[k]); }); } // Spotlight: rivals sink back
    // occupied states: diagonal hatching in the occupier's colour
    ctx.globalAlpha = 1; ctx.save(); ctx.clip(takenPath);
    ctx.strokeStyle = "rgba(255,240,220,.16)"; ctx.lineWidth = 1.2 / s; ctx.beginPath();
    const step = 9 / s, x0 = vp.x0, x1 = vp.x1, y0 = vp.y0, y1 = vp.y1;
    for (let x = x0 - (y1 - y0); x < x1; x += step) { ctx.moveTo(x, y0); ctx.lineTo(x + (y1 - y0), y1); }
    ctx.stroke(); ctx.restore();
    ctx.lineJoin = "round"; ctx.lineCap = "round";
    ctx.strokeStyle = "rgba(8,10,8,.75)"; ctx.lineWidth = Math.max(3.2 / s, grid.R * 0.13); ctx.stroke(allEdges);
    BLOCS.forEach((b, k) => { if (k !== f || !insetPaths[k]) return; ctx.strokeStyle = "#f1ece0"; ctx.globalAlpha = 0.9; ctx.lineWidth = Math.max(5 / s, grid.R * 0.2); ctx.stroke(insetPaths[k]); }); // the bloc you came to watch
    BLOCS.forEach((b, k) => { ctx.strokeStyle = b.color; ctx.globalAlpha = spot && k !== f ? 0.55 : 0.95; ctx.lineWidth = Math.max(2.4 / s, grid.R * 0.09); ctx.stroke(insetPaths[k]); });
    ctx.restore();
  },
};

// ---------------- canvas, camera, cache ----------------
const canvas = $("map"), ctx = canvas.getContext("2d");
const cam = new Camera(world.width, world.height);
const state = { cities, lens: null, band: null, hoverCell: -1, selectedCity: null, selectedState: null, showResources: false, highlight: null, resourceFilter: null };
let dpr = 1, hits = [];
const cache = { cv: document.createElement("canvas"), vp: null, key: "" };
const cctx = cache.cv.getContext("2d");
const MARGIN = 160;
const keyNow = () => `${ui.territory}|${ui.resources}|${dpr}|${cam.w}x${cam.h}|${state.selectedCity?.id ?? ""}`;
function renderStatic() {
  const s = cam.scale, v = cam.view(), m = MARGIN / s;
  const vp = { x0: v.x0 - m, y0: v.y0 - m, x1: v.x1 + m, y1: v.y1 + m, s, dpr, cssW: cam.w + 2 * MARGIN, cssH: cam.h + 2 * MARGIN };
  const W = Math.ceil(vp.cssW * dpr), H = Math.ceil(vp.cssH * dpr);
  if (cache.cv.width !== W || cache.cv.height !== H) { cache.cv.width = W; cache.cv.height = H; }
  state.showResources = ui.resources;
  drawStatic(cctx, vp, w, { lens: null, showResources: ui.resources, resourceFilter: null, selectedCity: state.selectedCity, layers: [blocLayer], hits: {} });
  cache.vp = vp; cache.key = keyNow();
}
// Until the viewer pans or zooms, the view follows the panel size: the whole country, then the Atlantic theatre.
// Inside a page, the wheel scrolls the page until the viewer clicks the map once.
let engaged = window.self === window.top;
let touched = false, introDone = false, introTimer = 0;
const touch = () => { touched = true; lastTouch = performance.now(); };
function opening(ms) {
  home(false);
  if (ms < 0) return;
  const p = cityById.get("38300") ?? bigCity; if (!p) return;
  const s = cam.fitScale * 2.2;
  if (ms === 0) { cam.scale = cam.clampScale(s); cam.centerOn(p.x + 60, p.y + 120); }
  else cam.flyTo(p.x + 60, p.y + 120, s, ms);
  request();
}
function resize() {
  const r = canvas.getBoundingClientRect();
  dpr = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = Math.max(1, Math.round(r.width * dpr)); canvas.height = Math.max(1, Math.round(r.height * dpr));
  cam.resize(r.width, r.height);
  if (!touched && r.width > 200 && r.height > 200) opening(introDone && !(META && META.kind === "live") ? 0 : -1);
  request();
}
function home(animate = true) {
  const M = world.margin || 200;
  const x0 = M * 0.6, y0 = M * 0.7, x1 = world.width - M * 0.6, y1 = world.height - M * 0.5;
  if (animate) { const s = Math.min(cam.w / (x1 - x0), cam.h / (y1 - y0)); cam.flyTo((x0 + x1) / 2, (y0 + y1) / 2, s, 600); }
  else cam.fit(x0, y0, x1, y1, 6);
  cam.minScale = cam.fitScale * 0.8; cam.maxScale = cam.fitScale * 14;
}

// ---------------- overlays: fronts, armies ----------------
function frontGeom(f) {
  const a = cityById.get(f[0]), b = cityById.get(f[1]); if (!a || !b) return null;
  const mx = (a.x + b.x) / 2 + (b.y - a.y) * 0.22, my = (a.y + b.y) / 2 - (b.x - a.x) * 0.22;
  return { a, b, mx, my };
}
function drawFronts(now) {
  const s = cam.scale;
  for (const f of FRONTS) {
    const g = frontGeom(f); if (!g) continue;
    const col = BLOCS[f[2]].color, you = BLOCS[f[2]].you;
    const { a, b, mx, my } = g;
    const ang = Math.atan2(b.y - my, b.x - mx), head = 16 / s;
    const ex = b.x - Math.cos(ang) * head * 0.6, ey = b.y - Math.sin(ang) * head * 0.6;
    ctx.lineCap = "round";
    ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.quadraticCurveTo(mx, my, ex, ey);
    ctx.strokeStyle = "rgba(10,8,6,.8)"; ctx.lineWidth = (you ? 13 : 10) / s; ctx.setLineDash([]); ctx.stroke();
    ctx.strokeStyle = col; ctx.lineWidth = (you ? 8 : 5.5) / s; ctx.stroke();
    ctx.strokeStyle = "rgba(255,250,235,.85)"; ctx.lineWidth = 1.4 / s; ctx.setLineDash([6 / s, 10 / s]);
    ctx.lineDashOffset = reduced ? 0 : -((now / 1000) * 26) / s; ctx.stroke(); ctx.setLineDash([]);
    ctx.beginPath(); ctx.moveTo(b.x, b.y);
    ctx.lineTo(b.x - Math.cos(ang - 0.42) * head, b.y - Math.sin(ang - 0.42) * head);
    ctx.lineTo(b.x - Math.cos(ang + 0.42) * head, b.y - Math.sin(ang + 0.42) * head); ctx.closePath();
    ctx.fillStyle = col; ctx.fill(); ctx.strokeStyle = "rgba(10,8,6,.85)"; ctx.lineWidth = 1.6 / s; ctx.stroke();
    // contested target pulse
    const p = reduced ? 0.5 : 0.5 + 0.5 * Math.sin(now / 380 + f[3]);
    ctx.beginPath(); ctx.arc(b.x, b.y, (14 + 8 * p) / s, 0, 7); ctx.strokeStyle = col; ctx.globalAlpha = 0.25 + 0.45 * (1 - p); ctx.lineWidth = 2.2 / s; ctx.stroke(); ctx.globalAlpha = 1;
  }
}
function drawArmies() {
  ctx.font = '600 11px "IBM Plex Mono",monospace'; ctx.textAlign = "center"; ctx.textBaseline = "middle";
  for (const f of FRONTS) {
    const g = frontGeom(f); if (!g) continue;
    const t = 0.38, x = (1 - t) * (1 - t) * g.a.x + 2 * (1 - t) * t * g.mx + t * t * g.b.x, y = (1 - t) * (1 - t) * g.a.y + 2 * (1 - t) * t * g.my + t * t * g.b.y;
    const [sx, sy] = cam.toScreen(x, y);
    const col = BLOCS[f[2]].color;
    ctx.beginPath(); // shield
    ctx.moveTo(sx - 11, sy - 11); ctx.lineTo(sx + 11, sy - 11); ctx.lineTo(sx + 11, sy + 2); ctx.quadraticCurveTo(sx + 11, sy + 10, sx, sy + 15); ctx.quadraticCurveTo(sx - 11, sy + 10, sx - 11, sy + 2); ctx.closePath();
    ctx.fillStyle = "rgba(12,14,12,.92)"; ctx.fill(); ctx.strokeStyle = col; ctx.lineWidth = 2; ctx.stroke();
    ctx.fillStyle = "#f4efe2"; ctx.fillText("×" + f[3], sx, sy);
  }
  ctx.textAlign = "start"; ctx.textBaseline = "alphabetic";
}

// ---------------- frame loop ----------------
let queued = false, last = 0;
function request() { if (!queued) { queued = true; requestAnimationFrame(frame); } }
function frame(now) {
  queued = false;
  const dt = last ? Math.min(0.1, (now - last) / 1000) : 1 / 60; last = now;
  const moving = cam.step(dt);
  draw(moving, now);
  if (reactions) direct(now);
  if (moving || (!reduced && (ui.fronts || spotOn()) && visible) || reactions?.busy()) request();
}
function draw(moving, now) {
  if (cam.w <= 1) return;
  const v = cam.view(), c = cache.vp;
  const same = c && cache.key === keyNow();
  const covers = same && v.x0 >= c.x0 && v.y0 >= c.y0 && v.x1 <= c.x1 && v.y1 <= c.y1;
  const ratio = c ? cam.scale / c.s : 1;
  if (!covers || (!moving && Math.abs(ratio - 1) > 1e-3) || ratio > 2) renderStatic();
  const vp = cache.vp, k = cam.scale / vp.s;
  ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.fillStyle = OCEAN_BG; ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.imageSmoothingEnabled = true;
  const [dx, dy] = cam.toScreen(vp.x0, vp.y0);
  ctx.drawImage(cache.cv, dx, dy, vp.cssW * k, vp.cssH * k);
  const s = cam.scale;
  ctx.setTransform(dpr * s, 0, 0, dpr * s, dpr * (cam.w / 2 - cam.x * s), dpr * (cam.h / 2 - cam.y * s));
  drawOverlay(ctx, cam, w, state);
  if (ui.fronts) drawFronts(now);
  spotPulse(now, s);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  state.bannerBounds = { x0: 0, x1: cam.w, y0: 40, y1: cam.h - 56 };
  hits = drawBanners(ctx, cam, w, state, nation.yields, nation);
  if (ui.fronts) drawArmies();
  pennant(now);
  if (reactions) {
    reactions.draw(ctx, now, { matrix: [s, 0, 0, s, cam.w / 2 - cam.x * s, cam.h / 2 - cam.y * s], pixelRatio: dpr, width: cam.w, height: cam.h });
    const [ox, oy] = reactions.shake(now); canvas.style.transform = ox || oy ? `translate(${ox.toFixed(1)}px,${oy.toFixed(1)}px)` : "";
  }
}
// The director camera: follows each beat's story, then returns to the whole country. A viewer who pans or zooms takes
// the camera for 10 seconds; the DIRECTOR button turns it off.
let lastTouch = -1e9, directed = null, wentHome = true;
function direct(now) {
  if (!ui.director || now - lastTouch < 10000) return;
  const f = reactions.focus();
  if (f && f !== directed) { directed = f; wentHome = false; cam.flyTo(f.x, f.y, cam.clampScale(cam.fitScale * f.zoom), 900); }
  else if (!f && !wentHome && reactions.idleFor(now) > 1800) { wentHome = true; directed = null; home(true); }
}

// ---------------- input ----------------
let drag = null, moved = 0, pinch = null;
const ptrs = new Map(); // active pointers; two of them pinch-zoom around their midpoint
const pinchOf = () => { const [a, b] = [...ptrs.values()]; return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, d: Math.hypot(a.x - b.x, a.y - b.y) || 1 }; };
canvas.addEventListener("pointerdown", (e) => { touch(); engaged = true; canvas.setPointerCapture(e.pointerId); ptrs.set(e.pointerId, { x: e.clientX, y: e.clientY });
  if (ptrs.size === 2) { pinch = pinchOf(); drag = null; moved = 99; hideTip(); return; }
  drag = { x: e.clientX, y: e.clientY }; moved = 0; canvas.classList.add("drag"); cam.stop?.(); });
canvas.addEventListener("pointermove", (e) => {
  const r = canvas.getBoundingClientRect(), mx = e.clientX - r.left, my = e.clientY - r.top;
  if (ptrs.has(e.pointerId)) ptrs.set(e.pointerId, { x: e.clientX, y: e.clientY });
  if (pinch && ptrs.size >= 2) {
    const p = pinchOf(); cam.zoomBy(p.x - r.left, p.y - r.top, p.d / pinch.d); cam.panBy(p.x - pinch.x, p.y - pinch.y); pinch = p; request(); return;
  }
  if (drag) {
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y; moved += Math.abs(dx) + Math.abs(dy);
    cam.panBy(dx, dy); drag = { x: e.clientX, y: e.clientY }; hideTip(); request(); return;
  }
  hover(mx, my, e);
});
const endPinch = (e) => { // after a pinch, the finger left behind keeps panning but never clicks
  ptrs.delete(e.pointerId); if (!pinch || ptrs.size >= 2) return false;
  pinch = null; const q = [...ptrs.values()][0]; if (q) drag = { x: q.x, y: q.y }; return true;
};
const endDrag = (e) => {
  if (endPinch(e)) return;
  if (!drag) return;
  canvas.classList.remove("drag"); drag = null;
  if (moved < 5) { const r = canvas.getBoundingClientRect(); click(e.clientX - r.left, e.clientY - r.top); }
};
canvas.addEventListener("pointerup", endDrag);
canvas.addEventListener("pointercancel", (e) => { endPinch(e); drag = null; canvas.classList.remove("drag"); });
// Embedded, the map keeps touch-action:pan-y so one finger scrolls the page; a second finger is ours to pinch.
for (const t of ["touchstart", "touchmove"]) canvas.addEventListener(t, (e) => { if (e.touches.length > 1) e.preventDefault(); }, { passive: false });
canvas.addEventListener("pointerleave", () => { if (state.hoverCell !== -1) { state.hoverCell = -1; request(); } hideTip(); });
canvas.addEventListener("wheel", (e) => { if (!engaged && !e.ctrlKey && !e.metaKey) return; touch(); e.preventDefault(); const r = canvas.getBoundingClientRect(); cam.zoomBy(e.clientX - r.left, e.clientY - r.top, Math.exp(-e.deltaY * 0.0022)); request(); }, { passive: false });
canvas.addEventListener("dblclick", (e) => { const r = canvas.getBoundingClientRect(); cam.zoomBy(e.clientX - r.left, e.clientY - r.top, 2); request(); });
$("zin").onclick = () => { touch(); cam.zoomBy(cam.w / 2, cam.h / 2, 1.6); request(); };
$("zout").onclick = () => { touch(); cam.zoomBy(cam.w / 2, cam.h / 2, 1 / 1.6); request(); };
$("zhome").onclick = () => { touch(); state.selectedState = null; home(true); repaintAll(); };
document.querySelectorAll(".lenses button").forEach((b) => b.addEventListener("click", () => {
  const k = b.dataset.lens; ui[k] = !ui[k]; b.setAttribute("aria-pressed", String(ui[k])); request();
}));
$("day").onclick = () => { const on = !document.documentElement.hasAttribute("data-day"); document.documentElement.toggleAttribute("data-day", on); $("day").textContent = on ? "SHOW NIGHT" : "SHOW DAY"; $("day").setAttribute("aria-pressed", String(on)); drawTrack(); };

const tip = $("tip");
function hideTip() { tip.style.display = "none"; }
const fmtN = (v) => v >= 1e12 ? `$${(v / 1e12).toFixed(2)}T` : v >= 1e9 ? `$${(v / 1e9).toFixed(1)}B` : v >= 1e6 ? (v / 1e6).toFixed(1) + "M" : v >= 1e3 ? Math.round(v / 1e3) + "K" : String(Math.round(v));
const esc = (t) => String(t).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const hitCity = (mx, my) => hits.find((h) => mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h)?.city;
function hover(mx, my) {
  const city = hitCity(mx, my);
  const [wx, wy] = cam.toWorld(mx, my);
  const i = grid.cellAt(wx, wy);
  const cell = i >= 0 && world.owner[i] >= 0 ? i : -1;
  if (cell !== state.hoverCell) { state.hoverCell = cell; request(); }
  if (city) {
    const b = BLOCS[cellBloc[city.cell]];
    tip.innerHTML = `<b>${esc(city.name)}</b>${fmtN(city.population)} people · ${esc((city.states || []).join("–"))}<br><span class="k">HELD BY ${esc(b ? b.name.toUpperCase() : "—")} · CLICK FOR CITY VIEW</span>`;
  } else if (cell >= 0) {
    const st = world.states[world.owner[cell]], b = BLOCS[cellBloc[cell]];
    const cov = w.tables.cover?.find?.((t) => t.id === w.cover[cell])?.name || "";
    const rel = w.tables.relief?.find?.((t) => t.id === w.relief[cell])?.name || "";
    const taken = keyed(TAKEN, st.abbr) != null ? ` · taken from ${BLOCS[keyed(TAKEN, st.abbr)].name}` : "";
    tip.innerHTML = `<b>${esc(cov || "Land")}${rel && rel !== "Flat" ? " · " + esc(rel) : ""}</b>${esc(st.name)} · ${Math.round(world.elev[cell]).toLocaleString()} m<br><span class="k">HELD BY ${esc(b ? b.name.toUpperCase() : "—")}${esc(taken.toUpperCase())}</span>`;
  } else { hideTip(); return; }
  tip.style.display = "block";
  const W = canvas.clientWidth, tw = tip.offsetWidth;
  tip.style.left = Math.min(mx + 14, W - tw - 8) + "px"; tip.style.top = (my + 16) + "px";
}
function click(mx, my) {
  const city = hitCity(mx, my);
  if (city) { selectCity(city); return; }
  const [wx, wy] = cam.toWorld(mx, my);
  const i = grid.cellAt(wx, wy);
  if (i >= 0 && world.owner[i] >= 0) {
    const ab = abbrOf[world.owner[i]];
    state.selectedState = state.selectedState === ab ? null : ab; request();
  } else { state.selectedState = null; request(); }
}
function selectCity(c) {
  state.selectedCity = c; state.selectedState = null;
  const b = BLOCS[cellBloc[c.cell]]; // the region holding the city's centre
  const front = FRONTS.find((f) => f[1] === c.id || f[0] === c.id);
  const y = c.yields || {};
  $("p-city").innerHTML = `
    <div class="h">CITY VIEW · METROPOLITAN AREA</div>
    <h3>${esc(c.name)}</h3><div class="full">${esc(c.full || "")}</div>
    ${b ? `<span class="owner"><i style="background:${b.color}"></i>HELD BY ${esc(b.name.toUpperCase())}${keyed(TAKEN, abbrOf[world.owner[c.cell]] ?? "") != null ? " · TAKEN THIS MATCH" : ""}</span>` : ""}
    <div class="stats" style="margin-top:12px">
      <div><small>POPULATION</small><b>${Math.round(c.population).toLocaleString()}</b></div>
      <div><small>GDP ${esc(c.gdp_year || "")}</small><b>${c.gdp ? fmtN(c.gdp) : "—"}</b></div>
      <div><small>MEDIAN INCOME</small><b>${c.median_income ? "$" + Math.round(c.median_income).toLocaleString() : "—"}</b></div>
      <div><small>UNEMPLOYMENT</small><b>${c.unemployment != null ? (c.unemployment * 100).toFixed(1) + "%" : "—"}</b></div>
    </div>
    <div class="h" style="margin-top:14px">YIELDS</div>
    <div class="yields"><div><b>${fmtN(y.food || 0)}</b>FOOD</div><div><b>${fmtN(y.production || 0)}</b>PROD</div><div><b>${fmtN(y.gold || 0)}</b>GOLD</div><div><b>${fmtN(y.science || 0)}</b>SCI</div><div><b>${fmtN(y.culture || 0)}</b>CULT</div></div>
    <div class="h" style="margin-top:14px">IN THIS MATCH</div>
    <p class="note" style="font-size:12.5px;color:var(--ink)">${front ? (front[1] === c.id ? `Under attack by ${esc(BLOCS[front[2]].name)}, ${front[3]} armies on the front.` : `Staging ground for ${esc(BLOCS[front[2]].name)}: ${front[3]} armies.`) : "No front here this season."}</p>
    <p class="note">Population, GDP, income, unemployment and yields are the real figures from usaciv’s data.</p>`;
  showTab("city"); request();
}
function showTab(t) {
  $("t-disp").setAttribute("aria-selected", String(t === "disp")); $("t-city").setAttribute("aria-selected", String(t === "city"));
  $("p-disp").hidden = t !== "disp"; $("p-disp").style.display = t === "disp" ? "flex" : "none"; $("p-city").hidden = t !== "city";
}
$("t-disp").onclick = () => showTab("disp");
$("t-city").onclick = () => { if (!state.selectedCity) selectCity(cityById.get("38300") ?? bigCity); else showTab("city"); };

// ---------------- moment clock + directive ----------------
const ta = $("dir"), cnt = $("cnt"), sendB = $("send");
const upd = () => { cnt.textContent = `${ta.value.length} / 140`; };
ta.addEventListener("input", upd); upd();
let momentT = 15, season = 24, clockS = 161;
function ring() {
  const f = momentT / 15, c = 2 * Math.PI * 16;
  $("ring").innerHTML = `<circle cx="20" cy="20" r="16" fill="none" stroke="rgba(229,83,63,.25)" stroke-width="4"/><circle cx="20" cy="20" r="16" fill="none" stroke="#e5533f" stroke-width="4" stroke-dasharray="${(c * f).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 20 20)"/><text x="20" y="24.5" text-anchor="middle" font-family="IBM Plex Mono,monospace" font-weight="600" font-size="12" fill="#e5533f">${Math.ceil(momentT)}</text>`;
}
sendB.onclick = () => {
  const txt = ta.value.trim(); if (!txt) return;
  DISPATCHES.unshift({ s: `S${season} · ATLANTIC · YOU · DIRECTIVE`, you: 1, h: `You sent: “${esc(txt)}”. <b>Tidewater accepted it</b>: it fits line 2 of your Mandate.` });
  renderDispatches(); showTab("disp"); sendB.disabled = true; sendB.textContent = "SENT · WAITING FOR NEXT MOMENT";
};
// The header clock says what it counts: a countdown before a live match, the season during it, the final season after it.
const mmss = (s) => { s = Math.max(0, Math.floor(s)); const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60); return (h ? h + ":" + String(m).padStart(2, "0") : String(m).padStart(2, "0")) + ":" + String(s % 60).padStart(2, "0"); };
function tickClock() {
  let label = "MATCH CLOCK", value = `${String(Math.floor(clockS / 60)).padStart(2, "0")}:${String(clockS % 60).padStart(2, "0")}`;
  if (META && META.kind === "live") {
    if (META.missing) { label = "MATCH"; value = "NOT FOUND"; }
    else if (META.status === "ended") { label = "FINAL"; value = `S${META.season}`; }
    else if (META.status === "live") { label = "SEASON"; value = `${META.season} OF ${META.seasons || 40}`; }
    else if (META.startsAt) { const left = META.startsAt - Date.now() / 1000; label = left > 0 ? "STARTS IN" : "STARTING"; value = left > 0 ? mmss(left) : "NOW"; }
    else { label = "WAITING"; value = "TO START"; }
  } else if (META) { label = META.over ? "FINAL" : "SEASON"; value = META.over ? `S${META.season}` : `${META.season} OF 40`; }
  $("clocklbl").textContent = label; $("clock").textContent = value;
}
setInterval(() => {
  clockS = clockS > 0 ? clockS - 1 : 300;
  tickClock();
  momentT -= 1;
  if (momentT <= 0) { momentT = 15; season += 1; $("mlabel").textContent = `MOMENT · SEASON ${season}`; sendB.disabled = false; sendB.textContent = "SEND DIRECTIVE"; }
  ring();
}, 1000);
ring(); tickClock();

// ---------------- season track ----------------
const SERIES = META ? META.series : (() => { const out = [[], [], [], []], v = [25, 25, 25, 25];
  for (let s = 1; s <= 23; s++) { v[0] += Math.sin(s * .7) * .9 - (s > 15 ? .5 : 0); v[1] += Math.cos(s * .5) * .8 + (s > 12 ? .45 : 0); v[2] += Math.sin(s * .9 + 1) * .7 - .35; v[3] += Math.cos(s * .4 + 2) * .6 + .33;
    const t = v[0] + v[1] + v[2] + v[3]; for (let i = 0; i < 4; i++) out[i].push(v[i] / t * 100); }
  const fin = BLOCS.map((b) => b.score); for (let i = 0; i < 4; i++) { const d = fin[i] - out[i][22]; for (let s = 0; s < 23; s++) out[i][s] += d * s / 22; } return out; })();
function drawTrack() {
  const cv = $("trk"), r = cv.getBoundingClientRect(), k = Math.min(devicePixelRatio || 1, 2);
  cv.width = Math.max(1, r.width * k); cv.height = Math.max(1, r.height * k);
  const c = cv.getContext("2d"); c.setTransform(k, 0, 0, k, 0, 0);
  const W = r.width, H = r.height, ink = getComputedStyle(document.documentElement).getPropertyValue("--dim").trim() || "#93a898";
  const x0 = 4, x1 = W - 14, sx = (s) => x0 + (x1 - x0) * (s - 1) / ((META?.seasons || 40) - 1), y0 = H - 14, yt = 4;
  if (!SERIES[0]?.length) return;
  const all = SERIES.flatMap((d) => d.slice(META && META.kind !== "live" ? 4 : 0)), mid = (Math.min(...all) + Math.max(...all)) / 2, half = Math.max((Math.max(...all) - Math.min(...all)) / 2 + 1, META ? 5 : 0), lo = mid - half, hi = mid + half, sy = (v) => y0 - (y0 - yt) * (Math.min(hi, Math.max(lo, v)) - lo) / (hi - lo);
  const N = Math.max(1, SERIES[0]?.length ?? 1);
  c.fillStyle = "rgba(127,150,135,.08)"; c.fillRect(sx(N), yt, x1 - sx(N), y0 - yt);
  c.strokeStyle = ink; c.globalAlpha = .5; c.beginPath(); c.moveTo(x0, y0); c.lineTo(x1, y0); c.stroke(); c.globalAlpha = 1;
  c.font = '500 9px "IBM Plex Mono",monospace'; c.fillStyle = ink;
  // The NOW / END label stays inside the canvas. On phones the track is too short for it beside the lines: it sits in the axis row instead.
  const lbl = META ? (META.over ? "END · S" : "S") + META.season : "NOW · S23", tw = c.measureText(lbl).width, narrow = matchMedia("(max-width:820px)").matches;
  const lx = narrow ? Math.max(x0, Math.min(sx(N) - 2, W - tw - 1)) : Math.min(sx(N) + 5, W - tw - 2), ly = narrow ? H - 2 : yt + 30;
  [1, 10, 20, 30, 40].forEach((s) => { const tx = sx(s) - 3; if (!narrow || tx + 12 < lx - 4 || tx > lx + tw + 4) c.fillText(String(s), tx, H - 2); });
  SERIES.forEach((d, i) => { c.strokeStyle = BLOCS[i].color; c.lineWidth = BLOCS[i].you ? 2.6 : 1.6; c.beginPath(); d.forEach((v, j) => c[j ? "lineTo" : "moveTo"](sx(j + 1), sy(v))); c.stroke(); c.fillStyle = BLOCS[i].color; c.beginPath(); c.arc(sx(N), sy(d[N - 1]), BLOCS[i].you ? 3.5 : 2.5, 0, 7); c.fill(); });
  if (!META) [1, 10, 20, 30].forEach((s, j) => { const x = sx(s), y = yt + 5; c.beginPath(); c.moveTo(x, y - 5); c.lineTo(x + 5, y); c.lineTo(x, y + 5); c.lineTo(x - 5, y); c.closePath(); if (j < 3) { c.fillStyle = "#e5533f"; c.fill(); } else { c.strokeStyle = "#e5533f"; c.stroke(); } });
  (META ? META.wars : [[14, 1], [22, 3]]).forEach(([s, b]) => { const x = sx(s), y = yt + 16; c.fillStyle = BLOCS[b].color; c.beginPath(); c.moveTo(x, y - 5); c.lineTo(x + 5, y + 4); c.lineTo(x - 5, y + 4); c.closePath(); c.fill(); });
  c.strokeStyle = ink; c.setLineDash([2, 2]); c.beginPath(); c.moveTo(sx(N), yt); c.lineTo(sx(N), y0); c.stroke(); c.setLineDash([]);
  if (!narrow && lx < sx(N)) { c.fillStyle = getComputedStyle(document.documentElement).getPropertyValue("--panel").trim() || "#17241c"; c.fillRect(lx - 3, ly - 9, tw + 6, 12); }
  c.fillStyle = ink; c.fillText(lbl, lx, ly);
}

// ---------------- recorded match: spectator panels ----------------
if (META && META.kind !== "live") {
  const lead = BLOCS[META.lead], names = ["DOMINION", "ASCENDANCY", "RENOWN", "PROSPERITY", "CONCORD"];
  const order = [3, 0, 2, 1, 4], esc2 = esc;
  document.querySelector(".meta").textContent = `RECORDED MATCH · SEED ${META.seed} · ${CNAME} · SEASON ${META.season}`;
  document.querySelector(".left .h").textContent = "RECORDED MATCH"; document.querySelector(".track .h2 span").textContent = "SEASONS 1–40 · ▲ WAR DECLARED";
  document.querySelector(".mandate").innerHTML = `<div class="t">${esc2(lead.name)} ${META.over ? "won" : "leads"}</div><p>${META.over ? (META.outcome ? `Victory by ${esc2(META.outcome.path)} in season ${META.season}.` : `Won on score after season ${META.season}.`) : `Season ${META.season}.`} Four scripted house agents played this match. Every move is replayed through the same engine the game server runs.</p>`;
  document.querySelector(".moment").style.display = "none";
  const hs = document.querySelectorAll(".left .h"); hs[hs.length - 1].textContent = `VICTORY PATHS · ${lead.name.toUpperCase()}`;
  const rows = document.querySelectorAll(".vp > div");
  order.forEach((p, i) => { const v = Math.round(Math.min(1, META.progress[p]) * 100), r = rows[i]; r.firstElementChild.textContent = names[p]; r.querySelector("u").style.width = v + "%"; r.lastElementChild.textContent = v + "%"; });
  rows.forEach((r) => r.classList.remove("lead")); [...rows].reduce((a, r) => (parseInt(r.lastElementChild.textContent) > parseInt(a.lastElementChild.textContent) ? r : a)).classList.add("lead");
  document.querySelector(".left > .note").textContent = "A recording of a real match. Terrain, borders and cities are real data.";
}

// ---------------- live server match (?match=<id>) ----------------
// Race to victory: every seat's closest path, so a rival about to win is visible before it does.
const PATHN = { dominion: "Dominion", ascendancy: "Ascendancy", renown: "Renown", prosperity: "Prosperity", concord: "Concord" };
function raceBoard() {
  let el = $("race");
  if (!el) { el = document.createElement("div"); el.id = "race"; document.querySelector(".mandate").after(el); }
  const rows = (META.blocs ?? []).filter((b) => b.alive !== false).map((b) => ({ b, c: closest(b), k: BLOCS.findIndex((x) => x.seat === b.seat) })).filter((r) => r.c && r.k >= 0).sort((x, y) => y.c.value - x.c.value);
  el.hidden = !rows.length;
  el.innerHTML = `<div class="h">RACE TO VICTORY</div>` + rows.map(({ b, c, k }) => { const v = Math.round(c.value * 100), hot = v >= 80;
    return `<div class="rrow${hot ? " hot" : ""}${BLOCS[k].you ? " you" : ""}"><span class="rn"><i style="background:${BLOCS[k].color}"></i>${esc(BLOCS[k].short)}</span><span class="rp">${PATHN[c.path] ?? c.path}</span><span class="rb"><u style="width:${v}%;background:${hot ? "#f0503b" : BLOCS[k].color}"></u></span><b>${v}%</b></div>`; }).join("") + `<p class="note">Each seat's closest victory path. Red means one more push wins it.</p>`;
}
const ord = (p) => (p ? p + (p % 10 === 1 && p !== 11 ? "st" : p % 10 === 2 && p !== 12 ? "nd" : p % 10 === 3 && p !== 13 ? "rd" : "th") : "");
// Order of Battle (header cards), the Dossier (left panel) and the follow list for viewers without a seat.
function whoPanels() {
  const on = META.status === "live" || META.status === "ended", f = focusK(), mineK = BLOCS.findIndex((b) => b.you);
  const oob = $("oob"); oob.hidden = !on; document.documentElement.classList.toggle("oobon", on);
  oob.innerHTML = on ? BLOCS.map((b, k) => { const t = k === mineK ? "YOU" : k === f ? "FOLLOWING" : "";
    return `<div class="oc${t ? " me" : ""}${f >= 0 && !t ? " dim" : ""}"><i style="background:${b.color}"></i><div style="min-width:0"><div class="k">${esc(b.seat.toUpperCase())} · ${b.kind === "player" ? "PLAYER" : "HOUSE"}${t ? `<em>${t}</em>` : ""}</div><div class="n">${esc(b.name)}</div><div class="w">${esc(b.who ?? "")}</div></div><div class="r"><b>${esc(ord(b.place).toUpperCase())}</b><span>${b.score.toFixed(1)}% land</span></div></div>`; }).join("") : "";
  const d = $("dossier"); d.hidden = !on;
  if (!on) return;
  const regions = (k) => { const seen = new Set(); (blocCells[k] ?? []).forEach((i) => seen.add(world.owner[i])); return seen.size; };
  if (f < 0) {
    d.innerHTML = `<div class="dos-k">WATCHING · NO SIDE YET</div><p class="note">Pick a bloc and the map follows it. Players' agents and house agents are marked.</p><div class="follow">${BLOCS.map((b, k) => `<button type="button" data-follow="${k}"><i style="background:${b.color}"></i><div style="min-width:0"><b>${esc(b.name)}</b><small>${esc(b.who ?? "")}</small></div><span>${esc(ord(b.place))}</span></button>`).join("")}</div>`;
  } else {
    const b = BLOCS[f], you = f === mineK, capName = b.capitalName || (b.capital ? (geo?.regionName(b.capital) ?? String(b.capital)) : "");
    d.innerHTML = `<div class="dos-k">${you ? "YOU ARE PLAYING AS" : "YOU'RE FOLLOWING"}</div><div class="dos-n"><span class="sw" style="background:${b.color}"></span><div style="min-width:0"><div class="nm">${esc(b.name)}</div><div class="by">${esc(b.seat)} bloc · ${esc(b.who ?? "")}</div></div></div>
      <dl>${b.place ? `<dt>Rank</dt><dd><b>${esc(ord(b.place))}</b> of ${BLOCS.length}</dd>` : ""}${capName ? `<dt>Capital</dt><dd>${esc(capName)}</dd>` : ""}<dt>Land</dt><dd>${b.score.toFixed(1)}% · ${regions(f)} of ${world.states.length} regions</dd>${b.last ? `<dt>Last</dt><dd>${esc(b.last)}</dd>` : ""}</dl>
      <button type="button" class="dos-b" data-find="1">⌖ Find ${you ? "me" : "them"} on the map</button>${you ? "" : '<button type="button" class="dos-b g" data-follow="-1">Follow another bloc</button>'}`;
  }
  $("zme").hidden = f < 0; $("zme").textContent = mineK >= 0 ? "⌖ ME" : "⌖ THEM";
}
document.addEventListener("click", (e) => {
  const t = e.target.closest?.("[data-follow],[data-find]"); if (!t || !isLive()) return;
  if (t.dataset.find) return flyToBloc(focusK());
  followK = Number(t.dataset.follow); buildBlocs(); livePanels(); refresh(); if (followK >= 0) flyToBloc(followK); else home(true);
});
$("zme").onclick = () => { const f = focusK(); if (f >= 0) flyToBloc(f); };
function livePanels() {
  const lead = BLOCS[META.lead], seasons = META.seasons || 40, mine = BLOCS.find((x) => x.you);
  const title = META.missing ? "No such match" : META.status === "ended" ? "Match over" : META.status === "waiting" ? "Waiting to start" : "Live match";
  document.querySelector(".meta").textContent = `${META.status === "live" ? "LIVE" : META.status === "ended" ? "ENDED" : "MATCH"} · ${esc(META.id)} · ${CNAME}${META.season ? ` · SEASON ${META.season}/${seasons}` : ""}`;
  document.querySelector(".sheet").textContent = `${CNAME} · ${META.status === "live" ? "LIVE MATCH" : META.status === "ended" ? "MATCH ENDED" : "WAITING"}`;
  const when = META.startsAt ? new Date(META.startsAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "";
  document.querySelector(".mandate").innerHTML = `<div class="t">${title}</div><p>${META.missing ? "The server does not know this match id." : META.status === "waiting" ? `The match starts${when ? " at " + when : " soon"}. This page follows it as soon as it begins.` : META.status === "ended" ? (META.replay ? "Replayed season by season with every map reaction." : `The match is over. <a class="replay" href="?match=${encodeURIComponent(META.id)}&replay=1${mine ? "&seat=" + encodeURIComponent(mine.seat) : ""}">Replay it season by season</a>.`) : (META.blocs ? `${esc(lead?.name ?? "")} leads on score${META.landLead !== META.lead && BLOCS[META.landLead] ? `; ${esc(BLOCS[META.landLead].name)} holds the most land` : " and holds the most land"}. The map updates every season.` : `${esc(lead?.name ?? "")} holds the most land. The map updates every season.`)}</p>`;
  raceBoard(); whoPanels();
  const chips = $("chips"); chips.innerHTML = (META.status === "live" || META.status === "ended" ? BLOCS : []).map((b) => `<span class="chip${b.you ? " you" : ""}"${b.you ? " title=\"The bloc you came to watch\"" : ""}><i style="background:${b.color}"></i>${b.short}${b.you ? ' <span class="yt">YOU</span>' : ""} <b>${b.score.toFixed(1)}</b></span>`).join("");
  document.documentElement.classList.add("ready");
}
// Sample story and replays: say what the map is, and on phones show who is winning (a compact Order of Battle, by score).
if (!isLive()) {
  document.querySelector(".sheet").textContent = `${CNAME} · ${META ? `REPLAY · SEED ${META.seed}` : "EXAMPLE MATCH"}`;
  const oob = $("oob"); oob.classList.add("mini"); oob.hidden = false;
  oob.innerHTML = [...BLOCS].sort((a, b) => b.score - a.score).map((b, k) => `<div class="oc${b.you ? " me" : ""}"><i style="background:${b.color}"></i><div style="min-width:0"><div class="k">${ord(k + 1).toUpperCase()}${b.you ? "<em>YOU</em>" : ""}</div><div class="n">${esc(b.name)}</div></div><div class="r"><b>${b.score.toFixed(1)}</b></div></div>`).join("");
}
if (META && META.kind === "live") {
  document.querySelector(".left .h").textContent = "WATCHING";
  document.querySelector(".moment").style.display = "none";
  const hs = document.querySelectorAll(".left .h"); hs[hs.length - 1].style.display = "none"; document.querySelector(".vp").style.display = "none";
  document.querySelector(".left > .note").textContent = "Territory share per bloc. The terrain, borders and cities are real data.";
  document.querySelector(".track .h2 span").textContent = "SEASONS · TERRITORY SHARE BY BLOC";
  livePanels();
  if (!document.documentElement.classList.contains("embed") && !META.missing) mountOwner({ id: META.id, host: document.querySelector(".left") });
  await startReactions();
  // Finished match: a timeline card from the end-of-match summary (quietly absent if the server has none).
  let tlDone = false;
  const timeline = async () => {
    if (tlDone || META.status !== "ended" || document.documentElement.classList.contains("embed")) return; tlDone = true;
    const sm = await loadSummary(META.id); if (!sm) return;
    renderSummary({ summary: sm, seasons: META.seasons || 40, name: (c) => BLOCS.find((b) => b.seat === c)?.name ?? c, host: document.querySelector(".left"), replayUrl: `${location.origin}${location.pathname}?match=${encodeURIComponent(META.id)}&replay=1` });
  };
  timeline();
  MATCH.onChange(() => { tickClock(); buildBlocs(); livePanels(); renderDispatches(); drawTrack(); refresh(); timeline(); });
}

// ---------------- Map Reactions ----------------
async function startReactions() {
  const regions = await fetch(new URL("regions.json", DATA)).then((r) => r.json()).catch(() => []);
  geo = geoFromBoard({ world, grid, regions, seatOfCell: (i) => BLOCS[cellBloc[i]]?.seat ?? null, seatInfo: (seat) => BLOCS.find((b) => b.seat === seat) });
  const capitalOf = (seat) => (META.blocs ?? []).find((b) => b.seat === seat)?.capital ?? null;
  reactions = createReactions({ geo, capital: capitalOf, reducedMotion: reduced, onCommit: () => { buildBlocs(); refresh(); }, request });
  reactions.setSeats(() => BLOCS.filter((b) => (META.blocs ?? []).find((x) => x.seat === b.seat)?.alive !== false).map((b) => b.seat));
  MATCH.onPoll((prev, next, events) => {
    const list = deriveReactions(prev, next, events);
    if (!list.length) return;
    reactions.pushAll(list);
    for (const e of list) attachDispatch(e);
  });
  // Dispatches: a tap replays that moment on the map.
  $("p-disp").addEventListener("click", (e) => { const el = e.target.closest(".disp[data-i]"); if (el) replayDispatch(+el.dataset.i); });
  $("p-disp").addEventListener("keydown", (e) => { if (e.key !== "Enter" && e.key !== " ") return; const el = e.target.closest(".disp[data-i]"); if (el) { e.preventDefault(); replayDispatch(+el.dataset.i); } });
  const lenses = document.querySelector(".lenses"), b = document.createElement("button");
  b.type = "button"; b.dataset.lens = "director"; b.setAttribute("aria-pressed", "true"); b.textContent = "DIRECTOR"; b.title = "The camera follows each event, then returns to the whole country";
  b.addEventListener("click", () => { ui.director = !ui.director; b.setAttribute("aria-pressed", String(ui.director)); if (!ui.director) { directed = null; wentHome = true; } });
  lenses.appendChild(b);
  if (new URLSearchParams(location.search).get("gallery") === "1") gallery();
}
function replayDispatch(i) {
  const d = DISPATCHES[i]; if (!d?.ev) return;
  lastTouch = -1e9; directed = null; reactions.replay(d.ev); request();
}
const fmtP = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? Math.round(n / 1e3) + "K" : String(Math.round(n || 0)));
const OFFERS = { peace: "peace", ceasefire: "a ceasefire", border_truce: "a border truce", fund_coalition: "a fund coalition", alliance: "an alliance", corridor_pact: "a corridor pact", aid_transfer: "aid", tribute: "tribute", defense_pact: "a defense pact", peace_treaty: "a peace treaty", embargo: "an embargo" };
// Captures and statements already have a dispatch line (live-source.js): give it the reaction. Everything else gets one.
let lastShockSeason = -1;
function attachDispatch(e) {
  if (e.kind === "offer" && !e.accepted && !["alliance", "peace", "tribute"].includes(e.offer)) return;
  if (e.kind === "shock") { if (e.season === lastShockSeason) return; lastShockSeason = e.season; }
  const bi = (seat) => BLOCS.findIndex((b) => b.seat === seat), nm = (seat) => { const x = BLOCS[bi(seat)]; return x ? esc(x.name) + (x.you ? " (you)" : x.kind === "house" ? " (house)" : "") : esc(seat); }, rn = (r) => esc(geo.regionName(r));
  if (e.kind === "capture") { const d = DISPATCHES.find((x) => x.region === e.region && !x.ev); if (d) d.ev = e; return; }
  if (e.kind === "statement") { const d = DISPATCHES.find((x) => x.statement === e.seat && !x.ev); if (d) d.ev = e; return; }
  const text = {
    season: () => null,
    capital: () => `${nm(e.seat)} takes ${nm(e.other)}'s capital, ${rn(e.region)} · ${fmtP(geo.population(e.region))} people.`,
    eliminated: () => `${nm(e.seat)} is out of the match.`,
    war: () => e.broke ? `${nm(e.seat)} breaks its pact and goes to war with ${nm(e.other)}.` : `${nm(e.seat)} declares war on ${nm(e.other)}.`,
    peace: () => `${nm(e.seat)} and ${nm(e.other)} agree ${OFFERS[e.offer] ?? "peace"}.`,
    offer: () => `${nm(e.seat)} offers ${nm(e.other)} ${OFFERS[e.offer] ?? "a deal"}${e.accepted == null ? "." : e.accepted ? ": accepted." : ": declined."}`,
    shock: () => `${({ storm: "A storm", flood: "A flood", quake: "An earthquake", fire: "Wildfire", drought: "Drought" })[e.hazard] ?? "A hazard"} hits ${rn(e.region)}${e.avoided > 0.05 ? `; defences stopped ${Math.round(e.avoided * 100)}% of the damage` : " with no defences built"}.`,
    threat: () => `Warning: ${nm(e.seat)} is ${Math.round(e.value * 100)}% of the way to a ${PATHN[e.path] ?? e.path} victory.`,
    overtaken: () => `${nm(e.seat)} overtakes ${nm(e.other)} for the lead.`,
    stage: () => `${nm(e.seat)} reaches Frontier stage ${e.stage} of ${e.of ?? 5}.`,
    renown: () => `People are moving to ${nm(e.seat)}: Renown ${Math.round((e.permille ?? 0) / 10)}% of the way to victory.`,
    prosperity: () => `${nm(e.seat)} holds the prosperity line: ${e.streak} of ${e.need} seasons.`,
    victory: () => null, moment: () => null,
  }[e.kind]?.();
  if (!text) { if (e.kind === "victory") { const d = DISPATCHES.find((x) => x.final); if (d) d.ev = e; } return; }
  const k = bi(e.seat);
  MATCH.dispatch({ s: MATCH.label ? MATCH.label(e.season, k) : `S${e.season} · ${BLOCS[k]?.short ?? "MATCH"}`, h: `<b>${text}</b>`, ev: e, kind: e.kind, seat: k, you: k >= 0 && BLOCS[k].you ? 1 : 0 });
}
// &gallery=1: every reaction in turn on the current board, for demos and design review.
function gallery() {
  MATCH.stop();
  const seats = BLOCS.map((b) => b.seat), A = seats[0], B = seats[1] ?? seats[0], C = seats[2] ?? A;
  const regionOf = (seat, k = 0) => geo.biggest(seat, k + 1)[k];
  const border = () => { for (const a of seats) for (const b of seats) if (a !== b && geo.border(a, b).length) return [a, b]; return [A, B]; };
  const [p, q] = border(), target = geo.regionsOf(q).sort((x, y) => { const c = geo.centroid(geo.regionsOf(p)[0] ?? x); return Math.hypot(...geo.centroid(x).map((v, i) => v - c[i])) - Math.hypot(...geo.centroid(y).map((v, i) => v - c[i])); })[0];
  const from = geo.regionsOf(p).sort((x, y) => Math.hypot(...geo.centroid(x).map((v, i) => v - geo.centroid(target)[i])) - Math.hypot(...geo.centroid(y).map((v, i) => v - geo.centroid(target)[i])))[0];
  const S = META.season || 12;
  const list = [
    { kind: "season", season: S, changed: [{ region: target, seat: p, other: q }, { region: regionOf(C, 2), seat: A, other: C }] },
    { kind: "capture", season: S, seat: p, other: q, region: target, via: from },
    { kind: "capital", season: S, seat: p, other: q, region: (META.blocs ?? []).find((b) => b.seat === q)?.capital ?? regionOf(q) },
    { kind: "eliminated", season: S, seat: C, last: regionOf(C) },
    { kind: "war", season: S, seat: p, other: q },
    { kind: "peace", season: S, seat: p, other: q, offer: "ceasefire" },
    { kind: "offer", season: S, seat: A, other: C, offer: "alliance", accepted: false },
    { kind: "statement", season: S, seat: B, text: "Our border is quiet. Let it stay that way, and nobody needs to march." },
    { kind: "shock", season: S, region: regionOf(A, 1), hazard: "storm", avoided: 0.3 },
    { kind: "overtaken", season: S, seat: B, other: A, scores: [31, 30] },
    { kind: "threat", season: S, seat: C, path: "renown", value: 0.9 },
    { kind: "stage", season: S, seat: C, stage: 3, of: 5 },
    { kind: "renown", season: S, seat: A, permille: 760 },
    { kind: "prosperity", season: S, seat: B, streak: 2, need: 3 },
    { kind: "moment", season: S, seat: A, secs: 90 },
    { kind: "victory", season: S, seat: A, path: "prosperity" },
  ];
  let k = 0; const next = () => { if (k >= list.length) return; const e = list[k++]; attachDispatch(e); renderDispatches(); lastTouch = -1e9; reactions.replay(e); setTimeout(next, e.kind === "victory" ? 7000 : 5600); };
  setTimeout(next, 1500);
}

// ---------------- start ----------------
let visible = true;
// Browsers may drop the memory of an off-screen canvas while the map is scrolled out of view or the tab is hidden.
// Rebuild the cached terrain layer whenever the map comes back, so it never shows overlays on a blank sea.
const refresh = () => { cache.vp = null; request(); };
// Browsers can also throw away the art sprites (land, cities, banners) under memory pressure, which left a finished
// match showing only water after the reset button. Repaint every cached bitmap from scratch when the page comes
// back, when a canvas context is restored, and on reset.
function repaintAll() { clearSprites(); clearCitySprites(); clearBannerSprites(); clearIconCache(); refresh(); drawTrack(); }
document.addEventListener("visibilitychange", () => { if (!document.hidden) repaintAll(); });
canvas.addEventListener("contextrestored", repaintAll);
cache.cv.addEventListener?.("contextrestored", repaintAll);
if ("IntersectionObserver" in window) new IntersectionObserver((es) => { const was = visible; visible = es[0].isIntersecting; if (visible) { if (!was) refresh(); request(); startIntro(); } }).observe(canvas);
new ResizeObserver(() => { resize(); drawTrack(); }).observe(canvas);
$("loading").remove();
resize(); drawTrack();
// open on the Atlantic theatre: your fronts
function startIntro() {
  if (document.documentElement.classList.contains("embed") || (META && META.kind === "live") || matchMedia("(max-width:820px)").matches) return; // landing page, live matches and phones keep the whole-country view
  if (introTimer || introDone || touched || cam.w <= 200) return;
  introTimer = setTimeout(() => { introDone = true; if (!touched) opening(1400); }, 900);
}
startIntro();
