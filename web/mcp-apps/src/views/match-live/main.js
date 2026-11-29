// Live match (ui://charter/match-live, opened by join_room, get_moment, submit_moment and answer_offers): the real
// map with who holds each state, fronts and armies, the moment your agent is deciding and its answer.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc, seatChip, seatColor } from "../../lib/dom.js";
import { board, neighbours, stateName, properNames, useCountry, current } from "../../lib/board.js";
import { situationHtml, decisionHtml, strengthHtml, setRegionNames } from "../../lib/moment.js";
import { redPhone, callLine } from "./phone.js";
import { supersession } from "../../lib/supersede.js";
import { regions } from "../../lib/board.js";
import { overlay } from "../../lib/overlay.js";
import { telestrator } from "../../lib/telestrator.js";
import { spoils, watchParty, posterWorld } from "../../lib/endgame.js";
import { roster, nameOf, identityHtml, cardsHtml, statusText } from "../../lib/whoami.js";
import { warRoom } from "../../lib/asks.js";
import { createReactions } from "../../../../site/board/js/reactions/reactions.js";
import { deriveReactions } from "../../../../site/board/js/reactions/derive.js";

setRegionNames(stateName);

const POLL_MS = 5000, RING_POLL_MS = 2000;
import { COUNTRY, countryOf, abbr } from "../../lib/countries.js";
const ui = { matchId: null, me: null, first: null, moment: null, secs: 0, decision: null, owners: {}, preview: null, phone: null, cursor: 0, over: false, feed: {}, R: new Map(), fedSeason: null };
const PATH = { dominion: "military conquest", ascendancy: "science", renown: "culture", prosperity: "the economy", concord: "diplomacy" };

// Ask the War Room: buttons that hand the conversation to Claude, and live model context each moment.
const room = warRoom({ after: $(".stage"), view: "match-live", superseded: () => elect.superseded(), names: { region: stateName, event: properNames } });
const map = board($("#map"), { onSelect: (ab) => room.look(ab, true), onHover: (ab, x, y) => {
  room.look(ab);
  const tip = $("#tip");
  if (!ab) { tip.hidden = true; return; }
  const s = ui.owners[ab];
  tip.innerHTML = `<b>${esc(stateName(ab))}</b><br><span class="k">${s ? "Held by " + (s === ui.me ? "you" : esc(nameOf(ui.R.get(s), s))) : "Unheld"}</span>`;
  tip.style.left = x + 14 + "px"; tip.style.top = y + 12 + "px"; tip.hidden = false;
} });
$("#zin").onclick = () => map.zoom(1.6);
$("#zout").onclick = () => map.zoom(1 / 1.6);
$("#zhome").onclick = () => map.home();

const status = (t, kind = "") => { $("#status").textContent = t; $("#status").className = "status " + kind; };

function ring() {
  const f = Math.max(0, ui.secs) / 30, c = 2 * Math.PI * 16, col = "#e5533f";
  $("#ring").innerHTML = `<circle cx="20" cy="20" r="16" fill="none" stroke="rgba(229,83,63,.25)" stroke-width="4"/><circle cx="20" cy="20" r="16" fill="none" stroke="${col}" stroke-width="4" stroke-dasharray="${(c * f).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 20 20)"/><text x="20" y="24.5" text-anchor="middle" font-family="IBM Plex Mono,monospace" font-weight="600" font-size="12" fill="${col}">${Math.max(0, Math.ceil(ui.secs))}</text>`;
}

/** Fronts: where you are at war (or would be), from your strongest bordering state into theirs. */
function fronts(c, d, enemies = c.at_war_with || []) {
  const forces = Object.fromEntries([...(d.mine || []), ...(d.border || [])].map((r) => [abbr(r.id), r.forces]));
  const out = [];
  for (const r of d.border || []) {
    if (!enemies.includes(r.holder)) continue;
    const to = abbr(r.id);
    const from = [...(neighbours.get(to) || [])].filter((a) => ui.owners[a] === c.me).sort((a, b) => (forces[b] || 0) - (forces[a] || 0))[0];
    if (from) out.push({ from, to, seat: c.me });
    if (out.length === 3) break;
  }
  return { fronts: out, forces: Object.fromEntries(Object.entries(forces).filter(([, k]) => k > 0)) };
}

