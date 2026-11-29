// Owner coaching view: a private panel on the live board for the human whose agent is playing.
// The owner link carries a per-seat token in the URL fragment (#owner=...). It is kept in sessionStorage for this match,
// stripped from the address bar, and sent as the x-owner-token header. Nothing here is shown to other viewers.
//   GET  /v1/matches/{id}/owner      -> {seat, charter, policy, reason, moment, alerts, directive}
//   POST /v1/matches/{id}/directive  {text <= 140} -> 202
const CHIPS = [["Defend the capital", "Defend our capital first. Pull forces home and hold it at all costs."], ["Pivot to war", "Switch to war now. Pick the weakest rival border and push."], ["Block Concord", "Do not let any rival reach Concord. Break their pacts if you must."], ["Seek peace", "Offer truces to every rival and keep every pact."], ["Hold the line", "Hold what we have. No new wars, strengthen the fronts."]];
const ALERT = { capital_threatened: "Capital threatened", region_lost: "Region lost", war_declared: "War declared", offer_received: "Offer received", close_rival: "A rival is close to winning" };
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

export function ownerToken(id) {
  const key = "moe_owner_" + id;
  const m = /(?:^|[#&])owner=([^&]+)/.exec(location.hash);
  if (m) { try { sessionStorage.setItem(key, decodeURIComponent(m[1])); } catch {} history.replaceState(null, "", location.pathname + location.search); }
  try { return sessionStorage.getItem(key); } catch { return m ? decodeURIComponent(m[1]) : null; }
}

let mockDirective = null;
const mockOwner = (season) => ({
  seat: "red",
  charter: { brief: "Take the coast, then the capital. Keep every pact until Dominion is in reach.", pledges: ["keep_every_pact"], risk: 4, victory: { path: "dominion", pct: 34 } }, pledges: [{ pledge: "keep_every_pact", kept: true }], ended: false,
  policy: { weights: { invest: 0.62, link: 0.41, fortify: 0.28, found: 0.2, care: 0.35, military: 0.74 }, targets: ["Chicago bloc", "Houston bloc"], war_plan: "Push from Pittsburgh to Cleveland, then the lakes." },
  reason: "Ohio is thin and Blue's fleet is in the Gulf. I am pressing the lakes now and keeping the pact with Green, so Blue cannot gang up on me before season 25.",
  moment: { season, open: season % 10 < 3, deadline_ms: Date.now() + 18000 },
  alerts: [{ kind: "capital_threatened", season: Math.max(1, season - 1), text: "Blue massed forces next to Washington." }, { kind: "war_declared", season: Math.max(1, season - 3), text: "Green declared war on Blue." }, { kind: "close_rival", season: Math.max(1, season - 5), text: "Gold is at 72% of Prosperity." }],
  directive: mockDirective,
});

async function call(id, token, path, body) {
  if (token === "mock") {
    if (path === "owner") return { ok: true, status: 200, data: mockOwner(Number(new URLSearchParams(location.search).get("season")) || 14) };
    mockDirective = { text: body.text, season: 14, state: "pending" }; setTimeout(() => { if (mockDirective) mockDirective.state = "read"; }, 4000); return { ok: true, status: 202, data: {} };
  }
  const r = await fetch(`/v1/matches/${encodeURIComponent(id)}/${path}`, { method: body ? "POST" : "GET", credentials: "same-origin", headers: { "x-owner-token": token, ...(body ? { "content-type": "application/json" } : {}) }, body: body ? JSON.stringify(body) : undefined });
  let data = null; try { data = await r.json(); } catch {}
  return { ok: r.ok, status: r.status, data };
}

export function mountOwner({ id, host }) {
  const token = ownerToken(id);
  if (!token) return null;
  const el = document.createElement("section"); el.id = "owner"; el.setAttribute("aria-label", "Owner view, private");
  el.innerHTML = `<div class="ow-k">OWNER VIEW · ONLY YOU CAN SEE THIS</div><div id="ow-body"><p class="ow-n">Loading your agent…</p></div>`;
  host.prepend(el);
  const body = el.querySelector("#ow-body");
  let draft = "", sendMsg = "", sending = false, focus = false;
  const render = (d) => {
    const w = d.policy?.weights ?? {}, keep = document.activeElement?.id === "ow-dir";
    const bars = Object.entries(w).sort((a, b) => b[1] - a[1]).map(([k, v]) => `<div class="ow-w"><span>${esc(k)}</span><i><u style="width:${Math.round(Math.max(0, Math.min(1, v)) * 100)}%"></u></i><b>${Math.round(v * 100)}</b></div>`).join("");
    const alerts = (d.alerts ?? []).slice(0, 5).map((a) => `<li class="ow-a ${esc(a.kind)}"><b>${esc(ALERT[a.kind] ?? a.kind)}</b> <span>S${esc(a.season)}</span><br>${esc(a.text)}</li>`).join("") || '<li class="ow-n">Nothing urgent.</li>';
    const m = d.moment, mom = d.ended ? "The match is over. The link works for an hour more." : !m && d.starts_at ? `The match starts at ${new Date(d.starts_at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : m ? (m.open ? `Moment open now${m.deadline_ms ? `, about ${Math.max(0, Math.round((m.deadline_ms - Date.now()) / 1000))} s left` : ""}` : `Season ${esc(m.season)}. Waiting for the next moment`) : "";
    const dir = d.directive ? `<p class="ow-n">Last directive (season ${esc(d.directive.season)}): “${esc(d.directive.text)}”, <b>${d.directive.state === "read" ? "your agent has read it" : "waiting for your agent's next moment"}</b>.</p>` : "";
    const c = d.charter ?? {}, v = c.victory && typeof c.victory === "object" ? c.victory : { path: c.victory },
      pledged = (d.pledges ?? []).map((p) => `${esc(String(p.pledge).replace(/_/g, " "))}: ${p.kept ? "kept" : "broken"}`).join(", ") || ((c.pledges ?? []).map((p) => esc(String(p).replace(/_/g, " "))).join(", "));
    body.innerHTML = `${mom ? `<div class="ow-m">${mom}</div>` : ""}
      <div class="ow-h">YOUR CHARTER</div><p class="ow-q">${esc(c.brief)}</p><p class="ow-n">${c.risk != null ? `Risk ${esc(c.risk)} of 5 · ` : ""}closest victory path ${esc(v.path ?? "unknown")}${v.pct != null ? ` (${esc(Math.round(v.pct))}%)` : ""}${pledged ? " · pledges " + pledged : ""}</p>
      <div class="ow-h">WHAT YOUR AGENT IS DOING</div>${bars}${(d.policy?.targets ?? []).length ? `<p class="ow-n">Targets: ${d.policy.targets.map(esc).join(", ")}</p>` : ""}${d.policy?.war_plan ? `<p class="ow-n">War plan: ${esc(d.policy.war_plan)}</p>` : ""}
      <div class="ow-h">ITS PRIVATE REASON</div><p class="ow-q">${esc(d.reason || "It has not explained itself yet.")}</p>
      <div class="ow-h">ALERTS</div><ul class="ow-al">${alerts}</ul>
      <div class="ow-h">SEND A DIRECTIVE</div>
      <div class="ow-chips">${CHIPS.map(([l], i) => `<button type="button" data-chip="${i}">${esc(l)}</button>`).join("")}</div>
      <textarea id="ow-dir" maxlength="140" placeholder="Or write your own, up to 140 characters">${esc(draft)}</textarea>
      <div class="ow-c"><span id="ow-cnt">${draft.length} / 140</span><button type="button" id="ow-send" ${sending ? "disabled" : ""}>SEND DIRECTIVE</button></div>
      <p class="ow-n" id="ow-msg" role="status">${esc(sendMsg)}</p>${dir}`;
    const ta = body.querySelector("#ow-dir"), cnt = body.querySelector("#ow-cnt");
    if (keep || focus) ta.focus();
    ta.addEventListener("input", () => { draft = ta.value; cnt.textContent = `${draft.length} / 140`; focus = true; });
    ta.addEventListener("blur", () => { focus = false; });
    body.querySelectorAll("[data-chip]").forEach((b) => b.addEventListener("click", () => { draft = CHIPS[+b.dataset.chip][1]; ta.value = draft; cnt.textContent = `${draft.length} / 140`; ta.focus(); }));
    body.querySelector("#ow-send").addEventListener("click", async () => {
      const text = ta.value.trim(); if (!text) { sendMsg = "Write or pick a directive first."; return render(last); }
      sending = true; sendMsg = "Sending…"; render(last);
      const r = await call(id, token, "directive", { text }); sending = false;
      if (r.ok) { draft = ""; sendMsg = "Sent. Your agent reads it at its next moment."; }
      else sendMsg = r.status === 401 || r.status === 403 ? "This owner link is no longer valid." : r.status === 429 ? "Slow down a little, then send again." : "Could not send it. Try again.";
      refresh();
    });
  };
  let last = {}, dead = false;
  async function refresh() {
    if (dead) return;
    const r = await call(id, token, "owner");
    if (r.status === 401 || r.status === 403) { dead = true; body.innerHTML = '<p class="ow-n">This owner link is not valid any more. Ask your agent for a fresh one.</p>'; return; }
    if (!r.ok || !r.data) { if (!body.querySelector(".ow-h")) body.innerHTML = '<p class="ow-n">Your agent\'s view is not available right now. It will retry.</p>'; return; }
    last = r.data; if (!(sending && draft)) render(last); else if (!sending) render(last);
  }
  refresh(); const t = setInterval(refresh, 5000);
  return () => { clearInterval(t); el.remove(); };
}
