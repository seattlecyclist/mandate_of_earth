import { test } from "node:test";
import assert from "node:assert/strict";
import { cardsHtml, joinText, nextIndex, pick, frame, silhouetteOf, MAX_CARDS } from "../src/views/lobby/rooms.js";

const room = (i, extra = {}) => ({ match_id: `us-${i}`, country: i % 2 ? "brazil" : "us", starts_at: 1000 + i * 60, seats: 4, players: i % 5, ...extra });
const count = (html, re) => (html.match(re) || []).length;

test("one card and one Join button per room", () => {
  const html = cardsHtml([room(1), room(2), room(3)], () => "", 1000);
  assert.equal(count(html, /<article class="card"/g), 3);
  assert.equal(count(html, /<button class="primary"/g), 3);
  assert.match(html, /<h2>Brazil<\/h2>/);
  assert.match(html, /1 taken · 3 open/);
  assert.match(html, /Starts in <b data-t="1060">1m 00s/);
  assert.match(html, /Open room/);
});

test("cards are capped at 8, soonest first", () => {
  const rooms = Array.from({ length: 12 }, (_, i) => room(12 - i));
  assert.equal(MAX_CARDS, 8);
  assert.equal(count(cardsHtml(rooms), /<article class="card"/g), 8);
  assert.deepEqual(pick(rooms).map((r) => r.match_id), ["us-1", "us-2", "us-3", "us-4", "us-5", "us-6", "us-7", "us-8"]);
});

test("empty state when no rooms are open", () => {
  for (const none of [[], undefined, null]) assert.match(cardsHtml(none), /No rooms are open right now/);
  assert.equal(count(cardsHtml([]), /<button/g), 0);
});

test("Join sends the same message the lobby always sent", () => {
  assert.equal(joinText({ country: "us", match_id: "us-4472" }),
    "Join the next United States room (match us-4472) with my charter. If I don't have one yet, help me write it first.");
});

test("a private room says so; odd seat counts stay sane", () => {
  assert.match(cardsHtml([room(1, { mode: "private" })]), /Private room/);
  assert.match(cardsHtml([room(1, { players: 9 })]), /4 taken · 0 open/);
});

test("room text is escaped", () => {
  assert.doesNotMatch(cardsHtml([room(1, { country: "<img src=x>" })]), /<img/);
});

test("arrow keys move between cards and stop at the ends", () => {
  assert.equal(nextIndex(1, "ArrowRight", 4), 2);
  assert.equal(nextIndex(1, "ArrowLeft", 4), 0);
  assert.equal(nextIndex(0, "ArrowLeft", 4), 0);
  assert.equal(nextIndex(3, "ArrowRight", 4), 3);
  assert.equal(nextIndex(2, "End", 4), 3);
  assert.equal(nextIndex(2, "Home", 4), 0);
  assert.equal(nextIndex(2, "a", 4), -1);
});

test("silhouette frames the mainland, not a far island", () => {
  const d = "M100,100L200,100L200,160L100,160ZM900,20L910,20L910,30L900,30Z";
  const [x, , w] = frame(d).split(" ").map(Number);
  assert.ok(x < 100 && x + w < 300);
  assert.match(silhouetteOf([{ n3: "840", d }], "us"), /<svg viewBox=/);
  assert.equal(silhouetteOf([{ n3: "840", d }], "narnia"), "");
});
