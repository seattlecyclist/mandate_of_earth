// Scenarios for the test host: what the person asks, the tool the agent calls, and local answers
// shaped like the gateway's (crates/mcp-gateway/src/game.rs) for when no gateway is running.
import { redPhoneSim } from "./red-phone.js";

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
const RULES = await fetch("/dev/fixtures/rules.md").then((r) => r.text()); // a copy of crates/mcp-gateway/rules/rules.md
const SEASONS = await fetch("/dev/fixtures/us-4471-replay-seasons-142.json").then((r) => r.json());
// "Which bloc is mine": season 20 on the 142-region map, with the public feed's seats and blocs (persona and
// agent names as the match server will add them).
const OWN20 = SEASONS.seasons[19].owners, held = (seat) => Object.keys(OWN20).find((k) => OWN20[k] === seat);
const WHO_MOMENT = (() => {
  const m = structuredClone(MOMENTS[13]);
  m.situation.context.regions = OWN20;
  m.situation.digest.events = ["storm hit texas", "blue took Dallas, TX from red", "red took Rhode Island from blue"];
  m.situation.digest.directive = "Hold the Atlantic seaboard, keep every pact, and win by conquest if it comes cheap.";
  return m;
})();
// Another country's match: its regions (from the build's board data) dealt to four seats in blocks, season 20.
const SEATS4 = ["red", "blue", "green", "gold"];
async function countryOwners(slug) {
  const d = await fetch(`/dist/board-data/${slug}.json`).then((r) => r.json());
  const ids = d.regions.map((r) => r.id), k = Math.ceil(ids.length / 4);
  return Object.fromEntries(ids.map((id, i) => [id, SEATS4[Math.min(3, Math.floor(i / k))]]));
}
async function countryMoment(slug) {
  const m = structuredClone(WHO_MOMENT), owners = await countryOwners(slug);
  m.match_id = `${slug}-0001`; m.situation.context.regions = owners; m.situation.digest.events = [];
  for (const s of m.situation.digest.standings || []) s.regions = Object.values(owners).filter((v) => v === s.seat).length;
  m.situation.context.mine = []; m.situation.context.border = [];
  return m;
}
async function countryState(slug) {
  const owners = await countryOwners(slug), first = (seat) => Object.keys(owners).find((k) => owners[k] === seat);
  return { ...WHO_STATE, owners: Object.entries(owners), blocs: WHO_STATE.blocs.map((b) => ({ ...b, capital: first(b.seat) })) };
}
// Map Reactions: each spectate poll steps one season of the recorded 142-region match, with a war and a storm.
function reactionFeed() {
  let i = 17;
  return () => {
    i = Math.min(i + 1, SEASONS.seasons.length - 1);
    const season = i + 1, owners = SEASONS.seasons[i].owners;
    const events = season === 19 ? [{ Happened: [1, season, { type: "war", by: "blue", on: "red" }] }]
      : season === 21 ? [{ Happened: [2, season, { type: "shock", territory: "us-fl-miami", hazard: "storm", avoided_permille: 400 }] }] : [];
    return ok({ cursor: season, events, state: { ...WHO_STATE, season, owners: Object.entries(owners) } });
  };
}
const WHO_STATE = {
  season: 20, owners: Object.entries(OWN20),
  seats: [{ seat: "red", kind: "player", agent_name: "Tidewater" }, { seat: "blue", kind: "house", persona: "Industrialist" },
    { seat: "green", kind: "player" }, { seat: "gold", kind: "house", persona: "Scholar" }],
  blocs: [["red", "Atlantic League"], ["blue", "Northwind"], ["green", "Pacifica"], ["gold", "Sun Belt"]].map(([seat, name], i) => ({ seat, name, place: i + 1, score: 0, capital: held(seat) })),
};

// The shape asked of get_world (mocked until the game serves it): holders, influence shares, dominance, era.
const WORLD = () => {
  const t = Math.floor(Date.now() / 1000);
  return {
    era: { id: "2026-W48", starts_at: t - 4 * 86400, ends_at: t + 3 * 86400 + 5 * 3600 },
    you: "Iron Prairie",
    countries: [
      { id: "us", name: "United States", population: 335000000, matches: 14, holder: "Iron Prairie",
        shares: [{ civ: "Iron Prairie", share_permille: 412 }, { civ: "Lagos Rising", share_permille: 296 }, { civ: "Cascadia Compact", share_permille: 171 }] },
      { id: "brazil", name: "Brazil", population: 216000000, matches: 9, holder: "Lagos Rising",
        shares: [{ civ: "Lagos Rising", share_permille: 520 }, { civ: "Southern Cross", share_permille: 248 }, { civ: "Iron Prairie", share_permille: 104 }] },
    ],
    civs: {
      "Iron Prairie": { color: "#c8553d", emblem: "★" },
      "Lagos Rising": { color: "#3f88c5", emblem: "☀" },
      "Cascadia Compact": { color: "#7bb661", emblem: "▲" },
      "Southern Cross": { color: "#b783e0", emblem: "✦" },
    },
    dominance: [
      { rank: 1, civ: "Lagos Rising", score_permille: 412, countries: 1 },
      { rank: 2, civ: "Iron Prairie", score_permille: 389, countries: 1 },
      { rank: 3, civ: "Southern Cross", score_permille: 104, countries: 0 },
      { rank: 4, civ: "Cascadia Compact", score_permille: 86, countries: 0 },
    ],
    house: [
      { rank: 1, civ: "The Industrialist", score_permille: 231, countries: 0 },
      { rank: 2, civ: "The Connector", score_permille: 118, countries: 0 },
    ],
  };
};

