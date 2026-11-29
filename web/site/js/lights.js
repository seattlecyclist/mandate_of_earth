// "Ways to win": one US map relit for each victory path, with a chart of how close the visitor's bloc is to that
// win line. Rules follow crates/engine/src/victory.rs and tuning.rs. The match shown is example data.
import { HexMap, BLOCS, YOU, BASE, CELLS, LAND, TEX, CAPITALS, CAPITAL_NAMES, STILL, city, mix, rgba, takenShare,
  arrow, pulse, capMark, label, dashLine, animate } from "./hexmap.js";

const PATHS = [
  { id: "dominion", n: "Dominion", by: "force", c: "#e46b54",
    rule: "Hold every rival's home capital, or take 15% of the regions you did not start with.",
    data: "Population and industry raise armies. Real terrain helps defenders, and military bases supply garrisons.",
    ex: "Strike first. Take Chicago, then hold the river crossings." },
  { id: "ascendancy", n: "Ascendancy", by: "science", c: "#7cc4d8",
    rule: "Finish all five stages of the Frontier research track.",
    data: "Knowledge-sector jobs, universities and R&D spending in each region.",
    ex: "Out-build them. Universities first, defend the coast, never start a war." },
  { id: "renown", n: "Renown", by: "culture", c: "#e7c15a",
    rule: "Build Renown to three times the next rival's, from visitors, heritage sites and people who move to you. It can't win before season 10.",
    data: "National parks, UNESCO sites, visitor counts and migration.",
    ex: "Make us the place everyone wants to visit. Protect the parks, build a wonder in New York." },
  { id: "prosperity", n: "Prosperity", by: "trade", c: "#8fd17a",
    rule: "Grow your share of the map's output 10 points above where you started, and hold it for three seasons in a row.",
    data: "Regional GDP, freight flows and ports.",
    ex: "Win by trade. Ports, freight and pacts. Grow output every season." },
  { id: "concord", n: "Concord", by: "diplomacy", c: "#c6a6f0",
    rule: "Keep a lasting pact with every surviving rival, held for eight of the last ten seasons, and win the Assembly vote at season 30.",
    data: "Population sets each country's vote weight. Pacts and aid earn votes.",
    ex: "Sign a pact with every neighbour by season 20, then win the Assembly." },
];
const EMBLEM = {
  dominion: '<path d="M17 47 47 17M41 15h8v8M47 47 17 17M15 23v-8h8M22 38l4 4M42 38l-4 4M14 50l5-5M50 50l-5-5"/>',
  ascendancy: '<path d="M12 50h10v-9h10v-9h10v-9h10"/><circle cx="46" cy="14" r="4"/><path d="M46 6v3M46 19v3M38 14h3M51 14h3"/>',
  renown: '<path d="M32 52c-10-2-18-10-19-22M32 52c10-2 18-10 19-22M15 38c3 0 5 2 6 4M13 30c3 0 5 1 6 3M14 22c2 1 4 3 4 5M49 38c-3 0-5 2-6 4M51 30c-3 0-5 1-6 3M50 22c-2 1-4 3-4 5M32 18l3 6 6 1-4 4 1 6-6-3-6 3 1-6-4-4 6-1z"/>',
  prosperity: '<path d="M32 12v38M22 50h20M14 22h36M14 22 9 35h10zM50 22l-5 13h10zM9 35c0 3 2 4 5 4s5-1 5-4M45 35c0 3 2 4 5 4s5-1 5-4"/><circle cx="32" cy="12" r="2.5"/>',
  concord: '<circle cx="26" cy="32" r="11"/><circle cx="38" cy="32" r="11"/><path d="M32 14v-4M32 54v-4"/>',
};
const emblem = (id) => `<svg viewBox="0 0 64 64" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">${EMBLEM[id]}</svg>`;

// Example match, season 24: Atlantic (the visitor) has pushed into the Ohio valley and taken Chicago.
const OWN = Int8Array.from(BASE);
["OH", "KY", "IN", "IL", "TN", "MI"].forEach((st) => CELLS[st].forEach((i) => { OWN[i] = YOU; }));
const HUBS = [["Boston", 3], ["New York", 3], ["Raleigh", 3], ["Baltimore", 3], ["Detroit", 3], ["Chicago", 3], ["San Francisco", 0], ["San Jose", 0], ["Seattle", 0], ["Austin", 1], ["Dallas", 1], ["Minneapolis", 2]];
const FAME = [["New York", 3, 1], ["Washington", 3, 0.8], ["Miami", 3, 0.7], ["Orlando", 3, 0.6], ["Boston", 3, 0.5], ["Chicago", 3, 0.35], ["Las Vegas", 0, 0.55], ["Los Angeles", 0, 0.6], ["San Francisco", 0, 0.45], ["Denver", 1, 0.3]];
const ROUTES = [["New York", "Philadelphia"], ["Philadelphia", "Baltimore"], ["Baltimore", "Washington"], ["Washington", "Virginia Beach"], ["Virginia Beach", "Charlotte"], ["Charlotte", "Atlanta"], ["Atlanta", "Jacksonville"], ["Jacksonville", "Miami"], ["New York", "Boston"], ["Pittsburgh", "Columbus"], ["Columbus", "Indianapolis"], ["Indianapolis", "Chicago"], ["Atlanta", "Nashville"], ["Nashville", "Cincinnati"], ["Charlotte", "Raleigh"]];

