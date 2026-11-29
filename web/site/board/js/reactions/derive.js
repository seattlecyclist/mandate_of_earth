// Map Reactions · derive: turns one spectate poll into the reactions the map plays.
// Pure over the feed's own shape: deriveReactions(prevState, nextState, events) with
//   state  { season, seats: [[seat, kind, civ?]], owners: [[region, seat|null]], ended, winner, path, blocs: [PublicBloc] }
//   events serde enum JSON: { SeasonStarted: [id, s] } | { Happened: [id, s, { type, ... }] } | { Statement: [id, seat, text] } | ...
// Returns normalized reactions, biggest first: { kind, season, w (weight), seat?, other?, region?, ... }. Seats are the
// feed's seat ids ("red"), regions its territory ids ("us-tx-houston"). Statement text stays untrusted: draw it as text only.

const PEACE = new Set(["peace", "peace_treaty", "ceasefire", "border_truce"]);
const variant = (e) => (e && typeof e === "object" ? [Object.keys(e)[0], e[Object.keys(e)[0]]] : [String(e), null]);
const ownersOf = (st) => new Map((st?.owners ?? []).map(([t, s]) => [t, s ?? null]));
const blocsOf = (st) => new Map((st?.blocs ?? []).map((b) => [b.seat, b]));
export const PATHS = ["dominion", "ascendancy", "renown", "prosperity", "concord"];
// How close a seat is to winning: its best path and progress (0 to 1). Prosperity and Ascendancy count in whole steps.
export function closest(b, need = 3) {
  if (!b) return null;
  const p = (b.progress ?? []).map((v) => (Number(v) || 0) / 1000);
  let best = 0; p.forEach((v, i) => { if (v > p[best]) best = i; });
  return { path: PATHS[best], value: p[best] ?? 0 };
}
const leader = (st) => (st?.blocs ?? []).find((b) => b.place === 1)?.seat ?? null;

export const WEIGHT = { victory: 100, eliminated: 90, capital: 80, threat: 75, war: 70, overtaken: 60, peace: 55, capture: 50, season: 48,
  stage: 45, prosperity: 40, renown: 35, offer: 28, shock: 26, statement: 20, moment: 15 };

