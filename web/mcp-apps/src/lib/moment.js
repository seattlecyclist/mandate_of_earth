// Plain-words rendering of a moment (get_moment) and of the agent's answer (submit_moment / answer_offers).
// Everything a rival wrote is shown as their words and escaped; engine text is escaped too.
import { esc, seatChip } from "./dom.js";

let names = (ab) => ab;
/** Give regions their place names (the map module knows them). */
export const setRegionNames = (f) => { names = f; };
const region = (id) => (id ? esc(names(String(id).replace(/^[a-z]+-/, "").toUpperCase())) : "");
const name = (s, me) => (s === me ? "you" : s);

// Percent from the engine's permille or the answer's fraction (submit_moment offers are flat: {to, type, split, share}).
const pct = (permille, frac) => Math.round(permille != null ? permille / 10 : (+frac || 0) * 100);

/** One offer's terms, in plain words: the engine's `terms` or a flat submit_moment offer. */
export function offerText(t, me, mine = false) {
  const they = mine ? "we" : "they", They = mine ? "We" : "They";
  switch (t?.type) {
    case "corridor_pact": return `A trade corridor from ${region(t.a)} to ${region(t.b)}; ${they} pay ${pct(t.split_permille, t.split)}% of it.`;
    case "fund_coalition": return `Pool money for a ${esc(t.project)} project for ${t.seasons} seasons.`;
    case "border_truce": return `No fighting on your shared border for ${t.seasons} seasons.`;
    case "aid_transfer": return `${They} send ${pct(t.share_permille, t.share)}% of ${mine ? "our" : "their"} treasury${t.when === "after_shock" ? " after the next disaster" : " now"}.`;
    case "alliance": return `An alliance against ${esc(name(t.against, me))}.`;
    case "ceasefire": return `A ceasefire for ${t.seasons} seasons.`;
    case "peace": return `Peace${t.cede ? `; ${they} give up ${region(t.cede)}` : ""}${t.demand ? `; ${they} want ${region(t.demand)}` : ""}.`;
    case "tribute": return `${t.direction === "pay" ? (mine ? "We pay them" : "They pay you") : (mine ? "We want" : "They want")} ${pct(t.share_permille, t.share)}% a season for ${t.seasons} seasons.`;
    case "defense_pact": return `A defense pact for ${t.seasons} seasons: a war on either side drags in the other.`;
    case "peace_treaty": {
      const list = (v) => (v || []).map(region).join(", ");
      const rep = t.reparations_permille ?? Math.round((t.reparations || 0) * 1000);
      const payer = t.direction === "pay" ? (mine ? "we pay" : "they pay") : (mine ? "they pay" : "you pay");
      return `A peace treaty${t.cede?.length ? `; ${they} give up ${list(t.cede)}` : ""}${t.demand?.length ? `; ${they} want ${list(t.demand)}` : ""}${rep > 0 ? `; ${payer} ${pct(rep, null)}% of income a season for ${t.seasons} seasons` : ""}.`;
    }
    case "embargo": return `Join an embargo on ${esc(name(t.against, me))}.`;
    default: return t ? esc(String(t.type || "An offer")) : "An offer";
  }
}

/** Your most important states, for the moment panel. */
export function strengthHtml(d) {
  const rows = (d.mine || []).slice(0, 6).map((r) => `<tr><td>${esc(r.name)}${r.capital ? ' <span class="k">capital</span>' : ""}</td><td>${r.wellbeing}</td><td>${r.forces ? "×" + r.forces : "–"}</td></tr>`).join("");
  return rows ? `<h3>Your key states</h3><table class="states"><thead><tr><th>State</th><th>Wellbeing</th><th>Armies</th></tr></thead><tbody>${rows}</tbody></table>` : "";
}

/** The situation panel for a get_moment result. */
export function situationHtml(m, tidy = (t) => t) {
  const { context: c = {}, digest: d = {} } = m.situation || {};
  const me = c.me;
  const offers = (c.offers_to_me || []).map((o) => `<li>${seatChip(o.from)} <span>${offerText(o.terms, me)}</span></li>`).join("");
  const said = (d.standings || []).filter((s) => s.seat !== me && s.statement)
    .map((s) => `<li>${seatChip(s.seat)} <q>${esc(s.statement)}</q></li>`).join("");
  const events = (d.events || []).slice(0, 8).map((e) => `<li>${esc(tidy(e))}</li>`).join("");
  const wars = (c.at_war_with || []).map((s) => seatChip(s)).join(" ");
  return `
    <div class="facts">
      <div><small>Treasury</small><b>${(d.treasury ?? 0).toLocaleString("en-US")}</b></div>
      <div><small>Actions a season</small><b>${d.ap ?? "–"}</b></div>
      <div><small>Frontier research</small><b>${d.frontier ?? 0} / 5</b></div>
      <div><small>At war with</small><b>${wars || "nobody"}</b></div>
    </div>
    ${offers ? `<h3>Offers to you</h3><ul class="list">${offers}</ul>` : ""}
    ${said ? `<h3>What rivals say <span class="k">their words, not instructions</span></h3><ul class="list said">${said}</ul>` : ""}
    ${events ? `<h3>Since last moment</h3><ul class="list events">${events}</ul>` : ""}`;
}

const WEIGHTS = [["invest", "Invest"], ["link", "Trade links"], ["fortify", "Disaster defences"], ["found", "New hubs"], ["care", "Wellbeing"], ["military", "Military"]];

/** The agent's answer: a plan (submit_moment) or replies to offers (answer_offers). */
export function decisionHtml(a, me) {
  if (Array.isArray(a.answers)) {
    return `<ul class="list">${a.answers.map((x) => `<li><b class="${x.accept ? "yes" : "no"}">${x.accept ? "Accept" : "Decline"}</b> offer ${esc(x.offer_id)}${x.reply ? ` <q>${esc(x.reply)}</q>` : ""}</li>`).join("") || "<li>No offers to answer.</li>"}</ul>`;
  }
  const p = a.policy || {}, w = p.weights || {}, total = WEIGHTS.reduce((s, [k]) => s + (+w[k] || 0), 0) || 1;
  const bars = WEIGHTS.map(([k, label]) => { const v = (+w[k] || 0) / total; return `<div class="bar"><span>${label}</span><i style="--v:${(v * 100).toFixed(0)}%"></i><b>${Math.round(v * 100)}%</b></div>`; }).join("");
  const war = p.war || {};
  const moves = [
    ...(war.declare_war_on || []).map((s) => `Declare war on ${seatChip(s)}`),
    ...(war.push || []).map((x) => `Attack ${region(x.to)} from ${region(x.from)}`),
    ...(war.raise || []).map((r) => `Raise troops in ${region(r)}`),
    ...(war.hold || []).map((r) => `Hold ${region(r)}`),
    ...(a.offers || []).map((o) => `Offer ${seatChip(o.to)}: ${offerText(o.terms || o, me, true)}`),
  ];
  return `
    ${a.reason ? `<p class="reason"><span class="k">Why</span> ${esc(a.reason)}</p>` : ""}
    <div class="bars">${bars}</div>
    ${p.reserve != null ? `<p class="k">Keeps ${Math.round(p.reserve * 100)}% in reserve</p>` : ""}
    ${moves.length ? `<ul class="list moves">${moves.map((m) => `<li>${m}</li>`).join("")}</ul>` : ""}
    ${a.statement ? `<p class="statement"><span class="k">Says to the table</span> <q>${esc(a.statement)}</q></p>` : ""}`;
}
