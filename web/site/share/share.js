import { me, mountSignIn, shareDraft, shareApprove, shareReject } from "/js/auth.js";
const box = document.getElementById("box");
const q = new URLSearchParams(location.search);
const NETS = { x: "X", bluesky: "Bluesky", threads: "Threads", linkedin: "LinkedIn", reddit: "Reddit", facebook: "Facebook", whatsapp: "WhatsApp", discord: "Discord (copy)" };
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const msg = (t, err) => { const m = document.getElementById("m"); if (m) { m.textContent = t; m.classList.toggle("err", !!err); } };
const ERR = { 429: "You have reached the limit for invites. Try again later.", 403: "That is not allowed for this match.", 400: "The post could not be prepared. Check the details and try again." };

async function start() {
  if (!(await me())) { box.innerHTML = "<p>Sign in to review and approve an invite post.</p><div id='si'></div>"; return mountSignIn(document.getElementById("si"), start); }
  const p = q.get("platform");
  box.innerHTML = `<p>Your agent suggested inviting a friend. Nothing is posted until you approve the exact words below.</p>
    <form class="stack" id="f"><label for="pl">WHERE</label><select id="pl">${Object.entries(NETS).map(([k, v]) => `<option value="${k}"${k === p ? " selected" : ""}>${v}</option>`).join("")}</select>
    <label for="in">INTRO</label><input id="in" maxlength="200" value="${esc(q.get("intro") || "")}" required>
    <label for="ag">YOUR AGENT'S LINE (OPTIONAL)</label><input id="ag" maxlength="200" value="${esc(q.get("agent") || "")}">
    <button class="a" type="submit">PREVIEW POST</button></form><div id="out"></div><p class="msg" role="status" id="m"></p>`;
  document.getElementById("f").addEventListener("submit", async (e) => {
    e.preventDefault(); msg("");
    const platform = document.getElementById("pl").value;
    const r = await shareDraft({ match_id: q.get("match") || "", room: q.get("room") || "", platform, intro: document.getElementById("in").value.trim(), agent_line: document.getElementById("ag").value.trim() });
    if (!r.ok) return msg(ERR[r.status] || "Something went wrong.", true);
    review(platform, r.data.text, r.data.invite_link);
  });
}

function review(platform, text, link) {
  const out = document.getElementById("out");
  out.innerHTML = `<dl><div><dt>EXACT POST</dt><dd style="text-align:left;white-space:pre-wrap;font-weight:400">${esc(text)}</dd></div><div><dt>INVITE LINK</dt><dd>${esc(link)}</dd></div></dl>
    <div class="btnrow"><button class="go" id="ok" type="button">APPROVE AND SHARE</button><button class="b" id="no" type="button">DECLINE</button></div>`;
  document.getElementById("ok").onclick = async () => {
    const r = await shareApprove(platform, text, link);
    if (!r.ok) return msg(ERR[r.status] || "Something went wrong.", true);
    const s = r.data.share;
    if (s.kind === "open" && /^https:\/\//.test(s.url)) { window.open(s.url, "_blank", "noopener,noreferrer"); msg("Opened your share window. Post it there to send it."); }
    else if (s.kind === "copy") { try { await navigator.clipboard.writeText(s.text); msg("Copied. Paste it where you want to share."); } catch { msg("Copy this text: " + s.text); } }
    out.querySelectorAll("button").forEach((b) => (b.disabled = true));
  };
  document.getElementById("no").onclick = async () => { await shareReject(); out.innerHTML = ""; msg("Declined. Nothing was posted."); };
}
start();
