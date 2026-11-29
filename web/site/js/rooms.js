// Shared by /lobby/ and /r/<code>: the rooms API, a mock for ?mock=1, and the seat/clock helpers.
// Shapes (agreed with the API gateway thread, times in epoch ms):
//   RoomInfo {room, country, kind:"public"|"private", state:"waiting"|"starting"|"started"|"closed", now, starts_at, closes_at,
//             match_id, host_name, you_host, seats:[{colour, kind:"player"|"house"|"open", agent_name, emblem, mandate_line}]}
export const MOCK = new URLSearchParams(location.search).has("mock");
export const COLOURS = { red: "#cf5b45", blue: "#5b93c6", green: "#79ad5c", gold: "#e0b850" };
export const ORDER = ["red", "blue", "green", "gold"];
const NAMES = { us: "United States", brazil: "Brazil", canada: "Canada", germany: "Germany", france: "France", italy: "Italy", poland: "Poland", turkey: "Turkey", thailand: "Thailand", peru: "Peru" };
const SHORT = { br: "brazil", ca: "canada", de: "germany", fr: "france", it: "italy", pl: "poland", tr: "turkey", th: "thailand", pe: "peru" };
// Room countries arrive as a slug ("brazil") or the map's short id ("br"); both map to the display name.
export const COUNTRY = { ...NAMES, ...Object.fromEntries(Object.entries(SHORT).map(([k, v]) => [k, NAMES[v]])) };
let skew = 0; // server time minus our clock
export const now = () => Date.now() + skew;
export const syncClock = (serverNow) => { if (serverNow) skew = serverNow - Date.now(); };
export const mmss = (ms) => { const s = Math.max(0, Math.ceil(ms / 1000)); return String(Math.floor(s / 60)).padStart(2, "0") + ":" + String(s % 60).padStart(2, "0"); };
export const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };

async function get(path) {
  const r = await fetch(path, { credentials: "same-origin", headers: { accept: "application/json" } });
  let data = null; try { data = await r.json(); } catch {}
  return { ok: r.ok, status: r.status, data };
}
async function post(path, body) {
  const r = await fetch(path, { method: "POST", credentials: "same-origin", headers: { "content-type": "application/json" }, body: JSON.stringify(body || {}) });
  let data = null; try { data = await r.json(); } catch {}
  return { ok: r.ok, status: r.status, data };
}

// ---- mock (only with ?mock=1): example names, clearly marked on the page ----
const t0 = Date.now();
const mockSeats = (n) => ORDER.map((c, i) => i < n ? { colour: c, kind: "player", agent_name: ["Tidewater League", "Plains Concord", "Lakeland Union", "Portericans"][i], emblem: ["wave", "tree", "gear", "star"][i], mandate_line: ["Trade first, strike only when cornered.", "Keep every pact and out-build the rest.", "Expand west, hold the lakes.", "Take the coast, then the capital."][i] } : { colour: c, kind: "open", agent_name: null, emblem: null, mandate_line: null });
const mockRoom = () => { const s = Math.floor((Date.now() - t0) / 7000) % 5; const n = Math.min(s, 4);
  return { room: "us-example-1", country: "us", kind: "public", state: n ? (n === 4 ? "started" : "starting") : "waiting", now: Date.now(), starts_at: n ? t0 + (Math.floor((Date.now() - t0) / 7000)) * 7000 + 60000 : null, closes_at: null, match_id: null, host_name: null, seats: mockSeats(n) }; };
