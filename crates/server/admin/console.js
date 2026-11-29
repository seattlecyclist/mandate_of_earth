// Admin console: polls /v1/admin/api/metrics every 30 s and draws it. No
// third-party code; every value is set with textContent (match statements are
// players' untrusted text).
"use strict";
(() => {
  const $ = (s) => document.querySelector(s);
  const NS = "http://www.w3.org/2000/svg";
  const css = (v) => getComputedStyle(document.documentElement).getPropertyValue(v).trim();
  const PATHS = ["prosperity", "ascendancy", "concord", "dominion", "renown", "score"];
  const SOURCE = { player: "--a", model: "--c", scripted: "--b", deadline: "--miss", failed: "--hot" };
  const usd = (micros, d = 2) => "$" + ((micros || 0) / 1e6).toFixed(d);
  const num = (n) => (n == null ? "–" : Number(n).toLocaleString());
  const day = (t) => new Date(t * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
  const hour = (t) => new Date(t * 1000).toLocaleTimeString(undefined, { hour: "numeric" });
  const when = (t) => new Date(t * 1000).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  const dur = (s) => (s > 86400 ? Math.floor(s / 86400) + "d " : "") + Math.floor((s % 86400) / 3600) + "h " + Math.floor((s % 3600) / 60) + "m";
  const title = (s) => s.charAt(0).toUpperCase() + s.slice(1).replace(/_/g, " ");

  function el(tag, attrs = {}, text) {
    const e = tag.startsWith("svg:") ? document.createElementNS(NS, tag.slice(4)) : document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (text != null) e.textContent = text;
    return e;
  }

  // ---- tooltip --------------------------------------------------------------
  const tip = $("#tip");
  function showTip(ev, head, lines) {
    tip.replaceChildren(el("div", { class: "t" }, head), ...lines.map((l) => el("div", {}, l)));
    tip.hidden = false;
    const x = Math.min(ev.clientX + 14, innerWidth - tip.offsetWidth - 8);
    tip.style.left = x + "px";
    tip.style.top = ev.clientY + 14 + "px";
  }
  const hideTip = () => (tip.hidden = true);

  // ---- charts ---------------------------------------------------------------
  // Stacked columns. rows: [{t, label, parts:[n...]}]; colors: css vars per part.
  function columns(host, rows, colors, names, fmt = num) {
    host.replaceChildren();
    if (!rows.length || rows.every((r) => r.parts.every((p) => !p))) {
      host.append(el("div", { class: "empty" }, "Nothing yet"));
      return;
    }
    const W = 600, H = 180, L = 40, B = 22, T = 8;
    const max = Math.max(1, ...rows.map((r) => r.parts.reduce((a, b) => a + b, 0)));
    const top = fmt === num ? Math.max(3, niceMax(max)) : niceMax(max);
    const svg = el("svg:svg", { viewBox: `0 0 ${W} ${H}`, role: "img" });
    for (let i = 0; i <= 3; i++) {
      const y = T + ((H - T - B) * i) / 3;
      svg.append(el("svg:line", { x1: L, x2: W, y1: y, y2: y, class: "grid-l" }));
      svg.append(el("svg:text", { x: L - 6, y: y + 4, "text-anchor": "end", class: "lbl" }, fmt(fmt === num ? Math.round((top * (3 - i)) / 3) : (top * (3 - i)) / 3)));
    }
    const step = (W - L) / rows.length, bw = Math.max(2, Math.min(22, step - 3));
    const every = Math.ceil(rows.length / 8);
    rows.forEach((r, i) => {
      const x = L + i * step + (step - bw) / 2;
      let y = H - B;
      r.parts.forEach((p, j) => {
        if (!p) return;
        const h = ((H - T - B) * p) / top;
        y -= h;
        svg.append(el("svg:rect", { x, y, width: bw, height: Math.max(1, h), rx: 2, fill: css(colors[j]) }));
        y -= 2; // 2px surface gap between stacked segments
      });
      if (i % every === 0) svg.append(el("svg:text", { x: x + bw / 2, y: H - 6, "text-anchor": "middle", class: "lbl" }, r.label));
      const hit = el("svg:rect", { x: L + i * step, y: 0, width: step, height: H, fill: "transparent" });
      hit.addEventListener("mousemove", (ev) => showTip(ev, r.long || r.label, r.parts.map((p, j) => `${names[j]}: ${fmt(p)}`)));
      hit.addEventListener("mouseleave", hideTip);
      svg.append(hit);
    });
    host.append(svg);
  }

  // Lines over hours, one shared axis (all are request counts).
  function lines(host, hours, keys, colors, names) {
    host.replaceChildren();
    if (!hours.length) return host.append(el("div", { class: "empty" }, "Nothing since boot"));
    const W = 600, H = 180, L = 40, B = 22, T = 8;
    const top = Math.max(3, niceMax(Math.max(1, ...hours.flatMap((h) => keys.map((k) => h[k] || 0)))));
    const svg = el("svg:svg", { viewBox: `0 0 ${W} ${H}`, role: "img" });
    for (let i = 0; i <= 3; i++) {
      const y = T + ((H - T - B) * i) / 3;
      svg.append(el("svg:line", { x1: L, x2: W, y1: y, y2: y, class: "grid-l" }));
      svg.append(el("svg:text", { x: L - 6, y: y + 4, "text-anchor": "end", class: "lbl" }, num(Math.round((top * (3 - i)) / 3))));
    }
    const X = (i) => L + (hours.length === 1 ? (W - L) / 2 : ((W - L) * i) / (hours.length - 1));
    const Y = (v) => H - B - ((H - T - B) * v) / top;
    keys.forEach((k, j) => {
      const d = hours.map((h, i) => `${i ? "L" : "M"}${X(i).toFixed(1)},${Y(h[k] || 0).toFixed(1)}`).join("");
      svg.append(el("svg:path", { d, fill: "none", stroke: css(colors[j]), "stroke-width": 2, "stroke-linejoin": "round" }));
      if (hours.length < 3) hours.forEach((h, i) => svg.append(el("svg:circle", { cx: X(i), cy: Y(h[k] || 0), r: 4, fill: css(colors[j]), stroke: css("--card"), "stroke-width": 2 })));
    });
    const every = Math.ceil(hours.length / 8);
    hours.forEach((h, i) => { if (i % every === 0) svg.append(el("svg:text", { x: X(i), y: H - 6, "text-anchor": "middle", class: "lbl" }, hour(h.t))); });
    const cross = el("svg:line", { y1: T, y2: H - B, stroke: css("--rule2"), "stroke-width": 1, visibility: "hidden" });
    svg.append(cross);
    const hit = el("svg:rect", { x: L, y: 0, width: W - L, height: H, fill: "transparent" });
    hit.addEventListener("mousemove", (ev) => {
      const box = svg.getBoundingClientRect();
      const fx = ((ev.clientX - box.left) / box.width) * W;
      const i = Math.max(0, Math.min(hours.length - 1, Math.round(((fx - L) / (W - L)) * (hours.length - 1))));
      cross.setAttribute("x1", X(i)); cross.setAttribute("x2", X(i)); cross.setAttribute("visibility", "visible");
      showTip(ev, when(hours[i].t), keys.map((k, j) => `${names[j]}: ${num(hours[i][k] || 0)}`));
    });
    hit.addEventListener("mouseleave", () => { cross.setAttribute("visibility", "hidden"); hideTip(); });
    svg.append(hit);
    host.append(svg);
  }

  function niceMax(v) {
    const p = Math.pow(10, Math.floor(Math.log10(v)));
    for (const m of [1, 1.5, 2, 3, 5, 10]) if (m * p >= v) return m * p;
    return 10 * p;
  }

  // One 100% bar of victory paths, legend below with counts.
  function pathBar(host, paths, winners) {
    host.replaceChildren();
    const total = Object.values(paths || {}).reduce((a, b) => a + b, 0);
    if (!total) return host.append(el("div", { class: "empty" }, "No finished matches yet"));
    const W = 600, H = 34;
    const svg = el("svg:svg", { viewBox: `0 0 ${W} ${H + 48}`, role: "img" });
    let x = 0;
    const order = PATHS.concat(Object.keys(paths).filter((p) => !PATHS.includes(p)));
    order.filter((p) => paths[p]).forEach((p, i, all) => {
      const w = (W * paths[p]) / total - (i < all.length - 1 ? 2 : 0);
      const r = el("svg:rect", { x, y: 0, width: Math.max(1, w), height: H, rx: 4, fill: css("--s-" + p) || css("--s-score") });
      r.addEventListener("mousemove", (ev) => showTip(ev, title(p), [`${paths[p]} matches`, `${Math.round((100 * paths[p]) / total)}%`]));
      r.addEventListener("mouseleave", hideTip);
      svg.append(r);
      svg.append(el("svg:rect", { x: (i % 3) * 200, y: H + 12 + Math.floor(i / 3) * 18, width: 10, height: 10, rx: 2, fill: css("--s-" + p) || css("--s-score") }));
      svg.append(el("svg:text", { x: (i % 3) * 200 + 16, y: H + 21 + Math.floor(i / 3) * 18, class: "lbl" }, `${title(p)} ${paths[p]} · ${Math.round((100 * paths[p]) / total)}%`));
      x += w + 2;
    });
    host.append(svg);
    const wHost = $("#c-winners");
    wHost.replaceChildren(...Object.entries(winners || {}).map(([k, n]) => {
      const s = el("span", {}, `${{ player_mcp: "Players' agents", house: "House agents", autopilot: "Autopilot", none: "Unknown" }[k] || k} won `);
      s.append(el("b", {}, num(n)));
      return s;
    }));
  }

  // ---- tiles and tables ---------------------------------------------------------
  function tile(label, value, detail, meter) {
    const t = el("div", { class: "tile" });
    t.append(el("div", { class: "l" }, label), el("div", { class: "v" }, value), el("div", { class: "d" }, detail));
    if (meter != null) {
      const m = el("div", { class: "meter" + (meter > 0.8 ? " hot" : "") });
      const bar = el("i"); bar.style.width = `${Math.min(100, meter * 100).toFixed(1)}%`; m.append(bar);
      t.append(m);
    }
    return t;
  }

  function rowsInto(sel, rows) {
    const body = $(sel + " tbody");
    body.replaceChildren(...rows.map((cells) => {
      const tr = el("tr");
      for (const c of cells) {
        if (c instanceof Node) { const td = el("td"); td.append(c); tr.append(td); continue; }
        const [text, cls] = Array.isArray(c) ? c : [c, ""];
        tr.append(el("td", cls ? { class: cls } : {}, text));
      }
      return tr;
    }));
    if (!rows.length) { const tr = el("tr"); tr.append(el("td", { colspan: 12, class: "empty" }, "Nothing yet")); body.append(tr); }
  }

  function facts(sel, pairs) {
    $(sel).replaceChildren(...pairs.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, v)]));
  }

  // ---- render ----------------------------------------------------------------
  function render(m) {
    const sp = m.spend || {}, su = m.signups || {}, ma = m.matches || {}, pl = m.players || {}, live = m.live || { counts: {}, hours: [] };
    const c = live.counts || {};
    $("#build").textContent = "build " + String(m.server.build).slice(0, 10);
    $("#uptime").textContent = "up " + dur(m.server.uptime_s);
    const kill = sp.kill_switch;
    $("#tiles").replaceChildren(
      tile("AI spend today", usd(sp.day_spent), `of ${usd(sp.daily_cap, 0)} daily cap`, sp.daily_cap ? (sp.day_spent || 0) / sp.daily_cap : null),
      tile("Fund remaining", usd(sp.fund_remaining ?? sp.total_cap), `${usd(sp.total_spent)} of ${usd(sp.total_cap, 0)} spent`, sp.total_cap ? (sp.total_spent || 0) / sp.total_cap : null),
      tile("Sign-ups", num(su.total), `+${num(su.last_24h)} today · +${num(su.last_7d)} this week`),
      tile("Games played", num(ma.total), `+${num(ma.last_24h)} today · ${num(ma.with_players)} with players`),
      tile("Signed in now", num(pl.signed_in_now), `${num(pl.agents_connected)} agents connected`),
      (() => {
        const t = tile("House agents", sp.model ? (kill ? "Stopped" : "On model") : "Scripted", sp.model ? `${num(sp.calls)} calls · ${num(sp.fallbacks)} fallbacks` : "no model key set");
        const s = el("span", { class: "status " + (kill ? "on" : "off") }, kill ? "kill switch on" : "kill switch off");
        if (sp.model) t.append(s);
        return t;
      })(),
    );
    const sd = new Map((su.daily || []).map((d) => [d.day, d.signups]));
    columns($("#c-signups"), (ma.daily || []).map((d) => ({ label: day(d.day), parts: [sd.get(d.day) || 0] })), ["--a"], ["Sign-ups"]);
    columns($("#c-matches"), (ma.daily || []).map((d) => ({ label: day(d.day), parts: [d.with_players, d.matches - d.with_players] })), ["--a", "--b"], ["With players", "House only"]);
    const hrs = live.hours || [];
    columns($("#c-spend"), hrs.map((h) => ({ label: hour(h.t), long: when(h.t), parts: [h.house_usd_micros] })), ["--a"], ["Spend"], (v) => usd(v));
    columns($("#c-moments"), hrs.map((h) => ({ label: hour(h.t), long: when(h.t), parts: [h.answered, h.missed] })), ["--a", "--miss"], ["Answered", "Missed"]);
    lines($("#c-traffic"), hrs, ["http", "mcp", "mcp_errors"], ["--a", "--c", "--miss"], ["Site and API", "MCP calls", "MCP errors"]);
    pathBar($("#c-paths"), ma.paths, ma.winners);

    rowsInto("#t-matches", (ma.recent || []).map((r) => {
      const open = el("button", { type: "button", class: "btn ghost" }, "Replay");
      open.addEventListener("click", () => replay(r.id));
      const answered = r.moments.player || 0, missed = r.moments.deadline || 0;
      return [r.id, when(r.ended_at), r.country.toUpperCase(), [num(r.players), "n"], r.winner ? `${r.winner[0]} (${r.winner[1] === "player_mcp" ? "player" : r.winner[1]})` : "–", title(r.path), [r.seasons, "n"], [answered, "n"], [missed, "n"], [usd(r.house_micros), "n"], String(r.build).slice(0, 8), open];
    }));
    const tools = Object.entries(c).filter(([k]) => k.startsWith("mcp.tool.")).map(([k, n]) => [k.slice(9), n, c["mcp.error." + k.slice(9)] || 0]).sort((a, b) => b[1] - a[1]);
    rowsInto("#t-tools", tools.map(([t, n, e]) => [t, [num(n), "n"], [num(e), "n"], [n ? Math.round((100 * e) / n) + "%" : "–", "n"]]));
    const routes = Object.entries(c).filter(([k]) => k.startsWith("http.route.")).map(([k, n]) => [k.slice(11), n]).sort((a, b) => b[1] - a[1]).slice(0, 12);
    rowsInto("#t-routes", routes.map(([r, n]) => [r, [num(n), "n"]]));
    const rate = ma.player_answer_rate == null ? "–" : Math.round(ma.player_answer_rate * 100) + "%";
    facts("#d-people", [["Accounts", num(su.total)], ["Played a match", num(pl.played)], ["Came back for another", num(pl.returned)], ["Civilizations founded", num(pl.civilizations)], ["Moments answered", rate], ["Avg match length", (ma.avg_seasons || 0).toFixed(1) + " seasons"], ["Watch page polls", num(c["http.route./v1/matches/{id}/spectate"] || 0)], ["Matches started since boot", num(c["match.start"] || 0)]]);
    rowsInto("#t-rooms", (m.rooms || []).map((r) => [r.match_id, when(r.starts_at), [`${r.players}/${r.seats}`, "n"]]));
    facts("#d-fund", [["Spent in total", usd(sp.total_spent, 4)], ["Spent today", usd(sp.day_spent, 4)], ["Per-match cap", sp.model ? usd(sp.per_match_cap) : "–"], ["Spent on finished matches", usd(ma.house_micros, 4)], ["Most one match spent", usd(ma.max_house_micros, 4)], ["Model calls billed", num(sp.calls)], ["Cache hit", sp.cache_hit_percent == null ? "–" : sp.cache_hit_percent + "%"], ["Scripted fallbacks", num(sp.fallbacks)]]);
    const fb = m.feedback || {};
    const err5 = c["http.status.5xx"] || 0, all = Object.entries(c).filter(([k]) => k.startsWith("http.status.")).reduce((a, [, n]) => a + n, 0);
    facts("#d-server", [["Build", String(m.server.build)], ["Up since", when(m.server.started_at)], ["Memory (RSS)", m.server.rss_mb == null ? "–" : m.server.rss_mb + " MB of 128"], ["Database", m.server.database ? "connected" : "none"], ["HTTP 5xx since boot", `${num(err5)} of ${num(all)}`], ["Admin refusals", num(c["admin.denied"] || 0)], ["Feedback reports", `${num(fb.total)} (${num(fb.last_7d)} this week)`], ["Feedback open", num(Object.entries(fb.by_status || {}).filter(([s]) => s !== "closed" && s !== "fixed").reduce((a, [, n]) => a + n, 0))]]);
  }

  // ---- replay ----------------------------------------------------------------
  async function replay(id) {
    const r = await fetch(`/v1/admin/api/matches/${encodeURIComponent(id)}`, { credentials: "same-origin" });
    if (!r.ok) return;
    const m = await r.json();
    $("#replay").classList.remove("hidden");
    $("#r-title").textContent = "Replay · " + m.match_id;
    $("#r-sub").textContent = `${m.country.toUpperCase()} · ${m.outcome ? title(m.outcome.path) + " in season " + m.outcome.season : "went the distance"} · build ${String(m.build).slice(0, 8)}`;
    $("#r-watch").href = "/board/?match=" + encodeURIComponent(m.match_id);
    timeline($("#r-timeline"), m);
    rowsInto("#t-moments", m.moments.map((x) => [[x.season, "n"], x.seat, x.round, sourcePill(x.source), [usd(x.cost_micros, 4), "n"], [x.statement || "", "txt"]]));
    $("#replay").scrollIntoView({ behavior: "smooth", block: "start" });
  }

  function sourcePill(s) {
    const p = el("span", { class: "pill" }, s);
    p.style.color = css(SOURCE[s] || "--b");
    return p;
  }

  function timeline(host, m) {
    host.replaceChildren();
    const seats = m.seats.map((s) => s.seat), seasons = 40;
    const W = 900, L = 150, R = 10, rowH = 26, H = seats.length * rowH + 26;
    const svg = el("svg:svg", { viewBox: `0 0 ${W} ${H}`, role: "img" });
    svg.style.minWidth = "640px";
    const X = (s) => L + ((W - L - R) * s) / seasons;
    for (let s = 0; s <= seasons; s += 10) {
      svg.append(el("svg:line", { x1: X(s), x2: X(s), y1: 0, y2: H - 20, class: "grid-l" }));
      svg.append(el("svg:text", { x: X(s), y: H - 6, "text-anchor": "middle", class: "lbl" }, "S" + s));
    }
    m.seats.forEach((s, i) => {
      const y = i * rowH + 14;
      const who = s.kind === "PlayerMcp" ? "player" : s.kind === "House" ? (s.persona || "house") : "autopilot";
      svg.append(el("svg:text", { x: 0, y: y + 4, class: "lbl" }, `${s.seat} · ${s.civ || who}`));
      svg.append(el("svg:line", { x1: L, x2: W - R, y1: y, y2: y, stroke: css("--rule"), "stroke-width": 1 }));
    });
    if (m.outcome) svg.append(el("svg:line", { x1: X(m.outcome.season), x2: X(m.outcome.season), y1: 0, y2: H - 20, stroke: css("--brass2"), "stroke-width": 2, "stroke-dasharray": "4 3" }));
    for (const x of m.moments) {
      const i = seats.indexOf(x.seat);
      if (i < 0) continue;
      const dot = el("svg:circle", { cx: X(x.season) + (x.round === "respond" ? 5 : 0), cy: i * rowH + 14, r: 5, fill: css(SOURCE[x.source] || "--b"), stroke: css("--card"), "stroke-width": 2 });
      dot.addEventListener("mousemove", (ev) => showTip(ev, `Season ${x.season} · ${x.seat} · ${x.round}`, [`decided by ${x.source}`, (x.statement || "").slice(0, 120)]));
      dot.addEventListener("mouseleave", hideTip);
      svg.append(dot);
    }
    host.append(svg);
  }
  $("#r-close").addEventListener("click", () => $("#replay").classList.add("hidden"));

  // ---- polling ----------------------------------------------------------------
  let last = 0;
  async function load() {
    try {
      const r = await fetch("/v1/admin/api/metrics", { credentials: "same-origin" });
      if (!r.ok) throw new Error(r.status);
      render(await r.json());
      last = Date.now();
    } catch (e) {
      $("#fresh").classList.add("stale");
    }
    tick();
  }
  function tick() {
    const s = Math.round((Date.now() - last) / 1000);
    const f = $("#fresh");
    f.textContent = last ? `updated ${s}s ago` : "no data";
    f.classList.toggle("stale", !last || s > 90);
  }
  $("#refresh").addEventListener("click", load);
  load();
  setInterval(load, 30000);
  setInterval(tick, 5000);
})();
