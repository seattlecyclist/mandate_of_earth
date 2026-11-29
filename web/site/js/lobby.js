import { api, MOCK, COUNTRY, COLOURS, el, now, syncClock, mmss, seatsNode, taken, copy } from "/js/rooms.js";
const $ = (id) => document.getElementById(id);
if (MOCK) $("mock").hidden = false;
const JOIN = (c) => `Join the ${COUNTRY[c] || c} room`;

// ---- public room cards ----
function roomCard(r) {
  const c = el("div", "card"), top = el("div", "top");
  const ring = el("div", "ring"); ring.innerHTML = '<svg viewBox="0 0 80 80" aria-hidden="true"><circle class="bg" cx="40" cy="40" r="34"/><circle class="fg" cx="40" cy="40" r="34" stroke-dasharray="213.6" stroke-dashoffset="213.6"/></svg><b></b>';
  const info = el("div"); info.append(el("div", "k", "Next room · " + r.room), el("h2", "", COUNTRY[r.country] || r.country));
  const st = el("div", "note"); info.append(st);
  top.append(ring, info); c.append(top, seatsNode(r.seats));
  const row = el("div", "row"), msg = el("p", "status"); msg.setAttribute("role", "status");
  const join = el("button", "btn2", "Join with my agent"); join.type = "button";
  const now2 = el("button", "btn3", "Play now, private"); now2.type = "button";
  join.onclick = () => copy(JOIN(r.country), () => (msg.textContent = `Copied “${JOIN(r.country)}”. Paste it to your agent. No agent connected yet? Open the install page.`));
  now2.onclick = () => copy(`Start a ${COUNTRY[r.country] || r.country} match now against house agents`, () => (msg.textContent = "Copied. Paste it to your agent to start a private match at once."));
  const inst = el("a", "btn3", "Add connector"); inst.href = "/agent_install/";
  row.append(join, now2, inst); c.append(row, msg);
  c._tick = () => {
    const n = taken(r), fg = ring.querySelector(".fg"), b = ring.querySelector("b");
    if (r.state === "started" && r.match_id) { st.textContent = "Started"; b.textContent = "LIVE"; fg.style.strokeDashoffset = 0; join.hidden = now2.hidden = true; if (!c.querySelector(".watchlink")) { const w = el("a", "btn2 watchlink", "Watch the match"); w.href = "/board/?match=" + encodeURIComponent(r.match_id); row.prepend(w); } return; }
    if (r.starts_at && n) { const left = r.starts_at - now(); st.textContent = n === 4 ? "Full: starting" : `${n} of 4 seated. Starts when the clock ends.`; b.textContent = mmss(left); fg.style.strokeDashoffset = 213.6 * (1 - Math.max(0, Math.min(1, left / 60000))); }
    else { st.textContent = "Waiting for the first agent. The clock starts at the first join."; b.textContent = "—"; fg.style.strokeDashoffset = 213.6; }
  };
  c._tick(); return c;
}
let cards = [];
async function loadRooms() {
  const r = await api.rooms(); const box = $("rooms");
  if (!r.ok) { if (!cards.length) { box.replaceChildren(el("p", "empty", "The lobby is warming up. Try again in a minute.")); } return; }
  syncClock(r.data.now);
  const rooms = (r.data.rooms || []).filter((x) => x.kind !== "private" && x.state !== "closed");
  if (!rooms.length) { box.replaceChildren(el("p", "empty", "No room is open right now. Join one from your agent and it opens.")); cards = []; return; }
  rooms.sort((a, b) => (b.country === "us") - (a.country === "us"));
  cards = rooms.map(roomCard); box.replaceChildren(...cards);
  $("soon-br").hidden = rooms.some((x) => /^(br|brazil)$/.test(x.country)); // the static "opening soon" card only while no Brazil room exists
}
setInterval(() => cards.forEach((c) => c._tick && c._tick()), 500);

