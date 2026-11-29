// "Which bloc is mine" for the live view: who each seat is, in names, from whatever the game sent.
// Sources, merged per seat: the moment's digest standings ({seat, rank, score_permille, regions}), the spectate
// feed's seats ([seat, kind, civ] or objects) and blocs ({seat, name, place, score, capital, agent, persona, kind,
// capital_name, regions}). Later fields from
// the match server (agent name, civ, persona, capital name) are read when present. "You" is never a colour alone:
// it is the word YOU, brass and an ivory outline.
import { esc, seatColor } from "./dom.js";

const cap = (s) => (s ? String(s)[0].toUpperCase() + String(s).slice(1) : "");
const KIND = { playermcp: "player", player: "player", house: "house", autopilot: "house", scripted: "house", model: "house" };
const ORD = (n) => n + (n % 100 >= 11 && n % 100 <= 13 ? "th" : ["th", "st", "nd", "rd"][n % 10] || "th");
const abbr = (id) => String(id).replace(/^us-/, "").toUpperCase();

/** One record per seat: {seat, name, agent, civ, kind, persona, capital (abbr), capitalName, rank, score, regions}. */
export function roster({ standings = [], seats = [], blocs = [] } = {}, regionName = (a) => a) {
  const out = new Map();
  const at = (seat) => { if (!out.has(seat)) out.set(seat, { seat }); return out.get(seat); };
  for (const s of seats || []) {
    // A row is [seat, kind, civ]: civ is the player's agent name, or the house persona.
    const o = Array.isArray(s) ? { seat: s[0], kind: s[1], ...(s[2] ? (KIND[String(s[1]).toLowerCase()] === "house" ? { persona: s[2] } : { agent: s[2] }) : {}) } : s;
    if (!o?.seat) continue;
    const r = at(o.seat);
    if (o.kind) r.kind = KIND[String(o.kind).toLowerCase()] || r.kind;
    for (const k of ["persona", "civ"]) if (o[k]) r[k] = o[k];
    if (o.agent_name || o.agent) r.agent = o.agent_name || o.agent;
    if (o.name) r.name = o.name;
    if (o.capital) setCapital(r, o.capital);
    if (o.rank ?? o.place) r.rank = o.rank ?? o.place;
    if (o.score != null) r.score = +o.score;
    if (o.regions != null) r.regions = o.regions;
  }
  for (const b of blocs || []) {
    if (!b?.seat) continue;
    const r = at(b.seat);
    r.civ ??= b.name; r.rank ??= b.place;
    if (b.kind) r.kind ??= KIND[String(b.kind).toLowerCase()];
    if (b.agent) r.agent ??= b.agent;
    if (b.persona) r.persona ??= b.persona;
    if (b.capital_name) r.capitalName ??= b.capital_name;
    if (b.regions != null) r.regions ??= b.regions;
    if (r.score == null && b.score != null) r.score = +b.score;
    if (!r.capital && b.capital) setCapital(r, b.capital);
  }
  for (const s of standings || []) {
    if (!s?.seat) continue;
    const r = at(s.seat);
    if (s.rank != null) r.rank = s.rank;
    if (s.score_permille != null) r.score = s.score_permille / 10;
    if (s.regions != null) r.regions = s.regions;
  }
  for (const r of out.values()) if (r.capital && !r.capitalName) r.capitalName = regionName(r.capital);
  return out;
  function setCapital(r, c) {
    if (typeof c === "string") r.capital = abbr(c);
    else { if (c.id) r.capital = abbr(c.id); if (c.name) r.capitalName = c.name; }
  }
}