/** The moves a plan would make, as board layers: its attacks, the wars it declares and the troops it raises. */
function planLayers(c, d, policy) {
  const war = policy?.war || {}, declared = (war.declare_war_on || []).filter((s) => !(c.at_war_with || []).includes(s));
  const f = fronts(c, d, [...(c.at_war_with || []), ...declared]);
  // Regions the board doesn't know (finer than states) are left off the map; the cards still list them.
  const known = (id) => neighbours.has(abbr(id));
  const pushes = (war.push || []).filter((x) => known(x.from) && known(x.to)).map((x) => ({ from: abbr(x.from), to: abbr(x.to), seat: c.me }));
  if (pushes.length) f.fronts = [...pushes, ...f.fronts.filter((x) => declared.includes(ui.owners[x.to]))].slice(0, 5);
  for (const r of war.raise || []) if (known(r)) f.forces[abbr(r)] = (f.forces[abbr(r)] || 0) + 1;
  return f;
}

function drawMap() {
  const m = ui.moment;
  if (!m) return;
  const { context: c = {}, digest: d = {} } = m.situation || {};
  const taken = Object.keys(ui.owners).filter((a) => ui.first[a] && ui.first[a] !== ui.owners[a]);
  for (const e of d.events || []) { const t = /^\w+ took (.+)$/.exec(e); if (t) { const a = Object.keys(ui.owners).find((k) => stateName(k) === t[1]); if (a && !taken.includes(a)) taken.push(a); } }
  const decided = ui.decision?.season === m.season ? ui.decision.args.policy : null;
  setMap({ owners: ui.owners, me: c.me, taken, ...spot(), ...planLayers(c, d, ui.preview || decided) });
  // While the phone is up, frame every state its options touch, so no card's moves fall off the map.
  const touched = (m.phone?.draft?.options || []).flatMap((o) => { const w = o.policy?.war || {}; return [...(w.push || []).flatMap((x) => [x.from, x.to]), ...(w.raise || [])]; });
  map.focus(touched.map(abbr).filter((a) => neighbours.has(a)));
}

/** C: your land lit, with a pennant on your capital. */
const spot = () => { const r = ui.R.get(ui.me); return { spot: !!ui.me, capital: r?.capital, meName: nameOf(r, ui.me) }; };

/** A, B and D: who you are, every seat by name, and the season in names. */
function whoami(m) {
  const d = m?.situation?.digest || {};
  ui.R = roster({ standings: d.standings, ...ui.feed }, stateName);
  if (!ui.me || !ui.R.size) return;
  const id = $("#ident"); id.hidden = false;
  const mandate = typeof d.directive === "string" ? d.directive : d.directive?.text;
  const open = id.querySelector("details")?.open;
  id.innerHTML = identityHtml(ui.R, ui.me, mandate);
  if (open) id.querySelector("details").open = true;
  $("#blocs").innerHTML = cardsHtml(ui.R, ui.me); $("#blocs").hidden = false; $("#chips").hidden = true;
  const regionAbbr = (name) => Object.keys(ui.owners).find((k) => stateName(k).toLowerCase() === String(name).toLowerCase()) || null;
  if (m) { $("#vstatus").textContent = statusText(d.season ?? m.season, d.events, ui.R, ui.me, { regionAbbr, before: (a) => (a && ui.prev?.[a]) || null }); $("#vstatus").hidden = false; }
}