const tint = (hue, you, other) => (i, o) => (o < 0 ? LAND[TEX[i]] : mix(LAND[TEX[i]], o === YOU ? hue : BLOCS[o].c, o === YOU ? you : other));
const FILL = {
  dominion: tint("#f0503b", 0.68, 0.14), ascendancy: tint("#7cc4d8", 0.22, 0.1), renown: tint("#e7c15a", 0.24, 0.1),
  prosperity: tint("#8fd17a", 0.3, 0.1), concord: (i, o) => (o < 0 ? LAND[TEX[i]] : mix(LAND[TEX[i]], BLOCS[o].c, 0.3)),
};

function overlay(id) {
  return (c, m, now) => {
    if (id === "dominion") {
      [["Pittsburgh", "Chicago"], ["Atlanta", "Dallas"]].forEach((r, k) => arrow(c, m, city(r[0]), city(r[1]), "#f0503b", ((now / 1400) + k * 0.4) % 1.4, 3));
      [0, 1, 2].forEach((k) => { const held = k === 2; capMark(c, m, CAPITALS[k], BLOCS[k].c, held); label(c, m, CAPITALS[k], (held ? "HELD · " : "") + CAPITAL_NAMES[k].toUpperCase(), held ? "#f0503b" : BLOCS[k].c, 9); });
      pulse(c, m, CAPITALS[YOU], "#f0503b", now);
    } else if (id === "ascendancy") {
      [["Boston", "New York"], ["New York", "Baltimore"], ["Baltimore", "Raleigh"], ["New York", "Chicago"], ["Chicago", "Detroit"]].forEach((r) => {
        const a = m.P(city(r[0])), b = m.P(city(r[1])); c.strokeStyle = "rgba(124,196,216,.5)"; c.lineWidth = 1; c.beginPath(); c.moveTo(a[0], a[1]); c.lineTo(b[0], b[1]); c.stroke(); });
      HUBS.forEach((h, k) => {
        const p = m.P(city(h[0])), own = h[1] === YOU, r = (own ? 20 : 12) + Math.sin(now / 500 + k) * 3;
        const g = c.createRadialGradient(p[0], p[1], 0, p[0], p[1], r);
        g.addColorStop(0, own ? "rgba(124,196,216,.95)" : rgba(BLOCS[h[1]].c, 0.7)); g.addColorStop(1, "rgba(0,0,0,0)");
        c.fillStyle = g; c.beginPath(); c.arc(p[0], p[1], r, 0, 7); c.fill(); c.fillStyle = "#eef2ea"; c.beginPath(); c.arc(p[0], p[1], 2, 0, 7); c.fill();
      });
      label(c, m, city("Boston"), "STAGE 4 LAB", "#7cc4d8", 10, -12);
    } else if (id === "renown") {
      FAME.forEach((f, k) => {
        const p = m.P(city(f[0])), col = f[1] === YOU ? "#e7c15a" : BLOCS[f[1]].c;
        for (let j = 0; j < 3; j++) { const t = ((now / 2400) + j / 3 + k * 0.13) % 1; c.strokeStyle = rgba(col, (1 - t) * 0.8 * f[2]); c.lineWidth = 1.4; c.beginPath(); c.arc(p[0], p[1], 4 + t * 40 * f[2], 0, 7); c.stroke(); }
        c.fillStyle = col; c.beginPath(); c.arc(p[0], p[1], 2.5, 0, 7); c.fill();
      });
      label(c, m, city("New York"), "WONDER · NEW YORK", "#e7c15a", 10, -10);
    } else if (id === "prosperity") {
      ROUTES.forEach((r, k) => {
        const a = m.P(city(r[0])), b = m.P(city(r[1]));
        c.strokeStyle = "rgba(143,209,122,.45)"; c.lineWidth = 1.6; c.beginPath(); c.moveTo(a[0], a[1]); c.lineTo(b[0], b[1]); c.stroke();
        for (let j = 0; j < 2; j++) { const t = ((now / 2000) + k * 0.19 + j * 0.5) % 1; c.fillStyle = "#bff0a8"; c.beginPath(); c.arc(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 2.2, 0, 7); c.fill(); }
      });
      ["New York", "Baltimore", "Virginia Beach", "Jacksonville", "Miami"].forEach((n) => { const p = m.P(city(n)); c.strokeStyle = "#8fd17a"; c.lineWidth = 1.5; c.strokeRect(p[0] - 4, p[1] - 4, 8, 8); });
      label(c, m, city("Virginia Beach"), "PORT · NORFOLK", "#8fd17a", 10, 4);
    } else {
      [[0, true], [2, true], [1, false]].forEach(([b, done]) => {
        dashLine(c, m, CAPITALS[YOU], CAPITALS[b], done ? "#c6a6f0" : "rgba(198,166,240,.4)", now, done ? 2.2 : 1.4);
        const a = CAPITALS[YOU], z = CAPITALS[b];
        label(c, m, [(a[0] + z[0]) / 2, (a[1] + z[1]) / 2], done ? "LASTING PACT" : "PENDING", done ? "#c6a6f0" : "#93a898", -14, -10);
      });
      [0, 1, 2, 3].forEach((k) => capMark(c, m, CAPITALS[k], BLOCS[k].c, false));
      pulse(c, m, CAPITALS[YOU], "#c6a6f0", now);
    }
  };
}

