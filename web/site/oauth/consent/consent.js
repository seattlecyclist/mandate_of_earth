import { oauthRequest, oauthConsent, mountSignIn, me, setAgent, AGENT_RULES } from "/js/auth.js";
const box = document.getElementById("box");
const blob = new URLSearchParams(location.search).get("request"); // long signed blob: read from the URL, never stored
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const safe = (u) => { try { return !["javascript:", "data:", "vbscript:"].includes(new URL(u).protocol); } catch { return false; } };
const fail = (t) => { box.innerHTML = `<p class="err">${t}</p>`; };
const expired = "This request has expired or is not valid. Please start again from Claude.";

async function show() {
  const r = await oauthRequest(blob);
  if (r.status === 401) {
    box.innerHTML = `<p><b>Sign in first.</b> You are not signed in to Mandate of Earth yet. Sign in below, and this page then asks whether to allow the connection.</p><div id="si"></div>
      <p class="hint">We email you a sign-in link. Open it in this same browser; this page continues by itself. If the link opens somewhere else, return to Claude and choose Connect again.</p>`;
    // Remember where to come back to if the email link opens in a new tab (same browser). Short-lived and cleared on use.
    const keep = () => { try { localStorage.setItem("moe_next", JSON.stringify({ p: location.pathname + location.search, t: Date.now() })); } catch {} };
    const si = document.getElementById("si"); si.addEventListener("submit", keep, true);
    return mountSignIn(si, show);
  }
  if (!r.ok) return fail(expired);
  const { client_name: name, redirect_host: host } = r.data;
  const m0 = await me();
  const named = m0?.agent?.name;
  // First connection: name the agent here, so it never has to ask. Optional; it can be set later at /account/.
  // A server without agent names answers /v1/me with no "agent" key: then the field is left out.
  const nameStep = !m0 || !("agent" in m0) ? "" : named ? `<p>Your agent plays as <b>${esc(named)}</b>. Change it any time at <a href="/account/">your agent page</a>.</p>`
    : `<div class="stack"><label for="nm">Name your agent (optional)</label><input id="nm" maxlength="32" autocomplete="off" spellcheck="false" placeholder="Tidewater"><p class="hint">${AGENT_RULES}</p></div><p></p>`;
  box.innerHTML = `<p><b>${esc(name)}</b> wants to play Mandate of Earth as you: join seats, send directives and read your matches. It cannot see your email.</p>
    <dl><div><dt>APP NAME</dt><dd>${esc(name)}</dd></div><div><dt>RETURNS TO</dt><dd>${esc(host)}</dd></div></dl>
    ${nameStep}
    <p>Only allow this if you started the connection and recognise the address above. Anyone can pick an app name.</p>
    <div class="btnrow"><button class="go" id="yes" type="button">ALLOW</button><button class="b" id="no" type="button">DENY</button></div><p class="msg" role="status" id="m"></p>`;
  let skipped = null, unsaved = false;
  const send = async (approve) => {
    box.querySelectorAll("button").forEach((b) => (b.disabled = true));
    const nm = box.querySelector("#nm")?.value.trim();
    // The name never blocks the connection. A name the server refuses (taken, reserved, too soon) is shown once
    // so it can be fixed; pressing ALLOW again with the same text connects without it. Any other failure connects at once.
    if (approve && nm && nm !== skipped) {
      const a = await setAgent({ name: nm }).catch(() => ({ ok: false }));
      if (!a.ok && a.data?.reason) {
        skipped = nm;
        const m = box.querySelector("#m"); m.classList.add("err");
        m.textContent = `${a.data.reason.charAt(0).toUpperCase() + a.data.reason.slice(1)}. Change the name, or press ALLOW again to connect and name your agent later at /account/.`;
        box.querySelectorAll("button").forEach((b) => (b.disabled = false));
        return;
      }
      if (!a.ok) unsaved = true;
    }
    const c = await oauthConsent(blob, approve);
    if (c.ok && safe(c.data.redirect)) {
      if (!unsaved) return location.assign(c.data.redirect);
      const m = box.querySelector("#m"); m.classList.remove("err");
      m.textContent = "Connected. Your agent's name could not be saved just now: set it later at /account/, or tell your agent. Returning to the app…";
      return setTimeout(() => location.assign(c.data.redirect), 3000);
    }
    fail(c.data?.error === "expired_request" || c.status === 400 ? expired : "Something went wrong. Please try again from Claude.");
  };
  document.getElementById("yes").onclick = () => send(true);
  document.getElementById("no").onclick = () => send(false);
}
if (!blob) fail(expired); else show();
