// Footer "Theatre of War": a hex map of the world. Playable countries pulse in brass,
// coming ones are lit, a scan line sweeps across, and each country links to /play/<slug>/.
import { PLAYABLE, NAMES, CODES, W, ROWS } from "./world-hex.js";

const H = ROWS.length;
const slug = (n) => n.toLowerCase().replace(/ /g, "-");

function hex(c, x, y, r) {
  c.beginPath();
  for (let i = 0; i < 6; i++) {
    const a = (Math.PI / 180) * (60 * i - 90);
    c.lineTo(x + r * Math.cos(a), y + r * Math.sin(a));
  }
  c.closePath();
}

export function mountTheatre(cv, tip) {
  if (!cv) return;
  const ctx = cv.getContext("2d");
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  let w, h, cw, s, rh, dpr, base, glow, hover = -1;
  const cx = (r, c) => (c + 0.5 + (r % 2 ? 0.5 : 0)) * cw;
  const cy = (r) => s + r * rh;
  const layer = () => {
    const l = document.createElement("canvas");
    l.width = cv.width; l.height = cv.height;
    const g = l.getContext("2d"); g.scale(dpr, dpr);
    return [l, g];
  };

  function layout() {
    w = cv.clientWidth; if (!w) return;
    dpr = Math.min(2, devicePixelRatio || 1);
    cw = w / (W + 0.5); s = cw / Math.sqrt(3); rh = cw * 0.866; h = Math.ceil(H * rh + s);
    cv.width = w * dpr; cv.height = h * dpr; cv.style.height = h + "px";
    let b, g;
    [base, b] = layer(); [glow, g] = layer();
    g.shadowColor = "#d9b25e"; g.shadowBlur = cw * 1.6;
    for (let r = 0; r < H; r++) {
      for (let c = 0; c < W; c++) {
        const ch = ROWS[r][c], x = cx(r, c), y = cy(r);
        if (ch === ".") {
          if ((r + c) % 2 === 0) { b.fillStyle = "rgba(61,107,79,.28)"; b.fillRect(x - 0.6, y - 0.6, 1.2, 1.2); }
        } else if (ch === "l") {
          b.fillStyle = "#263f30"; hex(b, x, y, s * 0.9); b.fill();
        } else if (CODES.indexOf(ch) >= PLAYABLE) {
          b.fillStyle = "rgba(185,138,46,.55)"; hex(b, x, y, s * 0.9); b.fill();
        } else {
          g.fillStyle = "#d9b25e"; hex(g, x, y, s * 0.92); g.fill();
        }
      }
    }
    draw(performance.now());
  }

  function draw(t) {
    if (!base) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.drawImage(base, 0, 0, w, h);
    if (!still) {
      const x = ((t / 28) % (w + 300)) - 150;
      const gr = ctx.createLinearGradient(x - 120, 0, x, 0);
      gr.addColorStop(0, "rgba(217,178,94,0)"); gr.addColorStop(1, "rgba(217,178,94,.10)");
      ctx.fillStyle = gr; ctx.fillRect(x - 120, 0, 120, h);
      ctx.fillStyle = "rgba(217,178,94,.35)"; ctx.fillRect(x, 0, 1, h);
    }
    ctx.globalAlpha = still ? 1 : 0.72 + 0.28 * Math.sin(t / 520);
    ctx.drawImage(glow, 0, 0, w, h);
    ctx.globalAlpha = 1;
    if (hover >= 0) {
      const ch = CODES[hover];
      ctx.fillStyle = "#eef2ea";
      for (let r = 0; r < H; r++) for (let c = 0; c < W; c++) if (ROWS[r][c] === ch) { hex(ctx, cx(r, c), cy(r), s * 0.95); ctx.fill(); }
    }
  }

  function pick(e) {
    const rc = cv.getBoundingClientRect();
    const x = e.clientX - rc.left, y = e.clientY - rc.top;
    const r = Math.round((y - s) / rh);
    const c = Math.round(x / cw - 0.5 - (r % 2 ? 0.5 : 0));
    const ch = ROWS[r] && ROWS[r][c];
    const i = ch ? CODES.indexOf(ch) : -1;
    if (i >= 0 && tip) {
      tip.replaceChildren();
      const k = document.createElement("small");
      k.textContent = i < PLAYABLE ? "PLAYABLE NOW" : "COMING";
      tip.append(k, NAMES[i]);
      tip.style.left = cv.offsetLeft + x + "px"; tip.style.top = cv.offsetTop + y + "px";
      tip.hidden = false;
    } else if (tip) tip.hidden = true;
    return i;
  }

  cv.addEventListener("pointermove", (e) => {
    hover = pick(e); cv.style.cursor = hover >= 0 ? "pointer" : "default"; if (still) draw(0);
  });
  cv.addEventListener("pointerleave", () => { hover = -1; if (tip) tip.hidden = true; if (still) draw(0); });
  cv.addEventListener("click", (e) => {
    const i = pick(e);
    if (i >= 0) location.href = "/play/" + slug(NAMES[i]) + "/";
  });
  new ResizeObserver(layout).observe(cv.parentNode);
  layout();
  if (!still) {
    let on = true;
    new IntersectionObserver(([en]) => { on = en.isIntersecting; if (on) requestAnimationFrame(loop); }).observe(cv);
    const loop = (t) => { if (!on) return; draw(t); requestAnimationFrame(loop); };
  }
}
