// Build every view in src/views/<name>/ into one self-contained dist/<name>.html:
// fonts, CSS, scripts and data are inlined, so the view names no remote origin (the gateway serves it
// with an empty CSP allowlist) and stays under the gateway's 2 MB cap. Usage: node build.mjs [outdir]
import { build } from "esbuild";
import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { feature } from "topojson-client";

const here = dirname(fileURLToPath(import.meta.url));
const out = process.argv[2] || join(here, "dist");
export const MAX = 2 * 1024 * 1024;
const FONTS = [
  ["Barlow Condensed", 600, "BarlowCondensed-600"], ["Barlow Condensed", 700, "BarlowCondensed-700"],
  ["IBM Plex Mono", 400, "IBMPlexMono-400"], ["IBM Plex Mono", 500, "IBMPlexMono-500"], ["IBM Plex Mono", 600, "IBMPlexMono-600"],
  ["IBM Plex Sans", "400 700", "IBMPlexSans-var"],
];
// Fonts are added from bytes with the FontFace API, not @font-face URLs: the spec's default view CSP has no
// font-src, so a data: font URL would be blocked, while a FontFace built from an ArrayBuffer fetches nothing.
const fontJs = `{const F=${JSON.stringify(FONTS.map(([f, w, file]) => [f, String(w), readFileSync(join(here, "fonts", file + ".woff2")).toString("base64")]))};
for(const[f,w,b]of F){const ff=new FontFace(f,Uint8Array.from(atob(b),c=>c.charCodeAt(0)).buffer,{weight:w});document.fonts.add(ff);ff.load().catch(()=>{})}}`;

// `import { world, cities, nation } from "moe-data:us"`: the website board's EarthCiv data, cities trimmed
// to the fields the renderer draws, so a map view fits the cap.
const CITY_KEYS = ["id", "name", "states", "metro", "capital", "x", "y", "cell", "population", "yields", "jobs", "growth"];
const BOARD = join(here, "../site/board/data");
// Gzipped base64 keeps the map views under the cap; src/lib/gz.js unpacks it at load.
const gz64 = (text) => gzipSync(text, { level: 9 }).toString("base64");
/** One country's board data as views use it, and exactly as get_board_data's structuredContent carries it. */
export function boardData(country) {
  const read = (f) => readFileSync(join(BOARD, country, f + ".json"), "utf8");
  const cities = JSON.parse(read("cities")).map((c) => Object.fromEntries(CITY_KEYS.filter((k) => k in c).map((k) => [k, c[k]])));
  return { country, world_gz: gz64(read("world")), cities_gz: gz64(JSON.stringify(cities)), regions: JSON.parse(read("regions")), nation: JSON.parse(read("nation")) };
}
const data = {
  name: "moe-data",
  setup(b) {
    b.onResolve({ filter: /^moe-data:/ }, (a) => ({ path: a.path.slice(9), namespace: "moe-data" }));
    // Gzipped base64 keeps the map views under the cap; src/lib/gz.js unpacks it at load.
    const gz = (text) => JSON.stringify(gzipSync(text, { level: 9 }).toString("base64"));
    const lib = join(here, "src/lib");
    b.onLoad({ filter: /^us$/, namespace: "moe-data" }, () => {
      const d = boardData("us");
      return { loader: "js", resolveDir: lib, contents: `import { gunzip } from "./gz.js";
export const world = await gunzip(${JSON.stringify(d.world_gz)}).json();
export const cities = await gunzip(${JSON.stringify(d.cities_gz)}).json();
export const nation = ${JSON.stringify(d.nation)};
export const regions = ${JSON.stringify(d.regions)};` };
    });
    // `import { countries, W, H } from "moe-data:earth"`: Natural Earth 1:110m countries (world-atlas, public
    // domain data) as Equal Earth SVG paths, projected here so the view ships no geometry code.
    b.onLoad({ filter: /^earth$/, namespace: "moe-data" }, () => {
      const topo = JSON.parse(readFileSync(join(here, "node_modules/world-atlas/countries-110m.json"), "utf8"));
      const W = 1000, H = Math.round(W * 0.4867), k = W / (2 * 2.7066), r = (n) => Math.round(n * 10) / 10;
      const proj = ([lon, lat]) => { // Equal Earth (Šavrič, Patterson and Jenny 2018)
        const l = (lon * Math.PI) / 180, t = Math.asin((Math.sqrt(3) / 2) * Math.sin((lat * Math.PI) / 180)), t2 = t * t, t6 = t2 * t2 * t2;
        const x = (2 * Math.sqrt(3) * l * Math.cos(t)) / (3 * (9 * 0.003796 * t6 * t2 + 7 * 0.000893 * t6 + 3 * -0.081106 * t2 + 1.340264));
        const y = t * (0.003796 * t6 * t2 + 0.000893 * t6 + -0.081106 * t2 + 1.340264);
        return [r(W / 2 + x * k), r(H / 2 - y * k)];
      };
      // A ring that crosses the date line (Russia, Fiji) is drawn whole past the east edge, where the frame clips it.
      const wrap = (c) => (c.some(([x]) => x > 150) && c.some(([x]) => x < -150) ? c.map(([x, y]) => [x < 0 ? x + 360 : x, y]) : c);
      const ring = (c) => "M" + wrap(c).map(proj).map((p) => p.join(",")).join("L") + "Z";
      const polys = (g) => (g.type === "Polygon" ? [g.coordinates] : g.type === "MultiPolygon" ? g.coordinates : []);
      const countries = feature(topo, topo.objects.countries).features
        .filter((f) => f.properties.name !== "Antarctica")
        .map((f) => ({ n3: f.id, name: f.properties.name, d: polys(f.geometry).map((p) => p.map(ring).join("")).join("") }));
      return { loader: "js", resolveDir: lib, contents: `import { gunzip } from "./gz.js";
export const W=${W}, H=${H};
export const countries = await gunzip(${gz(JSON.stringify(countries))}).json();` };
    });
    // EarthCiv's edition modules fetch their manifest at load; a view can't fetch, so inline the US edition.
    b.onLoad({ filter: /board[\\/]js[\\/]app[\\/]edition(-index)?\.js$/ }, () => {
      const dir = join(here, "../site/board/data"), read = (f) => readFileSync(join(dir, f), "utf8");
      const ed = JSON.parse(read("us/edition.json"));
      return { loader: "js", contents: `const index=${read("editions.json")};export const EDITIONS=index.editions;export const DEFAULT_EDITION="us";export const EDITION_ID="us";
export const DATA_URL=new URL("moe:/data/");export const EDITION_URL=new URL("moe:/data/us/");export const edition=${JSON.stringify(ed)};
export const TEXT=${ed.text ? read("us/" + ed.text) : "{}"};const files=new Set(edition.files||[]);export const declares=(n)=>files.has(n);
export const dataURL=(n)=>new URL(n+".json",EDITION_URL);export async function loadJSON(){throw new Error("views load no data at run time")}` };
    });
  },
};

