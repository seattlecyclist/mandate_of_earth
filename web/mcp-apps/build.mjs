// Build every view in src/views/<name>/ into one self-contained dist/<name>.html:
// fonts, CSS, scripts and data are inlined, so the view names no remote origin (the gateway serves it
// with an empty CSP allowlist) and stays under the gateway's 2 MB cap. Usage: node build.mjs [outdir]
import { build } from "esbuild";
import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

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
const data = {
  name: "moe-data",
  setup(b) {
    b.onResolve({ filter: /^moe-data:/ }, (a) => ({ path: a.path.slice(9), namespace: "moe-data" }));
    b.onLoad({ filter: /.*/, namespace: "moe-data" }, (a) => {
      const dir = join(here, "../site/board/data", a.path), read = (f) => JSON.parse(readFileSync(join(dir, f + ".json"), "utf8"));
      const cities = read("cities").map((c) => Object.fromEntries(CITY_KEYS.filter((k) => k in c).map((k) => [k, c[k]])));
      return { loader: "js", contents: `export const world=${JSON.stringify(read("world"))};export const cities=${JSON.stringify(cities)};export const nation=${JSON.stringify(read("nation"))};` };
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
if (failed) process.exit(1);
