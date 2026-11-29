// Open every test-host scenario under the spec's default view CSP and report fonts and errors.
// Needs the test host running (npm run dev) and Playwright. Usage: node dev/csp-check.cjs
const { chromium } = require("playwright");
(async () => {
  const b = await chromium.launch(), p = await b.newPage();
  const errors = [];
  p.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  p.on("pageerror", (e) => errors.push(e.message));
  await p.goto("http://127.0.0.1:8791/dev/host.html?demo=1");
  const names = await p.$$eval("#pick option", (o) => o.map((x) => x.textContent));
  for (const n of names) {
    errors.length = 0;
    await p.goto("http://127.0.0.1:8791/dev/host.html?demo=1&s=" + encodeURIComponent(n));
    await p.waitForTimeout(2000);
    const fonts = await p.evaluate(() => [...window.__inner("html").ownerDocument.fonts].filter((f) => f.status === "loaded").length);
    console.log(`${n.padEnd(32)} fonts loaded: ${fonts}/6  errors: ${errors.length ? errors.join(" | ") : "none"}`);
  }
  await b.close();
})();
