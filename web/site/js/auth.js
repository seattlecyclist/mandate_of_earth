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
    if (r.ok) { const t = setInterval(async () => { if (await me()) { clearInterval(t); onSignedIn(); } }, 2500); }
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
