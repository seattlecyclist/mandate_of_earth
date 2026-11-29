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
const fontCss = FONTS.map(([f, w, file]) => {
  const b64 = readFileSync(join(here, "fonts", file + ".woff2")).toString("base64");
  return `@font-face{font-family:"${f}";font-weight:${w};font-style:normal;font-display:block;src:url(data:font/woff2;base64,${b64}) format("woff2")}`;
}).join("");

async function bundle(entry, loader) {
  const r = await build({ entryPoints: [entry], bundle: true, minify: true, write: false, format: "esm", target: "es2022", loader, legalComments: "none" });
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
    .replace("<!--STYLE-->", () => `<style>${fontCss}${css}</style>`)
    .replace("<!--SCRIPT-->", () => `<script type="module">${js.replace(/<\/script/gi, "<\\/script")}</script>`);
  const remote = html.match(/(?:src|href)\s*=\s*["']?(?:https?:)?\/\/|url\(\s*["']?(?:https?:)?\/\//i);
  const size = Buffer.byteLength(html);
  if (remote) { console.error(`${v}: names a remote origin near "${remote[0]}"`); failed = true; }
  if (size > MAX) { console.error(`${v}: ${size} bytes is over the ${MAX} byte cap`); failed = true; }
  writeFileSync(join(out, v + ".html"), html);
  console.log(`${v}.html ${(size / 1024).toFixed(0)} KB`);
}
if (failed) process.exit(1);
