// Host side of MCP Apps for local testing: plays a scenario (the person's ask, the agent's tool call)
// and renders the linked view the way a host does. Tool calls from the view go to the gateway when the
// dev server has one (dev/serve.mjs), else to the scenario's local answers.
import { SCENARIOS } from "./scenarios.js";

const $ = (s) => document.querySelector(s);
const cfg = await fetch("/config.json").then((r) => r.json());
$("#mode").textContent = cfg.gateway ? "· tools and views from the local gateway" : "· local answers";
// The CSP the MCP Apps spec (2026-01-26) tells hosts to use when a view declares no domains.
const CSP = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self' data:; connect-src 'none'";

function log(dir, m) {
  const d = document.createElement("div");
  d.className = dir;
  const brief = JSON.stringify(m, (k, v) => (typeof v === "string" && v.length > 160 ? v.slice(0, 160) + "…" : v));
  d.textContent = (dir === "in" ? "view → host  " : "host → view  ") + brief;
  $("#log").prepend(d);
}
const noDownloads = new URLSearchParams(location.search).has("nodownload"); // a host without ui/download-file
const say = (who, text) => { const t = document.createElement("div"); t.className = `turn ${who}`; t.textContent = text; $("#chat").append(t); return t; };

async function gateway(method, params) {
  const r = await fetch("/mcp", { method: "POST", body: JSON.stringify({ method, params }) });
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}
async function callTool(sc, name, args) {
  if (cfg.gateway) return gateway("tools/call", { name, arguments: args });
  if (name === "view_log") { console.info("view_log", JSON.stringify(args)); return { content: [{ type: "text", text: '{"ok":true}' }] }; }
  const f = sc.tools?.[name] || (name === "get_board_data" ? boardData : null);
  if (!f) return { isError: true, content: [{ type: "text", text: `no local answer for ${name}` }] };
  return f(args);
}
/** get_board_data as the gateway answers it: the build's dist/board-data/<country>.json, verbatim. */
async function boardData({ country }) {
  const r = await fetch(`/dist/board-data/${encodeURIComponent(country)}.json`);
  if (!r.ok) return { isError: true, content: [{ type: "text", text: `unknown_country: ${country}; known: us` }] };
  return { content: [{ type: "text", text: `Board data for ${country}.` }], structuredContent: await r.json() };
}
async function viewHtml(view) {
  if (cfg.gateway) {
    const r = await gateway("resources/read", { uri: `ui://charter/${view}` });
    return r.contents[0].text;
  }
  return fetch(`/dist/${view}.html`).then((r) => r.text());
}

