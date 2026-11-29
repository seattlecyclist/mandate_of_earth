import { guessCountry, slugOf } from "./country.js";
// Follows a live server match for the board (`/board/?match=<id>`): polls the public spectate feed and keeps the board's match data current.
// Feed (MCP gateway thread): GET /v1/matches/{id}/spectate?cursor=N -> { state, events, cursor } with
//   state  { id, season, seats: [[seat, kind]], owners: [[territory, seat|null]], seasons, ended, winner, path } (null before the start)
//   events SeasonStarted | TerritoryChanged | Statement | MatchStarting | MatchEnded | MomentOpened | MomentClosed (serde enum JSON)
// Seat names are colours, kinds are "player" | "house". Statement text is untrusted: it only ever reaches the page as text.
const COLOR = { red: "#f0503b", blue: "#5b93e6", green: "#5cc07a", yellow: "#f0c93b", gold: "#f0c93b", purple: "#b783e0", orange: "#f0a72e", teal: "#46c2b8", white: "#dfe6d8" };
const FALLBACK = ["#5b93e6", "#f0a72e", "#b783e0", "#f0503b"];
const cap = (s) => String(s).charAt(0).toUpperCase() + String(s).slice(1);
const plain = (t) => String(t ?? "").replace(/[\u0000-\u001f\u007f]/g, " ").slice(0, 280);
const esc = (t) => plain(t).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const variant = (e) => { const k = e && typeof e === "object" ? Object.keys(e)[0] : String(e); return [k, e && typeof e === "object" ? e[k] : null]; };

export async function realFeed(id, cursor, { history = false } = {}) {
  const r = await fetch(`/v1/matches/${encodeURIComponent(id)}/spectate?cursor=${cursor}${history ? "&history=1" : ""}`, { headers: { accept: "application/json" } });
  const body = await r.json().catch(() => null);
  if (!r.ok && !(body && body.events)) return { missing: r.status === 404 };
  return body;
}

// Region display names and populations ("us-ky-covington" -> "Covington, KY", 1.7M), from board/data/us/regions.json.
let REGIONS = null, REGIONS_OF = null;
async function regionInfo(country) {
  if (REGIONS && REGIONS_OF === country) return REGIONS;
  REGIONS_OF = country;
  try { REGIONS = new Map((await fetch(new URL(`./data/${country}/regions.json`, import.meta.url)).then((r) => r.json())).map((r) => [r.id, r])); }
  catch { REGIONS = new Map(); }
  return REGIONS;
}
const people = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? Math.round(n / 1e3) + "K" : String(Math.round(n || 0)));

// Season-by-season replay of a finished match (`&replay=1`): pulls the whole public record once (`history=1` adds the
// state after every season), then hands it to the board one season per poll, as if it were live.
export function replayFeed(feed = realFeed) {
  let all = null;
  async function load(id) {
    const events = []; let cur = 0, last = null;
    for (let k = 0; k < 60; k++) {
      const res = await feed(id, cur, { history: true });
      if (!res || res.missing) return res ?? { missing: true };
      last = res; events.push(...(res.events ?? []));
      const next = Number(res.cursor ?? cur); if (next <= cur || !(res.events ?? []).length) break; cur = next;
    }
    const hist = Array.isArray(last?.history) && last.history.length ? last.history : [last?.state].filter(Boolean);
    const bySeason = hist.map(() => []); let s = 0;
    for (const e of events) { const k = e && typeof e === "object" ? Object.keys(e)[0] : String(e); if (k === "SeasonStarted") s = Math.min(hist.length - 1, Math.max(0, Number(e[k][1]) - 1)); (bySeason[s] ??= []).push(e); }
    return { hist, bySeason };
  }
  return async function (id, cursor) {
    all ??= await load(id);
    if (!all || all.missing || !all.hist) return all;
    const k = Math.min(Number(cursor) || 0, all.hist.length - 1);
    const st = { ...all.hist[k], ended: k === all.hist.length - 1 && !!all.hist[k].ended };
    return { state: st, events: Number(cursor) >= all.hist.length ? [] : all.bySeason[k] ?? [], cursor: k + 1 };
  };
}

