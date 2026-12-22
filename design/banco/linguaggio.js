// Pezzi delle tavole del linguaggio delle app: segni nuovi, scene, onde, note. Tutto finto ma sempre uguale.
const NUOVI = {
  scegli: '<path d="M4.5 2.5v10.3l2.6-2.4 1.8 3.9 1.7-.8-1.8-3.8h3.6z"/>', aggancio: '<path d="M3.5 2.5V8a4.5 4.5 0 0 0 9 0V2.5h-3V8a1.5 1.5 0 0 1-3 0V2.5zM3.5 5.5h3M9.5 5.5h3"/>',
  passaggio: '<path d="M2.5 4v8L8 8zM13.5 4v8L8 8z"/>', onda: '<path d="M2.5 7v2M5 5v6M7.5 2.5v11M10 5.5v5M12.5 7v2"/>', rullo: '<path class="v" d="M2.5 4h4M6.5 8h5M4.5 12h3M11.5 4h2"/>',
  manopola: '<circle cx="8" cy="8" r="5.5"/><path d="M8 8l2.8-3.4"/>', mixer: '<path d="M4 2.5v11M8 2.5v11M12 2.5v11"/><path class="v" d="M2.5 10h3M6.5 5h3M10.5 8h3"/>',
  metronomo: '<path d="M6 2.5h4l2.5 11h-9zM8 10.5l3.5-6"/>', passi: '<rect class="p" x="2.5" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="9" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="2.5" y="9" width="4.5" height="4.5" rx="1"/><rect class="p" x="9" y="9" width="4.5" height="4.5" rx="1"/>',
  tamburo: '<ellipse cx="8" cy="7" rx="5.5" ry="2"/><path d="M2.5 7v4.5c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2V7M3.5 2l3 3.2M12.5 2l-3 3.2"/>', chitarra: '<path d="M13.5 2.5L8.9 7.1M9.3 6.7C8 5.6 6.4 5.9 5.8 7c-.6 1-1.400.9-2.200 1.700-1.300 1.200-1.100 3-.1 4 1 1 2.800 1.200 4-.1.800-.8.700-1.600 1.700-2.200 1.100-.6 1.400-2.300.1-3.700z"/><circle cx="6.300" cy="9.700" r=".900"/>',
  arco: '<path d="M2.500 13.500l11-11M4 14c3.500-.500 9.500-6 10-10"/>', basso: '<path d="M10.500 2.500v11M5.500 2.500v11M5.500 5h5M5.500 8h5M5.500 11h5"/>',
  'a-sinistra': '<path d="M2.500 4h11M2.500 8h7M2.500 12h9"/>', 'al-centro': '<path d="M2.500 4h11M4.500 8h7M3.500 12h9"/>', pari: '<path d="M2.500 4h11M2.500 8h11M2.500 12h11"/>', puntato: '<path d="M6 4h7.500M6 8h7.500M6 12h7.500M2.800 4h.01M2.800 8h.01M2.800 12h.01"/>',
  contagocce: '<path d="M9.8 4.800l1.700-1.800a1.500 1.500 0 0 1 2.200 2.200L12 6.900M8.500 3.500l4.200 4.200M10.200 5.200L4 11.400l-1.500 2.600 2.600-1.500 6.200-6.200"/>',
  albero: '<path d="M3 3.5h5M3 3.5v9h3M3 8h3M8 8h5M8 12.5h5"/>', confronto: '<path d="M8 2.5v11M2.5 4.5h3M2.5 7.5h3M10.5 7.5h3M10.5 10.5h3"/>',
  coda: '<path d="M2.500 8h6.500M6.500 5.500L9 8l-2.500 2.500M11.500 3.500v9M13.500 3.500v9"/>', zone: '<rect x="1.500" y="3" width="13" height="10" rx="1"/><path d="M4 7V5.500h2M12 7V5.500h-2M4 9v1.500h2M12 9v1.500h-2"/>',
};
const S = (id, w) => SVG16(NUOVI[id] || segno(id), ' class="s"' + (w ? ' style="width:' + w + 'px;height:' + w + 'px"' : ''));
const caso = s => () => (s = s * 16807 % 2147483647) / 2147483647;
const P = c => '--p:var(--pigmento-' + c + ')';