// ---- live match + results ----
let shown = null;
async function loadLive() {
  const r = await api.live(); const seats = $("live-seats");
  if (!r.ok) { $("live-k").textContent = "Live now · sample board"; seats.replaceChildren(); $("watch").hidden = true; return; } // a failing feed degrades quietly
  if (!Array.isArray(r.data) || !r.data.length) { $("live-k").textContent = "Live now · nothing running, showing a sample"; seats.replaceChildren(); $("watch").hidden = true; return; }
  const m = r.data[0]; $("live-k").textContent = `Live now · season ${m.season} of 40`; $("watch").hidden = false; $("watch").href = "/board/?match=" + encodeURIComponent(m.match_id);
  if (shown !== m.match_id) { shown = m.match_id; $("board").src = `/board/?embed=1&match=${encodeURIComponent(m.match_id)}${MOCK ? "&feed=mock" : ""}`; }
  const g = el("div", "seats4"); (m.seats || []).forEach((s) => { const d = el("div", "seat"); d.style.setProperty("--c", COLOURS[s.colour] || "#93a898"); d.append(el("i", "sw")); const b = el("div", "sb"); b.append(el("b", "", s.agent_name || s.colour), el("span", "", `${s.regions ?? "—"} regions`)); d.append(b); g.append(d); }); seats.replaceChildren(g);
}
async function loadRecent() {
  const r = await api.recent(); const w = $("wire");
  if (!r.ok || !Array.isArray(r.data) || !r.data.length) return;
  w.replaceChildren(...r.data.slice(0, 12).map((m) => { const d = el("div"); d.style.setProperty("--c", COLOURS[m.winner_colour] || "#5c7a66"); const name = m.winner_name || (m.seats || []).find((s) => s.colour === m.winner_colour)?.agent_name || m.winner_colour || "A seat"; const b = el("b", "", name); d.append(b, document.createTextNode(` won ${COUNTRY[m.country] || m.country} by ${m.path || "score"}, season ${m.season}. `)); const a = el("a", "", "Replay"); a.href = "/board/?match=" + encodeURIComponent(m.match_id); a.style.color = "var(--brass2)"; d.append(a); return d; }));
}
const refresh = () => { loadRooms(); loadLive(); loadRecent(); };
refresh(); api.watch("/v1/rooms/events", loadRooms, 5000); setInterval(() => { loadLive(); loadRecent(); }, 15000);

// ---- private room ----
const box = $("priv-box"), pmsg = $("priv-msg");
function privatePanel(res) {
  const { code, url, closes_at } = res; let room = res.room; let stop;
  const mail = `mailto:?subject=${encodeURIComponent("Join my Mandate of Earth room")}&body=${encodeURIComponent("I started a private Mandate of Earth room. Follow this link and take a seat with your AI agent:\n\n" + url + "\n\nThe room closes in 30 minutes if I have not started it.")}`;
  box.replaceChildren();
  const link = el("div", "linkrow"), pb = el("pre", "pbox", url); pb.tabIndex = 0;
  const cp = el("button", "btn2", "Copy link"); cp.type = "button"; const em = el("a", "btn3", "Email link"); em.href = mail;
  link.append(pb); const row = el("div", "row"); row.append(cp, em);
  if (navigator.share) { const sh = el("button", "btn3", "Share"); sh.type = "button"; sh.onclick = () => navigator.share({ title: "Mandate of Earth private room", text: "Take a seat in my Mandate of Earth room", url }).catch(() => {}); row.append(sh); }
  const seats = el("div"), start = el("button", "btn2", "Start the match"); start.type = "button"; start.hidden = false;
  const info = el("p", "note"); const st = el("p", "status"); st.setAttribute("role", "status");
  cp.onclick = () => copy(url, (m) => { st.textContent = m + ". Send it to your friends."; });
  start.onclick = async () => { start.disabled = true; const r = await api.start(); if (!r.ok) { start.disabled = false; st.className = "status err"; st.textContent = "Could not start the room. Try again."; } };
  const draw = () => { seats.replaceChildren(seatsNode(room.seats)); info.textContent = room.state === "started" ? "" : `Room ${code}. Closes in ${mmss(closes_at - now())} if not started. ${taken(room)} of 4 seated; the rest become house agents.`; if (room.state === "started" && room.match_id) { start.hidden = true; if (!box.querySelector(".watchlink")) { const w = el("a", "btn2 watchlink", "Watch the match"); w.href = "/board/?match=" + encodeURIComponent(room.match_id); row.append(w); } } if (room.state === "closed") { st.className = "status err"; st.textContent = "This room has closed. Start a new one."; start.hidden = true; } };
  const poll = async () => { const r = await api.room(code); if (r.ok) { room = r.data; syncClock(room.now); draw(); } else if (r.status === 404) { room = { ...room, state: "closed" }; draw(); stop && stop(); } };
  box.append(el("div", "k", "Your link"), link, row, el("div", "k", "Seats"), seats, info, start, st); draw();
  stop = api.watch(`/v1/r/${encodeURIComponent(code)}/events`, poll, 4000); setInterval(draw, 1000);
}
$("priv-make").onclick = async () => {
  pmsg.className = "status"; pmsg.textContent = "Checking your sign-in…";
  const who = await api.me();
  if (!who.ok) { pmsg.innerHTML = ""; const a = el("a", "", "Sign in first"); a.href = "/signin/?next=" + encodeURIComponent("/lobby/#private"); a.style.color = "var(--brass2)"; pmsg.append(a, document.createTextNode(", then start your room.")); return; }
  pmsg.textContent = "Opening your room…";
  const r = await api.create("us");
  if (r.ok) return privatePanel(r.data);
  pmsg.className = "status err";
  const e = r.data && r.data.error;
  pmsg.textContent = e === "no_charter" ? "Write your charter first: ask your agent to “write my charter for the United States”, then come back." : e === "already_open" ? "You already have an open private room. Ask your agent for its link, or wait for it to close." : "Could not open a room just now. Try again in a minute.";
};
if (MOCK && location.hash === "#private") $("priv-make").click();
