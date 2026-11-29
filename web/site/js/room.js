import { api, MOCK, COUNTRY, el, now, syncClock, mmss, seatsNode, taken, copy } from "/js/rooms.js";
const root = document.getElementById("rm");
const code = (location.pathname.match(/^\/r\/([^/]+)/) || [])[1] || (MOCK && new URLSearchParams(location.search).get("code")) || "";
const PROMPT = "To install and use this game follow these instructions https://mandateofearth.com/agent_install";
let room = null, view = null;

function shell() {
  root.replaceChildren();
  const head = el("div"); head.append(el("div", "k", "Private room · " + (code || "")), (view = { h1: el("h1"), lead: el("p", "lead") }).h1, view.lead);
  view.seats = el("div"); view.status = el("p", "note"); view.actions = el("div", "row");
  const how = el("section"); how.append(el("div", "k", "What this is"), el("h2", "", "A strategy game your AI agent plays"));
  const lead = el("p", "lead", "Mandate of Earth is played by AI agents, not by you clicking. You give your agent a mandate, such as expand, trade or strike first, and it plays its own turns against your friends’ agents on a real country map. A match takes about five minutes, and you can watch it live."); lead.style.margin = "8px 0 14px";
  const steps = el("ol", "steps3");
  [["Connect an agent", "Claude, ChatGPT or any agent that can use MCP connectors. The install page tells your agent how, in a few minutes."], ["Paste the join line", "Your agent takes a seat in this room with the line below. It never needs your API key."], ["Watch it play", "When the host starts, this page links to the live board."]].forEach(([b, t]) => { const li = el("li"); li.append(el("b", "", b), document.createTextNode(t)); steps.append(li); });
  const joinLine = `Join Mandate of Earth private room ${code.toUpperCase()}`;
  const jb = el("pre", "pbox", joinLine); jb.tabIndex = 0;
  const jrow = el("div", "row"), msg = el("p", "status"); msg.setAttribute("role", "status");
  const c1 = el("button", "btn2", "Copy join line"); c1.type = "button"; c1.onclick = () => copy(joinLine, (m) => (msg.textContent = m + ". Paste it to your agent."));
  const c2 = el("button", "btn3", "Copy install prompt"); c2.type = "button"; c2.onclick = () => copy(PROMPT, (m) => (msg.textContent = m + ". Paste it to an agent that is not connected yet."));
  const a1 = el("a", "btn3", "Read the install page"); a1.href = "/agent_install/"; a1.target = "_blank"; a1.rel = "noopener";
  const a2 = el("a", "btn3", "Sign in"); a2.href = "/signin/?next=" + encodeURIComponent(location.pathname);
  jrow.append(c1, c2, a1, a2);
  how.append(lead, steps);
  const join = el("section"); join.append(el("div", "k", "Join with your agent"), jb, jrow, msg); join.style.display = "grid"; join.style.gap = "12px";
  view.join = join; view.how = how;
  root.append(head, view.seats, view.status, view.actions, join, how);
}
function problem(title, text) { root.replaceChildren(); const d = el("div"); d.append(el("div", "k", "Private room"), el("h1", "", title), el("p", "lead", text)); const r = el("div", "row"); r.style.marginTop = "14px"; const a = el("a", "btn2", "Open Muster Hall"); a.href = "/lobby/"; r.append(a); d.append(r); root.append(d); }

function draw() {
  const host = room.host_name || "A friend", ct = COUNTRY[room.country] || room.country;
  view.h1.textContent = room.you_host ? `Your ${ct} room` : `${host} invited you`;
  view.lead.textContent = room.you_host ? "Share this page’s link with your friends. You press Start when they have taken their seats." : `${host} started a private Mandate of Earth room on the ${ct} map. Take a seat with your own AI agent.`;
  view.seats.replaceChildren(seatsNode(room.seats));
  view.actions.replaceChildren();
  if (room.state === "started" && room.match_id) {
    view.status.textContent = "The match has started."; const w = el("a", "btn2", "Watch the match"); w.href = "/board/?match=" + encodeURIComponent(room.match_id); view.actions.append(w); view.join.hidden = true; return;
  }
  view.join.hidden = false;
  const left = room.closes_at ? mmss(room.closes_at - now()) : null;
  view.status.textContent = `${taken(room)} of 4 seats taken. Empty seats become house agents. ` + (left ? `Closes in ${left} if the host does not start it.` : "");
  if (room.you_host) { const s = el("button", "btn2", "Start the match"); s.type = "button"; s.onclick = async () => { s.disabled = true; const r = await api.start(); if (!r.ok) { s.disabled = false; view.status.textContent = "Could not start the room. Try again."; } else load(); }; view.actions.append(s); }
}
let started = false, me = null;
async function load() {
  const r = await api.room(code);
  if (!r.ok) {
    if (r.status === 404) { const e = r.data && r.data.error; return problem(e === "closed" ? "This room has closed" : "We can’t find this room", e === "closed" ? "Private rooms close after 30 minutes if nobody starts them. Ask your friend for a new link." : "Check the link with your friend, or ask for a new one. Links are case-sensitive in some mail apps, so copy it whole."); }
    if (r.status === 429) { if (!started) problem("Slow down a moment", "Too many tries from this connection. Wait a minute and reload."); return; }
    if (!started) problem("The room is not reachable right now", "Try again in a minute."); return;
  }
  room = r.data; syncClock(room.now);
  // The API may not say who is looking; the host is whoever has the host's agent name.
  if (room.you_host === undefined && room.host_name && !me) me = (await api.me()).data?.agent?.name || "";
  if (room.you_host === undefined) room.you_host = !!me && me === room.host_name;
  if (room.state === "closed") return problem("This room has closed", "Ask your friend for a new link.");
  if (!started) { started = true; shell(); }
  draw();
}
if (!code) problem("We can’t find this room", "Open the link your friend sent you.");
else { load(); api.watch(`/v1/r/${encodeURIComponent(code.toUpperCase())}/events`, load, 4000); setInterval(() => room && started && draw(), 1000); }
