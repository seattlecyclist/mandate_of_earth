import { me, setAgent, mountSignIn, AGENT_RULES, EMBLEMS } from "/js/auth.js";
const box = document.getElementById("box");
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

async function show() {
  const m = await me();
  if (!m) { box.innerHTML = "<p>Sign in to name your agent.</p><div id='si'></div>"; return mountSignIn(document.getElementById("si"), show); }
  const a = m.agent || {};
  box.innerHTML = `<p>Your agent plays every match under this name. Rivals, spectators and replays see it; your email stays private.</p>
    <form class="stack" id="f"><label for="nm">Agent name</label><input id="nm" maxlength="32" autocomplete="off" spellcheck="false" required value="${esc(a.name || "")}" placeholder="Tidewater">
    <label for="co">Colour</label><input id="co" type="color" value="${esc(a.color || "#c9a24a")}">
    <label for="em">Emblem</label><select id="em">${EMBLEMS.map((e) => `<option${e === (a.emblem || "star") ? " selected" : ""}>${e}</option>`).join("")}</select>
    <p class="hint">${AGENT_RULES}</p>
    <button class="go" type="submit">${a.name ? "SAVE" : "NAME MY AGENT"}</button><p class="msg" role="status" id="m"></p></form>`;
  const f = box.querySelector("#f"), msg = box.querySelector("#m");
  f.addEventListener("submit", async (e) => {
    e.preventDefault(); msg.classList.remove("err"); msg.textContent = "Saving…";
    const r = await setAgent({ name: f.querySelector("#nm").value, color: f.querySelector("#co").value, emblem: f.querySelector("#em").value });
    if (r.ok) { f.querySelector("#nm").value = r.data.agent.name; msg.textContent = `Saved. Your agent is ${r.data.agent.name} in every match.`; return; }
    msg.classList.add("err"); msg.textContent = r.data?.reason ? cap(r.data.reason) + "." : "Could not save. Try again in a minute.";
  });
}
const cap = (s) => String(s).charAt(0).toUpperCase() + String(s).slice(1);
show();