async function play(sc) {
  $("#chat").replaceChildren(); $("#log").replaceChildren();
  // An entry point (Claude's Artifacts page or a sidebar pin) opens the view full screen, with no ask.
  const fs = !!sc.entry, H = 760;
  if (!fs) say("user", sc.ask);
  const turn = say("agent", fs ? "Opened from the Artifacts page (global entry point), full screen" : sc.agent);
  const tool = document.createElement("div"); tool.className = "tool";
  tool.textContent = `${sc.tool}(${JSON.stringify(sc.args)})`;
  turn.append(tool);
  const frame = document.createElement("iframe");
  // ?demo=1 lets a recorder reach into the view (same origin); never how a real host frames a view.
  frame.setAttribute("sandbox", demo ? "allow-scripts allow-same-origin" : "allow-scripts");
  current = frame;
  frame.title = sc.view;
  const html = await viewHtml(sc.view);
  frame.srcdoc = html.replace("<head>", `<head><meta http-equiv="Content-Security-Policy" content="${CSP}">`);
  if (fs) { frame.style.height = H + "px"; turn.style.maxWidth = "none"; }
  turn.append(frame);
  const ctxLine = document.createElement("div"); ctxLine.className = "tool"; let ctxCount = 0;
  $("#composer").hidden = $("#context").hidden = true;
  const post = (m) => { log("out", m); frame.contentWindow.postMessage({ jsonrpc: "2.0", ...m }, "*"); };
  const result = callTool(sc, sc.tool, sc.args);
  // Host -> view requests (app tools): Claude's tools/list and tools/call on the view.
  let hostId = 1, appTools = null;
  const waiting = new Map();
  const ask = (method, params) => new Promise((ok, fail) => { const id = `host-${hostId++}`; waiting.set(id, { ok, fail }); post({ id, method, params }); });
  const callApp = async (name, args = {}) => {
    const line = document.createElement("div"); line.className = "tool claude"; line.textContent = `Claude → view  ${name}(${JSON.stringify(args)})`;
    turn.append(line);
    const r = await ask("tools/call", { name, arguments: args });
    line.textContent += `\n  ← ${(r.content || []).map((c) => c.text).join(" ")}${r.isError ? "  (isError)" : ""}`;
    return r;
  };
  async function toolsPanel() {
    const { tools } = await ask("tools/list", {});
    appTools?.remove();
    appTools = document.createElement("div"); appTools.className = "apptools";
    appTools.innerHTML = `<b>App tools in this view</b> <span>what Claude can call (${tools.length})</span>`;
    for (const t of tools) {
      const row = document.createElement("div"); row.className = "apptool";
      const args = document.createElement("input"); args.value = JSON.stringify(t.inputSchema?.examples?.[0] || {}); args.setAttribute("aria-label", `${t.name} arguments`);
      const go = document.createElement("button"); go.textContent = "Call"; go.onclick = () => { let a; try { a = JSON.parse(args.value || "{}"); } catch { a = args.value; } callApp(t.name, a); };
      const name = document.createElement("code"); name.textContent = t.name; name.title = t.description;
      row.append(name, args, go); appTools.append(row);
    }
    if (!tools.length) appTools.append(" none (a newer board took them)");
    turn.append(appTools);
  }
  // Console and recorder helpers, as Claude would use them: __appTools() lists, __callApp(name, args) calls.
  window.__appTools = () => ask("tools/list", {});
  window.__callApp = callApp;
  let declaresTools = false;
  const handlers = {
    "ui/initialize": (p) => {
      declaresTools = !!p?.appCapabilities?.tools;
      // Strict like a host on the official SDK: these are the spec's required params.
      if (!p?.appInfo?.name || !p.appCapabilities || !p.protocolVersion) throw new Error("Invalid params for ui/initialize: appInfo, appCapabilities and protocolVersion are required");
      return { protocolVersion: "2026-01-26", hostInfo: { name: "moe-dev-host", version: "1" }, hostCapabilities: { serverTools: {}, openLinks: {}, ...(noDownloads ? {} : { downloadFile: {} }) },
      hostContext: { theme: "light", displayMode: fs ? "fullscreen" : "inline", availableDisplayModes: ["inline", "fullscreen"],
        containerDimensions: fs ? { width: frame.clientWidth, height: H } : { maxHeight: 2000 }, locale: "en-US", safeAreaInsets: { top: 0, bottom: 0, left: +(new URLSearchParams(location.search).get("safe") || 0), right: +(new URLSearchParams(location.search).get("safe") || 0) }, toolInfo: { tool: { name: sc.tool } } } };
    },
    "tools/call": (p) => callTool(sc, p.name, p.arguments),
    "ui/message": async (p) => {
      const text = p.content.map((c) => c.text).join(" ");
      say("user", text).classList.add("from-view");
      // What Claude would put in the person's message box, verbatim.
      $("#composer").hidden = false; $("#composer pre").textContent = text; $("#composer .n").textContent = `${text.length} chars`;
      await new Promise((r) => setTimeout(r, 700)); // Claude answers once the person has seen it, not at once
      return {};
    },
    // Each update replaces the last, as in Claude: one line per turn, and the latest payload in full below.
    "ui/update-model-context": (p) => {
      const text = p.content.map((c) => c.text).join("\n");
      ctxLine.textContent = "model context ← " + text.replace(/\n/g, " "); turn.append(ctxLine);
      $("#context").hidden = false; $("#context pre").textContent = text + "\n\nstructuredContent " + JSON.stringify(p.structuredContent ?? null, null, 1);
      $("#context .n").textContent = `${text.length} chars · update ${++ctxCount}`;
      return {};
    },
    "ui/open-link": (p) => { const t = document.createElement("div"); t.className = "tool"; t.textContent = "open-link → " + p.url; turn.append(t); console.info("open-link", p.url); return {}; },
    "ui/download-file": (p) => downloadDialog(p),
    "ui/request-display-mode": () => ({ mode: "inline" }),
  };
  const onMsg = async (e) => {
    if (e.source !== frame.contentWindow) return;
    const m = e.data; log("in", m);
    if (m.id != null && !m.method) { const w = waiting.get(m.id); waiting.delete(m.id); if (w) m.error ? w.fail(new Error(m.error.message)) : w.ok(m.result); return; }
    if (m.method === "ui/notifications/size-changed") { if (!fs) frame.style.height = Math.min(m.params.height, 2000) + "px"; return; }
    if (m.method === "notifications/tools/list_changed") { toolsPanel(); return; }
    if (m.method === "ui/notifications/initialized") {
      post({ method: "ui/notifications/tool-input", params: { arguments: sc.args } });
      post({ method: "ui/notifications/tool-result", params: await result });
      sc.after?.(post);
      if (declaresTools) toolsPanel();
      return;
    }
    const h = handlers[m.method];
    if (m.id == null) return;
    try { post({ id: m.id, result: h ? await h(m.params) : {} }); } catch (err) { post({ id: m.id, error: { code: -32000, message: String(err.message) } }); }
  };
  window.onmessage = onMsg;
}

