// Claude's drawings over the board (the telestrator): a focus on some regions, arrows and pinned notes. Built on
// board.addLayer, so it never touches the match layers; display only. Regions are the board's abbreviations ("OH-COLUMBUS").
// Animations (zoom, the arrow drawing itself, the pin dropping) are skipped under prefers-reduced-motion.
import { seatColor } from "./dom.js";

const BRASS = "#d9b25e", INK = "#f4efe2", SHADOW = "rgba(10,8,6,.85)";
const DRAW_MS = 700, DROP_MS = 380, GLOW_MS = 1400;
export const MAX_ARROWS = 8, MAX_PINS = 6;
const ease = (t) => 1 - Math.pow(1 - Math.min(1, Math.max(0, t)), 3);

/** Claude's drawings on `map` (a board()). Returns { focus(abbrs), arrow(from, to, seat, label), pin(abbr, note), clear(), counts() }. */
export function overlay(map, { reduced = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false, clock = () => performance.now() } = {}) {
  let focused = [], focusAt = 0, arrows = [], pins = [];
  const since = (t0, now, ms) => (reduced ? 1 : (now - t0) / ms);

  function layer(ctx, now, { matrix: m, pixelRatio: pr }) {
    const sx = (x) => (m[0] * x + m[4]) / pr, sy = (y) => (m[3] * y + m[5]) / pr, unit = pr / m[0]; // 1 CSS px in world units
    let busy = false;
    // Focus: a brass border around each region, glowing in and settling.
    if (focused.length) {
      const g = since(focusAt, now, GLOW_MS); busy ||= g < 1;
      ctx.save(); ctx.setTransform(...m); ctx.lineJoin = ctx.lineCap = "round";
      for (const a of focused) {
        const p = map.outline(a); if (!p) continue;
        ctx.strokeStyle = SHADOW; ctx.lineWidth = 6 * unit; ctx.stroke(p);
        ctx.strokeStyle = BRASS; ctx.globalAlpha = 1; ctx.lineWidth = (2.5 + 5 * (1 - ease(g))) * unit; ctx.stroke(p);
      }
      ctx.restore();
    }
    // Arrows: a curve from one region's anchor to the other's, drawn over DRAW_MS, then its head and label.
    for (const ar of arrows) {
      const a = map.anchor(ar.from), b = map.anchor(ar.to); if (!a || !b) continue;
      const p = ease(since(ar.t0, now, DRAW_MS)); busy ||= p < 1;
      const ax = sx(a.x), ay = sy(a.y), bx = sx(b.x), by = sy(b.y);
      const mx = (ax + bx) / 2 - (by - ay) * 0.25, my = (ay + by) / 2 + (bx - ax) * 0.25; // bows the other way from fronts
      const at = (t) => [(1 - t) ** 2 * ax + 2 * (1 - t) * t * mx + t * t * bx, (1 - t) ** 2 * ay + 2 * (1 - t) * t * my + t * t * by];
      ctx.lineCap = ctx.lineJoin = "round"; ctx.beginPath(); ctx.moveTo(ax, ay);
      const steps = 32; for (let i = 1; i <= Math.ceil(steps * p); i++) ctx.lineTo(...at(Math.min(p, i / steps) * 0.96));
      ctx.strokeStyle = SHADOW; ctx.lineWidth = 9; ctx.stroke();
      ctx.strokeStyle = ar.color; ctx.lineWidth = 5; ctx.stroke();
      ctx.setLineDash([2, 7]); ctx.strokeStyle = INK; ctx.lineWidth = 1.6; ctx.stroke(); ctx.setLineDash([]);
      if (p >= 1) {
        const [hx, hy] = at(1), [tx, ty] = at(0.9), ang = Math.atan2(hy - ty, hx - tx), h = 16;
        ctx.beginPath(); ctx.moveTo(hx, hy); ctx.lineTo(hx - Math.cos(ang - .45) * h, hy - Math.sin(ang - .45) * h); ctx.lineTo(hx - Math.cos(ang + .45) * h, hy - Math.sin(ang + .45) * h); ctx.closePath();
        ctx.fillStyle = ar.color; ctx.fill(); ctx.strokeStyle = SHADOW; ctx.lineWidth = 1.6; ctx.stroke();
        if (ar.label) { const [lx, ly] = at(0.5); tag(ctx, lx, ly - 14, ar.label, ar.color); }
      }
    }
    // Pins: a brass pin at the region's anchor, dropped in, with its note on a card.
    for (const pn of pins) {
      const a = map.anchor(pn.region); if (!a) continue;
      const d = ease(since(pn.t0, now, DROP_MS)); busy ||= d < 1;
      const x = sx(a.x), y = sy(a.y) - (1 - d) * 28;
      ctx.globalAlpha = d;
      ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x, y - 16); ctx.strokeStyle = SHADOW; ctx.lineWidth = 3; ctx.stroke(); ctx.strokeStyle = INK; ctx.lineWidth = 1.4; ctx.stroke();
      ctx.beginPath(); ctx.arc(x, y - 20, 6, 0, Math.PI * 2); ctx.fillStyle = BRASS; ctx.fill(); ctx.strokeStyle = SHADOW; ctx.lineWidth = 1.6; ctx.stroke();
      tag(ctx, x + 10, y - 34, pn.note, BRASS, true);
      ctx.globalAlpha = 1;
    }
    return busy;
  }
  /** A small card with text: centred on (x, y), or starting at x when `left`. */
  function tag(ctx, x, y, text, edge, left) {
    ctx.font = '500 12px "IBM Plex Sans",system-ui,sans-serif'; ctx.textBaseline = "middle";
    const lines = wrap(ctx, text, 220), w = Math.max(...lines.map((l) => ctx.measureText(l).width)) + 16, h = lines.length * 16 + 8;
    const x0 = left ? x : x - w / 2, y0 = y - h / 2;
    ctx.fillStyle = "rgba(19,32,25,.94)"; ctx.fillRect(x0, y0, w, h);
    ctx.strokeStyle = edge; ctx.lineWidth = 1.5; ctx.strokeRect(x0 + .5, y0 + .5, w - 1, h - 1);
    ctx.fillStyle = INK; lines.forEach((l, i) => ctx.fillText(l, x0 + 8, y0 + 12 + i * 16));
  }
  function wrap(ctx, text, max) {
    const out = []; let line = "";
    for (const word of String(text).split(/\s+/)) {
      const t = line ? line + " " + word : word;
      if (line && ctx.measureText(t).width > max) { out.push(line); line = word; } else line = t;
    }
    return [...out, line].slice(0, 4);
  }
  map.addLayer(layer);
  return {
    /** Zoom to these regions (animated) and ring them; an empty list goes back to the whole map. */
    focus(list) { focused = [...list]; focusAt = clock(); map.focus(focused, true); map.redraw(); },
    /** Draw an arrow between two regions in a seat's colour (brass without one). Keeps the newest MAX_ARROWS. */
    arrow(from, to, seat, label) { arrows = [...arrows, { from, to, color: seat ? seatColor(seat) : BRASS, label, t0: clock() }].slice(-MAX_ARROWS); map.redraw(); },
    /** Pin a note on a region; a second note on the same region replaces the first. Keeps the newest MAX_PINS. */
    pin(region, note) { pins = [...pins.filter((p) => p.region !== region), { region, note, t0: clock() }].slice(-MAX_PINS); map.redraw(); },
    /** Remove every drawing and go back to the whole map. Returns what was removed. */
    clear() { const was = this.counts(); focused = []; arrows = []; pins = []; map.focus([], true); map.redraw(); return was; },
    counts: () => ({ focused: focused.length, arrows: arrows.length, pins: pins.length }),
  };
}
