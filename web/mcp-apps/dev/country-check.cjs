// Open the live board on a non-US match and report the get_board_data call, the title and any errors (dev host running).
const { chromium } = require('playwright');
(async () => {
  const b = await chromium.launch();
  for (const [s, file] of [["live match: a map fetched by country", "canada"]]) {
    const pg = await b.newPage({ viewport: { width: 1000, height: 1300 } });
    const errs = []; pg.on('pageerror', e => errs.push(e.message.slice(0, 160)));
    pg.on('console', m => { if (m.type() === 'error') errs.push(m.text().slice(0, 160)); });
    await pg.goto('http://127.0.0.1:8791/dev/host.html?s=' + encodeURIComponent(s) + '&log=1');
    await pg.waitForTimeout(3500);
    const f = pg.frames()[1];
    console.log(file, 'calls:', (await pg.evaluate(() => document.body.innerText)).match(/get_board_data[^\n]*/g), 'title:', await f.evaluate(() => document.querySelector('#title').textContent), '| errors:', errs.length ? errs : 'none');
    await pg.screenshot({ path: `/tmp/country-${file}.png` });
    await pg.close();
  }
  await b.close();
})();