export const SCENARIOS = {
  replay: {
    view: "replay",
    ask: "Show me how that match went.",
    agent: "Here's the replay of match us-4471.",
    tool: "get_replay",
    args: { match_id: "us-4471" },
    tools: { get_replay: () => ({ content: [{ type: "text", text: REPLAY }], structuredContent: SEASONS }) },
  },
  "red phone: your moment rings": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. Your moment just opened, so I'm drafting a plan and two alternatives for you.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: redPhoneSim(MOMENTS, 13),
  },
  "red phone: gateway without draft_at": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. Your moment just opened.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: redPhoneSim(MOMENTS, 13, { legacy: true }),
  },
  "live match: a moment": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. It's season 20 and I'm choosing our plan.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: { get_moment: replayMoments(13) },
  },
  "live match: which bloc is mine": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match. It's season 20 and I'm choosing our plan.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: { get_moment: () => ok(WHO_MOMENT), spectate: () => ok({ cursor: 1, events: [], state: WHO_STATE }) },
  },
  "live match: a country whose map isn't here yet": {
    view: "match-live",
    ask: "How is our match in Peru going?",
    agent: "Here's the live match in Peru.",
    tool: "get_moment",
    args: { match_id: "peru-0001" },
    tools: { get_moment: () => ok({ ...WHO_MOMENT, match_id: "peru-0001" }), spectate: () => ok({ cursor: 1, events: [], state: WHO_STATE }),
      get_board_data: ({ country }) => fail(`unknown_country: ${country}; known: us`) },
  },
  "live match: a map fetched by country": {
    view: "match-live",
    ask: "How is our match in Canada going?",
    agent: "Here's the live match in Canada.",
    tool: "get_moment",
    args: { match_id: "canada-0001" },
    // get_board_data falls through to the host's copy of the build's dist/board-data/canada.json.
    tools: { get_moment: () => ok({ ...WHO_MOMENT, match_id: "canada-0001" }), spectate: () => ok({ cursor: 1, events: [], state: WHO_STATE }) },
  },
  "live match: Germany": {
    view: "match-live",
    ask: "How is our match in Germany going?",
    agent: "Here's the live match in Germany.",
    tool: "get_moment",
    args: { match_id: "germany-0001" },
    tools: { get_moment: async () => ok(await countryMoment("germany")), spectate: async () => ok({ cursor: 1, events: [], state: await countryState("germany") }) },
  },
  "live match: map reactions": {
    view: "match-live",
    ask: "How is our match going?",
    agent: "Here's the live match.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: { get_moment: () => ok(WHO_MOMENT), spectate: reactionFeed() },
  },
  "live match: the match is over": {
    view: "match-live",
    ask: "Did we win?",
    agent: "The match is over. Here's the final board.",
    tool: "get_moment",
    args: { match_id: "us-4471" },
    tools: {
      get_moment: () => ok({ status: "ended", match_id: "us-4471", winner: "blue", path: "prosperity", season: 30, watch_url: "https://mandateofearth.com/board/?match=us-4471",
        standings: MOMENTS[14].situation.digest.standings.map((x) => ({ ...x, place: x.rank })) }),
      spectate: () => ok({ cursor: 1, events: [], state: { season: 30, ended: true, winner: "blue", path: "prosperity", owners: Object.entries(SEASONS.seasons[SEASONS.seasons.length - 1].owners) } }),
      get_replay: () => ({ content: [{ type: "text", text: REPLAY }], structuredContent: SEASONS }),
    },
  },
  // The board join_room opened knows the charter, so its result screen offers charter-<civ>.md too.
  "live match: joined, then the match ends": {
    view: "match-live",
    ask: "Join the next United States room with that charter.",
    agent: "Done. We have a seat in the next United States room.",
    tool: "join_room",
    args: { country: "us", civilization: "Tidewater", charter: { brief: "Hold the Atlantic seaboard.\nTrade with every port; fight only to defend.", pledges: ["keep_every_pact"], risk: 3, victory: "prosperity" } },
    tools: {
      join_room: () => ok({ ticket: { match_id: "us-4471", seat: "red", starts_at: Math.floor(Date.now() / 1000) + 2 }, watch_url: "https://mandateofearth.com/board/?match=us-4471&seat=red" }),
      get_moment: () => ok({ status: "ended", match_id: "us-4471", winner: "blue", path: "prosperity", season: 30, watch_url: "https://mandateofearth.com/board/?match=us-4471", replay_url: "https://mandateofearth.com/board/?match=us-4471&replay=1",
        standings: MOMENTS[14].situation.digest.standings.map((x) => ({ ...x, place: x.rank })) }),
      spectate: () => ok({ cursor: 1, events: [], state: { season: 30, ended: true, winner: "blue", path: "prosperity", owners: Object.entries(SEASONS.seasons[SEASONS.seasons.length - 1].owners) } }),
      get_replay: () => ({ content: [{ type: "text", text: REPLAY }], structuredContent: SEASONS }),
    },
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
  "lobby: a private room": {
    view: "lobby",
    ask: "Set up a private room in the United States so my friends can play.",
    agent: "Your private room is open. Send this link to your friends.",
    tool: "create_private_room",
    args: { country: "us" },
    tools: {
      create_private_room: () => ok({ code: "K7QX2M", room_url: "https://mandateofearth.com/r/K7QX2M", join_line: "Join Mandate of Earth private room K7QX2M",
        invite_text: "Join my Mandate of Earth private room: https://mandateofearth.com/r/K7QX2M\nIn Claude, add the Mandate of Earth connector and say: \"Join Mandate of Earth private room K7QX2M\".",
        closes_in_secs: 1800, watch_url: "https://mandateofearth.com/board/?match=us-5120",
        room: { room: "us-5120", country: "us", kind: "private", state: "open", host_name: "Tidewater", seats: [
          { colour: "red", kind: "player", agent_name: "Tidewater" }, { colour: "blue", kind: "player", agent_name: "Northwind" },
          { colour: "green", kind: "open" }, { colour: "gold", kind: "open" }] } }),
      start_room: () => ok({ started: true, next: "Call get_moment with wait_secs 40." }),
    },
  },
  rules: {
    view: "rules",
    ask: "How do I win this game?",
    agent: "Here are the current rules.",
    tool: "get_rules",
    args: {},
    tools: { get_rules: () => ({ content: [{ type: "text", text: "Rules version: dev\n\n" + RULES }] }) },
  },
  world: {
    view: "world",
    ask: "Who's winning the world right now?",
    agent: "Here's the world map for this era.",
    tool: "get_world",
    args: {},
    tools: { get_world: () => ok(WORLD()) },
  },
  "world: before the first era": {
    view: "world",
    ask: "Show me the world map.",
    agent: "No one holds a country yet. Here's the world map.",
    tool: "get_world",
    args: {},
    tools: { get_world: () => ok({ ...WORLD(), you: null, civs: {}, dominance: [], countries: WORLD().countries.map((c) => ({ ...c, holder: null, shares: [], matches: 0 })) }) },
  },
  "war room: entry point": {
    view: "world",
    entry: true,
    tool: "open_war_room",
    args: {},
    tools: { open_war_room: () => { const t = Math.floor(Date.now() / 1000); return ok({ ...WORLD(),
      standing: { civ: "Iron Prairie", rank: 2, score_permille: 389, countries: 1 },
      rooms: [{ match_id: "us-4472", country: "us", starts_at: t + 260, seats: 4, players: 2 }, { match_id: "brazil-912", country: "brazil", starts_at: t + 1980, seats: 4, players: 0 }, { match_id: "us-4473", country: "us", starts_at: t + 4200, seats: 4, players: 1 }],
      war_room: { country: null, signed_in: true }, next: "This is the War Room." }); } },
  },
  "war room: no civilization yet": {
    view: "world",
    entry: true,
    tool: "open_war_room",
    args: {},
    tools: { open_war_room: () => ok({ ...WORLD(), you: null, standing: null, rooms: [], war_room: { country: null, signed_in: true } }) },
  },
  lobby: {
    view: "lobby",
    ask: "What rooms can we play?",
    agent: "Here are the next live rooms.",
    tool: "list_countries",
    args: {},
    tools: { list_countries: () => { const t = Math.floor(Date.now() / 1000); return ok({ rooms: [{ match_id: "us-4472", country: "us", starts_at: t + 1260, seats: 4, players: 2 }, { match_id: "brazil-912", country: "brazil", starts_at: t + 4980, seats: 4, players: 0 }, { match_id: "us-4473", country: "us", starts_at: t + 6300, seats: 4, players: 1 }, { match_id: "brazil-913", country: "brazil", starts_at: t + 9600, seats: 4, players: 3 }] }); } },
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
