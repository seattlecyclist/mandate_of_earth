// Drives the extension in headless Chromium against the server run-local.sh started, prints what it sees and
// saves screenshots. Usage: node smoke.cjs <base url> <out dir>   (needs the `playwright` package)
const { chromium } = require("playwright");
const [base, out] = process.argv.slice(2);
(async () => {
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 1400, height: 850 }, deviceScaleFactor: 1 });
  const errors = [];
  p.on("pageerror", (e) => errors.push(e.message));
  await p.goto(`${base}/?country=us&moe=${base}`, { waitUntil: "load" });
  await p.waitForSelector("#btn-mandate", { timeout: 30000 });
  console.log("Play button present in the EarthCiv top bar");
  await p.click("#btn-mandate");
  await p.waitForSelector("#moe-step");
  await p.waitForTimeout(600);
  console.log("War Room opened; url hash:", await p.evaluate(() => location.hash));
  const read = () => p.evaluate(() => ({
    season: document.querySelector(".moe header b").textContent,
    hash: document.querySelector(".moe-hash code").textContent,
    legend: [...document.querySelectorAll(".lg-cat")].map((e) => e.textContent.trim().replace(/\s+/g, " ")),
  }));
  console.log("season 0:", JSON.stringify(await read()));
  await p.screenshot({ path: `${out}/earthciv-play-start.png` });
  while (!(await p.$(".moe-result"))) await p.click("#moe-step"); // the panel re-renders after each season; a victory can end it early
  await p.waitForTimeout(800);
  console.log("final:", JSON.stringify(await read()));
  console.log("result:", await p.textContent(".moe-result"));
  await p.screenshot({ path: `${out}/earthciv-play-end.png` });
  console.log("page errors:", errors.length ? errors : "none");
  await b.close();
  process.exit(errors.length ? 1 : 0);
})();