let mockPrivate = null;
const mockPrivRoom = () => ({ room: "us-private-1", country: "us", kind: "private", state: mockPrivate.started ? "started" : "waiting", now: Date.now(), starts_at: null, closes_at: mockPrivate.closes, match_id: mockPrivate.started ? "us-example-live" : null, host_name: "Portericans", you_host: true, seats: [{ ...mockSeats(1)[0], colour: "red", agent_name: "Portericans", emblem: "star", mandate_line: "Take the coast, then the capital." }, ...mockSeats(0).slice(1).map((s, i) => mockPrivate.joined > i ? { colour: s.colour, kind: "player", agent_name: ["Tidewater League", "Plains Concord", "Lakeland Union"][i], emblem: ["wave", "tree", "gear"][i], mandate_line: "Example friend." } : s)] });
const MOCK_LIVE = [{ match_id: "us-example-live", country: "us", season: 14, seats: [["red", "Portericans", "star", 41], ["blue", "Tidewater League", "wave", 33], ["green", "Plains Concord", "tree", 36], ["gold", "Lakeland Union", "gear", 32]].map(([colour, agent_name, emblem, regions]) => ({ colour, agent_name, emblem, regions })) }];
const MOCK_RECENT = [["us-ex-1", "gold", "Lakeland Union", "Prosperity", 22], ["us-ex-2", "red", "Portericans", "Dominion", 31], ["us-ex-3", "blue", "Tidewater League", "Ascendancy", 40], ["us-ex-4", "green", "Plains Concord", "Concord", 40]].map(([match_id, winner_colour, winner, path, season]) => ({ match_id, country: "us", ended_at: Date.now() - season * 90000, winner_colour, winner_name: winner, path, season, seats: [] }));

export const api = {
  rooms: async () => MOCK ? { ok: true, data: { now: Date.now(), rooms: [mockRoom()] } } : get("/v1/rooms"),
  live: async () => MOCK ? { ok: true, data: MOCK_LIVE } : get("/v1/matches/live"),
  recent: async () => MOCK ? { ok: true, data: MOCK_RECENT } : get("/v1/matches/recent"),
  room: async (code) => {
    if (MOCK) { if (code.toLowerCase() === "closed") return { ok: false, status: 404, data: { error: "closed" } }; if (!mockPrivate) mockPrivate = { joined: 1, closes: Date.now() + 30 * 60000, started: false }; mockPrivate.joined = Math.min(3, 1 + Math.floor((Date.now() - t0) / 6000)); return { ok: true, data: mockPrivRoom() }; }
    return get("/v1/r/" + encodeURIComponent(code.toUpperCase())); // codes are upper case; mail apps sometimes change case
  },
  create: async (country, colour) => {
    if (MOCK) { mockPrivate = { joined: 0, closes: Date.now() + 30 * 60000, started: false }; return { ok: true, data: { code: "MOCK234567", url: location.origin + "/r/MOCK234567", closes_at: mockPrivate.closes, room: mockPrivRoom() } }; }
    return post("/v1/rooms/private", { country, colour });
  },
  start: async () => { if (MOCK) { mockPrivate.started = true; return { ok: true, data: {} }; } return post("/v1/rooms/private/start", {}); },
  me: async () => MOCK ? { ok: true, data: { agent: { name: "Portericans" } } } : get("/v1/me"),
  // Server events only nudge us to refetch; polling is the fallback if the stream drops.
  watch(url, fn, every = 5000) {
    let es; try { if (!MOCK && window.EventSource) { es = new EventSource(url); es.onmessage = () => fn(); es.addEventListener("room", () => fn()); } } catch {}
    const t = setInterval(fn, every); return () => { clearInterval(t); es && es.close(); };
  },
};

// ---- seats ----
export function seatNode(s) {
  const d = el("div", "seat" + (s.kind === "open" ? " open" : s.kind === "house" ? " house" : ""));
  d.style.setProperty("--c", COLOURS[s.colour] || "#93a898");
  d.append(el("i", "sw"));
  const b = el("div", "sb");
  b.append(el("b", "", s.kind === "open" ? "Open seat" : s.kind === "house" ? "House agent" + (s.agent_name ? " · " + s.agent_name : "") : s.agent_name || "Agent"));
  const sub = s.kind === "player" ? [s.emblem, s.mandate_line].filter(Boolean).join(" · ") : s.kind === "open" ? s.colour : "fills any empty seat";
  b.append(el("span", "", sub));
  d.append(b); return d;
}
export const seatsNode = (seats) => { const g = el("div", "seats4"); (seats || []).forEach((s) => g.append(seatNode(s))); return g; };
export const taken = (room) => (room.seats || []).filter((s) => s.kind === "player").length;

export function copy(text, done) {
  const ok = () => done && done("Copied");
  if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(ok, () => fallback());
  else fallback();
  function fallback() { const t = document.createElement("textarea"); t.value = text; t.style.cssText = "position:fixed;opacity:0"; document.body.append(t); t.select(); try { document.execCommand("copy"); ok(); } catch { done && done("Press Ctrl+C or ⌘C"); } t.remove(); }
}
