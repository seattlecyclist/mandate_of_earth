import { oauthRequest, oauthConsent, mountSignIn } from "/js/auth.js";
const box = document.getElementById("box");
const blob = new URLSearchParams(location.search).get("request"); // long signed blob: read from the URL, never stored
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const safe = (u) => { try { return !["javascript:", "data:", "vbscript:"].includes(new URL(u).protocol); } catch { return false; } };
const fail = (t) => { box.innerHTML = `<p class="err">${t}</p>`; };
const expired = "This request has expired or is not valid. Please start again from Claude.";

async function show() {
  const r = await oauthRequest(blob);
  if (r.status === 401) { box.innerHTML = "<p>Sign in first, then you can choose whether to allow this app.</p><div id='si'></div>"; return mountSignIn(document.getElementById("si"), show); }
  if (!r.ok) return fail(expired);
  const { client_name: name, redirect_host: host } = r.data;
  box.innerHTML = `<p><b>${esc(name)}</b> wants to play Mandate of Earth as you: join seats, send directives and read your matches. It cannot see your email.</p>
    <dl><div><dt>APP NAME</dt><dd>${esc(name)}</dd></div><div><dt>RETURNS TO</dt><dd>${esc(host)}</dd></div></dl>
    <p>Only allow this if you started the connection and recognise the address above. Anyone can pick an app name.</p>
    <div class="btnrow"><button class="go" id="yes" type="button">ALLOW</button><button class="b" id="no" type="button">DENY</button></div><p class="msg" role="status" id="m"></p>`;
  const send = async (approve) => {
    box.querySelectorAll("button").forEach((b) => (b.disabled = true));
    const c = await oauthConsent(blob, approve);
    if (c.ok && safe(c.data.redirect)) return location.assign(c.data.redirect);
    fail(c.data?.error === "expired_request" || c.status === 400 ? expired : "Something went wrong. Please try again from Claude.");
  };
  document.getElementById("yes").onclick = () => send(true);
  document.getElementById("no").onclick = () => send(false);
}
if (!blob) fail(expired); else show();