// Cinque scene da 160×90, una volta sola: poi si riusano.
const SCENE = {
  tramonto: '<rect width="160" height="56" fill="url(#g1)"/><circle cx="80" cy="49" r="13" fill="#FFE3A3"/><rect y="55" width="160" height="35" fill="#3B2551"/><path stroke="#FFBE6B" stroke-width="2.2" stroke-linecap="round" d="M66 60h28M70 65h20M67 70h24M73 75h14M70 80h18M75 85h10"/>',
  onde: '<rect width="160" height="44" fill="url(#g2)"/><circle cx="104" cy="22" r="9" fill="#FFF8E0"/><rect y="42" width="160" height="26" fill="#2A9DB5"/><path fill="#59C2CB" d="M0 54c20-5 34 5 54 0s36-5 54 0 34 5 52 0v18H0z"/><path fill="#E9D3A4" stroke="#fff" stroke-width="2.4" d="M-3 68c20-7 34 5 54 0s36-7 54-1 34 6 58-1v30H-3z"/>',
  aurora: '<rect width="160" height="90" fill="url(#g3)"/><path fill="none" stroke="#3FD6A0" stroke-width="11" stroke-linecap="round" opacity=".34" d="M-6 36c34-22 54 12 86-6s52-18 88 2"/><path fill="none" stroke="#8CF0C6" stroke-width="3.4" stroke-linecap="round" opacity=".7" d="M-6 38c34-22 54 12 86-6s52-18 88 2"/><path fill="#fff" opacity=".8" d="M18 14h1v1h-1zM52 8h1v1h-1zM96 12h1v1h-1zM132 9h1v1h-1zM144 50h1v1h-1zM30 54h1v1h-1zM70 58h1v1h-1z"/><path fill="#04070C" d="M0 74c30-9 52 2 82-5s54-1 78 1v20H0z"/>',
  dune: '<rect width="160" height="90" fill="url(#g4)"/><path fill="#D98B45" d="M0 58c30-16 58-4 84-12s50-6 76 2v42H0z"/><path fill="#B9682C" d="M84 46c-10 12-2 26-34 44H0V72c40 2 60-14 84-26z"/><path fill="#E8A561" d="M160 60c-40-6-60 14-110 30h110z"/>',
  citta: '<rect width="160" height="90" fill="url(#g5)"/><circle cx="126" cy="18" r="6" fill="#F6F1DC"/><path fill="#0A0E1C" d="M0 90V54h12V44h14v18h10V36h12v20h12V46h16v14h10V32h10v26h14V44h12v16h12V40h12v18h14v32z"/><path fill="#F5C860" d="M4 60h2v2H4zM16 50h2v2h-2zM21 56h2v2h-2zM40 42h2v2h-2zM44 50h2v2h-2zM66 52h2v2h-2zM72 60h2v2h-2zM90 38h2v2h-2zM94 48h2v2h-2zM114 50h2v2h-2zM138 46h2v2h-2zM143 56h2v2h-2z"/>',
};
document.body.insertAdjacentHTML('afterbegin', '<svg width="0" height="0" style="position:absolute"><defs>' +
  [['g1', '#33265F', '#D9573F 55%', '#FFB35C'], ['g2', '#5DA9E0', '#CFE6EE 70%', '#FBEBCB'], ['g3', '#07101F', '#0E2A3A 60%', '#123B3C'], ['g4', '#7FB6DB', '#E6E3D2 45%', '#F1D9A8'], ['g5', '#141A3A', '#3B2E5E 60%', '#7A4A6A']]
    .map(([id, a, b, c]) => '<linearGradient id="' + id + '" x2="0" y2="1"><stop stop-color="' + a + '"/><stop offset="' + b.split(' ')[1] + '" stop-color="' + b.split(' ')[0] + '"/><stop offset="1" stop-color="' + c + '"/></linearGradient>').join('') + '</defs>' +
  Object.entries(SCENE).map(([k, v]) => '<symbol id="sc-' + k + '" viewBox="0 0 160 90" preserveAspectRatio="xMidYMid slice">' + v + '</symbol>').join('') + '</svg>');
const scena = (k, stile = '') => '<svg style="' + stile + '"><use href="#sc-' + k + '" width="100%" height="100%"/></svg>';

