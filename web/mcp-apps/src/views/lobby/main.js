// Lobby (ui://charter/lobby, opened by list_countries): the next live room for each country, when it starts and
// how many seats players hold. Picking one asks the agent, in the conversation, to join it.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";

const COUNTRY = { us: "United States", brazil: "Brazil" };
let rooms = [], app = null;

function until(t) {
  const s = Math.max(0, Math.round(t - Date.now() / 1000));
  if (s === 0) return "Starting now";
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
  return d ? `${d}d ${h}h` : h ? `${h}h ${String(m).padStart(2, "0")}m` : `${m}m ${String(s % 60).padStart(2, "0")}s`;
}
function show() {
  const el = $("#rooms");
  el.removeAttribute("aria-busy");
  if (!rooms.length) { el.innerHTML = '<p class="status">No rooms are open right now.</p>'; return; }
  el.innerHTML = rooms.map((r, i) => `
    <article class="room">
      <div><div class="k">Match ${esc(r.match_id)}</div><h2>${esc(COUNTRY[r.country] || r.country)}</h2></div>
      <div class="when"><small>Starts in</small><span data-t="${r.starts_at}">${until(r.starts_at)}</span></div>
      <div class="k">${new Date(r.starts_at * 1000).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}</div>
      <div><div class="seats" aria-label="${r.players} of ${r.seats} seats taken by players">${Array.from({ length: r.seats }, (_, k) => `<i class="${k < r.players ? "taken" : ""}"></i>`).join("")}</div>
        <div class="k" style="margin-top:6px">${r.players} of ${r.seats} seats taken by players</div></div>
      <button class="primary" data-i="${i}">Join this room</button>
    </article>`).join("");
}
setInterval(() => document.querySelectorAll("[data-t]").forEach((e) => { e.textContent = until(+e.dataset.t); }), 1000);

$("#rooms").addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-i]"); if (!b || !app) return;
  const r = rooms[+b.dataset.i];
  b.disabled = true;
  try {
    await app.message(`Join the next ${COUNTRY[r.country] || r.country} room (match ${r.match_id}) with my charter. If I don't have one yet, help me write it first.`);
    $("#status").textContent = "Asked your agent to join. It will reply in the conversation.";
  } catch (err) { b.disabled = false; $("#status").textContent = "Couldn't send that to your agent: " + err.message; }
});

app = await connect({ name: "mandate-lobby", version: "1" }, {
  result: (r) => {
    const err = resultError(r);
    if (err) { $("#rooms").innerHTML = `<p class="status bad">${esc(err)}</p>`; return; }
    rooms = (resultData(r)?.rooms || []).slice().sort((a, b) => a.starts_at - b.starts_at);
    show();
  },
});