// The board shows the match's country: the US is built in, another is fetched once (board.js useCountry).
// Until it arrives, moments and feed updates wait; a country whose map can't be had says so on the board.
let shown = "us", switching = null;
function inCountry(id, then) {
  const slug = countryOf(id) || "us";
  if (slug === shown) return true;
  if (switching?.slug !== slug) switching = { slug, p: useCountry(slug, callWhenReady).then((ok) => {
    shown = slug; ui.lastState = null; dropReactions();
    if (ok) posterWorld(current().world); else map.missing(COUNTRY[slug] || slug);
  }) };
  switching.p.then(then);
  return false;
}

function showMoment(m) {
  if (!inCountry(m.match_id, () => showMoment(m))) return;
  const { context: c = {}, digest: d = {} } = m.situation || {};
  ui.matchId = m.match_id; ui.me = c.me; ui.moment = m; ui.secs = m.seconds_left;
  // A model-called get_moment may send only the regions that changed hands since the seat's last moment.
  const owners = c.regions ? Object.fromEntries(Object.entries(c.regions).map(([k, v]) => [abbr(k), v]))
    : { ...ui.owners, ...Object.fromEntries(Object.entries(c.changed_regions || {}).map(([k, v]) => [abbr(k), v])) };
  if (ui.season !== m.season) { ui.prev = ui.owners; ui.season = m.season; }
  ui.owners = owners;
  ui.first ??= { ...ui.owners };
  whoami(m);
  // Names, kinds and capitals come from the public feed: ask once a season.
  if (app && ui.fedSeason !== m.season) { ui.fedSeason = m.season; spectate().catch(() => {}); }
  drawMap();
  $("#ring").style.visibility = "";
  const country = COUNTRY[m.match_id.split("-")[0]] || "Match";
  $("#kicker").textContent = `Mandate of Earth · Live match · ${m.match_id}`;
  $("#title").textContent = `${country} · Season ${d.season ?? m.season} of 40`;
  $("#chips").innerHTML = (d.standings || []).slice().sort((a, b) => a.rank - b.rank).map((s) =>
    `<span class="chip${s.seat === c.me ? " you" : ""}">#${s.rank} ${seatChip(s.seat, s.seat === c.me ? "you" : s.seat)} · score<b>${(s.score_permille / 10).toFixed(0)}</b> · ${s.regions} regions</span>`).join("");
  $("#when").textContent = `Season ${d.season ?? m.season} · ${d.why || "scheduled"}`;
  if (ui.decision && ui.decision.season == null) ui.decision.season = m.season;
  const decided = ui.decision?.season === m.season;
  const told = callLine(d);
  $("#what").textContent = decided ? "Your agent has decided" : m.kind === "Respond" ? "Your agent is answering offers" : "Your agent is choosing a plan";
  // What the player's last call did, over the map for the season it played in.
  $("#callout").hidden = !told;
  if (told) $("#callout").innerHTML = `<span class="k brass">Season ${esc(String(d.season ?? m.season))} · the red phone</span>${esc(told)}`;
  ui.phone?.update(m);
  $("#situation").innerHTML = situationHtml(m, properNames);
  if (!decided) $("#decision").innerHTML = strengthHtml(d);
  ring();
  room.live(m, ui.first);
}

function showDecision(args) {
  ui.decision = { season: ui.moment?.season, args };
  $("#what").textContent = "Your agent has decided";
  $("#decision").innerHTML = `<h3>${Array.isArray(args.answers) ? "Its replies" : "Its plan"}</h3>` + decisionHtml(args, ui.me);
  drawMap(); // draw its planned attacks on the map
}

function waiting(t) {
  ui.matchId = t.match_id;
  $("#title").textContent = `Seat taken: ${COUNTRY[t.match_id.split("-")[0]] || "the next room"}`;
  $("#what").textContent = `Starts ${new Date(t.starts_at * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}`;
  $("#when").textContent = `Match ${t.match_id} · you play ${t.seat}`;
  $("#ring").style.visibility = "hidden";
  status("House agents fill any empty seats when the room starts. This view updates when your first moment opens.");
}

/**
 * The match is over: who won and how, the final standings, and the way to the replay. Reads get_moment's
 * ended payload ({status: "ended", winner, path, season, standings, watch_url}) or the spectate state.
 */
