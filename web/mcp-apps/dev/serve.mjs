// Local test host for the views: http://127.0.0.1:8791/dev/host.html
// With MOE_GATEWAY=http://127.0.0.1:8790/mcp (mandate-mcp run with MOE_MCP_DEV=1 MOE_MCP_VIEWS=dist), views are
// read from the gateway as ui:// resources and their tool calls go to it, as Claude would do. Without it,
// views come from dist/ and the host answers tool calls from its scenarios.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { join, extname, dirname, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const gateway = process.env.MOE_GATEWAY;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".json": "application/json", ".css": "text/css" };
let session = null, nextId = 1;

async function rpc(method, params, notify = false) {
  const headers = { "content-type": "application/json", accept: "application/json, text/event-stream" };
  if (session) headers["mcp-session-id"] = session;
  const body = notify ? { jsonrpc: "2.0", method, params } : { jsonrpc: "2.0", id: nextId++, method, params };
  const r = await fetch(gateway, { method: "POST", headers, body: JSON.stringify(body) });
  session = r.headers.get("mcp-session-id") || session;
  if (notify) return null;
  const text = await r.text();
  const json = r.headers.get("content-type")?.includes("event-stream")
    ? text.split("\n").filter((l) => l.startsWith("data:") && l.slice(5).trim()).map((l) => JSON.parse(l.slice(5))).find((m) => m.id != null)
    : JSON.parse(text);
  if (json.error) throw new Error(json.error.message);
  return json.result;
}
async function mcp(method, params) {
  if (!session) {
    await rpc("initialize", { protocolVersion: "2025-11-25", capabilities: { extensions: { "io.modelcontextprotocol/ui": { mimeTypes: ["text/html;profile=mcp-app"] } } }, clientInfo: { name: "moe-dev-host", version: "1" } });
    await rpc("notifications/initialized", {}, true);
  }
  return rpc(method, params);
}

createServer(async (req, res) => {
  try {
    const url = new URL(req.url, "http://x");
    if (url.pathname === "/mcp" && req.method === "POST") {
      if (!gateway) { res.writeHead(404).end(); return; }
      let body = ""; for await (const c of req) body += c;
      const { method, params } = JSON.parse(body);
      if (!["tools/call", "tools/list", "resources/read", "resources/list"].includes(method)) throw new Error("not allowed: " + method);
      const out = JSON.stringify(await mcp(method, params));
      res.writeHead(200, { "content-type": "application/json" }).end(out);
      return;
    }
    if (url.pathname === "/config.json") { res.writeHead(200, { "content-type": TYPES[".json"] }).end(JSON.stringify({ gateway: !!gateway })); return; }
    const path = normalize(join(root, url.pathname));
    if (!path.startsWith(root)) { res.writeHead(403).end(); return; }
    const data = await readFile(path);
    res.writeHead(200, { "content-type": TYPES[extname(path)] || "application/octet-stream" }).end(data);
  } catch (e) {
    res.writeHead(e.code === "ENOENT" ? 404 : 500, { "content-type": "text/plain" }).end(String(e.message));
  }
}).listen(+process.env.PORT || 8791, "127.0.0.1", () => console.log(`test host: http://127.0.0.1:${+process.env.PORT || 8791}/dev/host.html${gateway ? " (gateway " + gateway + ")" : ""}`));
