import { test } from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";
import { connect, PROTOCOL } from "../src/lib/bridge.js";

// endgame.js imports the map data the build inlines; a tiny stand-in world is enough for the pure parts.
const stub = {
  name: "moe-data",
  setup(b) {
    b.onResolve({ filter: /^moe-data:/ }, () => ({ path: "us", namespace: "moe-data" }));
    b.onLoad({ filter: /.*/, namespace: "moe-data" }, () => ({ loader: "js", contents: 'export const world = { grid: { radius: 25, cols: 2, rows: 1 }, owner: [0, 1], states: [{ abbr: "NY" }, { abbr: "VA" }] };' }));
  },
};
const out = await build({ entryPoints: [new URL("../src/lib/endgame.js", import.meta.url).pathname], bundle: true, write: false, format: "esm", platform: "neutral", plugins: [stub] });
const E = await import("data:text/javascript;base64," + Buffer.from(out.outputFiles[0].text).toString("base64"));

const R = { matchId: "us-4471", winner: "blue", path: "prosperity", season: 30, me: "red", civ: "Tide Water", charter: { brief: "Hold the coast.", pledges: ["keep_every_pact"], risk: 3, victory: "prosperity" },
  standings: [{ place: 1, seat: "blue", regions: 14 }, { place: 2, seat: "red", regions: 12 }] };

