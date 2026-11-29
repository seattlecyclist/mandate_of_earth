// Replay (ui://charter/replay, opened by get_replay): a finished match season by season on the real map, with
// every seat's decisions, statements and private reasons, and the final standings. The signed log is the tool's
// text; who held each state each season comes in structuredContent.season_changes or .seasons (replayed on the server's engine,
// since the default view CSP blocks WebAssembly here). Without it the view shows the decisions only.
import { connect, resultError } from "../../lib/bridge.js";
import { $, esc, seatChip } from "../../lib/dom.js";
import { board, stateName, useCountry, current } from "../../lib/board.js";
import { framesOf } from "../../lib/frames.js";
import { regions } from "../../lib/board.js";
import { overlay } from "../../lib/overlay.js";
import { telestrator } from "../../lib/telestrator.js";
import { spoils, fromReplay, posterWorld } from "../../lib/endgame.js";
import { warRoom } from "../../lib/asks.js";

const PATH = { dominion: "military conquest", ascendancy: "science", renown: "culture", prosperity: "the economy", concord: "diplomacy" };
import { countryOf, countryName } from "../../lib/countries.js";
const SOURCE = { player: "player's agent", scripted: "house", model: "house", deadline: "missed the deadline", autopilot: "autopilot" };
const room = warRoom({ after: $(".scrub"), view: "replay", names: { region: stateName } }); // Ask the War Room
const map = board($("#map"), { onSelect: (ab) => room.look(ab, true), onHover: (ab, x, y) => {
  room.look(ab);
  const tip = $("#tip"); if (!ab || !ui.frames.length) { tip.hidden = true; return; }
  const s = ui.frames[ui.at].owners[ab];
  tip.innerHTML = `<b>${esc(stateName(ab))}</b><br><span class="k">${s ? "Held by " + esc(s) : "Unheld"}</span>`;
  tip.style.left = x + 14 + "px"; tip.style.top = y + 12 + "px"; tip.hidden = false;
} });
const ui = { rec: null, frames: [], at: 0, timer: 0 };
// App tools: Claude can point at regions, draw arrows and pin notes, and jump to a season (lib/telestrator.js).
const tools = telestrator({ draw: overlay(map), regions, season: (n) => {
  if (!ui.frames.length || $(".stage").hidden) return `Nothing changed: this replay has no season-by-season map, so it can't show season ${n}.`;
  if (n > ui.frames.length) return `Nothing changed: this replay has seasons 1 to ${ui.frames.length}.`;
  stop(); show(n - 1);
  const held = {}; for (const s of Object.values(ui.frames[n - 1].owners)) if (s) held[s] = (held[s] || 0) + 1;
  return `Showing season ${n} of ${ui.frames.length}: ${Object.entries(held).map(([s, k]) => `${s} holds ${k} regions`).join(", ") || "nobody holds a region"}.`;
} });

function show(i) {
  ui.at = i;
  const f = ui.frames[i], rec = ui.rec, season = i + 1;
  const prev = ui.frames[Math.max(0, i - 1)].owners;
  map.set({ owners: f.owners, me: player(), taken: Object.keys(f.owners).filter((a) => ui.frames[0].owners[a] !== f.owners[a]) });
  $("#season").value = season;
  $("#label").textContent = `Season ${season} of ${ui.frames.length}`;
  const count = {}; for (const s of Object.values(f.owners)) if (s) count[s] = (count[s] || 0) + 1;
  $("#held").innerHTML = rec.seats.map((s) => `<span class="chip">${seatChip(s.seat, s.seat === player() ? "you" : s.seat)}<b>${count[s.seat] || 0}</b> regions</span>`).join("");
  const changed = Object.keys(f.owners).filter((a) => prev[a] !== f.owners[a]).map((a) => `${f.owners[a] ? seatChip(f.owners[a], f.owners[a] === player() ? "you" : f.owners[a]) : "Nobody"} took ${esc(stateName(a))}`);
  const ms = rec.moments.filter((m) => m.season === i);
  $("#mh").textContent = ms.length ? `What the seats decided, season ${season}` : `Season ${season}`;
  $("#moments").innerHTML = changed.map((c) => `<li>${c}</li>`).join("") + ms.map((m) =>
    `<li>${seatChip(m.seat)} <span class="k">${m.round === "respond" ? "answered offers" : "set a plan"} · ${SOURCE[m.source] || esc(m.source)}</span>${m.statement ? `<q>${esc(m.statement)}</q>` : ""}${m.reason ? `<span class="why">Why: ${esc(m.reason)}</span>` : ""}</li>`).join("")
    || '<li>Nobody decided anything this season; the engine played their policies.</li>';
  room.replay(rec, ui.frames, i);
}
const player = () => ui.rec?.seats.find((s) => s.kind === "PlayerMcp" || s.kind === "PlayerApi")?.seat ?? null;