export function deriveReactions(prev, next, events = []) {
  if (!next) return [];
  const out = [], season = Number(next.season) || 0;
  const add = (r) => out.push({ season, ...r, w: (WEIGHT[r.kind] ?? 0) + (r.boost ?? 0) });
  const happened = [];
  for (const ev of events) {
    const [k, v] = variant(ev);
    if (k === "Happened" && v && v[2]) happened.push({ ...v[2], season: Number(v[1]) || season });
    else if (k === "Statement" && v) add({ kind: "statement", seat: v[1], text: String(v[2] ?? "") });
    else if (k === "MomentOpened" && v && v.kind === "Propose") add({ kind: "moment", seat: v.seat, secs: Number(v.deadline_secs) || 30 });
  }
  // The first poll only sets the board.
  if (!prev) return out.filter((r) => r.kind === "moment").sort(byWeight);

  // Wars, offers and answers, broken pacts and hazards, straight from the feed.
  const answers = new Map(happened.filter((h) => h.type === "answer").map((h) => [h.id, h]));
  const offered = new Set();
  for (const h of happened) {
    if (h.type === "war") add({ kind: "war", seat: h.by, other: h.on });
    else if (h.type === "offer") {
      offered.add(h.id);
      const a = answers.get(h.id);
      if (a && a.accepted && PEACE.has(h.kind)) add({ kind: "peace", seat: h.from, other: h.to, offer: h.kind });
      else add({ kind: "offer", seat: h.from, other: h.to, offer: h.kind, accepted: a ? !!a.accepted : null });
    } else if (h.type === "answer" && !offered.has(h.id)) {
      if (h.accepted && PEACE.has(h.kind)) add({ kind: "peace", seat: h.from, other: h.to, offer: h.kind });
      else add({ kind: "offer", seat: h.from, other: h.to, offer: h.kind, accepted: !!h.accepted, late: true });
    } else if (h.type === "shock") add({ kind: "shock", region: h.territory, hazard: h.hazard, avoided: (Number(h.avoided_permille) || 0) / 1000 });
    else if (h.type === "pact_broken") add({ kind: "war", seat: h.by, other: h.with, broke: h.kind });
  }

  // Land that changed hands: by an attack (strike arrow from where it came), by treaty, or unheld land claimed.
  const po = ownersOf(prev), no = ownersOf(next), changed = [];
  for (const [t, s] of no) {
    const was = po.has(t) ? po.get(t) : null;
    if (s === was || s == null) continue;
    const hit = happened.find((h) => h.type === "assault" && h.won && h.to === t && h.by === s);
    const ceded = happened.some((h) => h.type === "ceded" && h.territory === t);
    changed.push({ region: t, seat: s, other: was, via: hit ? hit.from : null, ceded });
  }
  for (const c of changed) add({ kind: "capture", ...c });
  if (changed.length > 1) add({ kind: "season", changed, boost: Math.min(10, changed.length) });

  // Standings: capitals, eliminations, the lead, research, renown, prosperity, the end.
  const pb = blocsOf(prev), nb = blocsOf(next);
  for (const [seat, b] of nb) {
    const a = pb.get(seat); if (!a) continue;
    const capHeld = no.get(a.capital);
    if (a.capital && capHeld && capHeld !== seat && po.get(a.capital) === seat) add({ kind: "capital", seat: capHeld, other: seat, region: a.capital, moved: b.capital !== a.capital ? b.capital : null });
    if (a.alive && !b.alive) add({ kind: "eliminated", seat, by: changed.find((c) => c.other === seat)?.seat ?? null, last: changed.filter((c) => c.other === seat).map((c) => c.region).pop() ?? a.capital });
    if ((b.stages ?? 0) > (a.stages ?? 0)) add({ kind: "stage", seat, stage: b.stages, of: 5 });
    const r0 = a.progress?.[2] ?? 0, r1 = b.progress?.[2] ?? 0;
    const mark = [500, 750, 900].find((m) => r0 < m && r1 >= m);
    if (mark) add({ kind: "renown", seat, permille: r1 });
    // A rival close to winning is the match's real drama: alarm at 80% and 90% of any path (and one step from
    // Ascendancy or Prosperity), once each.
    const c0 = closest(a), c1 = closest(b);
    const stepAway = (b.stages ?? 0) === 4 && (a.stages ?? 0) < 4 ? "ascendancy" : null;
    const near = [0.8, 0.9].find((m) => c0 && c1 && c0.value < m && c1.value >= m);
    if (b.alive && !next.ended && (near || stepAway)) add({ kind: "threat", seat, path: stepAway ?? c1.path, value: stepAway ? 0.8 : c1.value, boost: near === 0.9 ? 5 : 0 });
    if ((b.prosperity_streak ?? 0) > (a.prosperity_streak ?? 0)) {
      const p = b.progress?.[3] ?? 0, need = p > 0 ? Math.max(b.prosperity_streak, Math.round((b.prosperity_streak * 1000) / p)) : 3;
      add({ kind: "prosperity", seat, streak: b.prosperity_streak, need });
    }
  }
  const l0 = leader(prev), l1 = leader(next);
  if (l0 && l1 && l0 !== l1 && !next.ended && season >= 5) add({ kind: "overtaken", seat: l1, other: l0, scores: [nb.get(l1)?.score ?? 0, nb.get(l0)?.score ?? 0] });
  if (next.ended && !prev.ended && next.winner) add({ kind: "victory", seat: next.winner, path: next.path ?? "score" });
  return out.sort(byWeight);
}
const byWeight = (a, b) => b.w - a.w;
