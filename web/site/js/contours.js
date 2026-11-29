// Faint terrain contour lines behind the page: marching squares over a sum of sines, drawn once.
export function drawContours(c) {
  const dpr = devicePixelRatio || 1, W = innerWidth, H = innerHeight;
  c.width = W * dpr; c.height = H * dpr;
  const g = c.getContext("2d"); g.scale(dpr, dpr); g.strokeStyle = "#2f4a39"; g.lineWidth = 1;
  const S = 14, nx = Math.ceil(W / S) + 1, ny = Math.ceil(H / S) + 1;
  const f = (x, y) => Math.sin(x * .0043 + 1.3) + Math.sin(y * .0051) + .6 * Math.sin((x + y) * .009) + .4 * Math.sin((x - 2 * y) * .014);
  const v = []; for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) v.push(f(i * S, j * S));
  g.beginPath();
  for (let lv = -2.2; lv <= 2.2; lv += .35) for (let j = 0; j < ny - 1; j++) for (let i = 0; i < nx - 1; i++) {
    const a = v[j * nx + i], b = v[j * nx + i + 1], d = v[(j + 1) * nx + i], e = v[(j + 1) * nx + i + 1], p = [];
    const x = i * S, y = j * S, L = (p0, p1, q0, q1) => (lv - p0) / (p1 - p0);
    if ((a < lv) !== (b < lv)) p.push([x + S * L(a, b), y]);
    if ((b < lv) !== (e < lv)) p.push([x + S, y + S * L(b, e)]);
    if ((d < lv) !== (e < lv)) p.push([x + S * L(d, e), y + S]);
    if ((a < lv) !== (d < lv)) p.push([x, y + S * L(a, d)]);
    for (let k = 0; k + 1 < p.length; k += 2) { g.moveTo(...p[k]); g.lineTo(...p[k + 1]); }
  }
  g.stroke();
}