function ended(e) {
  if (ui.over) return;
  ui.over = true;
  ui.phone?.update(null);
  document.body.classList.add("over");
  const seatOf = (x) => (typeof x === "number" ? e.seats?.[x]?.[0] ?? e.seats?.[x] : x);
  const winner = seatOf(e.winner), you = winner && winner === ui.me;
  const country = COUNTRY[String(ui.matchId).split("-")[0]] || "Match";
  $("#kicker").textContent = `Mandate of Earth · Match over · ${ui.matchId}`;
  $("#title").textContent = winner ? `${country} · ${you ? "You won" : `${winner[0].toUpperCase()}${winner.slice(1)} won`}${e.path ? ` by ${PATH[e.path] || e.path}` : " on score"}${e.season ? ` · season ${e.season}` : ""}` : `${country} · The match is over`;
  $("#when").textContent = "Final";
  $("#what").textContent = you ? "Your mandate is granted" : "The match is over";
  $("#ring").style.visibility = "hidden";
  // Standings come sorted (by regions held) and may carry no place of their own.
  const rows = (e.standings || []).map((s, i) => ({ ...s, place: s.place ?? s.rank ?? i + 1 })).sort((a, b) => a.place - b.place).map((s) => {
    const seat = seatOf(s.seat ?? s.bloc);
    return `<tr><td>#${s.place}</td><td>${seatChip(seat, seat === ui.me ? "you" : nameOf(ui.R.get(seat), seat))}</td><td>${s.score_permille != null ? (s.score_permille / 10).toFixed(0) : s.score ?? ""}</td><td>${s.regions ?? ""}</td></tr>`;
  }).join("");
  $("#decision").innerHTML = (rows ? `<h3>Final standings</h3><table class="states"><thead><tr><th></th><th>Seat</th><th>Score</th><th>Regions</th></tr></thead><tbody>${rows}</tbody></table>` : "")
    + `<p class="row"><button class="primary" id="see-replay">See the replay</button></p>`;
  $("#see-replay").onclick = (ev) => { ev.target.disabled = true; app?.message(`Show me the replay of match ${ui.matchId}.`).catch(() => { ev.target.disabled = false; }); };
  room.ended({ ...e, match_id: ui.matchId, me: ui.me }, $("#see-replay").parentElement);
  if (e.watch_url || e.replay_url) $("#decision").insertAdjacentHTML("beforeend", `<p class="k">Replay on the web: <a href="#" id="open-replay">${esc((e.replay_url || e.watch_url).replace(/^https:\/\//, ""))}</a></p>`);
  $("#open-replay")?.addEventListener("click", (ev) => { ev.preventDefault(); app?.openLink(e.replay_url || e.watch_url).catch(() => {}); });
  $("#situation").innerHTML = `<h3>How it ended</h3><p>${winner ? `${you ? "You" : esc(winner[0].toUpperCase() + winner.slice(1))} took the mandate${e.path ? ` by ${esc(PATH[e.path] || e.path)}` : " on score"}${e.season ? ` in season ${esc(String(e.season))}` : ""}.` : "The match is over."} Every decision, statement and private reason is in the replay.</p>`;
  if (!Object.keys(ui.owners).length && app) spectate().catch(() => {}); // the final map, if the feed still has it
  status("Final. This board has stopped updating.");
  if (!elect.superseded()) spoils($("#decision"), { app: () => app, superseded: elect.superseded, result: () => ({ ...e, matchId: ui.matchId, replayUrl: e.replay_url, winner, me: ui.me, owners: ui.owners, civ: ui.civ, charter: ui.charter,
    standings: (e.standings || []).map((s, i) => ({ place: s.place ?? s.rank ?? i + 1, seat: seatOf(s.seat ?? s.bloc), regions: s.regions })).sort((a, b) => a.place - b.place) }) });
}

