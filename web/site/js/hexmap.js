// Small canvas renderer for the US hex map used by the landing-page sections: four blocs of real states,
// a cached base layer of hexes and per-frame overlays (arrows, pulses, labels). No dependencies.
import { US } from "./us-hex.js";

const AL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const R = US.R, W = Math.sqrt(3) * R, H = 1.5 * R;
export const DPR = Math.min(2, window.devicePixelRatio || 1);
export const STILL = matchMedia("(prefers-reduced-motion: reduce)").matches;

// Blocs as in the live board: West, Central, Great Lakes, Atlantic (the visitor's seat).
export const BLOCS = [
  { n: "West", c: "#5b93e6" }, { n: "Central", c: "#f0a72e" },
  { n: "Great Lakes", c: "#b783e0" }, { n: "Atlantic", c: "#f0503b" },
];
export const YOU = 3;
export const STATE_BLOC = { WA: 0, OR: 0, CA: 0, NV: 0, ID: 0, MT: 0, WY: 0, UT: 0,
  AZ: 1, CO: 1, NM: 1, TX: 1, OK: 1, KS: 1, NE: 1, SD: 1, ND: 1, AR: 1, LA: 1, TN: 1,
  MN: 2, IA: 2, MO: 2, WI: 2, IL: 2, MI: 2, IN: 2, OH: 2, KY: 2,
  ME: 3, NH: 3, VT: 3, MA: 3, RI: 3, CT: 3, NY: 3, NJ: 3, PA: 3, DE: 3, MD: 3, DC: 3, VA: 3, WV: 3, NC: 3, SC: 3, GA: 3, FL: 3, AL: 3, MS: 3 };

export const CX = [], CY = [], TEX = [], BASE = [], GI = [], CELLS = {};
for (let i = 0; i < US.cells.length; i++) {
  const ch = US.cells[i];
  if (ch === ".") continue;
  const st = US.states[AL.indexOf(ch)], r = (i / US.cols) | 0, c = i % US.cols, n = CX.length;
  GI.push(i); CX.push(W * (c + 0.5 * (r & 1))); CY.push(H * r);
  BASE.push(STATE_BLOC[st] ?? -1);
  TEX.push((Math.imul(i ^ 0x9e3779b9, 2654435761) >>> 0) % 5 === 0 ? 1 : 0);
  (CELLS[st] = CELLS[st] || []).push(n);
}
export const N = CX.length;
let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
for (let i = 0; i < N; i++) { x0 = Math.min(x0, CX[i]); x1 = Math.max(x1, CX[i]); y0 = Math.min(y0, CY[i]); y1 = Math.max(y1, CY[i]); }
x0 -= R; y0 -= R; x1 += R; y1 += R;
const BW = x1 - x0, BH = y1 - y0;

const CITY = {};
US.cities.forEach((c) => { CITY[c.n] = c; });
export const city = (n) => [CITY[n].x, CITY[n].y];
export const nearestCity = (x, y) => { let b = null, d = Infinity; US.cities.forEach((c) => { const e = (c.x - x) ** 2 + (c.y - y) ** 2; if (e < d) { d = e; b = c; } }); return b.n; };
export const CAPITALS = ["Los Angeles", "Dallas", "Chicago", "Washington"].map(city);
export const CAPITAL_NAMES = ["Los Angeles", "Dallas", "Chicago", "Washington"];

const UC = [];
for (let k = 0; k < 6; k++) { const a = ((60 * k - 30) * Math.PI) / 180; UC.push([Math.cos(a), Math.sin(a)]); }
const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
export function mix(a, b, t) { const A = rgb(a), B = rgb(b); return `rgb(${A.map((v, i) => Math.round(v + (B[i] - v) * t)).join(",")})`; }
export function rgba(c, a) { return `rgba(${rgb(c).join(",")},${a})`; }
export const LAND = ["#22362a", "#273e30"];

export class HexMap {
  constructor(cv, fill) {
    this.cv = cv; this.ctx = cv.getContext("2d");
    this.base = document.createElement("canvas"); this.bctx = this.base.getContext("2d");
    this.owner = Int8Array.from(BASE); this.fill = fill; this.dirty = true; this.w = 0; this.h = 0; this.trans = [];
  }
  size() {
    const w = this.cv.clientWidth, h = this.cv.clientHeight;
    if (!w || !h) return false;
    if (w !== this.w || h !== this.h) {
      this.w = w; this.h = h;
      this.cv.width = this.base.width = Math.round(w * DPR);
      this.cv.height = this.base.height = Math.round(h * DPR);
      const pad = Math.max(4, w * 0.02), k = Math.min((w - 2 * pad) / BW, (h - 2 * pad) / BH);
      this.k = k; this.ox = (w - BW * k) / 2 - x0 * k; this.oy = (h - BH * k) / 2 - y0 * k; this.dirty = true;
    }
    return true;
  }
  P(p) { return [this.ox + p[0] * this.k, this.oy + p[1] * this.k]; }
  setFill(f) { this.fill = f; this.dirty = true; }
  reset() { this.owner.set(BASE); this.trans = []; this.dirty = true; }
  // Hand cells `ids` to bloc `to`, spreading in list order over `dur` ms.
  flip(ids, to, now, dur) { this.trans.push({ ids, to, t0: now, dur, done: 0 }); }
  share() { const n = [0, 0, 0, 0]; let t = 0; for (let i = 0; i < N; i++) { const o = this.owner[i]; if (o >= 0) { n[o]++; t++; } } return n.map((v) => v / t); }
  drawBase() {
    const c = this.bctx, groups = new Map(), r = R * this.k * 0.93;
    c.setTransform(DPR, 0, 0, DPR, 0, 0); c.clearRect(0, 0, this.w, this.h);
    for (let i = 0; i < N; i++) {
      const col = this.fill(i, this.owner[i]);
      if (!col) continue;
      let p = groups.get(col);
      if (!p) { p = new Path2D(); groups.set(col, p); }
      const x = this.ox + CX[i] * this.k, y = this.oy + CY[i] * this.k;
      p.moveTo(x + UC[0][0] * r, y + UC[0][1] * r);
      for (let j = 1; j < 6; j++) p.lineTo(x + UC[j][0] * r, y + UC[j][1] * r);
      p.closePath();
    }
    groups.forEach((p, col) => { c.fillStyle = col; c.fill(p); });
    this.dirty = false;
  }
  draw(now, overlay) {
    if (!this.size()) return;
    this.trans = this.trans.filter((tr) => {
      const f = Math.min(1, Math.max(0, (now - tr.t0) / tr.dur)), n = Math.floor(f * tr.ids.length);
      for (let j = tr.done; j < n; j++) this.owner[tr.ids[j]] = tr.to;
      if (n > tr.done) { tr.done = n; this.dirty = true; }
      return f < 1;
    });
    if (this.dirty) this.drawBase();
    const c = this.ctx;
    c.setTransform(DPR, 0, 0, DPR, 0, 0); c.clearRect(0, 0, this.w, this.h);
    c.drawImage(this.base, 0, 0, this.w, this.h);
    if (overlay) overlay(c, this, now);
  }
}

