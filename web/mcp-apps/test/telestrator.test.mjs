import { test } from "node:test";
import assert from "node:assert/strict";
import { connect, PROTOCOL } from "../src/lib/bridge.js";
import { telestrator, TOOLS, REPLACED } from "../src/lib/telestrator.js";
import { layerStack } from "../src/lib/layers.js";

const REGIONS = [["OH-CLEVELAND", "Cleveland, OH"], ["OH-COLUMBUS", "Columbus, OH"], ["IN-INDIANAPOLIS", "Indianapolis, IN"], ["IL-CHICAGO", "Chicago, IL"], ["CT", "Connecticut"]].map(([abbr, name]) => ({ id: "us-" + abbr.toLowerCase(), abbr, name }));
/** An overlay that records what it was asked to draw. */
function fakeDraw() {
  const did = [];
  let n = { focused: 0, arrows: 0, pins: 0 };
  return { did, focus: (l) => { did.push(["focus", l]); n.focused = l.length; }, arrow: (...a) => { did.push(["arrow", ...a]); n.arrows++; }, pin: (...a) => { did.push(["pin", ...a]); n.pins++; },
    clear: () => { const was = n; n = { focused: 0, arrows: 0, pins: 0 }; did.push(["clear"]); return was; } };
}
const textOf = (r) => r.content.map((c) => c.text).join(" ");

/** A fake window pair, as in bridge.test.mjs: the view posts to `parent`, the test answers as the host. */
function fakeWindow(host) {
  const listeners = [];
  const win = { document: { documentElement: { getBoundingClientRect: () => ({ height: 300 }) } }, innerWidth: 600, addEventListener: (_, f) => listeners.push(f) };
  win.parent = { postMessage: (m) => queueMicrotask(() => host(m)) };
  win.deliver = (m) => listeners.forEach((f) => f({ source: win.parent, data: { jsonrpc: "2.0", ...m } }));
  return win;
}
async function hostWith(tools) {
  const sent = [];
  const win = fakeWindow((m) => {
    sent.push(m);
    if (m.method === "ui/initialize") win.deliver({ id: m.id, result: { protocolVersion: PROTOCOL, hostContext: {} } });
    if (m.method === "tools/call") win.deliver({ id: m.id, result: { content: [] } }); // view_log
  });
  const app = await connect({ name: "t", version: "1" }, { tools }, win);
  const ask = (id, method, params) => new Promise((ok) => {
    const at = sent.length;
    win.deliver({ id, method, params });
    const wait = () => { const r = sent.slice(at).find((m) => m.id === id && !m.method); r ? ok(r) : setTimeout(wait, 1); };
    wait();
  });
  return { app, sent, ask };
}

test("tool definitions: object schemas, unique valid names, titles, short complete first lines, at most 64", () => {
  assert.ok(TOOLS.length >= 1 && TOOLS.length <= 64);
  assert.equal(new Set(TOOLS.map((t) => t.name)).size, TOOLS.length);
  for (const t of TOOLS) {
    assert.match(t.name, /^[A-Za-z0-9_.-]{1,128}$/);
    assert.ok(t.title, t.name);
    assert.equal(t.inputSchema.type, "object", t.name);
    const first = t.description.split("\n")[0];
    assert.ok(first.length <= 200 && first.endsWith("."), `${t.name}: ${first}`);
  }
  assert.ok(JSON.stringify(TOOLS).length < 1024 * 1024);
  assert.deepEqual(TOOLS.map((t) => t.name), ["focus_regions", "draw_arrow", "pin_note", "show_season", "clear_board"]);
});

test("the bridge declares app tools and answers tools/list and tools/call; unknown requests get an error", async () => {
  const draw = fakeDraw();
  const { sent, ask, app } = await hostWith(telestrator({ draw, regions: REGIONS, season: (n) => `Showing season ${n}.` }));
  assert.deepEqual(sent[0].params.appCapabilities.tools, { listChanged: true });
  const list = await ask("h1", "tools/list", {});
  assert.deepEqual(list.result.tools.map((t) => t.name), TOOLS.map((t) => t.name));
  const call = await ask("h2", "tools/call", { name: "focus_regions", arguments: { regions: ["us-oh", "IN"] } });
  assert.equal(textOf(call.result), "Zoomed to Ohio, Indiana.");
  assert.deepEqual(draw.did, [["focus", ["OH-CLEVELAND", "OH-COLUMBUS", "IN-INDIANAPOLIS"]]], "a state stands for all its regions");
  const bad = await ask("h3", "resources/list", {});
  assert.equal(bad.error.code, -32601);
  app.toolsChanged();
  await new Promise((r) => setTimeout(r, 1));
  assert.equal(sent.at(-1).method, "notifications/tools/list_changed");
});

