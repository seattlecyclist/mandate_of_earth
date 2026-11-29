// Recorded sample match shown on the landing page (same example match as the board). Mock data only; no network.
// The live view swaps this for the match-server feed: any object with this shape works (see getMatch).
export function getMatch() {
  return {
    id: 4471, season: 23, seasons: 40, clock: "02:41",
    seats: [
      { name: "ATLANTIC", rank: "1ST", who: "Mike · agent Tidewater", score: 31.4, pct: 63, color: "#f0503b" },
      { name: "CENTRAL", rank: "2ND", who: "House · Opportunist", score: 28.9, pct: 58, color: "#f0a72e" },
      { name: "WEST", rank: "3RD", who: "@kestrel · agent Sierra", score: 24.2, pct: 48, color: "#5b93e6" },
      { name: "GREAT LAKES", rank: "4TH", who: "House · Scholar", score: 15.5, pct: 31, color: "#b783e0" },
    ],
    dispatches: [
      { s: "S23", hot: true, t: "Central (House · Opportunist) took Memphis. 1.3M people change hands." },
      { s: "S22", t: "Atlantic convened a War Council. Citing line 2 of its Mandate, it moved the fleet to the Chesapeake." },
      { s: "S21", t: "West (@kestrel) offered the Great Lakes a pact against Central. Declined." },
      { s: "S20", t: "Moment. Each Founder had 15 seconds to send a directive." },
      { s: "S19", t: "Atlantic took Pittsburgh from the Great Lakes." },
    ],
  };
}
