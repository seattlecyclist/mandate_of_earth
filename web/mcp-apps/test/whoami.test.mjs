import { test } from "node:test";
import assert from "node:assert/strict";
import { roster, nameOf, whoOf, cardsHtml, identityHtml, statusText } from "../src/lib/whoami.js";

const feed = {
  standings: [{ seat: "red", rank: 2, score_permille: 846, regions: 30 }, { seat: "blue", rank: 1, score_permille: 1000, regions: 41 }],
  seats: [["red", "PlayerMcp"], { seat: "blue", kind: "house", persona: "Industrialist" }],
  blocs: [{ seat: "red", name: "Richmond", place: 2, score: 12, capital: "us-va-richmond" }, { seat: "blue", name: "Los Angeles", place: 1, score: 15, capital: "us-ca-los-angeles" }],
};
const R = roster(feed, (a) => ({ "VA-RICHMOND": "Richmond, VA" })[a] || a);

test("names: agent name, else civilization, else colour; house seats say House and persona", () => {
  assert.equal(nameOf(R.get("red")), "Richmond");
  assert.equal(nameOf(roster({ seats: [{ seat: "red", agent_name: "Tidewater" }] }).get("red")), "Tidewater");
  assert.equal(nameOf(undefined, "gold"), "Gold");
  assert.equal(whoOf(R.get("blue")), "House · Industrialist");
  assert.equal(R.get("red").capitalName, "Richmond, VA");
});

test("the match server's shape: [seat, kind, civ] rows and blocs with agent, persona and capital_name", () => {
  const r = roster({ seats: [["red", "PlayerMcp", "Tidewater"], ["blue", "House", "Scholar"]],
    blocs: [{ seat: "red", name: "Richmond", place: 1, score: 9, capital: "us-va-richmond", capital_name: "Richmond, VA", kind: "player", agent: "Tidewater" }] });
  assert.equal(nameOf(r.get("red")), "Tidewater");
  assert.equal(r.get("red").capitalName, "Richmond, VA");
  assert.equal(whoOf(r.get("blue")), "House · Scholar");
});

test("you are marked by the word YOU, never by colour alone", () => {
  assert.match(cardsHtml(R, "red"), /oc me[\s\S]*<em>YOU<\/em>/);
  assert.match(identityHtml(R, "red"), /You are playing as[\s\S]*Richmond[\s\S]*2nd of 2/);
  assert.doesNotMatch(identityHtml(R, "red"), /mandate/); // no mandate text unless the owner's view passes it
});

test("the status line speaks in names", () => {
  const t = statusText(7, ["storm hit texas", "red took Norfolk, VA from blue"], R, "red");
  assert.equal(t, "Season 7. You took Norfolk, VA from Los Angeles. Los Angeles (house, Industrialist) leads. You are 2nd, 15.4 behind.");
  const u = statusText(8, ["blue took Norfolk, VA"], R, "red", { regionAbbr: () => "VA-NORFOLK", before: () => "red" });
  assert.match(u, /^Season 8\. Los Angeles took Norfolk, VA from you\./);
});
