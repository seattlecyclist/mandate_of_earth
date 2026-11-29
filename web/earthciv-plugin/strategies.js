// Play styles and event wording for the EarthCiv Play extension. Each style is one of the game's five scripted house
// personas (crates/agents/src/persona.rs), which the wasm engine plays at every moment: the same adaptive rules the
// house blocs and the evals use, so a style reacts to shocks, offers and war instead of replaying one fixed policy.
export const PRESETS = {
  connector: { name: "Connector", blurb: "Proposes coalitions to everyone and lives off shared access." },
  scholar: { name: "Scholar", blurb: "Races up the Frontier research track." },
  industrialist: { name: "Industrialist", blurb: "Builds on its strongest sector, founds hubs early, keeps its corridor pacts." },
  steward: { name: "Steward", blurb: "Defends first, spends on wellbeing, offers aid after shocks." },
  opportunist: { name: "Opportunist", blurb: "Makes truces, then breaks them when it pays most." },
};
/** The three house styles for a match: every style but yours, rotated by the seed. */
export const housesFor = (mine, seed) => {
  const others = Object.keys(PRESETS).filter((k) => k !== mine);
  return [0, 1, 2].map((i) => others[(seed + i) % others.length]);
};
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
