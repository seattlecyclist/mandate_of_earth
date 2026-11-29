// Stand-in for the server's spectate feed: replays board/mock/spectate-us.json, a real match on the US map recorded
// poll by poll from the match server (`cargo run -p mandate-match-server --example spectate_dump -- 6`).
// Try it at /board/?match=demo&feed=mock . Not used in production.
let data = null;
export async function mockFeed(id, cursor) {
  data ??= await fetch(new URL("./mock/spectate-us.json", import.meta.url)).then((r) => r.json());
  const k = Math.min(Math.max(0, Number(cursor) || 0), data.polls.length - 1);
  const p = data.polls[k], { o, ...rest } = p.state;
  const owners = data.regions.map((r, i) => [r, o[i] >= 0 ? rest.seats[o[i]][0] : null]);
  return { state: { ...rest, owners }, events: Number(cursor) >= data.polls.length ? [] : p.events, cursor: k + 1 };
}
