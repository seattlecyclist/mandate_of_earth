// Spoils of war and the watch party: what a finished match gives the player to keep and to share, and the
// live board's way out to the browser. The war poster is drawn here from the final map; files go through the
// host's ui/download-file (sandboxed views can't download any other way) and links through ui/open-link,
// always to mandateofearth.com: our /share page hands off to X, LinkedIn, Bluesky and Threads, so the view
// never opens a third-party site itself. Every control is feature-detected and hidden when the host lacks it.
import { world as usWorld } from "moe-data:us";
import { makeGrid } from "../../../site/board/js/hex.js";
import { esc, seatColor } from "./dom.js";

export const SITE = "https://mandateofearth.com";
/** The fixed opening of every invite post (crates/mcp-gateway/src/social.rs INTRO). */
export const INTRO = "I'm playing Mandate of Earth. Take a seat in my next match:";
export const PLATFORMS = [["x", "X"], ["linkedin", "LinkedIn"], ["bluesky", "Bluesky"], ["threads", "Threads"]];
const PATH = { dominion: "military conquest", ascendancy: "science", renown: "culture", prosperity: "the economy", concord: "diplomacy" };
const PLEDGE = { keep_every_pact: "Keep every pact", never_declare_war: "Never declare war" };
import { COUNTRY } from "./countries.js";
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : "");

