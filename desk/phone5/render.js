// Renderizza gli SVG in PNG (dimensione nativa, deviceScaleFactor 1).
// Uso: node render.js <cartella_svg> <cartella_png> <w> <h>
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

(async () => {
  const [, , inDir, outDir, w, h] = process.argv;
  fs.mkdirSync(outDir, { recursive: true });
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: +w, height: +h }, deviceScaleFactor: 1 });
  for (const f of fs.readdirSync(inDir).filter((n) => n.endsWith('.svg'))) {
    const svg = fs.readFileSync(path.join(inDir, f), 'utf8');
    await page.setContent(`<html><body style="margin:0">${svg}</body></html>`);
    await page.screenshot({ path: path.join(outDir, f.replace('.svg', '.png')), clip: { x: 0, y: 0, width: +w, height: +h } });
  }
  await browser.close();
  console.log('png ok:', outDir);
})();