/** Who holds what from the public spectate feed, for when no moment is open; it also says when the match ends. */
// ---- Map Reactions (web/site/board/js/reactions, shared with the watch page): each spectate poll's changes play on
// the map, the camera follows the biggest one, and a region being taken shows its old holder until the strike lands.
let reactions = null, dropLayer = null;
function dropReactions() { reactions?.clear(); dropLayer?.(); reactions = dropLayer = null; }
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;
function react(next, events) {
  if (!reactions) {
    const geo = map.geo((seat) => ({ name: nameOf(ui.R.get(seat), seat), color: seatColor(seat) }));
    reactions = createReactions({ geo, reducedMotion, capital: (seat) => (ui.feed.blocs || []).find((b) => b.seat === seat)?.capital ?? null,
      onCommit: () => (ui.moment ? drawMap() : setMap({ owners: ui.owners, me: ui.me, taken: [], ...spot() })), request: () => map.redraw() });
    reactions.setSeats?.(() => (ui.feed.blocs || []).filter((b) => b.alive !== false).map((b) => b.seat));
    let looked = null;
    dropLayer = map.addLayer((ctx, now, info) => {
      reactions.draw(ctx, now, { ...info, matrix: info.matrix.map((v) => v / info.pixelRatio) });
      const [ox, oy] = reactions.shake(now); $("#map").style.transform = ox || oy ? `translate(${ox.toFixed(1)}px,${oy.toFixed(1)}px)` : "";
      // The director camera, except while the phone frames its options.
      const f = ui.phone?.ringing() ? null : reactions.focus(), key = f ? `${f.x | 0},${f.y | 0},${f.zoom}` : "";
      if (key !== looked) { looked = key; map.look(f); }
      return reactions.busy();
    });
  }
  const list = deriveReactions(ui.lastState, next, events);
  ui.lastState = next;
  if (list.length) reactions.pushAll(list);
}
/** What the map shows: the owners, except regions a reaction is still holding at their old holder. */
function setMap(m) {
  const held = reactions?.held();
  if (held?.size) { m = { ...m, owners: { ...m.owners } }; for (const [region, seat] of held) m.owners[abbr(region)] = seat; }
  map.set(m);
}

async function spectate() {
  if (!inCountry(ui.matchId, () => spectate().catch(() => {}))) return;
  ui.specAt = Date.now();
  const r = await app.call("spectate", { match_id: ui.matchId, cursor: ui.cursor });
  const d = resultData(r);
  if (resultError(r) || !d) return;
  // A finished match the server no longer holds: final, stop polling.
  if (d.status === "gone" || (d.ended && !d.state)) return ended({ ...d, ...(d.ended && typeof d.ended === "object" ? d.ended : {}) });
  if (Number.isFinite(d.cursor)) ui.cursor = d.cursor;
  const st = d.state;
  if (!st) return;
  react(st, d.events || []);
  if (st.seats || st.blocs) { ui.feed = { seats: st.seats, blocs: st.blocs }; whoami(ui.moment); if (ui.moment) drawMap(); }
  if (Array.isArray(st.owners)) {
    ui.owners = Object.fromEntries(st.owners.map(([t, seat]) => [abbr(t), seat]));
    ui.first ??= { ...ui.owners };
    if (ui.moment) drawMap(); else setMap({ owners: ui.owners, me: ui.me, taken: [], ...spot() });
  }
  if (st.ended) ended({ ...st, seats: st.seats });
}

let app = null;
// A result can arrive before connect() resolves; a tool call made then waits for the bridge.
const callWhenReady = async (n, a) => { while (!app) await new Promise((r) => setTimeout(r, 50)); return app.call(n, a); };
// Older boards in the chat freeze once a newer one appears; offscreen boards don't poll.
let onScreen = true;
if (window.IntersectionObserver) new IntersectionObserver((es) => { onScreen = es.some((e) => e.isIntersecting); }).observe(document.body);
// App tools: Claude can point at regions, draw arrows and pin notes on this board (lib/telestrator.js).
const tools = telestrator({ draw: overlay(map), regions, season: (n, live = ui.moment?.situation?.digest?.season ?? ui.moment?.season) =>
  `Nothing changed: this is the live board, and it shows the live season only${live != null ? ` (season ${live})` : ""}. To show season ${n}, open the match's replay with get_replay once the match is over.` });
