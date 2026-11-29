import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { standing, rooms, startsIn, joinText, layout, FOUND_TEXT, MAX_ROOMS } from "../src/views/world/war-room.js";

const WORLD = {
  you: "Iron Prairie",
  countries: [{ id: "us", name: "United States" }, { id: "brazil", name: "Brazil" }],
  dominance: [{ rank: 1, civ: "Lagos Rising", score_permille: 412, countries: 1 }, { rank: 2, civ: "Iron Prairie", score_permille: 389, countries: 1 }],
};

test("standing comes from open_war_room, or from get_world's dominance board", () => {
  assert.deepEqual(standing(WORLD), { state: "ranked", civ: "Iron Prairie", rank: 2, of: 2, score_permille: 389, countries: 1 });
  assert.equal(standing({ ...WORLD, you: "New Dawn" }).state, "unranked");
  assert.equal(standing({ ...WORLD, you: null, war_room: { signed_in: true } }).state, "no-civ");
  assert.equal(standing({ ...WORLD, you: null, war_room: { signed_in: false } }).state, "signed-out");
  assert.equal(standing({ ...WORLD, you: null }), null, "get_world with no civilization says nothing about you");
});

test("rooms carry their country's name, and only open_war_room sends them", () => {
  assert.equal(rooms(WORLD), null);
  const r = rooms({ ...WORLD, rooms: [{ match_id: "us-1", country: "us", starts_at: 100, seats: 4, players: 2 }, { match_id: "x-1", country: "x", starts_at: 200 }] });
  assert.deepEqual(r.map((x) => [x.name, x.players, x.seats]), [["United States", 2, 4], ["X", 0, 4]]);
  assert.equal(rooms({ ...WORLD, rooms: Array.from({ length: 20 }, (_, i) => ({ match_id: "us-" + i, country: "us" })) }).length, MAX_ROOMS);
  assert.equal(startsIn(1000, 1000), "starting");
  assert.equal(startsIn(1300, 1000), "starts in 5m");
  assert.equal(startsIn(1000 + 3900, 1000), "starts in 1h 5m");
  assert.equal(startsIn(1000 + 2 * 86400 + 7200, 1000), "starts in 2d 2h");
});

test("Join and Found send short user messages Claude accepts", () => {
  const t = joinText({ name: "Brazil", match_id: "brazil-912" });
  assert.match(t, /Brazil room \(match brazil-912\)/);
  for (const m of [t, FOUND_TEXT]) assert.ok(m.length < 8000);
});

test("full screen fills the container; inline grows; insets and the full screen button follow the host", () => {
  assert.deepEqual(layout({ displayMode: "fullscreen", containerDimensions: { width: 1200, height: 760 }, safeAreaInsets: { top: 8 } }),
    { fullscreen: true, height: 760, insets: { top: 8, right: 0, bottom: 0, left: 0 }, canFullscreen: false });
  assert.deepEqual(layout({ displayMode: "inline", containerDimensions: { maxHeight: 2000 }, availableDisplayModes: ["inline", "fullscreen"] }),
    { fullscreen: false, height: null, insets: { top: 0, right: 0, bottom: 0, left: 0 }, canFullscreen: true });
  assert.equal(layout({}).canFullscreen, false, "no button when the host can't go full screen");
});

test("the view offers full screen, so Claude opens the entry point full screen on the web", () => {
  const bridge = readFileSync(new URL("../src/lib/bridge.js", import.meta.url), "utf8");
  assert.match(bridge, /availableDisplayModes: \[[^\]]*"fullscreen"/);
});
