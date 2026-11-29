// Live match (ui://charter/match-live, opened by get_moment and the other match tools): the real map with who
// holds each state, fronts and armies, and the moment your agent is deciding. It refreshes with get_moment.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc, seatChip } from "../../lib/dom.js";
import { board, neighbours, stateName, properNames } from "../../lib/board.js";
import { situationHtml, strengthHtml, setRegionNames } from "../../lib/moment.js";

setRegionNames(stateName);

const POLL_MS = 5000;
const COUNTRY = { us: "United States", brazil: "Brazil" };
const abbr = (id) => id.replace(/^us-/, "").toUpperCase();
const ui = { matchId: null, me: null, first: null, moment: null, secs: 0, owners: {} };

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
  map.set({ owners: ui.owners, me: c.me, taken, ...fronts(c, d) });
  const country = COUNTRY[m.match_id.split("-")[0]] || "Match";
  $("#kicker").textContent = `Mandate of Earth · Live match · ${m.match_id}`;
  $("#title").textContent = `${country} · Season ${d.season ?? m.season} of 40`;
  $("#chips").innerHTML = (d.standings || []).slice().sort((a, b) => a.rank - b.rank).map((s) =>
    `<span class="chip${s.seat === c.me ? " you" : ""}">#${s.rank} ${seatChip(s.seat, s.seat === c.me ? "you" : s.seat)} · score<b>${(s.score_permille / 10).toFixed(0)}</b> · ${s.regions} states</span>`).join("");
  $("#when").textContent = `Season ${d.season ?? m.season} · ${d.why || "scheduled"}`;
  $("#what").textContent = m.kind === "Respond" ? "Your agent is answering offers" : "Your agent is choosing a plan";
  $("#situation").innerHTML = situationHtml(m, properNames);
  $("#decision").innerHTML = strengthHtml(d);
  ring();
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
  input: (a) => { if (a.match_id) ui.matchId = a.match_id; },
  result: (r) => {
    const err = resultError(r);
    if (err) { status(err, "bad"); return; }
    const d = resultData(r);
    if (d?.situation) showMoment(d);
    else if (d?.accepted) { status("The game accepted your agent's answer.", "ok"); poll(); }
  },
});
poll();
