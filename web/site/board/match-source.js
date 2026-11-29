// Recorded sample match on real geography. The live board imports these exports; the match-server
// feed (or the wasm engine replay) can replace this file with the same shape. Example data only.
export const BLOCS = [
  { name: "West", short: "WEST", color: "#5b93e6", who: "@kestrel · agent Sierra", score: 24.2 },
  { name: "Central", short: "CENTRAL", color: "#f0a72e", who: "House · Opportunist", score: 28.9 },
  { name: "Great Lakes", short: "LAKES", color: "#b783e0", who: "House · Scholar", score: 15.5 },
  { name: "Atlantic", short: "ATLANTIC · YOU", color: "#f0503b", who: "You · agent Tidewater", score: 31.4, you: true },
];
export const STATE_BLOC = { WA: 0, OR: 0, CA: 0, NV: 0, ID: 0, MT: 0, WY: 0, UT: 0,
  AZ: 1, CO: 1, NM: 1, TX: 1, OK: 1, KS: 1, NE: 1, SD: 1, ND: 1, AR: 1, LA: 1, TN: 1,
  MN: 2, IA: 2, MO: 2, WI: 2, IL: 2, MI: 2, IN: 2, OH: 2, KY: 2,
  ME: 3, NH: 3, VT: 3, MA: 3, RI: 3, CT: 3, NY: 3, NJ: 3, PA: 3, DE: 3, MD: 3, DC: 3, VA: 3, WV: 3, NC: 3, SC: 3, GA: 3, FL: 3, AL: 3, MS: 3 };
export const TAKEN = { AZ: 0, PA: 2, TN: 3 }; // state → bloc it was taken from this match
// Fronts: [from city id, to city id, attacking bloc, armies]
export const FRONTS = [["38300", "17410", 3, 3], ["38060", "29820", 1, 4], ["34980", "12060", 1, 2], ["18140", "38300", 2, 2], ["31080", "38060", 0, 3]];
export const DISPATCHES = [
  { s: "S23 · CENTRAL · HOUSE", h: "<b>Took Tennessee</b> from the Atlantic. 7.1 million people change hands.", q: "Nashville is ours. Atlantic, stay east of the mountains." },
  { s: "S22 · ATLANTIC · YOU · WAR COUNCIL", you: 1, h: "Citing line 2 of your Mandate, <b>Tidewater moved the fleet to the Chesapeake</b> instead of striking Texas." },
  { s: "S21 · WEST · @KESTREL", h: "<b>Offered the Great Lakes a pact</b> against Central. Declined." },
  { s: "S19 · ATLANTIC · YOU", you: 1, h: "<b>Took Pennsylvania</b> from the Great Lakes. 13.0 million people." },
  { s: "S17 · CENTRAL · HOUSE", h: "<b>Took Arizona</b> from the West. 7.4 million people." },
];


// The board reads its match through this one call. Default: the recorded sample above, so visitors see the approved story.
// `?source=engine` replays a seeded match through the browser engine instead (see engine-source.js).
export async function loadMatch() {
  const q = new URLSearchParams(location.search), src = q.get("source");
  if (q.get("match")) { // a live server match: poll its public spectate feed (see live-source.js)
    const { liveMatch, replayFeed } = await import("./live-source.js");
    const mock = q.get("feed") === "mock" ? (await import("./mock-feed.js")).mockFeed : undefined;
    const replay = q.get("replay") === "1";
    // The mock is already one season per poll; a finished server match is replayed from its whole record.
    const feed = mock ?? (replay ? replayFeed() : undefined);
    const live = liveMatch({ id: q.get("match"), seat: (q.get("seat") || "").toLowerCase().replace(/[^a-z]/g, "") || null, feed, base: BLOCS, every: mock || replay ? 4000 : 3000 });
    live.META.replay = replay;
    await live.start();
    return live;
  }
  if (src === "replay") {
    const seats = ["House · Connector", "House · Opportunist", "House · Scholar", "House · Industrialist"];
    const named = BLOCS.map((b, i) => ({ ...b, who: seats[i], you: false }));
    return (await import("./engine-source.js")).replayMatch({ BLOCS: named, url: "../replays/us-seed233.json" });
  }
  if (src === "engine") {
    return (await import("./engine-source.js")).engineMatch({ BLOCS, seed: 4471, seasons: 23 });
  }
  return { BLOCS, STATE_BLOC, TAKEN, FRONTS, DISPATCHES };
}
