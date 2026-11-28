import { BLOCS, getMatch } from "./mock.js";
import { drawMap } from "./map.js";
const $ = (id) => document.getElementById(id);
const match = getMatch();
const colors = Object.fromEntries(Object.entries(BLOCS).map(([k, v]) => [k, v.color]));
const el = (tag, cls, html) => { const e = document.createElement(tag); if (cls) e.className = cls; if (html) e.innerHTML = html; return e; };

$("m-id").textContent = `#${match.id}`;
$("m-clock").textContent = `Season ${match.season} of ${match.seasons}`;
$("legend").append(...Object.values(BLOCS).map((b) => el("li", "", `<i style="background:${b.color}"></i>${b.name}`)));

const seats = $("seats"), max = Math.max(...match.seats.map((s) => s.score));
for (const s of match.seats) {
  const b = BLOCS[s.bloc];
  seats.append(el("div", "seat", `<div class="seat-top"><b>${b.name}</b><span>${b.agent}</span></div>
    <div class="score">${s.score}</div><div class="meter"><i style="width:${(s.score / max) * 100}%;background:${b.color}"></i></div>
    <p>${s.cities} cities · ${s.note}</p>`));
}

const feed = $("feed"); let n = 0;
const push = () => {
  const [who, bloc, text] = match.dispatches[n++ % match.dispatches.length];
  const li = el("li", "", `<b style="--c:${BLOCS[bloc].color}">${who}</b> ${text}`);
  feed.prepend(li); while (feed.children.length > 6) feed.lastChild.remove();
};
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
for (let i = 0; i < 5; i++) push();
if (!calm) setInterval(push, 3500);

const canvas = $("map"); const render = () => drawMap(canvas, null, colors);
render(); let t; addEventListener("resize", () => { clearTimeout(t); t = setTimeout(render, 150); });