// ui/download-file as Claude does it: check the request, show a Download dialog listing the files, save them on
// Download (the host page isn't sandboxed), and answer isError when the person cancels or a dialog is already open.
let dialogOpen = false;
function downloadDialog(p) {
  const items = p?.contents;
  const bad = !Array.isArray(items) || !items.length || items.some((c) => c.type !== "resource" || !/^file:\/\/\/[^/]+\.[a-z0-9]+$/i.test(c.resource?.uri || "")
    || (c.resource.blob == null) === (c.resource.text == null) || (c.resource.blob != null && !/^[A-Za-z0-9+/]*={0,2}$/.test(c.resource.blob)));
  if (bad) throw new Error("Invalid params for ui/download-file");
  if (dialogOpen) return { isError: true };
  dialogOpen = true;
  const files = items.map((c) => {
    const r = c.resource, name = r.uri.slice(8);
    const bytes = r.blob != null ? Uint8Array.from(atob(r.blob), (ch) => ch.charCodeAt(0)) : new TextEncoder().encode(r.text);
    return { name, type: r.mimeType || "application/octet-stream", bytes, img: r.blob != null && /^image\//.test(r.mimeType) ? `data:${r.mimeType};base64,${r.blob}` : null };
  });
  const d = document.createElement("dialog"); d.id = "download";
  d.innerHTML = `<h3>${files.length > 1 ? "Download files" : "Download file"}</h3><ul>${files.map((f) => `<li>${f.img ? `<img src="${f.img}" alt="">` : ""}<b></b> <span></span></li>`).join("")}</ul>
    <p><button id="dl-cancel">Cancel</button> <button id="dl-go">Download</button></p>`;
  d.querySelectorAll("li").forEach((li, i) => { li.querySelector("b").textContent = files[i].name; li.querySelector("span").textContent = `${(files[i].bytes.length / 1024).toFixed(1)} KB`; });
  document.body.append(d); d.showModal();
  return new Promise((done) => {
    const close = (r) => { d.close(); d.remove(); dialogOpen = false; done(r); };
    d.querySelector("#dl-cancel").onclick = () => close({ isError: true });
    d.addEventListener("cancel", () => close({ isError: true }));
    d.querySelector("#dl-go").onclick = () => {
      for (const f of files) {
        const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([f.bytes], { type: f.type })); a.download = f.name; a.click();
        console.info("download-file saved", f.name, f.bytes.length);
      }
      close({});
    };
  });
}

// Recorder helpers (?demo=1): act on an element inside the view, or place #mark over it to ring it.
let current = null;
const demo = new URLSearchParams(location.search).has("demo");
if (demo) document.body.classList.add("demo", "grid-1");
window.__inner = (sel) => current.contentDocument.querySelector(sel);
window.__mark = (sel) => {
  const r = window.__inner(sel).getBoundingClientRect(), f = current.getBoundingClientRect();
  let m = $("#mark");
  if (!m) { m = document.createElement("div"); m.id = "mark"; m.style.cssText = "position:absolute;pointer-events:none"; document.body.append(m); }
  Object.assign(m.style, { left: f.left + r.left + scrollX + "px", top: f.top + r.top + scrollY + "px", width: r.width + "px", height: r.height + "px" });
};

const pick = $("#pick");
pick.innerHTML = Object.keys(SCENARIOS).map((k) => `<option>${k}</option>`).join("");
const q = new URLSearchParams(location.search);
if (q.get("s")) pick.value = q.get("s");
if (q.get("log") === "0") { $("#showlog").checked = false; document.body.classList.add("grid-1"); }
$("#showlog").onchange = (e) => document.body.classList.toggle("grid-1", !e.target.checked);
pick.onchange = () => play(SCENARIOS[pick.value]);
play(SCENARIOS[pick.value]);
