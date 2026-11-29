// Strategy presets and event wording for the EarthCiv Play extension. The policies are the engine's own PolicyInput
// (weights over the six actions: invest, link, fortify, found, care, military), so the same JSON works in the real game.
export const PRESETS = {
  fortress: { name: "Fortress", blurb: "Harden against shocks and look after people. The sturdiest start: about half of matches.", policy: { weights: { fortify: 0.4, care: 0.4, invest: 0.2 }, reserve: 0.3 } },
  builder: { name: "Builder", blurb: "Invest steadily, found hubs, keep the peace.", policy: { weights: { invest: 0.5, found: 0.2, link: 0.2, care: 0.1 }, sector_focus: ["making", "know"] } },
  trader: { name: "Trader", blurb: "Build corridors and trade; fund what pays.", policy: { weights: { link: 0.5, invest: 0.3, care: 0.2 }, sector_focus: ["trade"], fund_bid: "return" } },
  conqueror: { name: "Conqueror", blurb: "Arm up and take what neighbours leave open.", policy: { weights: { military: 0.7, invest: 0.3 }, sector_focus: ["making"] } },
};
export const HOUSE_ORDER = ["builder", "fortress", "trader", "conqueror"];
export const BLOC_COLORS = ["#e0b84c", "#4f93d6", "#c2463d", "#4aa88f", "#9b7bd0", "#e08a4c", "#7fb069", "#b0b0b0"];

/** The five victory paths, by the engine's name for them. */
export const PATHS = { dominion: "Dominion (conquest)", ascendancy: "Ascendancy (science)", renown: "Renown (culture)", prosperity: "Prosperity (economy)", concord: "Concord (diplomacy)", score: "score" };

const region = (names, i) => names[i] ?? `region ${i}`;

/** One line for a notable season event, or null for routine ones (investment, care, garrisons). `who(i)` names a bloc. */
export function describeEvent(e, names, who) {
  switch (e.type) {
    case "war_declared": return `${who(e.bloc)} declared war on ${who(e.target)}.`;
    case "assault": return `${who(e.bloc)} ${e.won ? "took" : "failed to take"} ${region(names, e.region)}.`;
    case "ceded": return `${region(names, e.region)} passed from ${who(e.from)} to ${who(e.to)} by treaty.`;
    case "found": return `${who(e.bloc)} founded a ${e.hub} hub in ${region(names, e.region)}.`;
    case "pact_broken": return `${who(e.bloc)} broke a pact.`;
    default: return null;
  }
}
