// Replay frames: who holds each region, season by season, from what get_replay's structuredContent carries.
const abbr = (id) => id.replace(/^us-/, "").toUpperCase();

/**
 * One frame per season: who holds each state. From the server's season_changes (the start, then only the
 * regions that changed hands), else its full `seasons` list, else nobody when it sent neither.
 */
export function framesOf(rec, sc) {
  const owners = (o) => Object.fromEntries(Object.entries(o || {}).map(([k, v]) => [abbr(k), v]));
  const ch = sc?.season_changes, seasons = Array.isArray(sc) ? sc : sc?.seasons;
  if (ch?.start) {
    // The compact form leaves out seasons where nothing changed hands, trailing ones too: the record says
    // how many seasons were played.
    const frames = [], last = Math.max(ch.start.season || 1, rec?.engine?.hashes?.length || 0, ...(ch.changes || []).map((c) => c.season || 0));
    const by = new Map((ch.changes || []).map((c) => [c.season, c]));
    let cur = owners(ch.start.owners);
    for (let s = 1; s <= last; s++) {
      const c = s > (ch.start.season || 1) ? by.get(s) : null;
      if (c) { cur = { ...cur, ...owners(c.owners) }; for (const r of c.lost || []) delete cur[abbr(r)]; }
      frames.push({ owners: cur });
    }
    return frames;
  }
  if (seasons?.length) return seasons.map((s) => ({ owners: owners(s.owners) }));
  return rec.engine.hashes.map(() => ({ owners: {} }));
}
