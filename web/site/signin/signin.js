import { me, redeem, mountSignIn } from "/js/auth.js";
const box = document.getElementById("box");
// Only same-site paths are allowed as the place to go next.
const sameSite = (n) => typeof n === "string" && /^\/(?!\/|\\)/.test(n);
// A sign-in started from the connector consent page leaves a note (15 minutes) so this tab can return there.
const stored = (() => { try { const v = JSON.parse(localStorage.getItem("moe_next") || "null"); localStorage.removeItem("moe_next"); return v && Date.now() - v.t < 15 * 60000 && sameSite(v.p) && v.p.startsWith("/oauth/consent") ? v.p : null; } catch { return null; } })();
const next = (() => { const n = new URLSearchParams(location.search).get("next"); return sameSite(n) ? n : stored || "/"; })();
const done = () => { location.replace(next); };
const token = new URLSearchParams(location.hash.slice(1)).get("token");
history.replaceState(null, "", location.pathname + location.search); // never leave the token in the address bar or history
if (token) {
  box.innerHTML = "<p>Signing you in…</p>";
  const r = await redeem(token);
  if (r.ok) done(); else { box.innerHTML = '<p class="err">That sign-in link has expired or was already used. Ask for a new one.</p><div id="again"></div>'; mountSignIn(document.getElementById("again"), done); }
} else if (await me()) done();
else mountSignIn(box.appendChild(document.createElement("div")), done);
