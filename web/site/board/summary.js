// Post-match timeline card: turning points on a season axis, score parts, pledge audit, and a copyable replay link.
// Fed by GET /v1/matches/{id}/summary -> {turning_points:[{season,kind,text,colour}], score:[{colour,total,parts}], pledges:[{colour,pledge,kept}], swings:[{colour,regions_delta}]}.
// ?summary=mock shows example data. If the route is missing or fails, nothing is drawn.
const COL = { red: "#cf5b45", blue: "#5b93c6", green: "#79ad5c", gold: "#e0b850" };
const KIND = { capital_fell: "Capital fell", region_swing: "Land changed hands", lead_change: "Lead changed", victory: "Victory" };
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const MOCK = { turning_points: [{ season: 6, kind: "lead_change", text: "Atlanta took the lead from Dallas.", colour: "red" }, { season: 14, kind: "region_swing", text: "Los Angeles gained 4 regions around the Gulf.", colour: "green" }, { season: 22, kind: "capital_fell", text: "Dallas lost its capital to Atlanta.", colour: "red" }, { season: 31, kind: "region_swing", text: "New York lost 5 regions in the northeast.", colour: "blue" }, { season: 37, kind: "victory", text: "Atlanta won by Dominion.", colour: "red" }], score: [{ colour: "red", total: 61.2, parts: { regions: 30, land_pct: 18, renown: 9.2, stages: 4 } }, { colour: "gold", total: 38.5, parts: { regions: 20, land_pct: 11, renown: 5.5, stages: 2 } }, { colour: "green", total: 33.1, parts: { regions: 18, land_pct: 9, renown: 4.1, stages: 2 } }, { colour: "blue", total: 21.0, parts: { regions: 11, land_pct: 6, renown: 2, stages: 2 } }], pledges: [{ colour: "red", pledge: "keep_every_pact", kept: true }], swings: [{ colour: "red", regions_delta: 12 }, { colour: "blue", regions_delta: -9 }] };

export async function loadSummary(id) {
  if (new URLSearchParams(location.search).get("summary") === "mock") return MOCK;
  try { const r = await fetch(`/v1/matches/${encodeURIComponent(id)}/summary`, { credentials: "same-origin" }); return r.ok ? await r.json() : null; } catch { return null; }
}

export function renderSummary({ summary, seasons = 40, name = (c) => c, host, replayUrl }) {
  document.getElementById("tl-card")?.remove();
  const s = summary; if (!s || !Array.isArray(s.turning_points)) return;
  const el = document.createElement("section"); el.id = "tl-card"; el.setAttribute("aria-label", "Match timeline");
  const W = 280, x = (n) => 10 + ((Math.max(1, Math.min(seasons, n)) - 1) / (seasons - 1)) * (W - 20);
  const dots = s.turning_points.map((t) => `<circle cx="${x(t.season).toFixed(1)}" cy="22" r="6" fill="${COL[t.colour] || "#93a898"}" stroke="#17241c" stroke-width="2"><title>Season ${esc(t.season)}: ${esc(t.text)}</title></circle>`).join("");
  const score = (s.score ?? []).map((p) => { const max = Math.max(...s.score.map((q) => q.total || 0), 1); return `<div class="tl-s"><i style="background:${COL[p.colour] || "#93a898"}"></i><span>${esc(name(p.colour))}</span><u style="width:${Math.round(100 * (p.total || 0) / max)}%;background:${COL[p.colour] || "#93a898"}"></u><b>${(+p.total || 0).toFixed(1)}</b></div>`; }).join("");
  const pledges = (s.pledges ?? []).length ? `<div class="tl-h">PLEDGES</div>` + s.pledges.map((p) => `<p class="tl-n"><b style="color:${COL[p.colour] || "#93a898"}">${esc(name(p.colour))}</b> ${esc(String(p.pledge).replace(/_/g, " "))}: ${p.kept ? "kept" : "broken"}</p>`).join("") : "";
  el.innerHTML = `<div class="tl-k">HOW IT WAS DECIDED</div>
    <svg viewBox="0 0 ${W} 44" role="img" aria-label="Turning points on a season axis"><line x1="10" y1="22" x2="${W - 10}" y2="22" stroke="#46684f" stroke-width="2"/>${dots}<text x="10" y="42" fill="#93a898" font-size="9" font-family="IBM Plex Mono,monospace">S1</text><text x="${W - 10}" y="42" text-anchor="end" fill="#93a898" font-size="9" font-family="IBM Plex Mono,monospace">S${seasons}</text></svg>
    <ol class="tl-l">${s.turning_points.map((t) => `<li style="--c:${COL[t.colour] || "#93a898"}"><b>S${esc(t.season)} · ${esc(KIND[t.kind] ?? t.kind)}</b><br>${esc(t.text)}</li>`).join("")}</ol>
    <div class="tl-h">FINAL SCORE</div>${score}${pledges}
    <button type="button" id="tl-copy">COPY REPLAY LINK</button><span id="tl-ok" role="status"></span>`;
  host.append(el);
  el.querySelector("#tl-copy").onclick = () => { const u = replayUrl; const done = () => (el.querySelector("#tl-ok").textContent = "Copied"); (navigator.clipboard?.writeText(u).then(done, done)) || done(); };
}
