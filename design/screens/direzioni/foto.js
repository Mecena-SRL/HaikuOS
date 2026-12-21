// Fotografa le due strade: node foto.js [scala] [cartella] → dir-a.png, dir-b.png
const { chromium } = require('playwright'), path = require('path');
(async () => {
  const s = +(process.argv[2] || 1), out = process.argv[3] || __dirname;
  const b = await chromium.launch(), p = await b.newPage({ viewport: { width: 1880, height: 1400 }, deviceScaleFactor: s });
  await p.goto('file://' + path.join(__dirname, 'direzioni.html'));
  await p.waitForFunction(() => document.body.dataset.pronto === '1'); await p.waitForTimeout(300);
  for (const k of ['a', 'b']) await (await p.$('#dir-' + k)).screenshot({ path: path.join(out, `dir-${k}.png`) });
  await b.close();
})();
