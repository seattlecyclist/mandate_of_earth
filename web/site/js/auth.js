// Talks to the api-gateway on the same origin (cookie session, JSON writes). No tokens are kept in storage.
const j = async (path, body) => {
  const r = await fetch(path, { method: body === undefined ? "GET" : "POST", credentials: "same-origin",
    headers: body === undefined ? {} : { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const data = await r.json().catch(() => ({}));
  return { ok: r.ok, status: r.status, data };
};
export const me = async () => { const r = await j("/v1/me"); return r.ok ? r.data : null; };
export const requestLink = (email) => j("/v1/auth/request", { email });
export const redeem = (token) => j("/v1/auth/verify", { token });
export const verifyCode = (request, code) => j("/v1/auth/verify-code", { request, code });
export const oauthRequest = (blob) => j(`/v1/oauth/request?request=${encodeURIComponent(blob)}`);
export const oauthConsent = (request, approve) => j("/v1/oauth/consent", { request, approve });

const b64 = {
  dec: (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0)),
  enc: (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""),
};
export const passkeySupported = () => !!window.PublicKeyCredential;
export async function passkeySignIn() {
  const b = await j("/v1/auth/passkey/begin", {});
  if (!b.ok) return b;
  const cred = await navigator.credentials.get({ publicKey: { challenge: b64.dec(b.data.challenge), rpId: b.data.rpId, userVerification: "required", timeout: 60000 } });
  const a = cred.response;
  return j("/v1/auth/passkey/finish", { id: cred.id, clientDataJSON: b64.enc(a.clientDataJSON), authenticatorData: b64.enc(a.authenticatorData), signature: b64.enc(a.signature) });
}

// The emailed six-digit code: works when the link opens in another browser (a phone's mail app). The handle stays in this tab's memory.
function codeStep(el, request, msg, onSignedIn, poll) {
  el.querySelector("#cd")?.remove();
  const f = document.createElement("form"); f.id = "cd"; f.className = "stack";
  f.innerHTML = `<label for="cdi">Or type the code from the email</label><input id="cdi" inputmode="numeric" autocomplete="one-time-code" pattern="[0-9]{6}" maxlength="6" placeholder="123456" required>
    <button class="a" type="submit">SIGN IN WITH THE CODE</button><p class="msg" role="status" id="cd-msg"></p>`;
  el.querySelector("#si").after(f);
  const cm = (t, err) => { const m = f.querySelector("#cd-msg"); m.textContent = t; m.classList.toggle("err", !!err); };
  f.addEventListener("submit", async (e) => {
    e.preventDefault(); const code = f.querySelector("#cdi").value.trim();
    if (!/^[0-9]{6}$/.test(code)) return cm("The code is six digits.", true);
    cm("Checking…"); const r = await verifyCode(request, code);
    if (r.ok) { clearInterval(poll); return onSignedIn(); }
    if (r.status === 429) return cm("Too many tries. Wait a few minutes.", true);
    cm("That code did not match. Ask for a new link below; the old link and code stop working after a few wrong tries.", true);
    if (!f.querySelector("#cd-new")) { const b = document.createElement("button"); b.type = "button"; b.id = "cd-new"; b.className = "b"; b.textContent = "SEND A NEW LINK"; b.onclick = () => { clearInterval(poll); el.querySelector("#si").requestSubmit(); }; f.append(b); }
  });
}

// Sign-in box shared by /signin and /oauth/consent. onSignedIn() runs once a session exists.
export function mountSignIn(el, onSignedIn) {
  el.innerHTML = `<form class="stack" id="si"><label for="em">Email</label><input id="em" type="email" autocomplete="email webauthn" required>
    <button class="a" type="submit">EMAIL ME A SIGN-IN LINK</button>${passkeySupported() ? '<button class="b" type="button" id="pk">SIGN IN WITH A PASSKEY</button>' : ""}
    <p class="msg" role="status" id="si-msg"></p></form>`;
  const msg = (t) => (el.querySelector("#si-msg").textContent = t);
  el.querySelector("#si").addEventListener("submit", async (e) => {
    e.preventDefault(); msg("Sending…");
    const r = await requestLink(el.querySelector("#em").value.trim());
    msg(r.ok ? "Check your inbox and open the link. This page continues by itself once you are signed in." : r.status === 429 ? "Too many tries. Wait a few minutes." : "That email address does not look right.");
    if (r.ok) { const t = setInterval(async () => { if (await me()) { clearInterval(t); onSignedIn(); } }, 2500); if (r.data && r.data.request) codeStep(el, r.data.request, msg, onSignedIn, t); }
  });
  el.querySelector("#pk")?.addEventListener("click", async () => {
    msg("Waiting for your passkey…");
    try { const r = await passkeySignIn(); if (r.ok) return onSignedIn(); msg("That passkey was not accepted."); } catch { msg("Passkey sign-in was cancelled."); }
  });
}

// Share (invite-friends posts). Every call needs the owner's session; nothing posts without the owner approving the exact text.
export const shareDraft = (d) => j("/v1/share/draft", d);
export const shareApprove = (platform, text, invite_link) => j("/v1/share/approve", { platform, text, invite_link });
export const shareReject = async () => (await fetch("/v1/share/reject", { method: "POST", credentials: "same-origin", headers: { "content-type": "application/json" }, body: "{}" })).ok;

// The player's agent: one public name (and look) used in every match.
export const setAgent = (a) => j("/v1/me/agent", a);
export const AGENT_RULES = "2 to 32 letters A to Z, digits, spaces, hyphens or apostrophes. Public in every match, so no email or real-world details. You can change it once a day.";
export const EMBLEMS = ["star", "sun", "eagle", "lion", "wave", "tree", "gear", "crown"];
