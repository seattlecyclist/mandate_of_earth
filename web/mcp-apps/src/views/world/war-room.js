// The War Room part of the world view: what open_war_room adds to get_world's payload (your standing and
// the next rooms), and the layout for Claude's entry point, which opens the view full screen with {} args.
// Pure functions, so test/war-room.test.mjs runs them without a DOM.

/** Most rooms shown. The gateway sends at most six. */
export const MAX_ROOMS = 6;

/**
 * Your standing on Earth: { state, civ, rank, of, score_permille, countries }.
 * state is "ranked" (on the dominance board), "unranked" (a civilization with no influence this era),
 * "no-civ" (signed in, no civilization yet), "signed-out", or null when the payload says nothing about you
 * (a get_world result with no civilization).
 */
export function standing(w) {
  if (!w) return null;
  const dom = Array.isArray(w.dominance) ? w.dominance : [];
  const civ = w.standing?.civ || w.you || null;
  if (civ) {
    const row = dom.find((d) => d.civ === civ);
    const s = w.standing || row || {};
    const rank = s.rank ?? row?.rank ?? null;
    return { state: rank ? "ranked" : "unranked", civ, rank, of: dom.length, score_permille: s.score_permille ?? 0, countries: s.countries ?? 0 };
  }
  if (w.war_room) return { state: w.war_room.signed_in ? "no-civ" : "signed-out", civ: null };
  return null;
}

/** The next rooms with their country's display name, soonest first (the chosen country's first, as sent). */
export function rooms(w) {
  if (!Array.isArray(w?.rooms)) return null;
  const names = Object.fromEntries((w.countries || []).map((c) => [c.id, c.name]));
  return w.rooms.slice(0, MAX_ROOMS).map((r) => ({
    match_id: String(r.match_id ?? ""),
    country: String(r.country ?? ""),
    name: names[r.country] || String(r.country ?? "").toUpperCase(),
    starts_at: Number(r.starts_at) || 0,
    seats: Number(r.seats) || 4,
    players: Math.max(0, Number(r.players) || 0),
  }));
}

/** "starts in 4m", "starts in 1h 5m", or "starting" once the time has passed. */
export function startsIn(at, now = Date.now() / 1000) {
  const s = Math.round(at - now);
  if (s <= 0) return "starting";
  if (s < 60) return `starts in ${s}s`;
  const d = Math.floor(s / 86400), h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  if (d) return `starts in ${d}d ${h % 24}h`;
  return h ? `starts in ${h}h ${m}m` : `starts in ${m}m`;
}

/** What Join sends as the user's message (ui/message): short, plain, under Claude's 8,000 characters. */
export function joinText(room) {
  return `Join the next ${room.name} room (match ${room.match_id}) for me with my charter. If I don't have a civilization or a charter yet, help me make them first, and show me the charter before you join.`;
}
export const FOUND_TEXT = "Help me found my Mandate of Earth civilization: ask me what to call it, then pick a colour and an emblem with me and create it.";
export const ROOMS_TEXT = "Show me the next Mandate of Earth rooms and help me pick one to join.";

/**
 * Layout from the host context: { fullscreen, height, insets, canFullscreen }.
 * Full screen fills containerDimensions.height (or the frame) and puts the War Room beside the map on wide
 * screens; inline grows with its content (auto-height, no nested scroll).
 */
export function layout(ctx = {}) {
  const fullscreen = ctx.displayMode === "fullscreen";
  const d = ctx.containerDimensions || {};
  const height = fullscreen && Number(d.height) > 0 ? Number(d.height) : null;
  const i = ctx.safeAreaInsets || {};
  const px = (v) => Math.max(0, Number(v) || 0);
  const insets = { top: px(i.top), right: px(i.right), bottom: px(i.bottom), left: px(i.left) };
  const modes = ctx.availableDisplayModes || [];
  return { fullscreen, height, insets, canFullscreen: !fullscreen && modes.includes("fullscreen") };
}
