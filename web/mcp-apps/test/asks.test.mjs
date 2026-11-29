import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { framesOf } from "../src/lib/frames.js";
import { clean, liveFacts, replayFacts, contextText, contextData, briefText, regionText, rematchText, regionLabel, contextFeed, asker, MAX_MESSAGE } from "../src/lib/asks.js";

const here = dirname(fileURLToPath(import.meta.url));
const fixture = (f) => readFileSync(join(here, "../dev/fixtures", f), "utf8");
const MOMENTS = JSON.parse(fixture("us-4471-moments.json"));
const REPLAY = JSON.parse(JSON.parse(fixture("us-4471-replay.json")).body);
const SEASONS = JSON.parse(fixture("us-4471-replay-seasons-142.json")).seasons;
const NAMES = { region: (a) => ({ OH: "Ohio", CT: "Connecticut", TX: "Texas", IN: "Indiana", "TX-DALLAS": "Dallas, TX", "OH-COLUMBUS": "Columbus, OH" })[a] || a };
const abbr = (id) => id.replace(/^us-/, "").toUpperCase();
const firstOwners = Object.fromEntries(Object.entries(MOMENTS[0].situation.context.regions).map(([k, v]) => [abbr(k), v]));
const INVISIBLE = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f­​-‏‪-‮⁠-⁯﻿]/;

/** The rules every ui/message text must keep. */
function wellFormed(t) {
  assert.ok(t.length > 0 && t.length <= MAX_MESSAGE, `length ${t.length}`);
  assert.doesNotMatch(t, INVISIBLE);
  assert.doesNotMatch(t, /\n{4,}/);
  assert.equal(t, t.trim());
}

test("clean() strips invisible characters, caps newlines and length", () => {
  const dirty = "﻿Brief​ me‮\n\n\n\n\n\nnow\u0007\r\nok  \n";
  assert.equal(clean(dirty), "Brief me\n\n\nnow\nok");
  const long = clean("word ".repeat(3000));
  assert.ok(long.length <= MAX_MESSAGE && long.endsWith("…"));
  wellFormed(long);
  assert.equal(clean(null), "");
});

test("every ask from every recorded moment stays within Claude's message limits", () => {
  for (const m of MOMENTS) {
    for (const looking of [null, "OH", "TX", "CT"]) {
      const f = liveFacts(m, { first: firstOwners, looking, names: NAMES });
      wellFormed(briefText(f));
      if (looking) wellFormed(regionText(f));
      wellFormed(rematchText({ ...f, outcome: { winner: "blue", path: "prosperity", season: 30 }, place: 4 }));
    }
  }
  // Hostile text from a rival (statements, event names) can't break the limits either.
  const m = structuredClone(MOMENTS[13]);
  m.situation.digest.events = ["red took " + "​X\n\n\n\n\n".repeat(4000)];
  wellFormed(briefText(liveFacts(m, { looking: "OH", names: { region: () => "O‮h\n\n\n\n\nio".repeat(2000) } })));
  wellFormed(regionText(liveFacts(m, { looking: "OH", names: { region: () => "O‮h\n\n\n\n\nio".repeat(2000) } })));
});

test("the region ask says lost for a state we held at the start", () => {
  const m = MOMENTS[14]; // season 30: red has lost Texas
  const f = liveFacts(m, { first: firstOwners, looking: "TX", names: NAMES });
  assert.equal(f.looking.lost, true);
  assert.equal(regionLabel(f.looking), "Why did we lose Texas?");
  assert.match(regionText(f), new RegExp(`^Why did we lose Texas in match us-4471 \\(season ${f.season}\\)\\? We held it at the start; ${f.looking.holder} holds it now\\.`));
  const g = liveFacts(m, { first: firstOwners, looking: "OH", names: NAMES });
  assert.equal(regionLabel(g.looking), "What happened in Ohio?");
  assert.equal(regionLabel(null), "Tap a state on the map");
  // The map's metro regions fall back to their state when the match is played on whole states.
  const h = liveFacts(m, { first: firstOwners, looking: "OH-COLUMBUS", names: NAMES });
  assert.deepEqual(h.looking, { id: "OH-COLUMBUS", name: "Columbus, OH", holder: "blue", start: "blue", lost: false });
});

