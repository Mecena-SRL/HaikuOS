// Fotografa le tavole del manuale: node design/manuale/foto.js [scala] [id…]
// Ogni <section class="tavola"> diventa tavole/NN-id.png (NN = ordine nel manuale). OUT=cartella cambia la destinazione,
// PAGINA=file.html fotografa un'altra pagina (es. design/screens/telefono-app/telefono-app.html).
const { chromium } = require('playwright');
const path = require('path'), fs = require('fs');
(async () => {
  const scala = +(process.argv[2] || 2), solo = process.argv.slice(3);
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: scala });
  p.on('pageerror', e => console.error('errore nella pagina:', e.message));
  await p.goto('file://' + path.resolve(process.env.PAGINA || path.join(__dirname, 'manuale.html')));
  await p.waitForFunction(() => document.documentElement.dataset.pronto, null, { timeout: 30000 });
  const stato = await p.evaluate(() => document.documentElement.dataset.pronto);
  if (stato !== '1') throw new Error(stato);
  const ids = await p.$$eval('section.tavola', s => s.map(x => x.id));
  const dir = process.env.OUT || path.join(__dirname, 'tavole');
  fs.mkdirSync(dir, { recursive: true });
  for (const [i, id] of ids.entries()) {
    if (solo.length && !solo.includes(id)) continue;
    await (await p.$('#' + id)).screenshot({ path: path.join(dir, String(i).padStart(2, '0') + '-' + id + '.png') });
  }
  await b.close();
})().catch(e => { console.error(e.message); process.exit(1); });
