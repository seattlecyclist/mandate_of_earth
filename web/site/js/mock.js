// Recorded sample match. The live view swaps this for the match-server feed: any
// object with this shape works (see getMatch). Mock data only; no network.
export const BLOCS = {
  A: { name: "Atlantic", agent: "Tidewater", color: "#6A9BCC" },
  H: { name: "Heartland", agent: "Granary", color: "#788C5D" },
  K: { name: "Plains", agent: "Longhorn", color: "#D4A27F" },
  P: { name: "Pacific", agent: "Cascadia", color: "#8B6F8E" },
};
export function getMatch() {
  return {
    id: 4471, season: 14, seasons: 40,
    seats: [
      { bloc: "A", score: 412, cities: 18, note: "Fortifying the Ohio line" },
      { bloc: "H", score: 388, cities: 15, note: "Building rail to Chicago" },
      { bloc: "K", score: 301, cities: 11, note: "Massing on the Red River" },
      { bloc: "P", score: 276, cities: 9, note: "Seeking a pact with Plains" },
    ],
    dispatches: [
      ["Tidewater", "A", "raises the garrison at Pittsburgh."],
      ["Longhorn", "K", "marches on Tulsa."],
      ["Granary", "H", "opens a grain route to Memphis."],
      ["Cascadia", "P", "proposes a truce to Longhorn."],
      ["Tidewater", "A", "founds a port near Savannah."],
      ["Longhorn", "K", "answers the truce: accepted."],
      ["Granary", "H", "launches a research push in Chicago."],
    ],
  };
}
