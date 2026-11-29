// Map Reactions · geo adapter for the EarthCiv board (and the in-Claude live view, which uses the same world.json).
// Everything is in world units; seats are the feed's seat ids ("red"), regions its territory ids ("us-tx-houston").
//   geoFromBoard({ world, grid, regions, seatOfCell, seatInfo }) → geo
//     world      world.json (states[k].abbr like "TX-HOUSTON", owner[cell] = state index)
//     grid       prepareWorld(...).grid (cx, cy, corners, neighbour, size, R)
//     regions    regions.json rows [{ id, name, population }]
//     seatOfCell (cell) → seat id shown there now, or null (the host's displayed ownership, holds included)
//     seatInfo   (seat) → { name, color } for the seat
//   geo.invalidate() after the host's displayed ownership changes.

const keyOf = (id) => String(id).replace(/^[a-z]+-/, "").toUpperCase(); // "us-tx-houston" -> "TX-HOUSTON"

export function geoFromBoard({ world, grid, regions = [], seatOfCell, seatInfo }) {
  const n = grid.size, info = new Map(regions.map((r) => [r.id, r]));
  const cellsByKey = new Map();
  for (let i = 0; i < n; i++) { const o = world.owner[i]; if (o < 0) continue; const k = world.states[o].abbr; (cellsByKey.get(k) ?? cellsByKey.set(k, []).get(k)).push(i); }
  const idByKey = new Map(regions.map((r) => [keyOf(r.id), r.id]));
  const cells = (id) => cellsByKey.get(keyOf(id)) ?? cellsByKey.get(keyOf(id).split("-")[0]) ?? [];
  const centres = new Map(), paths = new Map();
  const hexPath = (p, i, k = 1) => { const x = grid.cx(i), y = grid.cy(i); p.moveTo(x + grid.corners[0][0] * k, y + grid.corners[0][1] * k); for (let d = 1; d < 6; d++) p.lineTo(x + grid.corners[d][0] * k, y + grid.corners[d][1] * k); p.closePath(); };
  let seatCells = null, seatPaths = new Map(), seatInsets = new Map(), borders = new Map();
  function seats() {
    if (seatCells) return seatCells;
    seatCells = new Map();
    for (let i = 0; i < n; i++) { const s = seatOfCell(i); if (s != null) (seatCells.get(s) ?? seatCells.set(s, []).get(s)).push(i); }
    return seatCells;
  }
  const geo = {
    R: grid.R,
    bounds: [0, 0, world.width, world.height],
    invalidate() { seatCells = null; seatPaths = new Map(); seatInsets = new Map(); borders = new Map(); },
    cells,
    hex: hexPath,
    cellX: (i) => grid.cx(i), cellY: (i) => grid.cy(i),
    regionPath(id) { if (!paths.has(id)) { const p = new Path2D(); cells(id).forEach((i) => hexPath(p, i)); paths.set(id, p); } return paths.get(id); },
    centroid(id) {
      if (!centres.has(id)) { const cs = cells(id); let x = 0, y = 0; cs.forEach((i) => { x += grid.cx(i); y += grid.cy(i); }); centres.set(id, cs.length ? [x / cs.length, y / cs.length] : [world.width / 2, world.height / 2]); }
      return centres.get(id);
    },
    regionName: (id) => info.get(id)?.name ?? keyOf(id),
    population: (id) => info.get(id)?.population ?? 0,
    seatName: (s) => seatInfo(s)?.name ?? String(s),
    color: (s) => seatInfo(s)?.color ?? "#d9b25e",
    regionsOf(s) { const out = new Set(); for (const i of seats().get(s) ?? []) { const o = world.owner[i]; if (o >= 0) out.add(idByKey.get(world.states[o].abbr) ?? world.states[o].abbr); } return [...out]; },
    seatPath(s) { if (!seatPaths.has(s)) { const p = new Path2D(); (seats().get(s) ?? []).forEach((i) => hexPath(p, i)); seatPaths.set(s, p); } return seatPaths.get(s); },
    seatInset(s) {
      if (!seatInsets.has(s)) {
        const p = new Path2D();
        for (const i of seats().get(s) ?? []) { const cx = grid.cx(i), cy = grid.cy(i);
          for (let d = 0; d < 6; d++) { const j = grid.neighbour(i, d); if (j >= 0 && seatOfCell(j) === s) continue; if (j < 0 || world.owner[j] < 0) continue;
            const [ax, ay] = grid.corners[d], [bx, by] = grid.corners[(d + 1) % 6]; p.moveTo(cx + ax * 0.8, cy + ay * 0.8); p.lineTo(cx + bx * 0.8, cy + by * 0.8); } }
        seatInsets.set(s, p);
      }
      return seatInsets.get(s);
    },
    // Shared border between two seats as [x0, y0, x1, y1] segments (empty when they don't touch).
    border(a, b) {
      const k = a + "|" + b; if (borders.has(k)) return borders.get(k);
      const out = [];
      for (const i of seats().get(a) ?? []) { const cx = grid.cx(i), cy = grid.cy(i);
        for (let d = 0; d < 6; d++) { const j = grid.neighbour(i, d); if (j < 0 || seatOfCell(j) !== b) continue;
          const [ax, ay] = grid.corners[d], [bx, by] = grid.corners[(d + 1) % 6]; out.push([cx + ax, cy + ay, cx + bx, cy + by]); } }
      borders.set(k, out); return out;
    },
    // The seat's biggest regions by population, for particles and research networks.
    biggest(s, k) { return geo.regionsOf(s).sort((x, y) => geo.population(y) - geo.population(x)).slice(0, k); },
  };
  return geo;
}