const elect = supersession("match-live", () => {
  tools.retire(); app?.toolsChanged(); // only the newest board takes Claude's drawings
  ui.phone?.stop(); ui.phone?.update(null);
  document.body.classList.add("superseded"); // collapses to a one-line strip
  reactions?.clear(); map.release();
  status("A newer board is open further down this chat. This one has stopped updating.");
});
const party = watchParty($("#status"), { app: () => app, superseded: elect.superseded });
async function poll() {
  if (!app || !ui.matchId || ui.over || document.hidden || !onScreen || elect.superseded()) return;
  try {
    const r = await app.call("get_moment", { match_id: ui.matchId, from_board: true });
    const d = resultData(r);
    if (d?.status === "ended" || d?.ended) return ended(d.ended && typeof d.ended === "object" ? d.ended : d);
    if (!resultError(r) && d?.situation) {
      showMoment(d); status("");
      if (Date.now() - (ui.specAt || 0) >= POLL_MS) await spectate(); // the feed that drives Map Reactions
      return;
    }
    // No moment open: the phone's line is closed too, so the two panels never disagree.
    ui.phone?.update(null);
    if (ui.moment) { $("#what").textContent = "Waiting for the next moment"; ui.secs = 0; ring(); }
    else { $("#what").textContent = "Between moments"; $("#title").textContent = `${COUNTRY[ui.matchId.split("-")[0]] || "Match"} · ${ui.matchId}`; }
    await spectate();
  } catch { status("Can't reach the game right now. Trying again.", "bad"); }
}
setInterval(() => { if (ui.secs > 0) { ui.secs -= 1; ring(); } }, 1000);
let last = 0;
setInterval(() => { const gap = ui.phone?.ringing() ? RING_POLL_MS : POLL_MS; if (Date.now() - last >= gap) { last = Date.now(); poll(); } }, 500);
ring();

app = await connect({ name: "mandate-match-live", version: "1" }, {
  tools,
  input: (a) => {
    if (a.match_id) ui.matchId = a.match_id;
    if (a.charter) { ui.charter = a.charter; ui.civ = a.civilization; }
    if (a.policy || Array.isArray(a.answers)) showDecision(a);
    else if (a.country) { $("#title").textContent = `Joining ${COUNTRY[a.country] || a.country}`; status(`Your agent is taking a seat as ${a.civilization || "your civilization"}…`); }
  },
  result: (r) => {
    elect.setKey(r?.structuredContent?.board);
    const err = resultError(r);
    if (err) { status(err, "bad"); return; }
    const d = resultData(r);
    party.set(d?.match_id || d?.ticket?.match_id || ui.matchId, d?.watch_url);
    if (d?.ticket?.seat) ui.me ??= d.ticket.seat;
    if (d?.status === "ended" || d?.ended) { if (d.match_id) ui.matchId = d.match_id; ended(d.ended && typeof d.ended === "object" ? d.ended : d); }
    else if (d?.situation) showMoment(d);
    else if (d?.ticket) waiting(d.ticket);
    else if (d?.accepted) { status("The game accepted your agent's answer.", "ok"); poll(); }
  },
});
room.connect(app);
// Expand to full screen; Claude only allows it straight from a click.
const big = $("#zbig");
if (!(app.hostContext().availableDisplayModes || ["fullscreen"]).includes("fullscreen")) big.hidden = true;
big.onclick = () => app.fullscreen().catch(() => {});
ui.phone = redPhone({ preview: (policy) => { ui.preview = policy; drawMap(); }, call: (n, a) => app.call(n, a) });
if (ui.moment) ui.phone.update(ui.moment);
if (ui.over && !Object.keys(ui.owners).length) spectate().catch(() => {}); // ended before the bridge was up
poll();
