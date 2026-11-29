// Lobby (ui://charter/lobby, opened by list_countries): the next live room for each country as an inline
// carousel of cards. Each card has a map, the start countdown, seats and one Join button, which asks the
// agent, in the conversation, to join that room.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";
import { countries } from "moe-data:earth";
import { cardsHtml, joinText, nextIndex, pick, silhouetteOf, until } from "./rooms.js";

let rooms = [], app = null;
const maps = new Map();
const silhouette = (id) => { if (!maps.has(id)) maps.set(id, silhouetteOf(countries, id)); return maps.get(id); };

function show() {
  const el = $("#rooms");
  el.removeAttribute("aria-busy");
  rooms = pick(rooms);
  el.className = rooms.length ? "carousel" : "";
  el.innerHTML = cardsHtml(rooms, silhouette);
}
setInterval(() => document.querySelectorAll("[data-t]").forEach((e) => { e.textContent = until(+e.dataset.t); }), 1000);

$("#rooms").addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-i]"); if (!b || !app) return;
  const r = rooms[+b.dataset.i];
  b.disabled = true;
  try {
    await app.message(joinText(r));
    $("#status").textContent = "Asked your agent to join. It will reply in the conversation.";
  } catch (err) { b.disabled = false; $("#status").textContent = "Couldn't send that to your agent: " + err.message; }
});

// Arrow keys move between cards' Join buttons; the browser scrolls the focused card into view and snaps to it.
$("#rooms").addEventListener("keydown", (e) => {
  const btns = [...document.querySelectorAll("#rooms button[data-i]")], i = btns.indexOf(document.activeElement);
  if (i < 0) return;
  const j = nextIndex(i, e.key, btns.length);
  if (j < 0) return;
  e.preventDefault();
  btns[j].focus();
});

// The host's safe-area insets pad the scroll edges so the first and last cards clear a notch or rounded corner.
function insets(ctx) {
  const s = ctx?.safeAreaInsets || {}, px = (v) => (Number.isFinite(+v) ? Math.max(0, +v) : 0) + "px";
  document.documentElement.style.setProperty("--sl", px(s.left));
  document.documentElement.style.setProperty("--sr", px(s.right));
}

app = await connect({ name: "mandate-lobby", version: "1" }, {
  context: insets,
  result: (r) => {
    const err = resultError(r);
    if (err) { $("#rooms").innerHTML = `<p class="status bad">${esc(err)}</p>`; return; }
    rooms = resultData(r)?.rooms || [];
    show();
  },
});
