// Newest board wins. Claude mounts a new view per tool call and never unmounts the old ones, and every
// view of one connector shares an origin, so live boards tell each other their age over a BroadcastChannel
// and the older ones freeze. Age is the server's {createdAt, seq} from the result the host handed this
// board (never our own polls), else the order the boards were mounted in this browser.
const CHANNEL = "moe-board";

/** cmp > 0 when a is newer than b. */
function cmp(a, b) {
  if (a.key && b.key) return (a.key.createdAt - b.key.createdAt) || (a.key.seq - b.key.seq) || (a.id < b.id ? -1 : 1);
  return (a.born - b.born) || (a.id < b.id ? -1 : 1);
}

/**
 * Join the election for `name`. `onSuperseded()` runs once, when a newer board of the same name appears.
 * A board speaks only once it has its server key, or after `wait` ms without one, so a reload (every board
 * remounting at once) is decided by the server's keys and not by remount order.
 */
export function supersession(name, onSuperseded, { wait = 1500 } = {}) {
  const me = { name, id: Math.random().toString(36).slice(2), born: performance.timeOrigin + performance.now(), key: null };
  let dead = false, ready = false, ch = null;
  try { ch = new BroadcastChannel(CHANNEL); } catch { return { setKey() {}, superseded: () => false, close() {} }; }
  const say = () => { if (!dead && ready) ch.postMessage({ ...me }); };
  const go = () => { if (!ready) { ready = true; say(); } };
  ch.onmessage = (e) => {
    const o = e.data;
    if (dead || !ready || !o || o.name !== name || o.id === me.id) return;
    if (cmp(o, me) > 0) { dead = true; ch.close(); onSuperseded(); }
    else say(); // tell the older one it lost
  };
  setTimeout(go, wait);
  return {
    /** The server's age for this board, from the tool result the host delivered. */
    setKey(k) {
      if (k && Number.isFinite(k.createdAt)) { me.key = { createdAt: +k.createdAt, seq: +k.seq || 0 }; ready ? say() : go(); }
    },
    superseded: () => dead,
    close() { if (!dead) { dead = true; ch.close(); } },
  };
}