test("live context from the us-4471 season-20 moment: about 600 chars with the facts the model needs", () => {
  const f = liveFacts(MOMENTS[13], { first: firstOwners, looking: "OH", names: NAMES });
  const t = contextText(f);
  assert.ok(t.length <= 700, `context is ${t.length} chars`);
  wellFormed(t);
  assert.match(t, /match us-4471 \(United States\), season 20 of 40 \(scheduled moment\)/);
  assert.match(t, /Player's bloc: red, rank 3 of 4, score 79, 15 regions/);
  assert.match(t, /#1 green 100 \(10\), #2 gold 82 \(11\), #3 red 79 \(15\), #4 blue 64 \(12\)/);
  assert.match(t, /At war with: blue\./);
  assert.match(t, /Recent: Red took Connecticut; /);
  assert.match(t, /Player is looking at Ohio \(held by blue\)\./);
  const d = contextData(f);
  assert.deepEqual({ match_id: d.match_id, season: d.season, bloc: d.bloc, rank: d.rank, wars: d.wars }, { match_id: "us-4471", season: 20, bloc: "red", rank: 3, wars: ["blue"] });
  assert.equal(d.standings.length, 4);
  assert.deepEqual(d.looking, { id: "OH", name: "Ohio", holder: "blue", start: "blue", lost: false });
  assert.ok(d.events.length <= 4 && d.events[0] === "Red took Connecticut");
  // Every recorded moment fits the budget.
  for (const m of MOMENTS) assert.ok(contextText(liveFacts(m, { first: firstOwners, looking: "TX", names: NAMES })).length <= 700);
});

test("replay context for the season being viewed", () => {
  const frames = framesOf(REPLAY, { seasons: SEASONS });
  const f = replayFacts(REPLAY, frames, 19, { looking: "OH", names: NAMES });
  const t = contextText(f);
  wellFormed(t);
  assert.ok(t.length <= 700);
  assert.match(t, /^Mandate of Earth replay, match us-4471 \(United States\)\. The player is viewing season 20 of 30\./);
  assert.match(t, /Player's bloc: red, rank \d of 4, \d+ regions\./);
  assert.match(t, /Final: blue won by the economy at season 30; the player placed #4\./);
  assert.match(rematchText(f), /^Write a rematch charter for United States that fixes what went wrong in match us-4471\. Blue won by the economy at season 30; we finished #4 as red\./);
  assert.match(briefText(f), /^Brief me on season 20 of the replay of match us-4471\. I'm red/);
  const lost = replayFacts(REPLAY, frames, 19, { looking: "TX-DALLAS", names: NAMES });
  assert.equal(regionLabel(lost.looking), "Why did we lose Dallas, TX?");
  assert.match(regionText(lost), /^Why did we lose Dallas, TX by season 20 of the replay of match us-4471\? We held it at the start; blue holds it now\./);
  assert.match(contextText(lost), /Player is looking at Dallas, TX \(held by blue; red at the start\)\./);
});

/** A bridge stand-in that records what the view sent. */
const fakeApp = () => { const sent = []; return { sent, context: async (text, data) => { sent.push(["context", text, data]); }, message: async (text) => { sent.push(["message", text]); } }; };

test("context is sent only when it changed, and queued until the bridge is up", () => {
  const app = fakeApp(), feed = contextFeed();
  const f = liveFacts(MOMENTS[13], { first: firstOwners, names: NAMES });
  assert.equal(feed.send(f), false); // not connected yet
  feed.connect(app);
  assert.equal(app.sent.length, 1);
  assert.equal(feed.send(f), false); // same board on the next poll: silent
  assert.equal(feed.send(liveFacts(MOMENTS[13], { first: firstOwners, names: NAMES })), false);
  assert.equal(feed.send(liveFacts(MOMENTS[14], { first: firstOwners, names: NAMES })), true); // a new moment
  assert.equal(feed.send({ ...f, looking: { id: "OH", name: "Ohio", holder: "blue", start: "blue", lost: false } }), true); // looking elsewhere
  assert.equal(app.sent.length, 3);
  assert.ok(app.sent.every(([k, t, d]) => k === "context" && t.length <= 700 && d.match_id === "us-4471"));
});

test("a superseded board stays silent: no context, no messages", async () => {
  let dead = false;
  const app = fakeApp(), feed = contextFeed({ superseded: () => dead }), q = asker({ superseded: () => dead });
  feed.connect(app); q.connect(app);
  assert.equal(feed.send(liveFacts(MOMENTS[12], { names: NAMES })), true);
  dead = true;
  assert.equal(feed.send(liveFacts(MOMENTS[13], { names: NAMES })), false);
  assert.equal(q.ready(), false);
  assert.equal(await q.ask("Brief me"), false);
  assert.equal(app.sent.length, 1);
});

test("one ask at a time: pending until the host answers, then a status line", async () => {
  let answer;
  const app = { message: () => new Promise((ok) => { answer = ok; }) }, q = asker();
  q.connect(app);
  const first = q.ask(briefText(liveFacts(MOMENTS[13], { names: NAMES })));
  assert.equal(q.pending(), true);
  assert.equal(await q.ask("again"), false); // a second click while pending does nothing
  answer({});
  assert.equal(await first, true);
  assert.equal(q.pending(), false);
  assert.match(q.note(), /Sent to Claude/);
  const failing = asker(); failing.connect({ message: async () => { throw new Error("rate limited"); } });
  assert.equal(await failing.ask("Brief me"), false);
  assert.match(failing.note(), /didn't take/);
});