// Forma d'onda a barrette: w×h punti; forma: come cresce e cala, da 0 a 1.
function onda(w, h, seme, forma = x => .55 + .45 * Math.sin(x * 9 + seme)) {
  const r = caso(seme * 7919 + 13); let d = '';
  for (let x = 2; x < w - 1; x += 3) { const a = Math.max(.6, (h / 2 - 1.5) * Math.max(0, forma(x / w)) * (.35 + .65 * r())); d += 'M' + x + ' ' + (h / 2 - a).toFixed(1) + 'v' + (2 * a).toFixed(1); }
  return '<svg viewBox="0 0 ' + w + ' ' + h + '" height="' + h + '" preserveAspectRatio="none" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="' + d + '"/></svg>';
}
// Note di una regione: [tempo 0-1, altezza 0-1, durata 0-1].
const notine = (w, h, n, a = 3) => '<svg viewBox="0 0 ' + w + ' ' + h + '" height="' + h + '" preserveAspectRatio="none" fill="none" stroke="currentColor" stroke-width="' + a + '" stroke-linecap="round"><path d="' +
  n.map(([t, y, d]) => 'M' + (4 + t * (w - 8)).toFixed(1) + ' ' + (h - 5 - y * (h - 10)).toFixed(1) + 'h' + Math.max(.1, d * (w - 8)).toFixed(1)).join('') + '"/></svg>';
// Manopola: arco di 270 gradi, pieno fino al valore; da = dove comincia (0,5 per l'equilibrio).
function manopola(nome, v, testo, da = 0) {
  const p = a => { const g = (135 + 270 * a) * Math.PI / 180; return (20 + 15 * Math.cos(g)).toFixed(2) + ' ' + (20 + 15 * Math.sin(g)).toFixed(2); };
  const arco = (a, b) => 'M' + p(a) + 'A15 15 0 ' + (Math.abs(b - a) > .667 ? 1 : 0) + ' 1 ' + p(b), [x, y] = p(v).split(' ');
  return '<span class="manopola"><svg viewBox="0 0 40 40" fill="none" stroke-width="4" stroke-linecap="round"><path stroke="color-mix(in srgb, var(--inchiostro) 14%, transparent)" d="' + arco(0, 1) + '"/>' + (v === da ? '' : '<path stroke="var(--accento)" d="' + arco(Math.min(da, v), Math.max(da, v)) + '"/>') + '<path stroke="var(--inchiostro)" stroke-width="2" d="M' + (20 + (x - 20) * .3).toFixed(1) + ' ' + (20 + (y - 20) * .3).toFixed(1) + 'L' + (20 + (x - 20) * .62).toFixed(1) + ' ' + (20 + (y - 20) * .62).toFixed(1) + '"/></svg><b>' + testo + '</b>' + nome + '</span>';
}
const cursore = (v, da = 0) => '<span class="cursore' + (da ? ' centro' : '') + '"><span class="pieno" style="left:' + Math.min(da, v) + '%;width:' + Math.abs(v - da) + '%"></span><span class="pomo" style="left:' + v + '%"></span></span>';
const par = (nome, v, testo, k = 0, da = 0) => '<div class="par"><span>' + nome + '</span>' + cursore(v, da) + '<span class="val">' + testo + '</span><i class="chiave' + (k ? ' si' : '') + '"></i></div>';
const segmenti = (voci, si) => '<span class="segmenti">' + voci.map((v, i) => '<span' + (i === si ? ' class="si"' : '') + '>' + v + '</span>').join('') + '</span>';
const cap = (...v) => '<span class="cap">' + v.map(x => Array.isArray(x) ? '<span class="si">' + S(x[0]) + '</span>' : '<span>' + S(x) + '</span>').join('') + '</span>';
const testa = ({ sx = '', mezzo = '', dx = '', doc, app, lato = 1, sotto = null, isp = 1 }) => '<div class="intestazione"><span class="comandi"><i class="comando chiudi"></i><i class="comando riduci"></i><i class="comando ingrandisci"></i></span>' +
  (lato !== null ? '<span class="o' + (lato ? ' acceso' : '') + '">' + S('pannello') + '</span>' : '') + sx + (mezzo ? '<span class="mezzo">' + mezzo + '</span>' : '') +
  '<span class="fine">' + dx + (sotto !== null ? '<span class="o' + (sotto ? ' acceso' : '') + '">' + S('pannello-sotto') + '</span>' : '') + (isp !== null ? '<span class="o' + (isp ? ' acceso' : '') + '">' + S('ispettore') + '</span>' : '') + '<span class="nome"><b>' + doc + '</b><i class="stato"></i><small>' + app + '</small></span></span></div>';
// Righello del tempo: px per unità, ogni quante unità la scritta.
const righello = (w, px, ogni, scritta, mezzi = 2) => { let h = ''; for (let i = 0; i * px <= w; i += ogni / mezzi) h += '<i class="' + (i % ogni ? '' : 'f') + '" style="left:' + i * px + 'px"></i>' + (i % ogni || i * px > w - 24 ? '' : '<span style="left:' + i * px + 'px">' + scritta(i) + '</span>'); return h; };
