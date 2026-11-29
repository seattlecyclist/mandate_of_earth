// World (ui://charter/world, opened by get_world): every country in play on a world map, coloured by the
// civilization holding it this era, with the dominance board and influence shares per country.
import { connect, resultData, resultError } from "../../lib/bridge.js";
import { $, esc } from "../../lib/dom.js";
import { countries, W, H } from "moe-data:earth";

// Game country ids to ISO 3166 numeric ids in the Natural Earth data; names are the fallback.
const ISO = { us: "840", brazil: "076", canada: "124", mexico: "484", india: "356", china: "156", nigeria: "566", germany: "276", france: "250", japan: "392", australia: "036" };
const HEX = /^#[0-9a-f]{6}$/i;
let app = null, w = null;

const status = (t, kind = "") => { $("#status").textContent = t; $("#status").className = "status " + kind; };
const colour = (civ) => (HEX.test(w?.civs?.[civ]?.color || "") ? w.civs[civ].color : "#8a9a8e");
const emblem = (civ) => esc(String(w?.civs?.[civ]?.emblem || "").slice(0, 4));
const pct = (p) => (p / 10).toFixed(p < 100 ? 1 : 0) + "%";
const civName = (civ) => (civ === w.you ? "You · " : "") + esc(civ);

// The map: draw once, then mark the countries in play and fill each held one with its holder's colour.
const svg = $("#map");
const top = H * 0.04, bottom = H * 0.84; // Antarctica is left out, so crop the empty south
svg.setAttribute("viewBox", `0 ${top} ${W} ${bottom - top}`);
svg.innerHTML = countries.map((c, i) => `<path data-i="${i}" d="${c.d}"><title>${esc(c.name)}</title></path>`).join("");
const paths = [...svg.querySelectorAll("path")];
const pathFor = (c) => paths.find((p) => { const n = countries[+p.dataset.i]; return n.n3 === ISO[c.id] || n.name === c.name; });

function until(t) {
  const s = Math.max(0, Math.round(t - Date.now() / 1000)), d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600);
  return d ? `${d}d ${h}h` : `${h}h ${Math.floor((s % 3600) / 60)}m`;
}

function show(data) {
  w = data;
  const era = w.era || {};
  $("#kicker").textContent = `Mandate of Earth · World${era.id ? " · Era " + era.id : ""}`;
  $("#era").textContent = era.ends_at ? `This era ends in ${until(era.ends_at)}. A civilization holds a country when it has the largest influence share there this era.` : $("#era").textContent;
  for (const p of paths) { p.removeAttribute("class"); p.style.fill = ""; }
  const list = w.countries || [];
  for (const c of list) {
    const p = pathFor(c);
    if (!p) continue;
    p.dataset.c = c.id;
    p.classList.add("play");
    if (c.holder) { p.classList.add("held"); p.style.fill = colour(c.holder); }
  }
  const dom = w.dominance || [];
  $("#dominance").innerHTML = dom.length
    ? `<tr><td class="k">#</td><td class="k">Civilization</td><td class="k n">Dominance</td><td class="k n">Holds</td></tr>` + dom.map((d) =>
      `<tr class="${d.civ === w.you ? "you" : ""}"><td class="n">${d.rank}</td><td><span class="sw" style="background:${colour(d.civ)}"></span>${emblem(d.civ)} ${civName(d.civ)}</td><td class="n">${pct(d.score_permille)}</td><td class="n">${d.countries}</td></tr>`).join("")
    : `<tr><td class="empty">No one holds a country yet. Win matches to build influence.</td></tr>`;
  $("#countries").innerHTML = list.map((c) => {
    const shares = (c.shares || []).slice(0, 4), rest = Math.max(0, 1000 - shares.reduce((a, s) => a + s.share_permille, 0));
    return `<div class="country" data-c="${esc(c.id)}"><h4>${esc(c.name)}<small>${c.holder ? "Held by " + civName(c.holder) : "Unheld"} · ${c.matches ?? 0} matches</small></h4>
      <div class="bar">${shares.map((s) => `<i style="width:${s.share_permille / 10}%;background:${colour(s.civ)}" title="${esc(s.civ)}"></i>`).join("")}<i style="width:${rest / 10}%"></i></div>
      <div class="shares">${shares.length ? shares.map((s) => `${civName(s.civ)} ${pct(s.share_permille)}`).join(" · ") : "No influence yet."}</div>
      <button data-play="${esc(c.id)}">Play for ${esc(c.name)}</button></div>`;
  }).join("") || '<p class="empty">No countries are in play yet.</p>';
  status("");
}

svg.addEventListener("mousemove", (e) => {
  const tip = $("#tip"), id = e.target.dataset?.c, c = id && w?.countries?.find((x) => x.id === id);
  if (!c) { tip.hidden = true; return; }
  const top3 = (c.shares || []).slice(0, 3).map((s) => `${civName(s.civ)} ${pct(s.share_permille)}`).join("<br>");
  tip.innerHTML = `<b>${esc(c.name)}</b><br><span class="k">${c.holder ? "Held by " + civName(c.holder) : "Unheld"}</span>${top3 ? "<br>" + top3 : ""}`;
  const r = svg.parentElement.getBoundingClientRect();
  tip.style.left = Math.min(e.clientX - r.left + 14, r.width - 250) + "px"; tip.style.top = e.clientY - r.top + 12 + "px"; tip.hidden = false;
});
svg.addEventListener("mouseleave", () => { $("#tip").hidden = true; });
svg.addEventListener("click", (e) => { const id = e.target.dataset?.c; if (id) document.querySelector(`.country[data-c="${CSS.escape(id)}"]`)?.scrollIntoView({ behavior: "smooth", block: "nearest" }); });
$("#countries").addEventListener("click", (e) => {
  const id = e.target.dataset?.play, c = id && w?.countries?.find((x) => x.id === id);
  if (c) app?.message(`Find me the next ${c.name} room and join it with my charter. If I don't have one yet, help me write it first.`);
});
$("#countries").addEventListener("mouseover", (e) => {
  const id = e.target.closest(".country")?.dataset.c;
  for (const p of paths) p.classList.toggle("on", !!id && p.dataset.c === id);
});

app = await connect({ name: "mandate-world", version: "1" }, {
  result: (r) => {
    const err = resultError(r);
    if (err) { status(err, "bad"); return; }
    const d = resultData(r);
    if (d?.countries) show(d); else status("The game sent no world map.", "bad");
  },
});