/** The name a seat goes by: its agent's public name, else its civilization, else its colour. */
export const nameOf = (r, seat) => r?.agent || r?.name || r?.civ || cap(r?.seat || seat);
/** Who plays it: "House · Industrialist", "agent Tidewater", or "Player's agent". */
export const whoOf = (r) => r?.kind === "house" ? `House${r.persona ? " · " + r.persona : " agent"}` : r?.agent ? `agent ${r.agent}` : "Player's agent";
/** A rival as the status line names it: "Los Angeles (house, Industrialist)". */
const rivalOf = (r, seat) => `${nameOf(r, seat)}${r?.kind === "house" ? ` (house${r.persona ? ", " + r.persona : ""})` : ""}`;
const score = (v) => (v == null ? "" : (+v).toFixed(1));

/** A: the identity bar. `mandate` (the owner's own) sits behind a toggle. */
export function identityHtml(R, me, mandate) {
  const r = R.get(me) || { seat: me }, total = R.size || 4;
  const bits = [cap(me), r.capitalName && `capital ${r.capitalName}`, r.agent ? `agent ${r.agent}` : whoOf(r) !== "Player's agent" && whoOf(r)].filter(Boolean);
  return `<span class="sw" style="background:${seatColor(me)}"></span>
    <div class="grow"><div class="k brass">You are playing as</div><div class="nm">${esc(nameOf(r, me))}</div></div>
    <div class="st">${r.rank ? `${ORD(r.rank)} of ${total}` : ""}${r.score != null ? ` · ${score(r.score)}` : ""}<small>${esc(bits.join(" · "))}</small></div>`
    + (mandate ? `<details class="mandate"><summary>Mandate</summary><p>${esc(mandate)}</p></details>` : "");
}

/** B: one card per seat, by rank; yours raised in brass with YOU. */
export function cardsHtml(R, me) {
  const list = [...R.values()].sort((a, b) => (a.rank ?? 9) - (b.rank ?? 9));
  return list.map((r) => {
    const you = r.seat === me;
    return `<div class="oc${you ? " me" : ""}"><i style="background:${seatColor(r.seat)}"></i>
      <div class="grow"><div class="k">${esc(r.seat.toUpperCase())} · ${r.kind === "house" ? "HOUSE" : "PLAYER"}${you ? "<em>YOU</em>" : ""}</div>
      <div class="n">${esc(nameOf(r))}</div><div class="w">${esc(whoOf(r))}${r.regions != null ? ` · ${r.regions} regions` : ""}</div></div>
      <div class="r"><b>${r.rank ? ORD(r.rank).toUpperCase() : ""}</b><span>${score(r.score)}</span></div></div>`;
  }).join("");
}

/**
 * D: the season in names. "Season 7. You took Richmond, VA from Northwind. You lead by 15.5 over Los Angeles
 * (house, Industrialist)." `before(abbr)` names who held a region last season, for events that don't say.
 */
export function statusText(season, events, R, me, { regionAbbr = () => null, before = () => null } = {}) {
  const took = (events || []).map((e) => /^(\w+) took (.+?)(?: from (\w+))?$/i.exec(e)).filter(Boolean);
  const line = took.find((t) => t[1].toLowerCase() === me) || took[0];
  const parts = [`Season ${season}.`];
  if (line) {
    const by = line[1].toLowerCase(), from = (line[3] || before(regionAbbr(line[2])) || "").toLowerCase();
    const who = by === me ? "You" : nameOf(R.get(by), by);
    const lost = from ? (from === me ? " from you" : ` from ${nameOf(R.get(from), from)}`) : "";
    parts.push(`${who} took ${line[2]}${lost}.`);
  }
  const list = [...R.values()].filter((r) => r.rank).sort((a, b) => a.rank - b.rank);
  const mine = R.get(me);
  if (list.length > 1 && mine?.score != null) {
    if (list[0].seat === me) parts.push(`You lead by ${score(mine.score - list[1].score)} over ${rivalOf(list[1])}.`);
    else parts.push(`${rivalOf(list[0])} leads. You are ${ORD(mine.rank)}, ${score(list[0].score - mine.score)} behind.`);
  }
  return parts.join(" ");
}