const T = (x, y, s, fill, anchor = "start", size = 10) => `<text x="${x}" y="${y}" fill="${fill}" font-family="IBM Plex Mono,monospace" font-size="${size}" text-anchor="${anchor}">${s}</text>`;
const meter = (l, v, pct, mark, col) => `<div class="mt"><div class="l"><span>${l}</span><b>${v}</b></div><div class="tr"><i style="width:${pct}%;background:${col}"></i><s style="left:${mark}"></s></div></div>`;
function chart(id) {
  if (id === "dominion") {
    const t = Math.round(takenShare(OWN, YOU) * 100);
    return meter("Regions taken beyond your start", `${t}% of 15%`, Math.min(100, (t / 15) * 100), "calc(100% - 2px)", "#e46b54")
      + meter("Rival home capitals held", "1 of 3 · Chicago", 33.3, "calc(100% - 2px)", "#e46b54");
  }
  if (id === "ascendancy") {
    const v = [2, 1, 3, 4];
    return `<svg viewBox="0 0 300 112" role="img" aria-label="Frontier research stages: Atlantic 4, Great Lakes 3, West 2, Central 1 of 5">${[3, 2, 0, 1].map((b, r) => T(0, r * 26 + 16, BLOCS[b].n.toUpperCase(), "#93a898")
      + [0, 1, 2, 3, 4].map((k) => `<rect x="${96 + k * 40}" y="${r * 26 + 6}" width="34" height="14" fill="${k < v[b] ? (b === YOU ? "#7cc4d8" : BLOCS[b].c) : "none"}" stroke="${b === YOU ? "#7cc4d8" : "#3d6b4f"}" opacity="${k < v[b] && b !== YOU ? 0.7 : 1}"/>`).join("")).join("")}${T(296, 110, "STAGE 5 WINS", "#6f8a77", "end", 9)}</svg>`;
  }
  if (id === "renown") {
    const v = [[3, 41], [0, 17], [2, 9], [1, 6]], mx = 55, x = (n) => 92 + (n / mx) * 200;
    return `<svg viewBox="0 0 300 120" role="img" aria-label="Renown: Atlantic 41, West 17, Great Lakes 9, Central 6. The win line is 51, three times the West.">${v.map((r, k) => T(0, k * 24 + 14, BLOCS[r[0]].n.toUpperCase(), "#93a898")
      + `<rect x="92" y="${k * 24 + 4}" width="${x(r[1]) - 92}" height="13" fill="${r[0] === YOU ? "#e7c15a" : BLOCS[r[0]].c}" opacity="${r[0] === YOU ? 1 : 0.65}"/>` + T(x(r[1]) + 4, k * 24 + 14, r[1], "#eef2ea")).join("")}
      <line x1="${x(51)}" x2="${x(51)}" y1="0" y2="100" stroke="#eef2ea" stroke-dasharray="3 3"/>${T(x(51), 114, "WIN LINE: 3× WEST = 51", "#eef2ea", "end", 9)}</svg>`;
  }
  if (id === "prosperity") {
    const v = [31, 32, 34, 35, 37, 38, 39, 40, 42, 43, 41.5], X = (i) => 20 + i * 26, Y = (s) => 100 - (s - 26) * 4.2, line = v.map((s, i) => `${X(i)} ${Y(s)}`).join(" L");
    return `<svg viewBox="0 0 300 118" role="img" aria-label="Atlantic output share from 31% at the start to 43%, above the 41% line for 3 seasons">
      <line x1="20" x2="290" y1="${Y(41)}" y2="${Y(41)}" stroke="#eef2ea" stroke-dasharray="3 3"/>${T(20, Y(41) - 6, "WIN LINE: START 31% + 10 = 41%", "#eef2ea", "start", 9)}
      <path d="M${line} L${X(10)} 100 L20 100Z" fill="rgba(143,209,122,.15)"/><path d="M${line}" fill="none" stroke="#8fd17a" stroke-width="2"/>
      ${v.map((s, i) => (s >= 41 ? `<circle cx="${X(i)}" cy="${Y(s)}" r="4" fill="#8fd17a"/>` : "")).join("")}${T(20, 114, "S14", "#6f8a77", "start", 9)}${T(290, 114, "S24 · 3 SEASONS RUNNING", "#6f8a77", "end", 9)}</svg>`;
  }
  const seats = []; [[3, 46], [0, 22], [2, 17], [1, 15]].forEach(([b, n]) => { for (let k = 0; k < n; k++) seats.push(b); });
  let dots = "", idx = 0;
  [18, 24, 28, 30].forEach((n, r) => { const rad = 40 + r * 14; for (let k = 0; k < n; k++, idx++) { const a = Math.PI - ((k + 0.5) / n) * Math.PI; dots += `<circle cx="${(150 + Math.cos(a) * rad).toFixed(1)}" cy="${(100 - Math.sin(a) * rad).toFixed(1)}" r="4.2" fill="${BLOCS[seats[idx]].c}" opacity="${seats[idx] === YOU ? 1 : 0.7}"/>`; } });
  return `<svg viewBox="0 0 300 118" role="img" aria-label="Assembly of 100 votes: Atlantic 46, West 22, Great Lakes 17, Central 15">${dots}<line x1="150" x2="150" y1="0" y2="104" stroke="#eef2ea" stroke-dasharray="3 3"/>${T(150, 116, "ATLANTIC 46 · WITH WEST 68 OF 100", "#eef2ea", "middle", 9)}</svg>`
    + meter("Lasting pacts with rivals", "2 of 3 · Central pending", 66.6, "calc(100% - 2px)", "#c6a6f0");
}

export function mountLights(root) {
  if (!root) return;
  const tabs = root.querySelector(".lt-tabs"), info = root.querySelector(".lt-info"), map = new HexMap(root.querySelector("canvas"), FILL.dominion);
  map.owner.set(OWN);
  tabs.innerHTML = PATHS.map((p, k) => `<button type="button" role="tab" id="lt-${p.id}" aria-controls="lt-panel" aria-selected="${k === 0}" tabindex="${k === 0 ? 0 : -1}" style="--pc:${p.c}" data-k="${k}">${emblem(p.id)}<span><b>${p.n}</b><small>by ${p.by}</small></span></button>`).join("");
  root.querySelector(".lt-static")?.setAttribute("hidden", "");
  info.hidden = false;
  let cur = 0, hold = 0, since = 0;
  function select(k, user, now = performance.now()) {
    cur = k; since = now; if (user) hold = now + 20000;
    const p = PATHS[k];
    [...tabs.children].forEach((b, i) => { b.setAttribute("aria-selected", String(i === k)); b.tabIndex = i === k ? 0 : -1; });
    info.setAttribute("aria-labelledby", `lt-${p.id}`); info.style.setProperty("--pc", p.c);
    info.querySelector(".by").textContent = `Win by ${p.by}`;
    info.querySelector("h3").textContent = p.n;
    info.querySelector(".rule").textContent = p.rule;
    info.querySelector(".lt-chart").innerHTML = chart(p.id);
    info.querySelector(".lt-data span").textContent = p.data;
    info.querySelector(".lt-ex").textContent = `Example mandate: “${p.ex}”`;
    map.setFill(FILL[p.id]);
  }
  tabs.addEventListener("click", (e) => { const b = e.target.closest("button"); if (b) select(+b.dataset.k, true); });
  tabs.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
    const k = (cur + (e.key === "ArrowRight" ? 1 : 4)) % 5; select(k, true); tabs.children[k].focus();
  });
  root.addEventListener("pointerenter", () => { hold = performance.now() + 20000; });
  select(0, false, 0);
  animate(root, (now) => {
    if (!STILL && now > hold && now - since > 7000) select((cur + 1) % 5, false, now);
    map.draw(STILL ? 1000 : now, overlay(PATHS[cur].id));
  });
}
