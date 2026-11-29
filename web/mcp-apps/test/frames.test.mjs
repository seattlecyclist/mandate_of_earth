import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { framesOf } from "../src/lib/frames.js";

const { seasons } = JSON.parse(readFileSync(new URL("../dev/fixtures/us-4471-replay-seasons-142.json", import.meta.url)));

// The gateway's compact form: the first season whole, then only the regions that changed hands.
function compact(list) {
  const changes = [];
  for (let i = 1; i < list.length; i++) {
    const a = list[i - 1].owners, b = list[i].owners, owners = {}, lost = [];
    for (const [k, v] of Object.entries(b)) if (a[k] !== v) owners[k] = v;
    for (const k of Object.keys(a)) if (!(k in b)) lost.push(k);
    if (Object.keys(owners).length || lost.length) changes.push({ season: i + 1, owners, ...(lost.length ? { lost } : {}) });
  }
  return { season_changes: { start: { season: 1, owners: list[0].owners }, changes } };
}

test("season_changes rebuild the same frames as the full seasons list", () => {
  const rec = { engine: { hashes: [] } };
  const full = framesOf(rec, { seasons }), small = framesOf(rec, compact(seasons));
  assert.equal(small.length, full.length);
  assert.deepEqual(small, full);
});

test("lost regions drop out, and seasons with no change repeat the last frame", () => {
  const f = framesOf({}, { season_changes: { start: { season: 1, owners: { "us-wa-seattle": "Red", "us-or-portland": "Red" } },
    changes: [{ season: 3, owners: { "us-wa-seattle": "Blue" }, lost: ["us-or-portland"] }] } });
  assert.deepEqual(f.map((x) => x.owners), [{ "WA-SEATTLE": "Red", "OR-PORTLAND": "Red" }, { "WA-SEATTLE": "Red", "OR-PORTLAND": "Red" }, { "WA-SEATTLE": "Blue" }]);
});

test("the old array and nothing at all still work", () => {
  assert.equal(framesOf({}, seasons).length, seasons.length);
  assert.equal(framesOf({ engine: { hashes: [1, 2] } }, null).length, 2);
});

test("trailing seasons with no change still get frames, up to the seasons played", () => {
  const f = framesOf({ engine: { hashes: Array(5).fill(0) } }, { season_changes: { start: { season: 1, owners: { "us-ct": "red" } }, changes: [{ season: 2, owners: { "us-ct": "blue" } }] } });
  assert.equal(f.length, 5);
  assert.deepEqual(f[4].owners, { CT: "blue" });
});
