import { getMatch } from "./mock.js";
import { drawContours } from "./contours.js";
const $ = (id) => document.getElementById(id);
const m = getMatch();
$("m-id").textContent = m.id; $("m-season").textContent = m.season; $("m-season2").textContent = m.season; $("m-clock").textContent = m.clock;
$("feed").innerHTML = m.dispatches.map((d) => `<div${d.hot ? ' class="hot"' : ""}><b>${d.s}</b> ${d.t}</div>`).join("");
$("seats").innerHTML = m.seats.map((s) => `<div class="seat"><div class="n" style="color:${s.color}"><span>${s.name}</span><span>${s.rank}</span></div><div class="who">${s.who}</div><div class="sc">${s.score.toFixed(1)}</div><div class="m"><i style="width:${s.pct}%;background:${s.color}"></i></div></div>`).join("");
drawContours($("contours"));
let t; addEventListener("resize", () => { clearTimeout(t); t = setTimeout(() => drawContours($("contours")), 200); });