async function bundle(entry, loader) {
  const r = await build({ entryPoints: [entry], bundle: true, minify: true, write: false, format: "esm", target: "es2022", loader, legalComments: "none", plugins: [data] });
  return r.outputFiles[0].text;
}

const views = readdirSync(join(here, "src/views")).filter((v) => existsSync(join(here, "src/views", v, "index.html")));
mkdirSync(out, { recursive: true });
let failed = false;
for (const v of views) {
  const dir = join(here, "src/views", v);
  const css = await bundle(join(here, "src/lib/theme.css"), { ".css": "css" }) +
    (existsSync(join(dir, "style.css")) ? await bundle(join(dir, "style.css"), { ".css": "css" }) : "");
  const js = await bundle(join(dir, "main.js"), { ".json": "json" });
  const html = readFileSync(join(dir, "index.html"), "utf8")
    .replace("<!--STYLE-->", () => `<script>${fontJs}</script><style>${css}</style>`)
    .replace("<!--SCRIPT-->", () => `<script type="module">${js.replace(/<\/script/gi, "<\\/script")}</script>`);
  const remote = html.match(/(?:src|href)\s*=\s*["']?(?:https?:)?\/\/|url\(\s*["']?(?:https?:)?\/\//i);
  const size = Buffer.byteLength(html);
  if (remote) { console.error(`${v}: names a remote origin near "${remote[0]}"`); failed = true; }
  if (size > MAX) { console.error(`${v}: ${size} bytes is over the ${MAX} byte cap`); failed = true; }
  writeFileSync(join(out, v + ".html"), html);
  console.log(`${v}.html ${(size / 1024).toFixed(0)} KB`);
}
// Every country's board data for the gateway's app-only get_board_data tool (it loads <views>/board-data/*.json):
// only the US is inlined in the views, so any other country's map is fetched by the view at run time.
mkdirSync(join(out, "board-data"), { recursive: true });
for (const c of readdirSync(BOARD, { withFileTypes: true }).filter((e) => e.isDirectory() && /^[a-z_]{2,24}$/.test(e.name)).map((e) => e.name)) {
  if (!["world", "cities", "regions", "nation"].every((f) => existsSync(join(BOARD, c, f + ".json")))) { console.log(`board-data: ${c} skipped, incomplete`); continue; }
  const text = JSON.stringify(boardData(c)), size = Buffer.byteLength(text);
  if (size > 4 * 1024 * 1024) { console.error(`board-data/${c}.json: ${size} bytes is over the gateway's 4 MB cap`); failed = true; }
  writeFileSync(join(out, "board-data", c + ".json"), text);
  console.log(`board-data/${c}.json ${(size / 1024).toFixed(0)} KB`);
}
if (failed) process.exit(1);