/** Percent-encode like the gateway's share_page: everything but A-Z a-z 0-9 - _ . ~ */
export const enc = (v) => encodeURIComponent(String(v ?? "")).replace(/[!'()*]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
/** Whether a URL is ours to open: https on mandateofearth.com exactly, no credentials or port. */
export function ours(url) {
  try { const u = new URL(url); return u.protocol === "https:" && u.hostname === "mandateofearth.com" && !u.port && !u.username && !u.password; } catch { return false; }
}
/** The website's Share page for this match, as share_invite's fallback builds it. */
export const shareUrl = ({ matchId, platform = "", intro = INTRO, agent = "" }) =>
  `${SITE}/share?match=${enc(matchId)}&room=${enc(matchId)}&platform=${enc(platform)}&intro=${enc(intro)}&agent=${enc(agent)}`;
/** The public watch page: the server's watch_url when it is ours, else built from the match id. */
export const watchUrl = (matchId, given) => (given && ours(given) ? given : `${SITE}/board/?match=${enc(matchId)}`);
export const replayUrl = (matchId, given) => (given && ours(given) ? given : `${watchUrl(matchId)}&replay=1`);
/** A safe file-name part: lower case letters, digits, dot, dash. */
export const slug = (s) => String(s ?? "").toLowerCase().replace(/[^a-z0-9.-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 60) || "match";
/** Standard base64 of bytes (no data: prefix). */
export function base64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s);
}
/** ui/download-file contents: one embedded resource per file, named by file:///name, as text or a base64 blob. */
export const downloadContents = (files) => files.map((f) => ({
  type: "resource",
  resource: { uri: `file:///${f.name}`, mimeType: f.mimeType, ...(f.blob != null ? { blob: f.blob } : { text: f.text }) },
}));
/** Which spoils controls this host supports. */
export const controls = (caps = {}) => ({ download: !!caps.downloadFile, links: !!caps.openLinks });

/** The line for the share page's "your agent's line" (140 characters, no links). */
export function resultLine(r) {
  const who = r.winner ? (r.winner === r.me ? "I won" : `${cap(r.winner)} won`) : "The match is over";
  const how = r.winner ? (r.path ? ` by ${PATH[r.path] || r.path}` : " on score") : "";
  return `${who}${how}${r.season ? ` in season ${r.season}` : ""}${r.me && r.winner !== r.me ? `. I played ${r.me}` : ""}.`.slice(0, 140);
}
export const headline = (r) => (r.winner ? `${cap(r.winner)} won${r.path ? ` by ${PATH[r.path] || r.path}` : " on score"}` : "The match is over");
export const files = (r) => ({
  poster: `war-poster-${slug(r.matchId)}.png`,
  replay: `replay-${slug(r.matchId)}.json`,
  charter: r.charter ? `charter-${slug(r.civ || r.me)}.md` : null,
});

/** The charter as Markdown, as the player wrote it. */
export function charterMd(r) {
  const c = r.charter;
  if (!c) return "";
  const lines = [`# Charter: ${r.civ || cap(r.me) || "my civilization"}`, "", `Match ${r.matchId} · ${resultLine(r)}`, ""];
  if (c.victory) lines.push(`- Victory path: ${c.victory}${PATH[c.victory] ? ` (${PATH[c.victory]})` : ""}`);
  if (c.risk != null) lines.push(`- Risk: ${c.risk} of 5`);
  for (const p of c.pledges || []) lines.push(`- Pledge: ${PLEDGE[p] || p.replace(/^no_region_below:(\d+)/, "No region below $1").replace(/_/g, " ")}`);
  lines.push("", "## Brief", "", String(c.brief || "").trim(), "", `Played on ${SITE.replace("https://", "")}`, "");
  return lines.join("\n");
}
/** The result as plain text, for hosts that can't save files. */
export function summaryText(r) {
  const rows = (r.standings || []).map((s) => `#${s.place} ${s.seat}${s.seat === r.me ? " (you)" : ""}${s.regions != null ? ` · ${s.regions} regions` : ""}`);
  return [`Mandate of Earth · ${COUNTRY[String(r.matchId).split("-")[0]] || "Match"} · ${r.matchId}`, resultLine(r), "", ...rows, "", `Replay: ${replayUrl(r.matchId, r.replayUrl)}`, ...(r.charter ? ["", charterMd(r)] : [])].join("\n");
}

// ---- the war poster: 1200 x 630, the final map with the result ----
// The poster draws the match's country: the US unless the view hands over another (board.js current().world).
let world, grid, abbrs, land = null;
/** Draw posters on this board world from now on. */
export function posterWorld(next) { world = next; grid = makeGrid(world.grid); abbrs = world.states.map((s) => s.abbr); land = null; }
posterWorld(usWorld);
function bounds() {
  if (land) return land;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (let i = 0; i < grid.size; i++) if (world.owner[i] >= 0) { const x = grid.cx(i), y = grid.cy(i); x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
  return (land = [x0 - grid.R, y0 - grid.R, x1 + grid.R, y1 + grid.R]);
}
function drawMap(c, owners, me, [bx, by, bw, bh]) {
  const [x0, y0, x1, y1] = bounds(), k = Math.min(bw / (x1 - x0), bh / (y1 - y0));
  const ox = bx + (bw - (x1 - x0) * k) / 2 - x0 * k, oy = by + (bh - (y1 - y0) * k) / 2 - y0 * k;
  const paths = new Map(), borders = new Path2D(), seatEdge = new Map();
  const seatOf = (i) => (world.owner[i] >= 0 ? owners[abbrs[world.owner[i]]] || "" : null);
  for (let i = 0; i < grid.size; i++) {
    if (world.owner[i] < 0) continue;
    const s = seatOf(i), x = ox + grid.cx(i) * k, y = oy + grid.cy(i) * k;
    if (!paths.has(s)) paths.set(s, new Path2D());
    const p = paths.get(s);
    p.moveTo(x + grid.corners[0][0] * k * 1.04, y + grid.corners[0][1] * k * 1.04);
    for (let d = 1; d < 6; d++) p.lineTo(x + grid.corners[d][0] * k * 1.04, y + grid.corners[d][1] * k * 1.04);
    p.closePath();
    for (let d = 0; d < 6; d++) {
      const j = grid.neighbour(i, d);
      if (j < 0 || world.owner[j] === world.owner[i]) continue;
      const [ax, ay] = grid.corners[d], [qx, qy] = grid.corners[(d + 1) % 6];
      const t = j >= 0 && world.owner[j] >= 0 && seatOf(j) === s ? borders : (seatEdge.get(s) || seatEdge.set(s, new Path2D()).get(s));
      t.moveTo(x + ax * k, y + ay * k); t.lineTo(x + qx * k, y + qy * k);
    }
  }
  for (const [s, p] of paths) { c.fillStyle = s ? seatColor(s) : "#33463a"; c.globalAlpha = s ? (s === me ? 0.92 : 0.72) : 1; c.fill(p); }
  c.globalAlpha = 1; c.lineCap = "round";
  c.strokeStyle = "rgba(10,14,11,.45)"; c.lineWidth = 1; c.stroke(borders);
  for (const [, p] of seatEdge) { c.strokeStyle = "rgba(10,14,11,.9)"; c.lineWidth = 2.2; c.stroke(p); }
}
/** Draw the war poster for result `r` into a 1200 x 630 canvas. */
export function drawPoster(canvas, r) {
  canvas.width = 1200; canvas.height = 630;
  const c = canvas.getContext("2d"), owners = r.owners || {};
  c.fillStyle = "#132019"; c.fillRect(0, 0, 1200, 630);
  c.strokeStyle = "#b98a2e"; c.lineWidth = 2; c.strokeRect(16, 16, 1168, 598);
  const country = COUNTRY[String(r.matchId).split("-")[0]] || "Match";
  c.fillStyle = "#d9b25e"; c.font = '500 18px "IBM Plex Mono", monospace';
  c.fillText(`MANDATE OF EARTH · ${country.toUpperCase()} · MATCH ${String(r.matchId).toUpperCase()}`, 44, 62);
  c.fillStyle = "#eef2ea"; c.font = '700 62px "Barlow Condensed", "Arial Narrow", sans-serif';
  c.fillText(headline(r).toUpperCase(), 44, 124, 1110);
  c.fillStyle = "#a9b8ac"; c.font = '500 20px "IBM Plex Mono", monospace';
  c.fillText(r.season ? `SEASON ${r.season} OF 40` : "FINAL", 44, 158);
  c.fillStyle = "#0d1a14"; c.fillRect(44, 180, 760, 400);
  if (Object.keys(owners).length) drawMap(c, owners, r.me, [56, 190, 736, 380]);
  else { c.fillStyle = "#7f9687"; c.font = '500 16px "IBM Plex Mono", monospace'; c.fillText("THE FINAL MAP WASN'T AVAILABLE", 300, 384); }
  // Right column: your bloc, then the standings.
  let y = 206;
  c.fillStyle = "#7f9687"; c.font = '500 15px "IBM Plex Mono", monospace'; c.fillText("YOUR BLOC", 836, y);
  y += 40;
  if (r.me) { c.fillStyle = seatColor(r.me); c.fillRect(836, y - 24, 26, 26); }
  c.fillStyle = "#eef2ea"; c.font = '700 34px "Barlow Condensed", "Arial Narrow", sans-serif';
  c.fillText(((r.civ ? `${r.civ} · ` : "") + (r.me || "spectator")).toUpperCase(), r.me ? 874 : 836, y, 300);
  y += 50;
  c.fillStyle = "#7f9687"; c.font = '500 15px "IBM Plex Mono", monospace'; c.fillText("FINAL STANDINGS", 836, y);
  for (const s of (r.standings || []).slice(0, 4)) {
    y += 40;
    c.fillStyle = seatColor(s.seat); c.fillRect(836, y - 18, 18, 18);
    c.fillStyle = s.seat === r.me ? "#eef2ea" : "#a9b8ac"; c.font = '600 20px "IBM Plex Mono", monospace';
    c.fillText(`#${s.place} ${String(s.seat).toUpperCase()}${s.seat === r.me ? " (YOU)" : ""}`, 866, y);
    if (s.regions != null) { c.textAlign = "right"; c.fillText(`${s.regions}`, 1156, y); c.textAlign = "start"; }
  }
  c.fillStyle = "#d9b25e"; c.font = '700 30px "Barlow Condensed", "Arial Narrow", sans-serif';
  c.textAlign = "right"; c.fillText("MANDATEOFEARTH.COM", 1156, 578); c.textAlign = "start";
  return canvas;
}
const pngBase64 = (canvas) => canvas.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");

// ---- the views' controls ----
const CSS = `.spoils{margin-top:14px;display:grid;gap:10px}.spoils .poster{width:100%;height:auto;border:1px solid var(--rule);border-radius:4px;display:block}
.spoils fieldset{border:1px solid var(--rule);border-radius:4px;padding:8px 12px;margin:0}.spoils legend{padding:0 4px}
.spoils label{display:flex;gap:10px;align-items:center;min-height:44px;font:13px var(--mono);color:var(--ink)}.spoils label input{width:20px;height:20px;accent-color:var(--brass)}
.spoils label .k{margin-left:auto;text-align:right}.spoils textarea{min-height:160px;font:12px/1.5 var(--mono)}
.spoils button,.party button{min-height:44px}.share{display:flex;flex-wrap:wrap;gap:8px}.dest{font:11px/1.4 var(--mono);color:var(--dim);overflow-wrap:anywhere;margin:2px 0}
.spoils input[readonly]{font:12px var(--mono)}.party{margin-top:12px;display:grid;gap:6px}.party .acts{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:10px}
body.superseded .party,body.superseded .spoils,body.over .party{display:none}`;
function style() {
  if (document.getElementById("endgame-css")) return;
  const s = document.createElement("style"); s.id = "endgame-css"; s.textContent = CSS; document.head.append(s);
}
const bare = (u) => u.replace(/^https:\/\//, "");
/** Open one of our URLs from a click; refuses anything off mandateofearth.com. */
async function open(app, url, say) {
  if (!ours(url)) return say?.("That link isn't on mandateofearth.com, so it wasn't opened.");
  try { const r = await app.openLink(url); if (r?.isError) say?.(`Not opened. The link is ${bare(url)}`); }
  catch { say?.(`Couldn't open it here. The link is ${bare(url)}`); }
}
/** The host's capabilities once the bridge is up (the view may mount before it). */
function whenApp(get, f, tries = 50) {
  const a = get();
  if (a) return f(a);
  if (tries > 0) setTimeout(() => whenApp(get, f, tries - 1), 100);
}

/**
 * Mount the spoils into `root` (appended): the war poster, the downloads (or copyable text where the host can't
 * save files) and share links. opts: { app: () => bridge, result: () => r, replayText?: () => string,
 * superseded?: () => bool }. r: { matchId, winner, path, season, me, civ, charter, standings: [{place, seat,
 * regions}], owners: {AB: seat}, watchUrl, replayUrl }. Returns { refresh() } to redraw the poster.
 */
export function spoils(root, opts) {
  style();
  const r0 = opts.result(), names = files(r0);
  const box = document.createElement("section");
  box.className = "spoils";
  box.innerHTML = `<h3>Spoils of war</h3><canvas class="poster" width="1200" height="630" role="img" aria-label="War poster: ${esc(headline(r0))}"></canvas><div class="sp-body"></div>`;
  root.append(box);
  const preview = box.querySelector(".poster");
  let sig = "";
  const refresh = () => { const r = opts.result(), s = Object.keys(r.owners || {}).length; if (String(s) !== sig) { sig = String(s); drawPoster(preview, r); } };
  (document.fonts?.ready || Promise.resolve()).then(refresh);
  // The final map can arrive a moment after the result (the spectate feed); redraw once it does.
  let waits = 0; const t = setInterval(() => { refresh(); if (sig !== "0" || ++waits > 60) clearInterval(t); }, 1000);
  let replay = null;
  const getReplay = async (app) => {
    if (opts.replayText) return opts.replayText();
    if (replay) return replay;
    const res = await app.call("get_replay", { match_id: r0.matchId });
    const text = !res?.isError && (res?.content || []).find((c) => c.type === "text")?.text;
    try { JSON.parse(text); return (replay = text); } catch { return null; }
  };
  whenApp(opts.app, (app) => {
    const can = controls(app.hostCapabilities?.() || {}), r = opts.result();
    if (can.download && !opts.replayText) getReplay(app).catch(() => {}); // fetched ahead, so the click sends at once
    box.querySelector(".sp-body").innerHTML = spoilsHtml(r, can);
    const st = (t, kind = "") => { const e = box.querySelector("#sp-st") || box.querySelector("#sp-sh"); if (e) { e.textContent = t; e.className = "status " + kind; } };
    let busy = false;
    box.querySelector("#sp-dl")?.addEventListener("click", async (ev) => {
      if (busy || opts.superseded?.()) return;
      const want = [...box.querySelectorAll("input[data-f]:checked")].map((i) => i.dataset.f);
      if (!want.length) return st("Pick at least one file.");
      busy = true; ev.target.disabled = true; st("Waiting for you to confirm the download…");
      const cur = opts.result(), out = [], missing = [];
      try {
        if (want.includes("poster")) out.push({ name: names.poster, mimeType: "image/png", blob: pngBase64(drawPoster(document.createElement("canvas"), cur)) });
        if (want.includes("replay")) { const t = await getReplay(app).catch(() => null); t ? out.push({ name: names.replay, mimeType: "application/json", text: t }) : missing.push("the replay isn't ready yet"); }
        if (want.includes("charter") && cur.charter) out.push({ name: names.charter, mimeType: "text/markdown", text: charterMd(cur) });
        if (!out.length) st(`Nothing to save: ${missing.join(", ")}. Try again in a moment.`, "bad");
        else {
          const res = await app.downloadFile(downloadContents(out));
          st(res?.isError ? "Download didn't finish." : `Download started: ${out.length} file${out.length > 1 ? "s" : ""}.${missing.length ? ` Not included: ${missing.join(", ")}.` : ""}`, res?.isError ? "bad" : "ok");
        }
      } catch { st("The download couldn't be confirmed.", "bad"); }
      busy = false; ev.target.disabled = false;
    });
    wireShare(box, app, r, can, opts);
  });
  return { refresh };
}

/** The spoils controls for result `r` on a host that can (`controls()`): checkboxes and one Download button, or
 * the result as text to copy where the host can't save files; then the share links. */
export function spoilsHtml(r, can) {
  const names = files(r);
  const items = [["poster", names.poster, "PNG · the final map"], ["replay", names.replay, "Signed match log"], ...(names.charter ? [["charter", names.charter, "Your charter"]] : [])];
  return (can.download
    ? `<fieldset><legend class="k">Save to your device</legend>${items.map(([k, n, what]) => `<label><input type="checkbox" data-f="${k}" checked>${esc(n)}<span class="k">${what}</span></label>`).join("")}</fieldset>
        <p class="row"><button class="primary" id="sp-dl">Download</button><span class="status" id="sp-st" role="status"></span></p>`
    : `<p class="k">Claude can't save files here. Copy the result instead:</p><textarea readonly aria-label="The result as text">${esc(summaryText(r))}</textarea>`) + shareHtml(r, can);
}

function shareHtml(r, can) {
  const link = replayUrl(r.matchId, r.replayUrl);
  return `<h3>Share the result</h3><p class="k">Each opens mandateofearth.com/share, where you sign in and approve the exact post. Nothing is posted without you.</p>
    ${can.links ? `<div class="share">${PLATFORMS.map(([p, n]) => `<button data-p="${p}">${n}</button>`).join("")}<button id="sp-copy">Copy link</button></div>
    <p class="dest" id="sp-dest">Opens ${esc(bare(shareUrl({ matchId: r.matchId, platform: "x", agent: resultLine(r) })))}</p>` : `<p class="k">Open this page to share: </p><input type="text" readonly value="${esc(shareUrl({ matchId: r.matchId, agent: resultLine(r) }))}" aria-label="Share page">`}
    <p class="row"><input type="text" readonly id="sp-link" value="${esc(link)}" aria-label="Link to this match's replay"></p><span class="status" id="sp-sh" role="status"></span>`;
}
function wireShare(box, app, r, can, opts) {
  const say = (t) => { box.querySelector("#sp-sh").textContent = t; };
  for (const b of box.querySelectorAll("[data-p]")) {
    const url = shareUrl({ matchId: r.matchId, platform: b.dataset.p, agent: resultLine(opts.result()) });
    const show = () => { box.querySelector("#sp-dest").textContent = `Opens ${bare(url)}`; };
    b.addEventListener("pointerenter", show); b.addEventListener("focus", show);
    b.addEventListener("click", () => { if (!opts.superseded?.()) { show(); open(app, url, say); } });
  }
  box.querySelector("#sp-copy")?.addEventListener("click", async () => {
    const input = box.querySelector("#sp-link");
    try { await navigator.clipboard.writeText(input.value); say("Copied the replay link."); }
    catch { input.select(); say(document.execCommand?.("copy") ? "Copied the replay link." : "Select the link above and copy it."); }
  });
}

/** The watch party's two buttons, each over its destination; only the destinations where links can't open. */
export const partyHtml = (watch, friends, can) => `<h3>Watch party</h3><p>Share this match while it's live. Friends see the same board, no account needed.</p>
  <div class="acts"><div>${can.links ? `<button class="primary" id="wp-watch">Watch in browser</button>` : ""}<p class="dest">${esc(bare(watch))}</p></div>
  <div>${can.links ? `<button id="wp-friends">Bring friends</button>` : ""}<p class="dest">${esc(bare(friends))}</p></div></div><span class="status" id="wp-st" role="status"></span>`;

/**
 * The watch party on the live board: "Watch in browser" and "Bring friends", each showing where it goes. Mounted
 * before `before`; hidden until set() names a match, on superseded boards and once the match is over.
 * opts: { app: () => bridge, superseded?: () => bool }. Returns { set(matchId, watchUrl) }.
 */
export function watchParty(before, opts) {
  style();
  const box = document.createElement("section");
  box.className = "party panel"; box.hidden = true;
  before.before(box);
  let at = null;
  return {
    set(matchId, given) {
      if (!matchId) return;
      const watch = watchUrl(matchId, given || (at?.matchId === matchId ? at.watch : null));
      if (at && at.matchId === matchId && at.watch === watch) return;
      at = { matchId, watch };
      whenApp(opts.app, (app) => {
        const friends = shareUrl({ matchId });
        box.innerHTML = partyHtml(watch, friends, controls(app.hostCapabilities?.() || {}));
        const say = (t) => { box.querySelector("#wp-st").textContent = t; };
        box.querySelector("#wp-watch")?.addEventListener("click", () => { if (!opts.superseded?.()) open(app, watch, say); });
        box.querySelector("#wp-friends")?.addEventListener("click", () => { if (!opts.superseded?.()) open(app, friends, say); });
        box.hidden = false;
      });
    },
  };
}

/** The spoils result from a replay record (the signed log's body), its last frame and the player's seat. */
export function fromReplay(rec, frames, me) {
  const last = frames[frames.length - 1]?.owners || {}, held = {};
  for (const s of Object.values(last)) if (s) held[s] = (held[s] || 0) + 1;
  const o = rec.outcome;
  return {
    matchId: rec.match_id, me, owners: last, winner: o ? rec.seats[o.winner]?.seat : rec.seats[rec.standings[0]?.bloc]?.seat,
    path: o?.path || null, season: o?.season || frames.length || null,
    standings: rec.standings.map((st) => ({ place: st.place, seat: rec.seats[st.bloc]?.seat, regions: held[rec.seats[st.bloc]?.seat] ?? null })),
  };
}
