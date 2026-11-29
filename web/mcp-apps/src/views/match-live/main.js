// Live match (ui://charter/match-live, opened by join_room, get_moment, submit_moment and answer_offers): the real
// map with who holds each state, fronts and armies, the moment your agent is deciding and its answer.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc, seatChip } from "../../lib/dom.js";
import { board, neighbours, stateName, properNames } from "../../lib/board.js";
import { situationHtml, decisionHtml, strengthHtml, setRegionNames } from "../../lib/moment.js";

setRegionNames(stateName);

const POLL_MS = 5000;
const COUNTRY = { us: "United States", brazil: "Brazil" };
const abbr = (id) => id.replace(/^us-/, "").toUpperCase();
const ui = { matchId: null, me: null, first: null, moment: null, secs: 0, decision: null, owners: {} };

const map = board($("#map"), { onHover: (ab, x, y) => {
  const tip = $("#tip");
  if (!ab) { tip.hidden = true; return; }
  const s = ui.owners[ab];
  tip.innerHTML = `<b>${esc(stateName(ab))}</b><br><span class="k">${s ? "Held by " + (s === ui.me ? "you" : esc(s)) : "Unheld"}</span>`;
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

/** Fronts: where you are at war, from your strongest bordering state into theirs. */
function fronts(c, d) {
  const forces = Object.fromEntries([...(d.mine || []), ...(d.border || [])].map((r) => [abbr(r.id), r.forces]));
  const out = [];
  for (const r of d.border || []) {
    if (!(c.at_war_with || []).includes(r.holder)) continue;
    const to = abbr(r.id);
    const from = [...(neighbours.get(to) || [])].filter((a) => ui.owners[a] === c.me).sort((a, b) => (forces[b] || 0) - (forces[a] || 0))[0];
    if (from) out.push({ from, to, seat: c.me });
    if (out.length === 3) break;
  }
  return { fronts: out, forces: Object.fromEntries(Object.entries(forces).filter(([, k]) => k > 0)) };
}

function showMoment(m) {
  const { context: c = {}, digest: d = {} } = m.situation || {};
  ui.matchId = m.match_id; ui.me = c.me; ui.moment = m; ui.secs = m.seconds_left;
  ui.owners = Object.fromEntries(Object.entries(c.regions || {}).map(([k, v]) => [abbr(k), v]));
  ui.first ??= { ...ui.owners };
  const taken = Object.keys(ui.owners).filter((a) => ui.first[a] && ui.first[a] !== ui.owners[a]);
  for (const e of d.events || []) { const t = /^\w+ took (.+)$/.exec(e); if (t) { const a = Object.keys(ui.owners).find((k) => stateName(k) === t[1]); if (a && !taken.includes(a)) taken.push(a); } }
  const f = fronts(c, d), planned = ui.decision?.season === m.season ? ui.decision.args.policy?.war?.push || [] : [];
  f.fronts.push(...planned.map((p) => ({ from: abbr(p.from), to: abbr(p.to), seat: c.me })));
  map.set({ owners: ui.owners, me: c.me, taken, ...f });
  $("#ring").style.visibility = "";
  const country = COUNTRY[m.match_id.split("-")[0]] || "Match";
  $("#kicker").textContent = `Mandate of Earth · Live match · ${m.match_id}`;
  $("#title").textContent = `${country} · Season ${d.season ?? m.season} of 40`;
  $("#chips").innerHTML = (d.standings || []).slice().sort((a, b) => a.rank - b.rank).map((s) =>
    `<span class="chip${s.seat === c.me ? " you" : ""}">#${s.rank} ${seatChip(s.seat, s.seat === c.me ? "you" : s.seat)} · score<b>${(s.score_permille / 10).toFixed(0)}</b> · ${s.regions} states</span>`).join("");
  $("#when").textContent = `Season ${d.season ?? m.season} · ${d.why || "scheduled"}`;
  if (ui.decision && ui.decision.season == null) ui.decision.season = m.season;
  const decided = ui.decision?.season === m.season;
  $("#what").textContent = decided ? "Your agent has decided" : m.kind === "Respond" ? "Your agent is answering offers" : "Your agent is choosing a plan";
  $("#situation").innerHTML = situationHtml(m, properNames);
  if (!decided) $("#decision").innerHTML = strengthHtml(d);
  ring();
}

function showDecision(args) {
  ui.decision = { season: ui.moment?.season, args };
  $("#what").textContent = "Your agent has decided";
  $("#decision").innerHTML = `<h3>${Array.isArray(args.answers) ? "Its replies" : "Its plan"}</h3>` + decisionHtml(args, ui.me);
  if (ui.moment) showMoment(ui.moment); // draw its planned attacks on the map
}

function waiting(t) {
  ui.matchId = t.match_id;
  $("#title").textContent = `Seat taken: ${COUNTRY[t.match_id.split("-")[0]] || "the next room"}`;
  $("#what").textContent = `Starts ${new Date(t.starts_at * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}`;
  $("#when").textContent = `Match ${t.match_id} · you play ${t.seat}`;
  $("#ring").style.visibility = "hidden";
  status("House agents fill any empty seats when the room starts. This view updates when your first moment opens.");
}

let app = null;
async function poll() {
  if (!app || !ui.matchId || document.hidden) return;
  try {
    const r = await app.call("get_moment", { match_id: ui.matchId });
    const d = resultData(r);
    if (!resultError(r) && d?.situation) { showMoment(d); status(""); }
    else if (ui.moment) { $("#what").textContent = "Waiting for the next moment"; ui.secs = 0; ring(); }
  } catch { status("Can't reach the game right now. Trying again.", "bad"); }
}
setInterval(() => { if (ui.secs > 0) { ui.secs -= 1; ring(); } }, 1000);
setInterval(poll, POLL_MS);
ring();

app = await connect({ name: "mandate-match-live", version: "1" }, {
  input: (a) => {
    if (a.match_id) ui.matchId = a.match_id;
    if (a.policy || Array.isArray(a.answers)) showDecision(a);
    else if (a.country) { $("#title").textContent = `Joining ${COUNTRY[a.country] || a.country}`; status(`Your agent is taking a seat as ${a.civilization || "your civilization"}…`); }
  },
  result: (r) => {
    const err = resultError(r);
    if (err) { status(err, "bad"); return; }
    const d = resultData(r);
    if (d?.situation) showMoment(d);
    else if (d?.ticket) waiting(d.ticket);
    else if (d?.accepted) { status("The game accepted your agent's answer.", "ok"); poll(); }
  },
});
poll();