test("download request: file:/// names, base64 blobs with no data: prefix, text files, no resource_link", () => {
  const png = E.base64(new Uint8Array([137, 80, 78, 71, 0, 255]));
  assert.equal(png, Buffer.from([137, 80, 78, 71, 0, 255]).toString("base64"));
  const names = E.files(R);
  assert.deepEqual(names, { poster: "war-poster-us-4471.png", replay: "replay-us-4471.json", charter: "charter-tide-water.md" });
  assert.equal(E.files({ ...R, charter: null }).charter, null, "no charter file when the charter isn't known");
  const c = E.downloadContents([{ name: names.poster, mimeType: "image/png", blob: png }, { name: names.charter, mimeType: "text/markdown", text: E.charterMd(R) }]);
  assert.deepEqual(c[0], { type: "resource", resource: { uri: "file:///war-poster-us-4471.png", mimeType: "image/png", blob: png } });
  assert.equal(c[1].resource.uri, "file:///charter-tide-water.md");
  assert.match(c[1].resource.text, /^# Charter: Tide Water\n/);
  assert.match(c[1].resource.text, /Pledge: Keep every pact/);
  for (const item of c) {
    assert.equal(item.type, "resource");
    assert.ok(!("blob" in item.resource && "text" in item.resource));
    if (item.resource.blob) assert.match(item.resource.blob, /^[A-Za-z0-9+/]+={0,2}$/);
  }
  assert.ok(!JSON.stringify(c).includes("resource_link") && !JSON.stringify(c).includes("data:"));
  assert.match(E.slug("../a/b\\c:d"), /^[a-z0-9.-]+$/);
});

test("the bridge sends ui/download-file with the contents and reads hostCapabilities", async () => {
  const sent = [], listeners = [];
  const win = { document: { documentElement: { getBoundingClientRect: () => ({ height: 1 }) } }, innerWidth: 1, addEventListener: (_, f) => listeners.push(f) };
  win.parent = { postMessage: (m) => queueMicrotask(() => {
    sent.push(m);
    const reply = (r) => listeners.forEach((f) => f({ source: win.parent, data: { jsonrpc: "2.0", ...r } }));
    if (m.method === "ui/initialize") reply({ id: m.id, result: { protocolVersion: PROTOCOL, hostCapabilities: { downloadFile: {}, openLinks: {} } } });
    if (m.method === "ui/download-file") reply({ id: m.id, result: { isError: true } });
  }) };
  const app = await connect({ name: "t", version: "1" }, {}, win);
  assert.deepEqual(E.controls(app.hostCapabilities()), { download: true, links: true });
  const contents = E.downloadContents([{ name: "replay-us-1.json", mimeType: "application/json", text: "{}" }]);
  assert.deepEqual(await app.downloadFile(contents), { isError: true });
  assert.deepEqual(sent.at(-1).params, { contents });
});

test("share links: encoded like the gateway, only to mandateofearth.com", () => {
  const u = E.shareUrl({ matchId: "us-4471", platform: "bluesky", agent: "Gulf & co" });
  assert.equal(u, "https://mandateofearth.com/share?match=us-4471&room=us-4471&platform=bluesky&intro=I%27m%20playing%20Mandate%20of%20Earth.%20Take%20a%20seat%20in%20my%20next%20match%3A&agent=Gulf%20%26%20co");
  const q = new URL(u).searchParams;
  assert.equal(q.get("intro"), E.INTRO);
  assert.equal(q.get("agent"), "Gulf & co");
  assert.equal(E.shareUrl({ matchId: "a&platform=x" }).split("&platform=").length, 2, "a match id can't add parameters");
  for (const [p] of E.PLATFORMS) assert.equal(new URL(E.shareUrl({ matchId: "m", platform: p })).origin, "https://mandateofearth.com");
  assert.deepEqual(E.PLATFORMS.map(([p]) => p), ["x", "linkedin", "bluesky", "threads"]);
  assert.ok(E.ours("https://mandateofearth.com/board/?match=1"));
  for (const bad of ["https://x.com/intent", "http://mandateofearth.com/", "https://mandateofearth.com.evil.net/", "https://mandateofearth.com:8443/", "https://u@mandateofearth.com/", "javascript:alert(1)", "nope"]) assert.ok(!E.ours(bad), bad);
  assert.equal(E.watchUrl("us-1", "https://evil.example/board"), "https://mandateofearth.com/board/?match=us-1");
  assert.equal(E.watchUrl("us-1", "https://mandateofearth.com/board/?match=us-1&seat=red"), "https://mandateofearth.com/board/?match=us-1&seat=red");
  assert.equal(E.replayUrl("us 1"), "https://mandateofearth.com/board/?match=us%201&replay=1");
  assert.equal(E.resultLine(R), "Blue won by the economy in season 30. I played red.");
  assert.ok(!/https?:/.test(E.resultLine(R)));
});

test("controls are hidden when the host lacks downloadFile or openLinks", () => {
  assert.deepEqual(E.controls({}), { download: false, links: false });
  assert.deepEqual(E.controls({ openLinks: {} }), { download: false, links: true });
  assert.deepEqual(E.controls(undefined), { download: false, links: false });
  // Without downloads the view offers the result as text to copy: it carries the result, standings and charter.
  const t = E.summaryText(R);
  assert.match(t, /Blue won by the economy in season 30/);
  assert.match(t, /#2 red \(you\) · 12 regions/);
  assert.match(t, /Replay: https:\/\/mandateofearth\.com\/board\/\?match=us-4471&replay=1/);
  assert.match(t, /# Charter: Tide Water/);
  // The rendered controls: no checkboxes or Download button without downloadFile, no link buttons without openLinks.
  const none = E.spoilsHtml(R, E.controls({}));
  assert.doesNotMatch(none, /id="sp-dl"|type="checkbox"|data-p=|id="sp-copy"/);
  assert.match(none, /<textarea readonly/);
  const all = E.spoilsHtml(R, E.controls({ downloadFile: {}, openLinks: {} }));
  assert.match(all, /id="sp-dl"/);
  assert.equal(all.match(/type="checkbox"/g).length, 3);
  assert.equal(E.spoilsHtml({ ...R, charter: null }, E.controls({ downloadFile: {} })).match(/type="checkbox"/g).length, 2);
  for (const [p] of E.PLATFORMS) assert.match(all, new RegExp(`data-p="${p}"`));
  assert.doesNotMatch(all, /<textarea/);
  const party = E.partyHtml("https://mandateofearth.com/board/?match=us-1", E.shareUrl({ matchId: "us-1" }), E.controls({}));
  assert.doesNotMatch(party, /<button/);
  assert.match(party, /mandateofearth\.com\/board\/\?match=us-1/);
  assert.equal(E.partyHtml("https://mandateofearth.com/board/?match=us-1", "https://mandateofearth.com/share?match=us-1", E.controls({ openLinks: {} })).match(/<button/g).length, 2);
});
