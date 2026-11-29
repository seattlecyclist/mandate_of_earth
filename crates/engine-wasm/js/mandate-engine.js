// Mandate of Earth engine in JavaScript. An ES module for browsers and Node 18+, no build step.
//
//   import { MandateEngine } from "./mandate-engine.js";
//   const eng = await MandateEngine.load("mandate_engine.wasm");   // URL, or bytes (ArrayBuffer/Uint8Array)
//   eng.loadMap(mapData);                       // MapData JSON from the adapter
//   eng.newMatch({ seed: 42, blocs: 4 });
//   eng.setPolicy(0, { weights: { invest: 0.6, found: 0.4 } });
//   const { events, snapshot } = eng.step();    // snapshot.hash is the state hash
//   eng.replay(log);                            // verify a MatchLog; throws on divergence
//
// Every method returns parsed JSON or throws Error with the engine's message. Hashes are
// 16-digit hex strings. Pass maps and logs as objects or as JSON text (text is passed through
// untouched, which keeps big 64-bit numbers exact).

const enc = new TextEncoder();
const dec = new TextDecoder();

export class MandateEngine {
  constructor(instance) {
    this.x = instance.exports;
  }

  static async load(source) {
    let bytes = source;
    if (typeof source === "string" || source instanceof URL) {
      if (typeof process !== "undefined" && process.versions?.node && !/^https?:/.test(String(source))) {
        bytes = await (await import("node:fs/promises")).readFile(source);
      } else {
        const res = await fetch(source);
        if (!res.ok) throw new Error(`could not fetch ${source}: ${res.status}`);
        bytes = await res.arrayBuffer();
      }
    }
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new MandateEngine(instance);
  }

  call(op, arg = "") {
    const x = this.x;
    const o = enc.encode(op);
    const a = enc.encode(typeof arg === "string" ? arg : JSON.stringify(arg));
    const ptr = x.moe_input(o.length + a.length);
    const mem = new Uint8Array(x.memory.buffer, ptr, o.length + a.length);
    mem.set(o, 0);
    mem.set(a, o.length);
    const len = x.moe_call(o.length);
    const out = new Uint8Array(x.memory.buffer, x.moe_output(), len);
    const reply = JSON.parse(dec.decode(out));
    if (reply.error !== undefined) throw new Error(reply.error);
    return reply.ok;
  }

  version() { return this.call("version"); }
  loadMap(mapData) { return this.call("load_map", mapData); }
  newMatch({ seed, blocs }) { return this.call("new_match", { seed, blocs }); } // seed: integer up to 2^53
  setPolicy(bloc, policy) { return this.call("set_policy", { bloc, policy }); }
  apply(bloc, input) { return this.call("apply", { bloc, input }); }
  offer(from, to, offer) { return this.call("offer", { from, to, offer }); }
  step() { return this.call("step"); }
  runToEnd() { return this.call("run_to_end"); }
  snapshot() { return this.call("snapshot"); }
  log() { return this.call("log"); }
  replay(log) { return this.call("replay", log); }
  personaMoment(bloc, persona, phase = "") { return this.call("persona_moment", { bloc, persona, phase }); } // scripted house persona plays the bloc
}
