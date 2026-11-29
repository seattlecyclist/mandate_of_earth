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
const PLAN = {
  match_id: "us-4471",
  policy: { weights: { military: 0.5, invest: 0.3, fortify: 0.2 }, reserve: 0.1, targets: ["us-in"], war: { declare_war_on: [], push: [{ from: "us-il", to: "us-in" }], raise: ["us-mo"], hold: ["us-tx"] } },
  offers: [{ to: "gold", terms: { type: "border_truce", seasons: 4 } }],
  statement: "The heartland holds. Gold, we have no quarrel with you.",
  reason: "Charter line 1: take the rust belt. Blue is already at war with us, so push into Indiana and keep Gold quiet with a truce.",
};

const REPLAY = await fetch("/dev/fixtures/us-4471-replay.json").then((r) => r.text());
// Who held each state each season, as the server would add it (replayed on the engine from that log).
const SEASONS = await fetch("/dev/fixtures/us-4471-replay-seasons.json").then((r) => r.json());

export const SCENARIOS = {
  replay: {
    view: "replay",
    ask: "Show me how that match went.",
    agent: "Here's the replay of match us-4471.",
    tool: "get_replay",
    args: { match_id: "us-4471" },
    tools: { get_replay: () => ({ content: [{ type: "text", text: REPLAY }], structuredContent: SEASONS }) },
  },
  "live match: a moment": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. It's season 20 and I'm choosing our plan.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: { get_moment: replayMoments(13) },
  },
  "live match: your agent decides": {
    view: "match-live",
    ask: "Go ahead and make the move.",
    agent: "Sending our plan for season 20.",
    tool: "submit_moment",
    args: PLAN,
    tools: { submit_moment: () => ok({ accepted: true }), get_moment: () => ok(MOMENTS[13]) },
  },
  "live match: joined a room": {
    view: "match-live",
    ask: "Join the next United States room with that charter.",
    agent: "Done. We have a seat in the next United States room.",
    tool: "join_room",
    args: { country: "us", civilization: "Tidewater", charter: { brief: "Hold the Atlantic seaboard.", pledges: ["keep_every_pact"], risk: 3, victory: "dominion" } },
    tools: { join_room: () => ok({ ticket: { match_id: "us-4471", seat: "red", starts_at: Math.floor(Date.now() / 1000) + 600 } }), get_moment: () => fail("no moment is open for your seat") },
  },
  rules: {
    view: "rules",
    ask: "How do I win this game?",
    agent: "Here are the current rules.",
    tool: "get_rules",
    args: {},
  },
  lobby: {
    view: "lobby",
    ask: "What rooms can we play?",
    agent: "Here are the next live rooms.",
    tool: "list_countries",
    args: {},
    tools: { list_countries: () => { const t = Math.floor(Date.now() / 1000); return ok({ rooms: [{ match_id: "us-4472", country: "us", starts_at: t + 1260, seats: 4, players: 2 }, { match_id: "brazil-912", country: "brazil", starts_at: t + 4980, seats: 4, players: 0 }] }); } },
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
