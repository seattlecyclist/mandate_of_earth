import { me, redeem, mountSignIn } from "/js/auth.js";
const box = document.getElementById("box");
// Only same-site paths are allowed as the place to go next.
const next = (() => { const n = new URLSearchParams(location.search).get("next") || "/"; return /^\/(?!\/|\\)/.test(n) ? n : "/"; })();
const done = () => { location.replace(next); };
const token = new URLSearchParams(location.hash.slice(1)).get("token");
history.replaceState(null, "", location.pathname + location.search); // never leave the token in the address bar or history
if (token) {
  box.innerHTML = "<p>Signing you in…</p>";
  const r = await redeem(token);
  if (r.ok) done(); else { box.innerHTML = '<p class="err">That sign-in link has expired or was already used. Ask for a new one.</p><div id="again"></div>'; mountSignIn(document.getElementById("again"), done); }
} else if (await me()) done();
else mountSignIn(box.appendChild(document.createElement("div")), done);
