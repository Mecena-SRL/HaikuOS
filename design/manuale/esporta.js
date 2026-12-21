// Esporta le icone di icone.js in fogli di simboli SVG (design/icone/), senza <style>:
// node design/manuale/esporta.js
const fs = require('fs'), path = require('path');
const I = require('./icone.js');
const OUT = path.join(__dirname, '..', 'icone');
fs.mkdirSync(OUT, { recursive: true });

// Le classi dei segni diventano attributi, così il file vale ovunque.
const piatto = s => s.replace(/<style>[^<]*<\/style>/g, '')
  .replace(/ class="p"/g, ' fill="currentColor" stroke="none"')
  .replace(/ class="pf"/g, ' fill="currentColor"')
  .replace(/ class="v"/g, ' stroke-width="2"');
// "<svg …viewBox=…>dentro</svg>" → "<symbol id viewBox>dentro</symbol>"
const simbolo = (id, svg) => {
  const vb = svg.match(/viewBox="([^"]+)"/)[1], dentro = svg.slice(svg.indexOf('>') + 1, svg.lastIndexOf('</svg>'));
  return `<symbol id="${id}" viewBox="${vb}">${piatto(dentro)}</symbol>`;
};
const foglio = (nome, righe) => {
  fs.writeFileSync(path.join(OUT, nome), `<svg xmlns="http://www.w3.org/2000/svg">\n<!-- HaikuOS · Carta e luce. Generato da design/manuale/esporta.js: non modificare a mano. -->\n${righe.join('\n')}\n</svg>\n`);
  return righe.length;
};

const n = [];
n.push(foglio('segni.svg', I.SEGNI.map(([id]) =>
  `<symbol id="${id}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round">${piatto(I.segno(id))}</symbol>`)));
for (const l of ['giorno', 'notte']) {
  const c = I.TINTE[l];
  n.push(foglio(`tessere-${l}.svg`, I.TESSERE.map(t => simbolo(t[0], I.tessera(t, c)))));
  n.push(foglio(`file-${l}.svg`, [...I.FOGLI.map(f => simbolo('file-' + f[0], I.foglio(f, c))), ...I.CARTELLE.map(k => simbolo('cartella-' + k[0], I.cartella(k, c)))]));
}
console.log('simboli', n.join(' + '));
