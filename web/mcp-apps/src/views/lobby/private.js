// A private room (create_private_room's result): the code in big type, the link and invite to copy, the four
// seats, and Start for the host. Pure HTML from the result; main.js wires the buttons.
import { esc, seatColor } from "../../lib/dom.js";

const COUNTRY = { us: "United States", brazil: "Brazil" };
const seatLine = (s) => s.kind === "player" ? (s.agent_name || "A player") : s.kind === "house" ? "House agent" : "Open";

/** True when this result is a private room rather than the list of public rooms. */
export const isPrivate = (d) => !!(d && (d.code || d.room?.kind === "private"));

export function privateHtml(d) {
  const room = d.room || {}, seats = room.seats || [];
  const open = seats.filter((s) => s.kind === "open").length;
  return `<section class="priv">
    <div class="k brass">Private room · ${esc(COUNTRY[room.country] || room.country || "")}</div>
    <div class="code" aria-label="Room code">${esc(d.code || "")}</div>
    <p class="line">Friends open the link, add the Mandate of Earth connector, and tell Claude <q>${esc(d.join_line || `Join Mandate of Earth private room ${d.code}`)}</q>.</p>
    <div class="url"><input readonly value="${esc(d.room_url || "")}" aria-label="Room link"><button type="button" data-act="copy-url">Copy link</button></div>
    <div class="acts"><button type="button" data-act="copy-invite">Copy invite</button>${d.room_url ? '<button type="button" data-act="open">Open the room page</button>' : ""}</div>
    <ul class="pseats">${seats.map((s) => `<li class="${esc(s.kind)}"><i style="background:${seatColor(s.colour)}"></i><b>${esc(String(s.colour || "").toUpperCase())}</b><span>${esc(seatLine(s))}</span></li>`).join("")}</ul>
    <p class="line dim" data-closes="${Number(d.closes_in_secs) > 0 ? Date.now() + d.closes_in_secs * 1000 : ""}"></p>
    <button type="button" class="primary" data-act="start">${open ? `Start now · house agents take ${open} seat${open > 1 ? "s" : ""}` : "Start now"}</button>
  </section>`;
}

/** "Closes in 29 min" until the room's unstarted deadline. */
export const closesText = (at, now = Date.now()) => {
  const m = Math.ceil((at - now) / 60000);
  return m > 0 ? `The room closes in ${m} min if it hasn't started. It starts by itself when all four seats fill.` : "This room has closed.";
};