function finals(rec) {
  const who = (s) => s.kind === "House" ? `House · ${esc(s.persona || "")}` : s.seat === player() ? "You" : "Player";
  // Scores are the engine's fixed-point totals: shown against the best score, like the in-match chips.
  const top = Math.max(1, ...rec.standings.map((st) => +st.score || 0));
  const last = ui.frames[ui.frames.length - 1]?.owners || {}, held = {};
  for (const s of Object.values(last)) if (s) held[s] = (held[s] || 0) + 1;
  const won = (st) => st.victory || (rec.outcome && rec.outcome.winner === st.bloc ? rec.outcome.path : null);
  $("#final").innerHTML = rec.standings.map((st) => { const s = rec.seats[st.bloc];
    return `<tr><td>#${st.place}</td><td>${seatChip(s.seat)}</td><td>${who(s)}</td><td class="num">${Math.round(((+st.score || 0) / top) * 100)}</td><td class="num">${held[s.seat] != null ? `${held[s.seat]} regions` : ""}</td><td>${won(st) ? `<span class="win">won by ${esc(PATH[won(st)] || won(st))}</span>` : ""}</td></tr>`; }).join("");
}

async function load(text, sc) {
  const have = !!(sc?.season_changes?.start || sc?.seasons?.length);
  let signed, rec;
  try { signed = JSON.parse(text); rec = JSON.parse(signed.body); } catch { $("#title").textContent = "This replay could not be read"; return; }
  ui.rec = rec;
  // The match's own country: the US is built in, another is fetched once; without it the board says so.
  const slug = countryOf(rec.match_id) || countryOf(rec.country) || "us";
  if (await useCountry(slug, callWhenReady)) posterWorld(current().world); else map.missing(countryName(slug));
  const o = rec.outcome, winner = o ? rec.seats[o.winner]?.seat : rec.seats[rec.standings[0]?.bloc]?.seat;
  $("#kicker").textContent = `Mandate of Earth · Replay · ${rec.match_id}`;
  $("#title").textContent = `${countryName(countryOf(rec.match_id) || rec.country)} · ${winner === player() ? "You" : winner} won${o ? ` by ${PATH[o.path] || o.path} at season ${o.season}` : " on score at season 40"}`;
  ui.frames = framesOf(rec, sc);
  finals(rec);
  $("#season").max = ui.frames.length;
  $("#verified").textContent = `Signed by the game server (key ${signed.key_id}).` + (have ? "" : " The season-by-season map isn't available for this match yet.");
  $(".stage").hidden = !have;
  show(0);
  spoils(document.body, { app: () => app, replayText: () => text, result: () => fromReplay(rec, ui.frames, player()) });
}

$("#season").addEventListener("input", (e) => { stop(); show(+e.target.value - 1); });
const stop = () => { clearInterval(ui.timer); ui.timer = 0; $("#play").textContent = "▶"; };
$("#play").onclick = () => {
  if (ui.timer) return stop();
  if (ui.at >= ui.frames.length - 1) show(0);
  $("#play").textContent = "❚❚";
  ui.timer = setInterval(() => (ui.at < ui.frames.length - 1 ? show(ui.at + 1) : stop()), 700);
};

let app = null;
// A result can arrive before connect() resolves; a tool call made then waits for the bridge.
const callWhenReady = async (n, a) => { while (!app) await new Promise((r) => setTimeout(r, 50)); return app.call(n, a); };
app = await connect({ name: "mandate-replay", version: "1" }, {
  tools,
  result: (r) => {
    const err = resultError(r);
    if (err) { $("#title").textContent = err; return; }
    load((r.content || []).find((c) => c.type === "text")?.text || "", r.structuredContent);
  },
});
room.connect(app);
