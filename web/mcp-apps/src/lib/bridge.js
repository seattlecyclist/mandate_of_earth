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
 * context(hostContext), teardown(). Resolves with { call, message, context, openLink, host }.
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
  let hostContext = {};
  const handlers = {
    "ui/notifications/tool-input": (p) => on.input?.(p?.arguments || {}),
    "ui/notifications/tool-input-partial": (p) => on.partial?.(p?.arguments || {}),
    "ui/notifications/tool-result": (p) => on.result?.(p),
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
    } else handlers[m.method]?.(m.params);
  });
  // Tell the host how tall the view wants to be.
  let lastH = 0;
  const size = () => {
    const h = Math.ceil(win.document.documentElement.getBoundingClientRect().height);
    if (h !== lastH) { lastH = h; notify("ui/notifications/size-changed", { width: win.innerWidth, height: h }); }
  };
  return request("ui/initialize", {
    protocolVersion: PROTOCOL,
    clientInfo: info,
    appCapabilities: { availableDisplayModes: ["inline", "fullscreen"] },
  }).then((init) => {
    hostContext = init?.hostContext || {};
    on.context?.(hostContext);
    notify("ui/notifications/initialized", {});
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
      fullscreen: () => request("ui/request-display-mode", { mode: "fullscreen" }),
      hostContext: () => hostContext,
    };
  });
}
