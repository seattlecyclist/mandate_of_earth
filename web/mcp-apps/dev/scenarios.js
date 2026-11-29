// Scenarios for the test host: what the person asks, the tool the agent calls, and local answers
// shaped like the gateway's (crates/mcp-gateway/src/game.rs) for when no gateway is running.
const ok = (v) => ({ content: [{ type: "text", text: JSON.stringify(v) }] });
const fail = (t) => ({ isError: true, content: [{ type: "text", text: t }] });
const PATHS = ["dominion", "ascendancy", "renown", "prosperity", "concord"];
function saveCharter(c) {
  if (!c.brief?.trim() || c.brief.length > 600) return fail("brief must be 1 to 600 characters");
  if ((c.pledges || []).length > 3) return fail("up to 3 pledges: keep_every_pact, never_declare_war, no_region_below:<0-100>");
  if (!(c.risk >= 1 && c.risk <= 5)) return fail("risk must be 1 to 5");
  if (!PATHS.includes(c.victory)) return fail(`victory must be one of ${PATHS.join(", ")}`);
  return ok({ charter: c, next: "Join a room with join_room." });
}

// A real US match: every moment the player's seat (red) got, from the engine with house rivals.
const MOMENTS = await fetch("/dev/fixtures/us-4471-moments.json").then((r) => r.json());
/** get_moment that walks forward through the recorded match, one moment per call, from `start`. */
function replayMoments(start) {
  let i = start;
  return () => ok(MOMENTS[Math.min(i++, MOMENTS.length - 1)]);
}
export const SCENARIOS = {
  "live match: a moment": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. It's season 20 and I'm choosing our plan.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: { get_moment: replayMoments(10) },
  },
  "charter editor": {
    view: "editor",
    ask: "Write us a charter for the United States. I want to win on the economy, but don't start wars.",
    agent: "Here's a first draft of your charter. You can change it in the view below.",
    tool: "save_charter",
    args: {
      brief: "Make the Atlantic seaboard the trade heart of the map and link every port.\nInvest in New York and Virginia first.\nFight only to defend what we hold.",
      pledges: ["keep_every_pact", "never_declare_war"],
      risk: 2,
      victory: "prosperity",
    },
    tools: { save_charter: saveCharter },
  },
};
