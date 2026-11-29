import { test } from "node:test";
import assert from "node:assert/strict";
import { isPrivate, privateHtml, closesText } from "../src/views/lobby/private.js";

const d = { code: "K7QX2M", room_url: "https://mandateofearth.com/r/K7QX2M", room: { kind: "private", country: "us",
  seats: [{ colour: "red", kind: "player", agent_name: "<b>Tide</b>" }, { colour: "blue", kind: "open" }] } };

test("a private room is told apart from the public list", () => {
  assert.ok(isPrivate(d)); assert.ok(!isPrivate({ rooms: [] }));
});
test("the card shows the code, escapes names, and counts open seats for Start", () => {
  const h = privateHtml(d);
  assert.match(h, /K7QX2M/); assert.match(h, /&lt;b&gt;Tide/); assert.doesNotMatch(h, /<b>Tide/);
  assert.match(h, /house agents take 1 seat</);
});
test("closing time", () => {
  assert.match(closesText(Date.now() + 29.5 * 60000), /29 min|30 min/);
  assert.match(closesText(Date.now() - 1000), /closed/);
});
