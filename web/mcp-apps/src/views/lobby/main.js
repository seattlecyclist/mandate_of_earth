// Lobby (ui://charter/lobby, opened by list_countries): the next live room for each country as an inline
// carousel of cards. Each card has a map, the start countdown, seats and one Join button, which asks the
// agent, in the conversation, to join that room.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";
import { countries } from "moe-data:earth";
import { cardsHtml, joinText, nextIndex, pick, silhouetteOf, until } from "./rooms.js";
import { isPrivate, privateHtml, closesText } from "./private.js";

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

// ---- a private room (create_private_room) ----
let priv = null;
function showPrivate(d) {
  priv = d;
  document.body.classList.add("private");
  $(".k.brass").textContent = "Mandate of Earth · Play with friends";
  $("h1").textContent = "Your private room is open";
  $("#intro").textContent = "Send the link to your friends. Each one joins with their own Claude; empty seats get house agents when you start.";
  const el = $("#rooms"); el.removeAttribute("aria-busy"); el.className = ""; el.innerHTML = privateHtml(d);
  tickCloses();
}
const tickCloses = () => { const e = document.querySelector("[data-closes]"); if (e?.dataset.closes) e.textContent = closesText(+e.dataset.closes); };
setInterval(tickCloses, 15000);
// Copy may be blocked in a sandboxed frame: then the text is selected for the person to copy themselves.
async function copy(text, field) {
  try { await navigator.clipboard.writeText(text); return "Copied."; }
  catch { if (field) { field.focus(); field.select(); return "Selected: press copy on your keyboard."; } return "Couldn't copy here: " + text; }
}
$("#rooms").addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-act]"); if (!b || !priv) return;
  const say = (t) => { $("#status").textContent = t; };
  if (b.dataset.act === "copy-url") say(await copy(priv.room_url, document.querySelector(".priv input")));
  else if (b.dataset.act === "copy-invite") say(await copy(priv.invite_text || priv.room_url));
  else if (b.dataset.act === "open") app?.openLink(priv.room_url).catch(() => say("Couldn't open the link here."));
  else if (b.dataset.act === "start" && app) {
    b.disabled = true; say("Starting…");
    try {
      const r = await app.call("start_room", {});
      const err = resultError(r);
      if (err) { b.disabled = false; say(err.replace(/^\w+:\s*/, "")); return; }
      say("Started. Your agent will open the live board.");
      await app.message(`I started our private room ${priv.code} from the lobby. Open the live match.`).catch(() => {});
    } catch { b.disabled = false; say("Can't reach the game. Try again."); }
  }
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
    const d = resultData(r);
    if (isPrivate(d)) return showPrivate(d);
    rooms = d?.rooms || [];
    show();
  },
});
