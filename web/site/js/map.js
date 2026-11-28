// Draws the compact hex map (data/hero-map.json) on a canvas. Pointy-top, odd rows shifted right.
const TERRAIN = ["#E7E2D3", "#DDD6C2", "#CFC6AE", "#BBB095"]; // relief 0..3, flat to mountain
const OCEAN = "#EEF0EA", LAKE = "#D9E3E8";
export async function drawMap(canvas, bloc, colors) {
  const d = await (await fetch("data/hero-map.json")).json();
  const r = d.radius, m = d.margin, w = r * Math.sqrt(3);
  const W = w * (d.cols + 0.5) + m, H = r * 1.5 * d.rows + r * 0.5 + m;
  const scale = canvas.parentElement.clientWidth / W, dpr = window.devicePixelRatio || 1;
  canvas.style.height = `${H * scale}px`;
  canvas.width = canvas.parentElement.clientWidth * dpr; canvas.height = H * scale * dpr;
  const ctx = canvas.getContext("2d"); ctx.scale(scale * dpr, scale * dpr); ctx.translate(m / 2, m / 2);
  const hex = (x, y, k) => { ctx.beginPath(); for (let i = 0; i < 6; i++) { const a = Math.PI / 6 + i * Math.PI / 3; ctx.lineTo(x + k * Math.cos(a), y + k * Math.sin(a)); } ctx.closePath(); };
  for (let row = 0; row < d.rows; row++) for (let col = 0; col < d.cols; col++) {
    const t = d.terrain[row][col]; if (t === "~") continue;
    const x = w * (col + (row & 1 ? 1 : 0.5)), y = r * (1.5 * row + 1);
    hex(x, y, r * 1.02);
    if (t === "l") { ctx.fillStyle = LAKE; ctx.fill(); continue; }
    ctx.fillStyle = TERRAIN[+t]; ctx.fill();
    const c = colors[d.bloc[row][col]];
    if (c) { ctx.globalAlpha = 0.5; ctx.fillStyle = c; ctx.fill(); ctx.globalAlpha = 1; }
  }
  // Fronts: stroke edges where neighbouring blocs differ.
  ctx.strokeStyle = "#141413"; ctx.lineWidth = 3; ctx.globalAlpha = 0.55;
  for (let row = 0; row < d.rows; row++) for (let col = 0; col < d.cols; col++) {
    const b = d.bloc[row][col]; if (b === "-") continue;
    const x = w * (col + (row & 1 ? 1 : 0.5)), y = r * (1.5 * row + 1);
    const nb = [[col + 1, row, 0], [col + (row & 1 ? 1 : 0), row + 1, 1], [col + (row & 1 ? 0 : -1), row + 1, 2]];
    for (const [nc, nr, e] of nb) {
      const o = d.bloc[nr]?.[nc]; if (!o || o === "-" || o === b) continue;
      const a0 = [-Math.PI / 6, Math.PI / 6, Math.PI / 2][e], a1 = a0 + Math.PI / 3;
      ctx.beginPath(); ctx.moveTo(x + r * Math.cos(a0), y + r * Math.sin(a0)); ctx.lineTo(x + r * Math.cos(a1), y + r * Math.sin(a1)); ctx.stroke();
    }
  }
  ctx.globalAlpha = 1;
  return { d, w, r, m };
}