test("a view without tools declares none and still answers unknown requests with an error", async () => {
  const { sent, ask } = await hostWith(undefined);
  assert.equal(sent[0].params.appCapabilities.tools, undefined);
  assert.equal((await ask("h1", "tools/list", {})).error.code, -32601);
});

test("calls validate their input and say what changed", async () => {
  const draw = fakeDraw();
  const t = telestrator({ draw, regions: REGIONS, season: (n) => `Showing season ${n}.` });
  assert.equal(textOf(await t.call("draw_arrow", { from: "us-il", to: "Ohio" })), "Drew an arrow Illinois → Ohio.");
  assert.equal(textOf(await t.call("draw_arrow", { from: "IL", to: "us-oh", seat: "red", label: "Push" })), 'Drew an arrow Illinois → Ohio in red, labelled "Push".');
  assert.equal(textOf(await t.call("pin_note", { region: "us-oh", note: "Blue's capital" })), `Pinned a note on Ohio: "Blue's capital"`);
  assert.equal(textOf(await t.call("show_season", { season: 20 })), "Showing season 20.");
  assert.deepEqual(draw.did.slice(0, 3).map((d) => d.slice(0, 3)), [["arrow", "IL-CHICAGO", "OH-CLEVELAND"], ["arrow", "IL-CHICAGO", "OH-CLEVELAND"], ["pin", "OH-CLEVELAND", "Blue's capital"]], "a state's arrow and note go on its first region");
  assert.equal(textOf(await t.call("draw_arrow", { from: "us-il-chicago", to: "Columbus, OH" })), "Drew an arrow Chicago, IL → Columbus, OH.");
  assert.equal(textOf(await t.call("focus_regions", { regions: ["us-ct", "OH-COLUMBUS"] })), "Zoomed to Connecticut, Columbus, OH.");
  const before = draw.did.length;
  for (const [name, args, want] of [
    ["focus_regions", { regions: ["us-oh", "atlantis"] }, /"atlantis" is not a region.*us-oh-columbus/],
    ["focus_regions", {}, /list of 1 to 12/],
    ["draw_arrow", { from: "us-oh", to: "us-oh" }, /same region/],
    ["draw_arrow", { from: "us-il", to: "us-oh", seat: "purple" }, /seat must be one of red, blue, green, gold/],
    ["pin_note", { region: "us-oh", note: "" }, /1 to 140 characters/],
    ["pin_note", { region: "us-oh", note: "x".repeat(141) }, /1 to 140 characters/],
    ["show_season", { season: 0 }, /whole number from 1 to 40/],
    ["show_season", { season: "20" }, /whole number from 1 to 40/],
  ]) {
    const r = await t.call(name, args);
    assert.match(textOf(r), /^Nothing changed/, name);
    assert.match(textOf(r), want, name);
    assert.ok(!r.isError, "recoverable input mistakes are normal results, so Claude reads the fix");
  }
  assert.equal(draw.did.length, before, "bad input draws nothing");
  const unknown = await t.call("move_army", {});
  assert.equal(unknown.isError, true);
  assert.match(textOf(unknown), /focus_regions/);
  assert.equal(textOf(await t.call("clear_board", {})), "Cleared 3 arrows, 1 note and the focus. The map shows the whole country again.");
  assert.equal(textOf(await t.call("clear_board", {})), "The board had no drawings. The map shows the whole country.");
});

test("a superseded board lists no tools and refuses calls", async () => {
  const draw = fakeDraw();
  const t = telestrator({ draw, regions: REGIONS, season: () => "" });
  t.retire();
  assert.deepEqual(t.list(), []);
  for (const tool of TOOLS) assert.equal(textOf(await t.call(tool.name, tool.inputSchema.examples[0])), REPLACED);
  assert.equal(REPLACED, "This board was replaced by a newer one further down the chat.");
  assert.deepEqual(draw.did, []);
});

test("board layers: add returns a remover, busy layers keep frames coming, a throwing layer is dropped", async () => {
  let asked = 0;
  const errors = [];
  const s = layerStack(() => asked++, (e) => errors.push(e.message));
  const ctx = { saves: 0, save() { this.saves++; }, restore() {} };
  const seen = [];
  const off = s.add((c, now, info) => { seen.push([now, info.width]); return now < 2; });
  s.add(() => false);
  assert.equal(asked, 2);
  assert.equal(s.draw(ctx, 1, { matrix: [1, 0, 0, 1, 0, 0], pixelRatio: 1, width: 300, height: 200 }), true);
  assert.equal(s.draw(ctx, 2, { width: 300 }), false);
  assert.deepEqual(seen, [[1, 300], [2, 300]]);
  off(); off();
  assert.equal(asked, 3, "removing twice asks for one frame");
  s.add(() => { throw new Error("boom"); });
  assert.equal(s.draw(ctx, 3, {}), false);
  assert.equal(s.size, 1);
  assert.deepEqual(errors, ["boom"]);
});
