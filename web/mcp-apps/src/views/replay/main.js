// Replay (ui://charter/replay, opened by get_replay): a finished match season by season on the real map, with
// every seat's decisions, statements and private reasons, and the final standings. The signed log is the tool's
// text; who held each state each season comes in structuredContent.seasons (replayed on the server's engine,
// since the default view CSP blocks WebAssembly here). Without it the view shows the decisions only.
import { connect, resultError } from "../../lib/bridge.js";
import { $, esc, seatChip } from "../../lib/dom.js";
import { board, stateName } from "../../lib/board.js";

const PATH = { dominion: "military conquest", ascendancy: "science", renown: "culture", prosperity: "the economy", concord: "diplomacy" };
const COUNTRY = { us: "United States" };
const SOURCE = { player: "player's agent", scripted: "house", model: "house", deadline: "missed the deadline", autopilot: "autopilot" };
const abbr = (id) => id.replace(/^us-/, "").toUpperCase();
const map = board($("#map"), { onHover: (ab, x, y) => {
  const tip = $("#tip"); if (!ab || !ui.frames.length) { tip.hidden = true; return; }
  const s = ui.frames[ui.at].owners[ab];
  tip.innerHTML = `<b>${esc(stateName(ab))}</b><br><span class="k">${s ? "Held by " + esc(s) : "Unheld"}</span>`;
  tip.style.left = x + 14 + "px"; tip.style.top = y + 12 + "px"; tip.hidden = false;
} });
const ui = { rec: null, frames: [], at: 0, timer: 0 };

/** One frame per season: who holds each state, from the server's replay, or nobody when it sent none. */
export function framesOf(rec, seasons) {
  if (seasons?.length) return seasons.map((s) => ({ owners: Object.fromEntries(Object.entries(s.owners).map(([k, v]) => [abbr(k), v])) }));
  return rec.engine.hashes.map(() => ({ owners: {} }));
}

function show(i) {
  ui.at = i;
  const f = ui.frames[i], rec = ui.rec, season = i + 1;
  const prev = ui.frames[Math.max(0, i - 1)].owners;
  map.set({ owners: f.owners, me: player(), taken: Object.keys(f.owners).filter((a) => ui.frames[0].owners[a] !== f.owners[a]) });
  $("#season").value = season;
  $("#label").textContent = `Season ${season} of ${ui.frames.length}`;
  const count = {}; for (const s of Object.values(f.owners)) if (s) count[s] = (count[s] || 0) + 1;
  $("#held").innerHTML = rec.seats.map((s) => `<span class="chip">${seatChip(s.seat, s.seat === player() ? "you" : s.seat)}<b>${count[s.seat] || 0}</b> states</span>`).join("");
  const changed = Object.keys(f.owners).filter((a) => prev[a] !== f.owners[a]).map((a) => `${f.owners[a] ? seatChip(f.owners[a], f.owners[a] === player() ? "you" : f.owners[a]) : "Nobody"} took ${esc(stateName(a))}`);
  const ms = rec.moments.filter((m) => m.season === i);
  $("#mh").textContent = ms.length ? `What the seats decided, season ${season}` : `Season ${season}`;
  $("#moments").innerHTML = changed.map((c) => `<li>${c}</li>`).join("") + ms.map((m) =>
    `<li>${seatChip(m.seat)} <span class="k">${m.round === "respond" ? "answered offers" : "set a plan"} · ${SOURCE[m.source] || esc(m.source)}</span>${m.statement ? `<q>${esc(m.statement)}</q>` : ""}${m.reason ? `<span class="why">Why: ${esc(m.reason)}</span>` : ""}</li>`).join("")
    || '<li>Nobody decided anything this season; the engine played their policies.</li>';
}
const player = () => ui.rec?.seats.find((s) => s.kind === "PlayerMcp" || s.kind === "PlayerApi")?.seat ?? null;

function finals(rec) {
  const who = (s) => s.kind === "House" ? `House · ${esc(s.persona || "")}` : s.seat === player() ? "You" : "Player";
  $("#final").innerHTML = rec.standings.map((st) => { const s = rec.seats[st.bloc];
    return `<tr><td>#${st.place}</td><td>${seatChip(s.seat)}</td><td>${who(s)}</td><td>${st.victory ? `<span class="win">won by ${esc(PATH[st.victory] || st.victory)}</span>` : ""}</td></tr>`; }).join("");
}

function load(text, seasons) {
  let signed, rec;
  try { signed = JSON.parse(text); rec = JSON.parse(signed.body); } catch { $("#title").textContent = "This replay could not be read"; return; }
  ui.rec = rec;
  const o = rec.outcome, winner = o ? rec.seats[o.winner]?.seat : rec.seats[rec.standings[0]?.bloc]?.seat;
  $("#kicker").textContent = `Mandate of Earth · Replay · ${rec.match_id}`;
  $("#title").textContent = `${COUNTRY[rec.country] || rec.country} · ${winner === player() ? "You" : winner} won${o ? ` by ${PATH[o.path] || o.path} at season ${o.season}` : " on score at season 40"}`;
  finals(rec);
  ui.frames = framesOf(rec, seasons);
  $("#season").max = ui.frames.length;
  $("#verified").textContent = `Signed by the game server (key ${signed.key_id}).` + (seasons?.length ? "" : " The season-by-season map isn't available for this match yet.");
  $(".stage").hidden = !seasons?.length;
  show(0);
}

$("#season").addEventListener("input", (e) => { stop(); show(+e.target.value - 1); });
const stop = () => { clearInterval(ui.timer); ui.timer = 0; $("#play").textContent = "▶"; };
$("#play").onclick = () => {
  if (ui.timer) return stop();
  if (ui.at >= ui.frames.length - 1) show(0);
  $("#play").textContent = "❚❚";
  ui.timer = setInterval(() => (ui.at < ui.frames.length - 1 ? show(ui.at + 1) : stop()), 700);
};

await connect({ name: "mandate-replay", version: "1" }, {
  result: (r) => {
    const err = resultError(r);
    if (err) { $("#title").textContent = err; return; }
    load((r.content || []).find((c) => c.type === "text")?.text || "", r.structuredContent?.seasons);
  },
});
