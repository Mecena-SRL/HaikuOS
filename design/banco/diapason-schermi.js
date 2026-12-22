// Tutti gli schermi di Diapason in una cartella, blocco per blocco, di sera e di giorno: node design/banco/diapason-schermi.js CARTELLA [scala] [filtro]
// Accanto alle immagini scrive «Guarda tutto.html», che le sfoglia senza rete.
const { chromium } = require('playwright'), fs = require('fs'), path = require('path');
const STRU = { chitarra: 'Chitarra', piano: 'Pianoforte', basso: 'Basso', archi: 'Archi', batteria: 'Batteria', note: 'Note della scala', passi: 'Passi col batterista' };
const SOTTO = ['Note', 'Spartito', 'Passi', 'Suono', 'Prove', 'Mixer'];
const BLOCCHI = {
  'Crea': [['Semplice', "creaS(t)"], ['Pro', "bancoPro(t)"], ['Montaggio', "bancoMontato(t)"]],
  'Registra': [['Semplice', "registraS(t)"], ['Pro', "registraB(t)"]],
  'Mixa': [['Semplice', "mixaS(t)"], ['Pro', "mixaB(t)"], ['Mixer staccato', "mixerPro(t)"]],
  'Le prove': [['Cartella chiusa, sfogliata, aperta', "cartellaP(t)"], ['Sopra il banco, col testo', "proveSopra(t)"]],
  'I giri': [['Accanto al brano', "giriB(t)"]],
  'Gli strumenti, Semplice': Object.keys(STRU).flatMap(k => [[STRU[k], `creaS(t, '${k}')`], [STRU[k] + ', da vicino', `sottoS(t, ['${k}'])`]]).slice(1),
  "L'armonia e i musicisti": [['Gli accordi, provarne uno', "accordiB(t)"], ['Gli accordi, Semplice', "creaS(t, 'accordi')"], ['Tempo e tonalità', "tempoB(t)"], ['I musicisti', "musicistiB(t)"]],
  'Il pannello sotto, Pro': SOTTO.slice(1).flatMap((n, i) => [[n, `bancoPro(t, ${i + 1})`], [n + ', da vicino', `vistaSotto(t, ${i + 1})`]]),
  'Il video': [['Flottante', "videoF(t)"], ['Agganciato, disposizione Immagini', "videoFisso(t)"], ['Dove può stare', "videoPosti(t)"], ['Tutte le opzioni', "videoOpzioni(t)"], ["Sull'altro schermo, per chi suona", "videoSchermo(t)"], ['Semplice', "videoS(t)"]],
  'Il master e il disco': [['Rifinire il brano', "masterB(t)"], ['Il disco', "discoB(t)"], ['La consegna', "consegnaB(t)"], ['Condividi, Semplice', "condividiS(t)"]],
  'Gli effetti': [['Scegliere un effetto', "scegliP(t)"], ['Aperti sul mixer', "inOperaP(t)"], ['Tutti, Semplice', "sempliciP(t)"], ...['Equalizzatore', 'Equalizzatore, solo dove fischia', 'Saturazione', 'Ampli', 'Compressore', 'Compressore a bande', 'Transitori', 'Limitatore', 'Intonazione', 'Sibilanti', 'Pulizia', 'Riverbero', 'Eco', 'Movimento', 'Porta', 'Larghezza', 'Misure'].map(n => [n, `PLUGIN_P['${n}'](t)`])],
  'Il palco': [['Suonare dal vivo', "palcoB(t)"]],
  'Lo spartito': [['A pagine', "bancoPagine(t)"]],
  'I pannelli': [['Spostarne uno dal nome', "bancoSposta(t)"], ['Pannelli di lato', "fogliLato(t)"], ['A riposo e quando ci passi', "riposo(t)"]],
};
const due = n => String(n).padStart(2, '0');
(async () => {
  const [out, scala = 2, filtro = ''] = process.argv.slice(2), b = await chromium.launch(), elenco = [];
  const lavori = Object.entries(BLOCCHI).flatMap(([bl, v], i) => { const c = due(i + 1) + ' ' + bl; elenco.push([bl, v.map(([n], k) => [n, c + '/' + due(k + 1) + ' ' + n + '.png'])]); return v.flatMap(([n, f], k) => [['Sera', 'notte'], ['Giorno', 'giorno']].map(([o, t]) => ({ f, t, file: path.join(out, o, c, due(k + 1) + ' ' + n + '.png') }))); }).filter(l => l.file.includes(filtro));
  await Promise.all([0, 1, 2].map(async () => {
    const p = await b.newPage({ viewport: { width: 1800, height: 1200 }, deviceScaleFactor: +scala });
    p.on('pageerror', e => console.error('errore:', e.message));
    await p.goto('file://' + path.join(__dirname, 'diapason.html')); await p.evaluate(() => { const s = [...document.querySelectorAll('svg')].filter(x => x.querySelector('symbol')); document.body.replaceChildren(...s, Object.assign(document.createElement('div'), { id: 'quadro', style: 'width:max-content' })); document.body.style.cssText = 'margin:0;padding:0;background:none'; document.documentElement.style.background = 'none'; return document.fonts.ready; });
    for (let l; l = lavori.shift();) {
      await p.evaluate(([f, t]) => { document.getElementById('quadro').innerHTML = new Function('t', 'return ' + f)(t); }, [l.f, l.t]);
      fs.mkdirSync(path.dirname(l.file), { recursive: true });
      await (await p.$('#quadro')).screenshot({ path: l.file, omitBackground: true });
    }
  }));
  await b.close();
  fs.writeFileSync(path.join(out, 'Guarda tutto.html'), `<!doctype html><html lang="it"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Diapason, tutti gli schermi</title><style>body{margin:0;font:15px/1.5 Inter,system-ui,sans-serif;background:#0f1012;color:#e8e9eb}body.g{background:#eceef0;color:#17181a}header{position:sticky;top:0;display:flex;gap:18px;align-items:center;padding:14px 32px;background:inherit;z-index:1;flex-wrap:wrap}h1{font-size:18px;margin:0 auto 0 0}a,button{color:inherit;font:inherit;text-decoration:none;opacity:.7;background:none;border:0;cursor:pointer;padding:4px 0}a:hover,button:hover{opacity:1}button{opacity:1;font-weight:600}h2{font-size:26px;margin:56px 0 0}main{max-width:1680px;margin:auto;padding:0 32px 80px}h3{font-size:15px;font-weight:500;margin:26px 0 10px;opacity:.75}img{max-width:100%;display:block}h2{scroll-margin-top:70px}</style><header><h1>Diapason</h1>${elenco.map(([n], i) => `<a href="#b${i}">${n}</a>`).join('')}<button id="o">Di giorno</button></header><main>${elenco.map(([n, v], i) => `<h2 id="b${i}">${n}</h2>` + v.map(([m, f]) => `<h3>${m}</h3><img loading="lazy" alt="${m}" data-f="${f}">`).join('')).join('')}</main><script>let g=0;const d=()=>{document.body.className=g?'g':'';o.textContent=g?'Di sera':'Di giorno';document.querySelectorAll('img').forEach(i=>i.src=encodeURI((g?'Giorno/':'Sera/')+i.dataset.f))};o.onclick=()=>{g=!g;d()};d()</script></html>`);
})();
