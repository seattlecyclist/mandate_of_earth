// The view side of MCP Apps (ext-apps spec 2026-01-26): JSON-RPC 2.0 over postMessage with the host.
// No SDK: the views must be self-contained and name no remote origin.
export const PROTOCOL = "2026-01-26";

/** Parse a CallToolResult: structuredContent if present, else the first text block as JSON. */
export function resultData(r) {
  if (!r) return null;
  if (r.structuredContent) return r.structuredContent;
  const t = (r.content || []).find((c) => c.type === "text")?.text;
  if (t == null) return null;
  try { return JSON.parse(t); } catch { return { text: t }; }
}
/** The error text of a failed CallToolResult, or null. */
export const resultError = (r) => (r?.isError ? (r.content || []).map((c) => c.text || "").join(" ").trim() || "failed" : null);

/**
 * Connect to the host. Handlers: input(args), partial(args), result(callToolResult), cancelled(reason),
 * context(hostContext), teardown(); optional `tools` ({ list, call }) declares app tools the host may call. Resolves with { call, message, context, openLink, downloadFile, hostCapabilities, host }.
 */
export function connect(info, on = {}, win = window) {
  const parent = win.parent;
  let next = 1;
  const pending = new Map();
  const send = (m) => parent.postMessage({ jsonrpc: "2.0", ...m }, "*");
  const request = (method, params) => new Promise((ok, fail) => {
    const id = next++;
    pending.set(id, { ok, fail });
    send({ id, method, params });
  });
  const notify = (method, params) => send({ method, params });
  const reply = (id, result) => send({ id, result });
  // Requests from the host: app tools (on.tools = { list() -> Tool[], call(name, args) -> CallToolResult }) when
  // the view has them; anything else gets a JSON-RPC error instead of silence.
  const tools = on.tools;
  async function answer(m) {
    if (tools && m.method === "tools/list") return reply(m.id, { tools: tools.list() });
    if (tools && m.method === "tools/call") {
      let r;
      try { r = await tools.call(m.params?.name, m.params?.arguments || {}); } catch (e) { r = { isError: true, content: [{ type: "text", text: `The view could not run ${m.params?.name}: ${e?.message || e}` }] }; }
      return reply(m.id, r);
    }
    send({ id: m.id, error: { code: -32601, message: `Method not found: ${m.method}` } });
  }
  let hostContext = {};
  const handlers = {
    "ui/notifications/tool-input": (p) => on.input?.(p?.arguments || {}),
    "ui/notifications/tool-input-partial": (p) => on.partial?.(p?.arguments || {}),
    "ui/notifications/tool-result": (p) => { on.result?.(p); rendered(); },
    "ui/notifications/tool-cancelled": (p) => on.cancelled?.(p?.reason || ""),
    "ui/notifications/host-context-changed": (p) => { hostContext = { ...hostContext, ...p }; on.context?.(hostContext); },
  };
  win.addEventListener("message", (e) => {
    if (e.source !== parent) return;
    const m = e.data;
    if (!m || m.jsonrpc !== "2.0") return;
    if (m.id != null && !m.method) {
      const p = pending.get(m.id);
      if (!p) return;
      pending.delete(m.id);
      m.error ? p.fail(new Error(m.error.message || "host error")) : p.ok(m.result);
    } else if (m.method === "ui/resource-teardown") {
      Promise.resolve(on.teardown?.()).finally(() => reply(m.id, {}));
    } else if (m.method === "ping") {
      reply(m.id, {});
    } else if (m.id != null) {
      answer(m);
    } else handlers[m.method]?.(m.params);
  });
  // Breadcrumbs to the server log (app-only `view_log`), so a view that fails inside a host's frame is visible.
  // Best effort: never throws, at most one "rendered" and five errors per view.
  const view = String(info.name || "").replace(/^mandate-(charter-)?/, "");
  let live = false, errors = 0, shown = false;
  const report = (stage, message) => {
    if (!live) return;
    const args = { view, stage, ...(message ? { message: String(message).replace(/[\u0000-\u001f]/g, " ").slice(0, 200) } : {}) };
    request("tools/call", { name: "view_log", arguments: args }).catch(() => {});
  };
  const rendered = () => {
    if (shown) return;
    shown = true;
    win.requestAnimationFrame?.(() => report("rendered", `h=${Math.ceil(win.document.documentElement.getBoundingClientRect().height)}`));
  };
  const oops = (m) => { if (errors++ < 5) report("error", m); };
  win.addEventListener("error", (e) => oops(`${e.message || "error"} @${(e.filename || "").split("/").pop()}:${e.lineno || 0}`));
  win.addEventListener("unhandledrejection", (e) => oops(`unhandled: ${e.reason?.message || e.reason || ""}`));
  // Tell the host how tall the view wants to be.
  let lastH = 0;
  const size = () => {
    const h = Math.ceil(win.document.documentElement.getBoundingClientRect().height);
    if (h !== lastH) { lastH = h; notify("ui/notifications/size-changed", { width: win.innerWidth, height: h }); }
  };
  return request("ui/initialize", {
    protocolVersion: PROTOCOL,
    appInfo: info,
    appCapabilities: { availableDisplayModes: ["inline", "fullscreen"], ...(tools ? { tools: { listChanged: true } } : {}) },
  }).then((init) => {
    hostContext = init?.hostContext || {};
    on.context?.(hostContext);
    notify("ui/notifications/initialized", {});
    live = true;
    report("initialized", `${init?.hostInfo?.name || "host"}/${init?.hostInfo?.version || "?"} ${init?.protocolVersion || ""}`);
    if (win.ResizeObserver) new win.ResizeObserver(size).observe(win.document.documentElement);
    size();
    return {
      host: init,
      /** Call a tool on our server through the host. */
      call: (name, args) => request("tools/call", { name, arguments: args || {} }),
      /** Add a user message to the conversation (the host may ask the person first). */
      message: (text) => request("ui/message", { role: "user", content: [{ type: "text", text }] }),
      /** Replace what the model knows about this view, without starting a turn. */
      context: (text, structuredContent) => request("ui/update-model-context", { content: [{ type: "text", text }], structuredContent }),
      openLink: (url) => request("ui/open-link", { url }),
      /** Save files to the person's device (ui/download-file): resource items with file:///name.ext and blob or text. */
      downloadFile: (contents) => request("ui/download-file", { contents }),
      /** What the host offers, from ui/initialize: check `downloadFile`, `openLinks` before showing a control. */
      hostCapabilities: () => init?.hostCapabilities || {},
      fullscreen: () => request("ui/request-display-mode", { mode: "fullscreen" }),
      hostContext: () => hostContext,
      /** Tell the host the app tools changed (e.g. none once a newer board took over). */
      toolsChanged: () => notify("notifications/tools/list_changed", {}),
    };
  });
}
