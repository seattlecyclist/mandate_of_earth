import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect, resultData, resultError, PROTOCOL } from "../src/lib/bridge.js";

test("tool results parse from structuredContent or JSON text", () => {
  assert.deepEqual(resultData({ structuredContent: { a: 1 }, content: [] }), { a: 1 });
  assert.deepEqual(resultData({ content: [{ type: "text", text: '{"charter":{"risk":2}}' }] }), { charter: { risk: 2 } });
  assert.deepEqual(resultData({ content: [{ type: "text", text: "plain" }] }), { text: "plain" });
  assert.equal(resultError({ isError: true, content: [{ type: "text", text: "risk must be 1 to 5" }] }), "risk must be 1 to 5");
  assert.equal(resultError({ content: [] }), null);
});

/** A fake window pair: the view posts to `parent`, the test answers as the host. */
function fakeWindow(host) {
  const listeners = [];
  const win = {
    document: { documentElement: { getBoundingClientRect: () => ({ height: 300 }) } },
    innerWidth: 600,
    addEventListener: (_, f) => listeners.push(f),
  };
  win.parent = { postMessage: (m) => queueMicrotask(() => host(m, (r) => listeners.forEach((f) => f({ source: win.parent, data: { jsonrpc: "2.0", ...r } })))) };
  win.deliver = (m, source = win.parent) => listeners.forEach((f) => f({ source, data: { jsonrpc: "2.0", ...m } }));
  return win;
}

test("handshake, tool input and result, and tool calls follow the spec", async () => {
  const sent = [];
  const win = fakeWindow((m, reply) => {
    sent.push(m);
    if (m.method === "ui/initialize") reply({ id: m.id, result: { protocolVersion: PROTOCOL, hostContext: { theme: "dark" } } });
    if (m.method === "tools/call") reply({ id: m.id, result: { content: [{ type: "text", text: '{"ok":true}' }] } });
  });
  const got = [];
  const app = await connect({ name: "t", version: "1" }, { input: (a) => got.push(["input", a]), result: (r) => got.push(["result", resultData(r)]) }, win);
  assert.equal(sent[0].method, "ui/initialize");
  assert.equal(sent[0].params.protocolVersion, "2026-01-26");
  // The spec names it appInfo; a host built on the official SDK rejects the handshake without it.
  assert.deepEqual(sent[0].params.appInfo, { name: "t", version: "1" });
  assert.ok(sent[0].params.appCapabilities);
  assert.ok(sent.some((m) => m.method === "ui/notifications/initialized"));
  assert.ok(sent.some((m) => m.method === "ui/notifications/size-changed" && m.params.height === 300));
  win.deliver({ method: "ui/notifications/tool-input", params: { arguments: { risk: 2 } } });
  win.deliver({ method: "ui/notifications/tool-result", params: { content: [{ type: "text", text: '{"x":1}' }] } });
  win.deliver({ method: "ui/notifications/tool-input", params: { arguments: { risk: 5 } } }, {}); // not from the host: ignored
  assert.deepEqual(got, [["input", { risk: 2 }], ["result", { x: 1 }]]);
  assert.deepEqual(resultData(await app.call("save_charter", { risk: 3 })), { ok: true });
  assert.deepEqual(sent.at(-1).params, { name: "save_charter", arguments: { risk: 3 } });
});

test("every view builds self-contained and under the gateway's 2 MB cap", () => {
  const out = mkdtempSync(join(tmpdir(), "moe-views-"));
  execFileSync("node", [new URL("../build.mjs", import.meta.url).pathname, out]);
  const files = readdirSync(out);
  assert.ok(files.includes("editor.html"));
  for (const f of files.filter((f) => f.endsWith(".html"))) {
    const html = readFileSync(join(out, f), "utf8");
    assert.ok(html.length < 2 * 1024 * 1024, f);
    assert.doesNotMatch(html, /(src|href)=["']?https?:/i, f);
  }
  // Board data for get_board_data: one file per country, exactly its structuredContent.
  const us = JSON.parse(readFileSync(join(out, "board-data", "us.json"), "utf8"));
  assert.deepEqual(Object.keys(us).sort(), ["cities_gz", "country", "nation", "regions", "world_gz"]);
  assert.equal(us.country, "us");
  assert.ok(us.regions.length > 100 && /^[A-Za-z0-9+/=]+$/.test(us.world_gz));
});
