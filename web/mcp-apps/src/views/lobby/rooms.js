// Lobby card logic with no DOM or bundler data in it, so tests can import it: what a room card says, the cap
// on cards, the Join message, and arrow-key movement. Claude's carousel guideline: 3 to 8 same-size cards,
// an image, a title, at most 3 lines and one button each.
import { esc } from "../../lib/dom.js";

export const MAX_CARDS = 8;
/** Game country ids to ISO 3166 numeric ids in the Natural Earth data (the world view's table). */
export const ISO = { us: "840", brazil: "076", canada: "124", mexico: "484", india: "356", china: "156", nigeria: "566", germany: "276", france: "250", japan: "392", australia: "036", italy: "380", poland: "616", turkey: "792", thailand: "764", peru: "604" };

export { COUNTRY, countryName } from "../../lib/countries.js";
import { countryName } from "../../lib/countries.js";

export function until(t, now = Date.now() / 1000) {
  const s = Math.max(0, Math.round(t - now));
  if (s === 0) return "Starting now";
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  return d ? `${d}d ${h}h` : h ? `${h}h ${String(m).padStart(2, "0")}m` : `${m}m ${String(s % 60).padStart(2, "0")}s`;
}

/** The text the Join button sends: the same ui/message the lobby has always sent. */
export const joinText = (r) => `Join the next ${countryName(r.country)} room (match ${r.match_id}) with my charter. If I don't have one yet, help me write it first.`;

/** list_countries lists only open public rooms; use a mode if the game ever sends one. */
export function modeOf(r) {
  const m = String(r.mode || r.visibility || "").toLowerCase();
  if (r.private === true || m === "private") return "Private room";
  return "Open room";
}

/** Rooms soonest first, capped at MAX_CARDS. */
export const pick = (rooms) => (Array.isArray(rooms) ? rooms : []).slice().sort((a, b) => a.starts_at - b.starts_at).slice(0, MAX_CARDS);

/** One card. `map` is the country's silhouette markup ("" when the data has none). */
export function card(r, i, map, now) {
  const seats = +r.seats || 0, players = Math.max(0, Math.min(+r.players || 0, seats)), open = seats - players;
  const name = countryName(r.country);
  const pips = Array.from({ length: seats }, (_, k) => `<i class="${k < players ? "taken" : ""}"></i>`).join("");
  return `<article class="card" aria-label="${esc(name)} room">
      <div class="map" aria-hidden="true">${map || `<span class="nomap">${esc(String(r.country || "").toUpperCase())}</span>`}</div>
      <h2>${esc(name)}</h2>
      <p class="line when">Starts in <b data-t="${+r.starts_at}">${until(r.starts_at, now)}</b></p>
      <p class="line" aria-label="${players} of ${seats} seats taken, ${open} open"><span class="seats" aria-hidden="true">${pips}</span>${players} taken · ${open} open</p>
      <p class="line mode">${esc(modeOf(r))}</p>
      <button class="primary" data-i="${i}" aria-label="Join the ${esc(name)} room">Join</button>
    </article>`;
}

export function cardsHtml(rooms, silhouette = () => "", now = Date.now() / 1000) {
  const list = pick(rooms);
  if (!list.length) return '<p class="status">No rooms are open right now.</p>';
  return list.map((r, i) => card(r, i, silhouette(r.country), now)).join("");
}

/** Arrow keys move between cards (Home and End jump to the ends); other keys return -1. */
export function nextIndex(i, key, n) {
  if (key === "ArrowRight" || key === "ArrowDown") return Math.min(n - 1, i + 1);
  if (key === "ArrowLeft" || key === "ArrowUp") return Math.max(0, i - 1);
  if (key === "Home") return 0;
  if (key === "End") return n - 1;
  return -1;
}

/** Frame a country on its mainland: the biggest piece plus pieces near it, so Alaska or far islands don't shrink it. Returns an SVG viewBox. */
export function frame(d) {
  const parts = d.split("M").filter(Boolean).map((p) => {
    const n = p.match(/-?\d+(?:\.\d+)?/g).map(Number);
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (let k = 0; k + 1 < n.length; k += 2) { x0 = Math.min(x0, n[k]); x1 = Math.max(x1, n[k]); y0 = Math.min(y0, n[k + 1]); y1 = Math.max(y1, n[k + 1]); }
    return { x0, y0, x1, y1, a: (x1 - x0) * (y1 - y0) };
  });
  if (!parts.length) return "0 0 1000 487";
  const big = parts.reduce((a, b) => (b.a > a.a ? b : a));
  const mx = (big.x1 - big.x0) * 0.1, my = (big.y1 - big.y0) * 0.1;
  const keep = parts.filter((p) => p === big || (p.x1 > big.x0 - mx && p.x0 < big.x1 + mx && p.y1 > big.y0 - my && p.y0 < big.y1 + my));
  const x0 = Math.min(...keep.map((p) => p.x0)), y0 = Math.min(...keep.map((p) => p.y0)), x1 = Math.max(...keep.map((p) => p.x1)), y1 = Math.max(...keep.map((p) => p.y1));
  const pad = Math.max(x1 - x0, y1 - y0) * 0.06;
  return [x0 - pad, y0 - pad, x1 - x0 + 2 * pad, y1 - y0 + 2 * pad].map((v) => Math.round(v * 10) / 10).join(" ");
}

/** An SVG silhouette from Natural Earth country paths (`{ n3, d }`), or "" when the country isn't in the data. */
export function silhouetteOf(countries, id) {
  const c = countries.find((x) => x.n3 === ISO[id]);
  return c ? `<svg viewBox="${frame(c.d)}" preserveAspectRatio="xMidYMid meet" focusable="false"><path d="${c.d}"/></svg>` : "";
}
