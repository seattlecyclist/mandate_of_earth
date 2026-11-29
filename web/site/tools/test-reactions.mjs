// Map Reactions: derive the reactions from the recorded real match (board/mock/spectate-us.json) and check every kind
// the feed can produce shows up, in the shape the board draws. Usage: node --test web/site/tools/test-reactions.mjs
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { deriveReactions, closest } from "../board/js/reactions/derive.js";

const mock = JSON.parse(fs.readFileSync(new URL("../board/mock/spectate-us.json", import.meta.url)));
const states = mock.polls.map((p) => { const { o, ...st } = p.state; return { ...st, owners: mock.regions.map((r, i) => [r, o[i] >= 0 ? st.seats[o[i]][0] : null]) }; });
const all = mock.polls.flatMap((p, k) => deriveReactions(k ? states[k - 1] : null, states[k], p.events));

test("the first poll only sets the board", () => {
  assert.ok(deriveReactions(null, states[0], mock.polls[0].events).every((r) => r.kind === "moment"));
});

test("a real match produces the reactions Mike picked", () => {
  const kinds = new Set(all.map((r) => r.kind));
  for (const k of ["capture", "season", "capital", "war", "peace", "offer", "statement", "shock", "stage", "prosperity", "victory", "moment"]) assert.ok(kinds.has(k), `no ${k}`);
});

test("captures name where they came from, and the land really changed hands", () => {
  const caps = all.filter((r) => r.kind === "capture");
  assert.ok(caps.length > 20);
  assert.ok(caps.some((c) => c.via), "some captures are strikes from a neighbouring region");
  assert.ok(caps.every((c) => c.seat && c.region && c.seat !== c.other));
});

test("each poll's reactions come biggest first, and victory is last and largest", () => {
  for (let k = 1; k < mock.polls.length; k++) {
    const list = deriveReactions(states[k - 1], states[k], mock.polls[k].events);
    for (let i = 1; i < list.length; i++) assert.ok(list[i - 1].w >= list[i].w);
  }
  const v = all.filter((r) => r.kind === "victory");
  assert.equal(v.length, 1); assert.equal(v[0].seat, states.at(-1).winner); assert.equal(v[0].path, states.at(-1).path);
});

test("a rival close to winning raises a threat once per threshold", () => {
  const a = { seat: "gold", alive: true, progress: [0, 100, 790, 0, 0], stages: 1 }, b = { ...a, progress: [0, 100, 850, 0, 0] };
  const st = (bl) => ({ ...states[5], ended: false, blocs: states[5].blocs.map((x) => (x.seat === "gold" ? bl : x)) });
  const t = deriveReactions(st(a), st(b), []).filter((r) => r.kind === "threat");
  assert.equal(t.length, 1); assert.equal(t[0].path, "renown");
  assert.equal(deriveReactions(st(b), st(b), []).filter((r) => r.kind === "threat").length, 0);
  assert.deepEqual(closest(b), { path: "renown", value: 0.85 });
});
