// Stand-in for the server's spectate feed: replays board/mock/spectate-us.json one season per poll, in the feed's own shape.
// Try it at /board/?match=demo&feed=mock . Not used in production.
let data = null, started = 0;
export async function mockFeed(id, cursor) {
  data ??= await fetch(new URL("./mock/spectate-us.json", import.meta.url)).then((r) => r.json());
  const f = Math.min(Math.max(1, Number(cursor) || 1), data.frames.length - 1);
  const civs = ["Portericans", "Tidewater League", "Plains Concord", "Lakeland Union"], seats = data.seats.map(([c, k], i) => [c, k, civs[i]]);
  const seat = (i) => (i >= 0 ? data.seats[i][0] : null);
  const owners = data.regions.map((r, k) => [r, seat(data.frames[f][k])]);
  const events = [{ SeasonStarted: [id, f] }];
  if (cursor > 0) data.regions.forEach((r, k) => { if (data.frames[f][k] !== data.frames[f - 1][k]) events.push({ TerritoryChanged: [id, r, seat(data.frames[f][k])] }); });
  const ended = f >= data.frames.length - 1 && data.over;
  if (ended) events.push({ MatchEnded: id });
  return { state: { id, season: f, seasons: 40, seats, owners, ended, winner: ended ? seat(data.outcome.winner) : null, path: ended ? data.outcome.path : null }, events, cursor: f + 1 };
}
