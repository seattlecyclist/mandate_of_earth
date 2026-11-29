// Which country's board data a match uses. The countries thread ships data/<slug>/ for each playable country.
export const COUNTRIES = {
  us: "United States", brazil: "Brazil", canada: "Canada", germany: "Germany", france: "France",
  italy: "Italy", poland: "Poland", turkey: "Turkey", thailand: "Thailand", peru: "Peru",
};
const ALIAS = { br: "brazil", ca: "canada", de: "germany", fr: "france", it: "italy", pl: "poland", tr: "turkey", th: "thailand", pe: "peru" };
export const slugOf = (s) => { s = String(s || "").toLowerCase(); return COUNTRIES[s] ? s : ALIAS[s] || null; };
// Spectate state carries `country`; until it arrives, `?country=` or the match-id prefix ("brazil-12-4"), else the US.
export function guessCountry() {
  const q = new URLSearchParams(location.search);
  return slugOf(q.get("country")) || slugOf((q.get("match") || "").split("-")[0]) || "us";
}
export const countryName = (slug) => (COUNTRIES[slug] ?? slug).toUpperCase();
