// The countries a match can be played on, by the slug that starts their match and room ids ("germany-…").
export const COUNTRY = {
  us: "United States", brazil: "Brazil", canada: "Canada", germany: "Germany", france: "France",
  italy: "Italy", poland: "Poland", turkey: "Turkey", thailand: "Thailand", peru: "Peru",
};
const cap = (s) => String(s || "").replace(/^./, (c) => c.toUpperCase());
/** "Germany" for "germany", a match id ("germany-7f3a") or a room id; a capitalised slug for one we don't know. */
export const countryName = (id) => { const s = String(id || "").toLowerCase(); return COUNTRY[s] || COUNTRY[s.split("-")[0]] || cap(s.split("-")[0]); };
/** The slug a match or room id starts with, or null when it names no known country. */
export const countryOf = (id) => { const s = String(id || "").toLowerCase().split("-")[0]; return s in COUNTRY ? s : null; };
/** A region id as the board names it: everything after the map's short prefix, upper case ("de-ni-bremen" → "NI-BREMEN"). */
export const abbr = (id) => String(id).replace(/^[a-z]+-/, "").toUpperCase();
