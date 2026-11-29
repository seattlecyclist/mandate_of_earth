// Plain-words rendering of a moment (get_moment) and of the agent's answer (submit_moment / answer_offers).
// Everything a rival wrote is shown as their words and escaped; engine text is escaped too.
import { esc, seatChip } from "./dom.js";

let names = (ab) => ab;
/** Give regions their place names (the map module knows them). */
export const setRegionNames = (f) => { names = f; };
const region = (id) => (id ? esc(names(String(id).replace(/^[a-z]+-/, "").toUpperCase())) : "");
const name = (s, me) => (s === me ? "you" : s);

/** One offer's terms, in plain words. */
export function offerText(t, me) {
  switch (t?.type) {
    case "corridor_pact": return `A trade corridor from ${region(t.a)} to ${region(t.b)}; they pay ${Math.round(t.split_permille / 10)}% of it.`;
    case "fund_coalition": return `Pool money for a ${esc(t.project)} project for ${t.seasons} seasons.`;
    case "border_truce": return `No fighting on your shared border for ${t.seasons} seasons.`;
    case "aid_transfer": return `They send ${Math.round(t.share_permille / 10)}% of their treasury${t.when === "after_shock" ? " after the next disaster" : " now"}.`;
    case "alliance": return `An alliance against ${esc(name(t.against, me))}.`;
    case "ceasefire": return `A ceasefire for ${t.seasons} seasons.`;
    case "peace": return `Peace${t.cede ? `; they give up ${region(t.cede)}` : ""}${t.demand ? `; they want ${region(t.demand)}` : ""}.`;
    case "tribute": return `${t.direction === "pay" ? "They pay you" : "They want"} ${Math.round(t.share_permille / 10)}% a season for ${t.seasons} seasons.`;
    default: return esc(JSON.stringify(t));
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