export function liveMatch({ id, feed = realFeed, every = 3000, base, seat: watchSeat = null }) {
  const BLOCS = [], STATE_BLOC = {}, TAKEN = {}, DISPATCHES = [], FRONTS = [];
  const META = { kind: "live", id, country: guessCountry(), series: [[], [], [], []], wars: [], season: 0, seasons: 40, over: false, outcome: null, lead: 0, status: "waiting", startsAt: null, missing: false };
  let seats = [], owners = new Map(), cursor = 0, listeners = [], polls = [], timer = null, first = true, prevState = null;
  const abbr = (t) => String(t).replace(/^[a-z]+-/, "").toUpperCase(); // "us-ca" -> "CA", the board's state key
  const idx = (s) => seats.findIndex((x) => x === s);

  let seatSig = "";
  function setSeats(list) {
    seats = list.map(([s]) => s); seatSig = JSON.stringify(list);
    BLOCS.splice(0, BLOCS.length, ...list.map(([s, kind, civ], i) => {
      const name = civ ? plain(civ).trim().slice(0, 40) : "";
      const k = /player/i.test(String(kind)) ? "player" : "house"; // serde sends "PlayerMcp" | "House" | "Autopilot"
      return { ...(base[i] ?? {}), seat: s, kind: k, name: name || cap(s), short: (name ? name.slice(0, 16) : cap(s)).toUpperCase(), color: COLOR[s] ?? FALLBACK[i % 4], who: k === "player" ? "Player's agent" : "House agent", score: 0, you: !!watchSeat && s === watchSeat, last: "" };
    }));
    while (META.series.length < BLOCS.length) META.series.push([]);
  }
  // Names, not colours: each seat speaks by its agent's public name (players) or its home region (house seats), the
  // viewer's own seat (`&seat=`) is "you", and house seats say so.
  function enrich() {
    for (const pb of META.blocs ?? []) {
      const i = idx(pb.seat); if (i < 0) continue; const b = BLOCS[i];
      const town = plain(pb.name).split(",")[0].trim().slice(0, 32);
      const agent = pb.agent ? plain(pb.agent).trim().slice(0, 32) : "", persona = pb.persona ? plain(pb.persona).trim().slice(0, 24) : "";
      if (pb.kind) b.kind = /player/i.test(String(pb.kind)) ? "player" : "house";
      b.name = (b.kind === "player" && agent) || town || b.name; b.short = b.name.slice(0, 16).toUpperCase();
      b.agent = agent; b.persona = persona; b.place = Number(pb.place) || 0; b.capital = pb.capital ?? null; b.capitalName = pb.capital_name ? plain(pb.capital_name).trim().slice(0, 40) : ""; b.home = town;
      b.who = b.kind === "player" ? (agent ? `Player · agent ${agent}` : "Player's agent") : `House agent${persona ? " · " + persona : ""}`;
    }
  }
  const me = () => BLOCS.findIndex((b) => b.you);
  const label = (season, k) => { if (k < 0) return `S${season} · MATCH`; const b = BLOCS[k];
    return `S${season} · ${esc(b.short)}${b.you ? " <em>YOU</em>" : b.kind === "house" ? ` <u>· HOUSE${b.persona ? " · " + esc(b.persona.toUpperCase()) : ""}</u>` : ""}`; };
  const named = (k) => (k === me() ? "you" : esc(BLOCS[k].name) + (BLOCS[k].kind === "house" ? " (house)" : ""));
  function line(season, seat, about, html) { DISPATCHES.unshift({ s: label(season, seat), h: `<b>${html}</b>`, seat, you: seat >= 0 && seat === me() ? 1 : 0, ...about }); DISPATCHES.length = Math.min(DISPATCHES.length, 12); }

  function applyEvents(events, season) {
    for (const ev of events) {
      const [k, v] = variant(ev);
      if (k === "SeasonStarted") META.season = Math.max(META.season, Number(v[1]) || 0);
      else if (k === "MatchStarting") META.startsAt = Number(v[1]) || null;
      else if (k === "TerritoryChanged") {
        const [, terr, seat] = v, to = seat == null ? -1 : idx(seat), from = owners.has(terr) ? owners.get(terr) : -1;
        owners.set(terr, to);
        if (!first && to >= 0 && to !== from) {
          const r = REGIONS?.get(terr), where = esc(r?.name ?? abbr(terr)), sn = META.season || season, mine = to === me();
          const who = mine ? "You" : esc(BLOCS[to].name) + (BLOCS[to].kind === "house" ? " (house)" : "");
          line(sn, to, { region: terr }, `${who} ${from >= 0 ? (mine ? "take" : "takes") : (mine ? "claim" : "claims")} ${where}${from >= 0 ? ` from ${named(from)}` : ""}${r?.population ? ` · ${people(r.population)} people` : ""}.`);
          BLOCS[to].last = `${from >= 0 ? "Took" : "Claimed"} ${r?.name ?? abbr(terr)} (S${sn})`; if (from >= 0) BLOCS[from].last = `Lost ${r?.name ?? abbr(terr)} (S${sn})`;
        }
      } else if (k === "Statement") { const s = idx(v[1]); if (s >= 0) DISPATCHES.unshift({ s: label(META.season, s), h: `${s === me() && BLOCS[s].agent ? `Your agent ${esc(BLOCS[s].agent)} said: ` : ""}<b>${esc(v[2])}</b>`, statement: v[1], seat: s, you: s === me() ? 1 : 0 }); DISPATCHES.length = Math.min(DISPATCHES.length, 12); }
      else if (k === "MatchEnded") META.over = true;
    }
  }
  function derive() {
    for (const k of Object.keys(STATE_BLOC)) delete STATE_BLOC[k];
    const count = BLOCS.map(() => 0); let total = 0;
    for (const [t, s] of owners) { if (s >= 0) { STATE_BLOC[abbr(t)] = s; count[s]++; total++; } }
    BLOCS.forEach((b, i) => { b.score = total ? (count[i] / total) * 100 : 0; });
    const top = count.indexOf(Math.max(...count)); META.lead = top < 0 ? 0 : top; META.landLead = META.lead;
    const first1 = (META.blocs ?? []).find((b) => b.place === 1); if (first1 && idx(first1.seat) >= 0) META.lead = idx(first1.seat);
    if (META.season > 0 && total) BLOCS.forEach((b, i) => { const row = META.series[i]; row[Math.max(0, META.season - 1)] = b.score; for (let j = 0; j < row.length; j++) if (row[j] == null) row[j] = row[j - 1] ?? b.score; });
  }
  async function poll() {
    await regionInfo(META.country);
    let res = null;
    try { res = await feed(id, cursor); } catch { res = null; }
    if (!res) return;
    META.missing = !!res.missing;
    if (res.missing) { notify(); return; }
    const st = res.state;
    if (st && JSON.stringify(st.seats) !== seatSig) setSeats(st.seats);
    if (st && slugOf(st.country) && slugOf(st.country) !== META.country) { META.country = slugOf(st.country); await regionInfo(META.country); }
    if (st) { META.season = Number(st.season) || META.season; META.seasons = Number(st.seasons) || META.seasons; META.blocs = Array.isArray(st.blocs) ? st.blocs : null; enrich(); }
    applyEvents(res.events ?? [], META.season); // against the previous owners, so a change reads as "took X from Y"
    if (st) { // the snapshot is authoritative: reconcile anything the events missed
      const seen = new Set();
      for (const [t, s] of st.owners) { seen.add(t); owners.set(t, s == null ? -1 : idx(s)); }
      for (const t of [...owners.keys()]) if (!seen.has(t)) owners.set(t, -1);
      if (st.ended) { META.over = true; META.outcome = st.outcome ?? (st.winner ? { winner: st.winner, path: st.path } : META.outcome); }
      META.status = META.over ? "ended" : "live";
    }
    if (META.over) { META.status = "ended"; if (!DISPATCHES.some((d) => d.final)) { DISPATCHES.unshift({ s: `S${META.season} · FINAL`, final: true, h: `<b>${META.outcome && META.outcome.winner != null ? (idx(META.outcome.winner) >= 0 && idx(META.outcome.winner) === me() ? "You win" : esc(BLOCS[idx(META.outcome.winner)]?.name ?? META.outcome.winner) + " wins") + (META.outcome.path ? " by " + esc(META.outcome.path) : "") : "The match has ended"}.</b>` }); } }
    if (!META.season && META.startsAt && META.status === "waiting" && !DISPATCHES.length) DISPATCHES.unshift({ s: "WAITING", waiting: true, h: "<b>The match has not started yet.</b>" });
    if (META.status !== "waiting" || META.season) for (let i = DISPATCHES.length - 1; i >= 0; i--) if (DISPATCHES[i].waiting) DISPATCHES.splice(i, 1);
    cursor = Number(res.cursor ?? cursor);
    derive();
    if (st) { polls.forEach((f) => f(prevState, st, res.events ?? [])); prevState = st; }
    first = false; notify();
    if (META.over && timer) { clearInterval(timer); timer = null; }
  }
  const notify = () => listeners.forEach((f) => f());
  return {
    BLOCS, STATE_BLOC, TAKEN, FRONTS, DISPATCHES, META,
    // A dispatch heading for seat index k: its name, YOU for the viewer's own seat, HOUSE and persona for house seats.
    label,
    async start() { await poll(); if (!BLOCS.length) setSeats([["blue", "house"], ["yellow", "house"], ["purple", "house"], ["red", "house"]]); timer = setInterval(poll, every); },
    onChange(f) { listeners.push(f); },
    // (prevState, state, events) after each poll that carried a state: what Map Reactions derives from.
    onPoll(f) { polls.push(f); },
    stop() { if (timer) { clearInterval(timer); timer = null; } },
    // A dispatch line about something new (from Map Reactions), newest first.
    dispatch(d) { DISPATCHES.unshift(d); DISPATCHES.length = Math.min(DISPATCHES.length, 12); },
  };
}
