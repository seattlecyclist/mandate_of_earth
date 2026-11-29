// Ask the War Room: buttons on the board that hand the conversation to Claude (ui/message, only from a click),
// and the board quietly keeping Claude up to date (ui/update-model-context) each season, so "what's going on?"
// needs no tool call. Only the newest board speaks: a superseded one hides its buttons and sends nothing.
// The text builders are pure, for the tests; warRoom() mounts the bar.

export const MAX_MESSAGE = 8000, CONTEXT_TARGET = 600;
const PATH = { dominion: "military conquest", ascendancy: "science", renown: "culture", prosperity: "the economy", concord: "diplomacy" };
const COUNTRY = { us: "United States", brazil: "Brazil" };
const abbr = (id) => String(id).replace(/^[a-z]+-/, "").toUpperCase();
const cap = (s) => String(s ?? "").replace(/^./, (c) => c.toUpperCase());
const countryOf = (matchId) => COUNTRY[String(matchId).split("-")[0]] || "this country";

/**
 * Text that is safe to hand to Claude: no control or invisible characters (zero-width, bidi, BOM, soft
 * hyphen), at most 3 newlines in a row, no trailing spaces, at most `max` characters.
 */
export function clean(text, max = MAX_MESSAGE) {
  let t = String(text ?? "").normalize("NFC").replace(/\r\n?/g, "\n")
    .replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f­؜ᅟᅠ᠎​-‏‪-‮⁠-⁯ㅤ︀-️﻿ﾠ￰-￻]/g, "")
    .replace(/\t/g, " ").replace(/[  ]+\n/g, "\n").replace(/\n{4,}/g, "\n\n\n").trim();
  if (t.length > max) t = t.slice(0, max - 1).replace(/\s+\S*$/, "") + "…";
  return t;
}

