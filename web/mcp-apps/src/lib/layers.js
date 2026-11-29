// Drawing hooks over the board (board.js addLayer). Kept apart from board.js so it runs, and is tested, without
// a canvas. A layer is fn(ctx, now, {matrix, pixelRatio, width, height}) and returns truthy while it's busy
// (animating); the board keeps its animation loop running while any layer is busy.

/** A stack of layers. `request()` asks the owner for a new frame (on add and remove). */
export function layerStack(request = () => {}, onError = (e) => queueMicrotask(() => { throw e; })) {
  const fns = new Set();
  return {
    /** Add a layer; returns a function that removes it. */
    add(fn) {
      fns.add(fn); request();
      return () => { if (fns.delete(fn)) request(); };
    },
    /** Run every layer for one frame, each in its own save/restore. True when any layer is busy. A layer that throws is dropped. */
    draw(ctx, now, info) {
      let busy = false;
      for (const fn of [...fns]) {
        ctx.save?.();
        try { if (fn(ctx, now, info)) busy = true; } catch (e) { fns.delete(fn); onError(e); }
        ctx.restore?.();
      }
      return busy;
    },
    get size() { return fns.size; },
  };
}
