// Release a board while a frame is queued, the way an election on reload does, and watch for errors.
const { chromium } = require('playwright');
(async () => {
  const b = await chromium.launch(); const pg = await b.newPage({ viewport: { width: 1000, height: 1300 } });
  const errs = []; pg.on('console', m => { if (/drawImage|InvalidState/.test(m.text())) errs.push(m.text().slice(0, 120)); });
  pg.on('pageerror', e => errs.push(e.message.slice(0, 120)));
  await pg.goto('http://127.0.0.1:8791/dev/host.html?s=' + encodeURIComponent('live match: which bloc is mine') + '&log=0');
  await pg.waitForTimeout(3000);
  const f = pg.frames()[1];
  // Open a second board on the same channel: the first loses the election and releases its canvases.
  await f.evaluate(() => { const c = new BroadcastChannel("moe-board"); c.postMessage({ name: "match-live", id: "zzz", born: 1e15, key: { createdAt: 9e15, seq: 1 } }); });
  await pg.waitForTimeout(1500);
  console.log('superseded:', await f.evaluate(() => document.body.classList.contains('superseded')), '| errors:', errs.length ? errs : 'none');
  await b.close();
})();
