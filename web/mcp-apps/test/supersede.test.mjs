import test from "node:test";
import assert from "node:assert/strict";
import { supersession } from "../src/lib/supersede.js";

const tick = () => new Promise((r) => setTimeout(r, 30));

test("the board mounted later wins without server keys", async () => {
  let lost = [];
  const a = supersession("t1", () => lost.push("a"), { wait: 0 });
  await tick();
  const b = supersession("t1", () => lost.push("b"), { wait: 0 });
  await tick();
  assert.deepEqual(lost, ["a"]);
  assert.equal(a.superseded(), true);
  assert.equal(b.superseded(), false);
  b.close();
});

test("the server's key outranks mount order, and other views are left alone", async () => {
  let lost = [];
  const newer = supersession("t2", () => lost.push("newer-mounted-first"), { wait: 0 });
  await tick();
  const older = supersession("t2", () => lost.push("older-mounted-later"), { wait: 0 });
  const other = supersession("t3", () => lost.push("other view"), { wait: 0 }); // a different view never interferes
  await tick();
  assert.deepEqual(lost, ["newer-mounted-first"]);
  older.close();
  lost = [];
  // e.g. a reload: both remount, and the server's keys decide.
  const n2 = supersession("t2", () => lost.push("n2"), { wait: 1000 }), o2 = supersession("t2", () => lost.push("o2"), { wait: 1000 });
  n2.setKey({ createdAt: 2000, seq: 9 }); o2.setKey({ createdAt: 1000, seq: 3 });
  await tick();
  for (const x of [other, n2, o2]) x.close();
  assert.deepEqual(lost, ["o2"]);
});