/** Facts from a live get_moment payload. `first`: who held each state (by abbreviation) when the board first saw the match. */
export function liveFacts(m, { first = null, looking = null, names = {} } = {}) {
  const { context: c = {}, digest: d = {} } = m?.situation || {};
  const owners = Object.fromEntries(Object.entries(c.regions || {}).map(([k, v]) => [abbr(k), v]));
  const standings = (d.standings || []).slice().sort((a, b) => a.rank - b.rank)
    .map((s) => ({ seat: s.seat, rank: s.rank, score: Math.round((s.score_permille ?? 0) / 10), regions: s.regions }));
  // Engine text names places in lower case ("storm hit texas"); the view's own namer first, then title case.
  const event = (t) => (names.event || cap)(t).replace(/\b(hit|took) ([a-z][a-z .'-]*)$/, (_, v, p) => `${v} ${p.replace(/\b[a-z]/g, (x) => x.toUpperCase())}`);
  return {
    view: "match-live", match_id: m?.match_id ?? null, country: countryOf(m?.match_id), season: d.season ?? m?.season ?? null, of: 40,
    moment: m?.kind ?? null, why: d.why || null, me: c.me ?? null, standings,
    wars: c.at_war_with ? [...c.at_war_with] : null, events: recent(d.events || []).map(event),
    looking: region(looking, owners, first || owners, c.me, names),
  };
}

/** Facts for one season of a replay: `rec` the signed log's body, `frames` [{owners}], `at` the frame shown. */
export function replayFacts(rec, frames, at, { looking = null, names = {} } = {}) {
  const me = rec?.seats?.find((s) => s.kind === "PlayerMcp" || s.kind === "PlayerApi")?.seat ?? null;
  const owners = frames[at]?.owners || {}, start = frames[0]?.owners || {}, prev = frames[Math.max(0, at - 1)]?.owners || {};
  const held = {}; for (const s of Object.values(owners)) if (s) held[s] = (held[s] || 0) + 1;
  const standings = (rec?.seats || []).map((s) => ({ seat: s.seat, regions: held[s.seat] || 0 }))
    .sort((a, b) => b.regions - a.regions).map((s, i) => ({ ...s, rank: i + 1 }));
  const name = names.region || ((a) => a);
  const events = at > 0 ? Object.keys(owners).filter((a) => prev[a] !== owners[a]).map((a) => `${cap(owners[a] || "nobody")} took ${name(a)}`) : [];
  const o = rec?.outcome;
  return {
    view: "replay", match_id: rec?.match_id ?? null, country: COUNTRY[rec?.country] || rec?.country || "this country", season: at + 1, of: frames.length,
    me, standings, events: recent(events),
    outcome: o ? { winner: rec.seats[o.winner]?.seat ?? null, path: o.path, season: o.season } : null,
    place: (() => { const b = (rec?.seats || []).findIndex((s) => s.seat === me); return rec?.standings?.find((s) => s.bloc === b)?.place ?? null; })(),
    looking: region(looking, owners, start, me, names),
  };
}

/** The last few events, captures first: they are what changed the map. */
function recent(events, n = 4) {
  const took = events.filter((e) => / took /.test(e)), rest = events.filter((e) => !/ took /.test(e));
  return [...took.slice(-n), ...rest.slice(-(n - Math.min(n, took.length)))].slice(0, n);
}

function region(ab, owners, first, me, names) {
  if (!ab) return null;
  // The map draws metro regions ("IN-INDIANAPOLIS"); a match on whole states keys them "IN".
  const key = ab in owners ? ab : ab.split("-")[0];
  const holder = owners[key] ?? null, start = first?.[key] ?? null;
  return { id: ab, name: (names.region || ((a) => a))(ab), holder, start, lost: !!me && start === me && holder !== me };
}

const you = (f) => f.standings.find((s) => s.seat === f.me);
const standingsLine = (f) => f.standings.map((s) => `#${s.rank} ${s.seat}${s.score != null ? ` ${s.score}` : ""}${s.regions != null ? ` (${s.regions})` : ""}`).join(", ");

/** ~600 characters for ui/update-model-context: what the model should know about this board right now. */
export function contextText(f) {
  const y = you(f), lines = [];
  lines.push(f.view === "replay"
    ? `Mandate of Earth replay, match ${f.match_id} (${f.country}). The player is viewing season ${f.season} of ${f.of}.`
    : `Mandate of Earth live board, match ${f.match_id} (${f.country})${f.outcome ? ", match over" : f.season != null ? `, season ${f.season} of ${f.of}${f.why ? ` (${f.why} moment)` : ""}` : ""}.`);
  if (f.me) lines.push(`Player's bloc: ${f.me}${y ? `, rank ${y.rank} of ${f.standings.length}${y.score != null ? `, score ${y.score}` : ""}, ${y.regions} regions` : ""}.`);
  if (f.standings.length) lines.push(`Standings (${f.view === "replay" ? "regions held" : "score, regions"}): ${standingsLine(f)}.`);
  if (f.wars) lines.push(`At war with: ${f.wars.length ? f.wars.join(", ") : "nobody"}.`);
  if (f.events.length) lines.push(`${f.view === "replay" ? "This season" : "Recent"}: ${f.events.join("; ")}.`);
  if (f.outcome) lines.push(`Final: ${f.outcome.winner} won by ${PATH[f.outcome.path] || f.outcome.path} at season ${f.outcome.season}${f.place ? `; the player placed #${f.place}` : ""}.`);
  if (f.looking) lines.push(`Player is looking at ${lookLine(f.looking)}.`);
  let t = lines.join("\n");
  // Over budget: drop events one by one from the oldest, then cut.
  for (let ev = f.events.slice(); t.length > CONTEXT_TARGET + 100 && ev.length; ) { ev.shift(); t = contextText({ ...f, events: ev }); }
  return clean(t, CONTEXT_TARGET + 100);
}
const lookLine = (l) => `${l.name} (held by ${l.holder || "nobody"}${l.start && l.start !== l.holder ? `; ${l.start} at the start` : ""})`;

/** The same facts as contextText, for structuredContent. */
export function contextData(f) {
  const { view, match_id, season, of, me, standings, wars, events, looking, outcome, place } = f;
  const y = you(f);
  return { view, match_id, season, of, bloc: me, rank: y?.rank ?? null, standings, ...(wars ? { wars } : {}), events, looking, ...(outcome ? { outcome, place } : {}) };
}

/** "Brief me": this season, who is gaining, what my agent plans next, one risk. */
export function briefText(f) {
  const y = you(f), where = f.view === "replay" ? `season ${f.season} of the replay of match ${f.match_id}` : `match ${f.match_id}, season ${f.season} of ${f.of}`;
  return clean(`Brief me on ${where}${f.me ? `. I'm ${f.me}${y ? `, ranked #${y.rank} of ${f.standings.length}` : ""}` : ""}.
In a few lines: what happened this season, who is gaining, what ${f.view === "replay" ? "my agent planned next at that point" : "you plan to do next"}, and one risk to watch.`);
}

/** The region button's label: "Why did we lose Ohio?" for a state we held at the start, else "What happened in Ohio?". */
export const regionLabel = (l) => (l ? (l.lost ? `Why did we lose ${l.name}?` : `What happened in ${l.name}?`) : "Tap a state on the map");

export function regionText(f) {
  const l = f.looking; if (!l) return "";
  const when = f.view === "replay" ? `by season ${f.season} of the replay of match ${f.match_id}` : `in match ${f.match_id} (season ${f.season})`;
  return clean(l.lost
    ? `Why did we lose ${l.name} ${when}? We held it at the start; ${l.holder || "nobody"} holds it now. Walk me through what happened there and whether we can take it back.`
    : `What happened in ${l.name} ${when}? ${cap(l.holder || "nobody")} holds it now${l.start && l.start !== l.holder ? ` (${l.start} held it at the start)` : ""}. Who fought over it, and what does it mean for us?`);
}

/** "Rematch charter": a charter for the next match that fixes what went wrong in this one. */
export function rematchText(f) {
  const o = f.outcome;
  const result = o ? `${o.winner === f.me ? "We won" : `${cap(o.winner)} won`} by ${PATH[o.path] || o.path || "score"}${o.season ? ` at season ${o.season}` : ""}${f.place ? `; we finished #${f.place} as ${f.me}` : ""}.` : "";
  return clean(`Write a rematch charter for ${f.country} that fixes what went wrong in match ${f.match_id}. ${result}
Use the replay (get_replay ${f.match_id}) to find the two or three decisions that cost us most, then draft the charter with save_charter: brief, victory path, risk and pledges. Tell me in one line what each change fixes.`);
}

/**
 * Sends ui/update-model-context only when its content changed, and never once `superseded()` is true.
 * Before the bridge is up it keeps the newest facts and sends them on connect.
 */
export function contextFeed({ superseded = () => false } = {}) {
  let app = null, last = "", queued = null;
  const send = (f) => {
    if (superseded() || !f?.match_id) return false;
    if (!app?.context) { queued = f; return false; }
    const text = contextText(f), data = contextData(f), key = text + JSON.stringify(data);
    if (key === last) return false;
    last = key;
    app.context(text, data).catch(() => { if (last === key) last = ""; });
    return true;
  };
  return { send, connect(a) { app = a; if (queued) { const f = queued; queued = null; send(f); } } };
}

/** One ask at a time: the button stays disabled until the host answers (or 30 s pass), with a status line. */
export function asker({ superseded = () => false, onChange = () => {} } = {}) {
  let app = null, pending = false, note = "";
  const set = (p, n) => { pending = p; note = n; onChange(); };
  return {
    connect(a) { app = a; onChange(); },
    ready: () => !!app?.message && !superseded(),
    pending: () => pending, note: () => note,
    async ask(text) {
      text = clean(text);
      if (!text || pending || !app?.message || superseded()) return false;
      set(true, "Handing this to Claude…");
      const t = setTimeout(() => pending && set(false, ""), 30000);
      try { await app.message(text); set(false, "Sent to Claude. It's in your conversation."); return true; }
      catch { set(false, "Claude didn't take the request. Try again."); return false; }
      finally { clearTimeout(t); }
    },
  };
}

/**
 * Mount the War Room bar after `after`. view "match-live" or "replay". Returns:
 * look(abbr, tapped) as the player hovers or taps, live(moment, first), ended(e, row) with e the result screen's
 * payload plus {match_id, me}, replay(rec, frames, at), connect(app).
 */
export function warRoom({ after, view, superseded = () => false, names = {} }) {
  const doc = after.ownerDocument;
  const bar = doc.createElement("div");
  bar.className = "asks"; bar.hidden = true; bar.setAttribute("aria-label", "Ask the War Room");
  bar.innerHTML = `<span class="k brass">Ask Claude</span><button data-ask="brief">Brief me</button><button data-ask="region">Tap a state on the map</button>${view === "replay" ? '<button data-ask="rematch">Rematch charter</button>' : ""}<span class="status" role="status"></span>`;
  after.after(bar);
  const btn = (k) => bar.querySelector(`[data-ask="${k}"]`);
  let src = null, looking = null, over = null, extra = null;
  const facts = () => {
    if (!src) return null;
    const f = src.rec ? replayFacts(src.rec, src.frames, src.at, { looking, names }) : liveFacts(src.m, { first: src.first, looking, names });
    if (over) {
      Object.assign(f, { outcome: over.outcome, place: over.place, wars: null, season: f.season ?? over.outcome.season });
      if (!f.standings.length) f.standings = over.standings; // ended before this board saw a moment
    }
    return f;
  };
  const feed = contextFeed({ superseded });
  const q = asker({ superseded, onChange: () => render() });
  function render() {
    const f = facts();
    bar.hidden = !f || !q.ready();
    if (!f) return;
    const busy = q.pending();
    btn("brief").hidden = !!over && view !== "replay";
    btn("brief").disabled = busy;
    btn("region").textContent = regionLabel(f.looking);
    btn("region").disabled = busy || !f.looking;
    if (btn("rematch")) btn("rematch").disabled = busy;
    if (extra) { extra.disabled = busy; extra.hidden = superseded(); }
    bar.querySelector(".status").textContent = q.note();
  }
  const go = (k) => { const f = facts(); if (f) q.ask(k === "brief" ? briefText(f) : k === "region" ? regionText(f) : rematchText(f)); };
  bar.addEventListener("click", (e) => { const k = e.target.closest("[data-ask]")?.dataset.ask; if (k) go(k); });
  const push = () => { feed.send(facts()); render(); };
  return {
    look(ab, tapped = false) { if (!ab || (ab === looking && !tapped)) return; looking = ab; tapped ? push() : render(); },
    live(m, first) { src = { m, first }; push(); },
    replay(rec, frames, at) { src = { rec, frames, at }; push(); },
    /** The match ended: add "Rematch charter" to the result screen's button row. */
    ended(e, row) {
      const me = e.me ?? src?.m?.situation?.context?.me;
      const seat = (x) => (typeof x === "number" ? e.seats?.[x]?.[0] ?? e.seats?.[x] : x);
      const standings = (e.standings || []).map((s, i) => ({ seat: seat(s.seat ?? s.bloc), rank: s.place ?? s.rank ?? i + 1, score: s.score_permille != null ? Math.round(s.score_permille / 10) : null, regions: s.regions ?? null }))
        .sort((a, b) => a.rank - b.rank);
      over = { outcome: { winner: seat(e.winner) ?? null, path: e.path || null, season: e.season ?? null }, place: standings.find((s) => s.seat === me)?.rank ?? null, standings };
      if (!src) src = { m: { match_id: e.match_id, situation: { context: { me } } }, first: null };
      if (row) {
        extra = doc.createElement("button");
        extra.className = "asks-extra";
        extra.textContent = "Rematch charter";
        extra.onclick = () => go("rematch");
        row.append(extra);
      }
      push();
    },
    connect(app) { feed.connect(app); q.connect(app); render(); },
    render,
  };
}