export function arrow(c, m, a, b, col, f, wd = 2.5) {
  const p = m.P(a), q = m.P(b), mx = (p[0] + q[0]) / 2, my = (p[1] + q[1]) / 2 - Math.hypot(q[0] - p[0], q[1] - p[1]) * 0.22;
  f = Math.max(0, Math.min(1, f));
  const pts = [];
  for (let i = 0; i <= 24 * f; i++) { const t = i / 24, u = 1 - t; pts.push([u * u * p[0] + 2 * u * t * mx + t * t * q[0], u * u * p[1] + 2 * u * t * my + t * t * q[1]]); }
  if (pts.length < 2) return;
  c.save(); c.strokeStyle = col; c.fillStyle = col; c.lineWidth = wd; c.lineCap = "round"; c.shadowColor = "rgba(0,0,0,.6)"; c.shadowBlur = 4;
  c.beginPath(); pts.forEach((pt, i) => (i ? c.lineTo(pt[0], pt[1]) : c.moveTo(pt[0], pt[1]))); c.stroke();
  const e = pts[pts.length - 1], d = pts[pts.length - 2], an = Math.atan2(e[1] - d[1], e[0] - d[0]), s = 7 + wd;
  c.beginPath(); c.moveTo(e[0] + Math.cos(an) * s * 0.6, e[1] + Math.sin(an) * s * 0.6);
  c.lineTo(e[0] + Math.cos(an + 2.5) * s, e[1] + Math.sin(an + 2.5) * s); c.lineTo(e[0] + Math.cos(an - 2.5) * s, e[1] + Math.sin(an - 2.5) * s); c.fill();
  c.restore();
}
export function pulse(c, m, a, col, now, size = 6) {
  const p = m.P(a), t = (now % 1600) / 1600;
  c.save(); c.strokeStyle = col; c.globalAlpha = 1 - t; c.lineWidth = 2;
  c.beginPath(); c.arc(p[0], p[1], size + t * size * 2.2, 0, 7); c.stroke();
  c.globalAlpha = 1; c.fillStyle = col; c.beginPath(); c.arc(p[0], p[1], size * 0.45, 0, 7); c.fill(); c.restore();
}
export function capMark(c, m, a, col, held) {
  const p = m.P(a);
  c.save(); c.translate(p[0], p[1]); c.rotate(Math.PI / 4); c.fillStyle = held ? "#17241c" : col; c.strokeStyle = held ? col : "#17241c";
  c.lineWidth = 2; c.fillRect(-5, -5, 10, 10); c.strokeRect(-5, -5, 10, 10); c.restore();
}
export function label(c, m, a, txt, col, dx = 8, dy = 0) {
  const p = m.P(a);
  c.save(); c.font = '500 10px "IBM Plex Mono",monospace'; c.textBaseline = "middle";
  const w = c.measureText(txt).width, y = p[1] + dy;
  let x = p[0] + dx;
  if (x + w + 4 > m.w) x = p[0] - Math.abs(dx) - w;
  c.fillStyle = "rgba(23,36,28,.88)"; c.fillRect(x - 3, y - 8, w + 6, 16); c.fillStyle = col; c.fillText(txt, x, y); c.restore();
}
export function dashLine(c, m, a, b, col, now, w = 1.6) {
  const p = m.P(a), q = m.P(b);
  c.save(); c.strokeStyle = col; c.lineWidth = w; c.setLineDash([5, 5]); c.lineDashOffset = -(now / 60) % 10;
  c.beginPath(); c.moveTo(p[0], p[1]); c.lineTo(q[0], q[1]); c.stroke(); c.restore();
}

// Run tick(now) every frame while el is on screen.
export function animate(el, tick) {
  let on = false, raf = 0;
  const loop = (now) => { tick(now); raf = on ? requestAnimationFrame(loop) : 0; };
  const set = (v) => { on = v; if (on && !raf) raf = requestAnimationFrame(loop); };
  if ("IntersectionObserver" in window) new IntersectionObserver((es) => es.forEach((e) => set(e.isIntersecting)), { rootMargin: "80px" }).observe(el);
  else set(true);
}
