// Riempie le tavole di manuale.html: icone da icone.js, token e prove da dati.js. Alla fine <html data-pronto="1">.
(async function () {
  const $ = (q, r = document) => r.querySelector(q), $$ = (q, r = document) => [...r.querySelectorAll(q)];
  const add = (sel, html) => { const e = typeof sel === 'string' ? $(sel) : sel; e.insertAdjacentHTML('beforeend', html); return e; };
  const T = n => TOKENS.color.tokens.find(t => t.name === n);
  const val = (n, l = 'giorno') => { let v = T(n).value; v = typeof v === 'string' ? v : v[l]; return v[0] === '{' ? val(v.slice(1, -1), l) : v; };
  const cap = s => s[0].toUpperCase() + s.slice(1);
  const lin = c => (c /= 255) <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4;
  const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
  const lum = h => { const [r, g, b] = rgb(h).map(lin); return .2126 * r + .7152 * g + .0722 * b; };
  const cr = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + .05) / (Math.min(x, y) + .05); };
  const f2 = x => x.toFixed(2).replace('.', ','), fs = x => String(+x.toFixed(2)).replace('.', ',');
  const S = (id, z = 16, forza) => SVG16(segno(id), ` class="s" width="${z}" height="${z}"` + (forza ? ` style="width:${z}px;height:${z}px"` : ''));
  const dim = (svg, z) => svg.replace('<svg ', `<svg width="${z}" height="${z}" `);
  const tema = el => (['sera', 'notte'].includes(el.dataset.l || el.closest('[data-theme]').dataset.theme) ? 'notte' : 'giorno');
  const nomeSegno = id => SEGNI.find(s => s[0] === id)[1];
  const LUCI = TOKENS.color.themes;

  // ── tavole riempite da dati ────────────────────────────────────────────────────────────
  const FAM = { sabbia: 'Scrivere e file', lago: 'Parlare', salvia: 'Tempo e strumenti', glicine: 'Guardare e giocare', ardesia: 'Sistema' };
  for (const p in FAM) add('#pigmenti', `<div><div class="campione" style="background:linear-gradient(90deg,${val('pigmento-' + p)} 50%,${val('pigmento-' + p, 'notte')} 50%)"></div><b style="display:block;margin-top:6px;font-size:13px">${cap(p)}</b><span class="nota" style="display:block">${FAM[p]}</span><code style="font-size:11px;color:var(--inchiostro-3)">${val('pigmento-' + p)} · ${val('pigmento-' + p, 'notte')}</code></div>`);
  ['luce', 'mare', 'viola', 'ambra', 'rosa', 'inchiostro'].map(a => ['accento-' + a, cap(a), 'su-accento-' + a]).forEach(([bg, nome, fg]) =>
    add('#accenti', `<div><div class="titoli" style="height:72px;border-radius:var(--angolo-6);background:linear-gradient(90deg,${val(bg)} 50%,${val(bg, 'sera')} 50%);display:grid;grid-template-columns:1fr 1fr;place-items:center;font-size:24px"><span style="color:${val(fg)}">Aa</span><span style="color:${val(fg, 'sera')}">Aa</span></div><b style="display:block;margin-top:6px;font-size:12px">${nome}${bg === 'accento-luce' ? ' · base' : ''}</b><code style="font-size:11px;color:var(--inchiostro-3)">${val(bg)} · ${val(bg, 'sera')}</code></div>`));
  [['alba', 'Alba', '6–9'], ['giorno', 'Giorno', '9–16'], ['tramonto', 'Tramonto', '16–19'], ['sera', 'Sera', '19–6'], ['notte', 'Notte', 'a scelta']].forEach(([l, n, h]) =>
    add('#cieli', `<div><div class="campione" style="height:96px;background:linear-gradient(${val('cielo-alto', l)},${val('cielo-basso', l)});box-shadow:inset 0 -14px 18px -8px ${val('alone', l)}"></div><b style="font-size:12px;display:block;margin-top:6px">${n}</b><span class="nota">${h}</span></div>`));

  for (const th of LUCI) add('#seiluci', `<div class="luce" data-theme="${th.id}"><div class="cielo luce-cielo"><div class="foglio davanti hk">
    <div class="intestazione"><span class="comandi"><i class="comando chiudi"></i><i class="comando riduci"></i><i class="comando ingrandisci"></i></span><span class="nome">${th.name}</span></div>
    <div style="padding:12px 16px 14px;display:flex;flex-direction:column;gap:5px">
      <div style="font-size:13px">Inchiostro: il testo che leggi.</div>
      <div style="font-size:13px;color:var(--inchiostro-2)">Inchiostro 2: le cose secondarie.</div>
      <div style="font-size:11px;color:var(--inchiostro-3)">Inchiostro 3: note e date · 17:16</div>
      <div style="display:flex;gap:8px;align-items:center;margin-top:6px"><span class="pulsante principale">Apri</span><span class="pulsante">Annulla</span><span class="distintivo attenzione">3</span><span class="etichetta" style="color:var(--sigillo-testo);border-color:var(--sigillo)"><i data-s="errore"></i>Disco pieno</span></div>
    </div></div></div>
    <div class="luce-valori">${['carta', 'carta-incavo', 'inchiostro', 'inchiostro-2', 'inchiostro-3', 'linea-forte', 'sigillo', 'sigillo-testo'].map(n => `<span><i style="background:${val(n, th.id)}"></i>${n}<code>${val(n, th.id)}</code></span>`).join('')}</div></div>`);

  const carta = val('carta');
  add('#primadopo', '<tr><th>Ruolo</th><th>Prima · theme.rs</th><th>Dopo · token</th><th>Soglia</th></tr>');
  [['Testo secondario', 'text2', '#646E7C', 'inchiostro-2', 4.5], ['Note, date, metadati', 'text3', '#9CA2A9', 'inchiostro-3', 4.5], ['Sigillo come forma', 'seal', '#DE7B63', 'sigillo', 3],
   ['Testo d’errore', 'red', '#C8553D', 'sigillo-testo', 4.5], ['Testo d’avviso', 'yellow', '#D9A441', 'avviso-testo', 4.5], ['Testo «fatto»', 'green', '#5E9B62', 'bene-testo', 4.5]].forEach(([r, v, h, t, s]) => {
    const a = cr(h, carta), b = cr(val(t), carta), ok = x => x >= s ? `<b style="color:var(--bene-testo)">${f2(x)} ✓</b>` : `<b style="color:var(--sigillo-testo)">${f2(x)} ✗</b>`;
    add('#primadopo', `<tr><td>${r}</td><td><span style="color:${h};font-weight:700">Aa</span> <code>${v} ${h}</code> ${ok(a)}</td><td><span style="color:${val(t)};font-weight:700">Aa</span> <code>${t} ${val(t)}</code> ${ok(b)}</td><td>${fs(s)}:1</td></tr>`);
  });
  for (const th of LUCI) add('#scale-testo', `<div class="scala-riga" style="background:${val('carta', th.id)};color:${val('inchiostro', th.id)}"><span style="font-size:12px">${th.name}</span>${['inchiostro', 'inchiostro-2', 'inchiostro-3', 'inchiostro-spento'].map(n => `<span style="color:${val(n, th.id)}">Aa <small>${f2(cr(val(n, th.id), val('carta', th.id)))}</small></span>`).join('')}</div>`);
  add('#scale-testo', '<p class="didascalia">Da sinistra: inchiostro, inchiostro 2, inchiostro 3, spento. Lo spento resta sotto apposta: dice «non si può usare».</p>');
  for (const th of LUCI) {
    const p = PROVE.filter(x => x[0] === th.id);
    add('#matrice', `<div><b style="font-size:12px;display:block;margin-bottom:6px">${th.name} · ${p.length}</b>${p.map(([, a, b, r, s, k]) => `<div class="prova-riga" title="${k} · ${fs(s)}:1"><i style="background:${val(a, th.id)}${s < 4.5 ? ';border-radius:50%' : ''}"></i><span>${a} / ${b}</span><b>${f2(r)}</b></div>`).join('')}</div>`);
  }

  for (const g of TOKENS.type.groups) add('#scale', `<div><h4 class="sez">${g.name}</h4>${g.styles.map(s => `<div class="stile"><div class="${s.name}">${s.sample}</div><span class="nota">${s.name} · ${parseInt(s.fontSize)}/${parseInt(s.lineHeight)}${s.fontWeight == 700 ? ' grassetto' : ''} · ${s.usage}</span></div>`).join('')}</div>`);

  for (const t of TOKENS.spacing.tokens) add('#spaziature', `<div class="spazio"><code>${t.name}</code><i style="width:${parseInt(t.value) * 4}px"></i><span class="nota" style="font-size:12px">${t.usage}</span></div>`);
  add('#spaziature', '<p class="didascalia">Le barre sono ingrandite 4 volte.</p>');
  add('#altezze', `<tr><th></th><th>Scrivania</th><th>Telefono, tablet</th><th>Tastierino</th><th>TV, console</th><th>Terminale</th></tr>
    ${[['Riga di elenco e menu', 26, 44, 22, 48, '1 cella'], ['Intestazione del foglio', 40, 52, 20, 48, '1 cella'], ['Comandi del foglio', '20, passo 25', '22 sul tablet', '—', '—', '—'], ['Barra di sistema', '30 (isole 26)', 28, 14, '—', '1 cella'], ['Orizzonte', '38 (isole 44)', 48, '22 (tasti funzione)', '48 (riga del pad)', '1 cella'],
       ['Segno', 16, 24, 16, '24–32', '1 carattere'], ['Corpo del testo', 13, 16, 13, 20, '8×16'], ['Bersaglio minimo', 24, 44, 'un tasto', 'il fuoco', 'una cella']].map(r => `<tr><td>${r[0]}</td>${r.slice(1).map(x => `<td>${x}</td>`).join('')}</tr>`).join('')}`);

  const GRIGLIE = [
    { n: 'Scrivania', d: '1280×800 · 12 colonne · margine 24 · intervallo 16', w: 1280, h: 800, s: .275, col: 12, m: 24, g: 16, su: 26, giu: 38 },
    { n: 'Tablet', d: '800×1280 · 8 colonne · 24 · 16', w: 800, h: 1280, s: .172, col: 8, m: 24, g: 16, su: 28, giu: 48 },
    { n: 'Telefono', d: '360×780 · 4 colonne · 16 · 12', w: 360, h: 780, s: .282, col: 4, m: 16, g: 12, su: 28, giu: 104 },
    { n: 'Tastierino', d: '240×320 · 1 colonna · 6', w: 240, h: 320, s: .6875, col: 1, m: 6, g: 0, su: 34, giu: 22 },
    { n: 'Game Boy', d: '240×160 · 1 colonna · 4', w: 240, h: 160, s: 1, col: 1, m: 4, g: 0, su: 34, giu: 16 },
    { n: 'TV e console', d: '960×540 · 12 colonne · margine sicuro 5%', w: 960, h: 540, s: .37, col: 12, m: 48, g: 24, su: 27, giu: 75, sicuro: 1 },
    { n: 'Terminale', d: '80×24 celle da 8×16', w: 640, h: 384, s: .52, celle: 1 }];
  for (const G of GRIGLIE) {
    const s = G.s, W = G.w * s, Hh = G.h * s; let inner = '';
    if (G.celle) inner = `<div style="position:absolute;inset:0;background-image:linear-gradient(90deg,var(--linea) 1px,transparent 1px),linear-gradient(var(--linea) 1px,transparent 1px);background-size:${8 * s}px ${16 * s}px"></div>
      <div style="position:absolute;left:0;right:0;top:0;height:${16 * s}px;background:var(--pigmento-ardesia)"></div><div style="position:absolute;left:0;right:0;bottom:0;height:${16 * s}px;background:var(--pigmento-ardesia)"></div>
      <div style="position:absolute;left:${16 * s}px;top:${48 * s}px;width:${44 * 8 * s}px;height:${15 * 16 * s}px;border:1px solid var(--inchiostro-3)"></div>`;
    else {
      inner = `<div style="position:absolute;left:0;right:0;top:0;height:${G.su * s}px;background:var(--pigmento-ardesia)"></div><div style="position:absolute;left:0;right:0;bottom:0;height:${G.giu * s}px;background:var(--pigmento-ardesia)"></div>
        <div style="position:absolute;left:0;top:${G.su * s}px;bottom:${G.giu * s}px;width:${G.m * s}px;background:color-mix(in srgb,var(--pigmento-sabbia) 70%,transparent)"></div><div style="position:absolute;right:0;top:${G.su * s}px;bottom:${G.giu * s}px;width:${G.m * s}px;background:color-mix(in srgb,var(--pigmento-sabbia) 70%,transparent)"></div>`;
      const cw = (G.w - 2 * G.m - (G.col - 1) * G.g) / G.col;
      for (let c = 0; c < G.col; c++) inner += `<div style="position:absolute;top:${G.su * s}px;bottom:${G.giu * s}px;left:${(G.m + c * (cw + G.g)) * s}px;width:${cw * s}px;background:color-mix(in srgb,var(--pigmento-lago) 55%,transparent)"></div>`;
      if (G.sicuro) inner += `<div style="position:absolute;left:0;right:0;top:0;height:${27 * s}px;background:color-mix(in srgb,var(--pigmento-sabbia) 70%,var(--carta))"></div><div style="position:absolute;left:0;right:0;bottom:0;height:${27 * s}px;background:color-mix(in srgb,var(--pigmento-sabbia) 70%,var(--carta))"></div><div style="position:absolute;inset:${27 * s}px ${48 * s}px;border:1px dashed var(--inchiostro-2)"></div>`;
    }
    add('#griglie', `<div class="schema-forma"><div class="area" style="width:${W}px;height:${Hh}px">${inner}</div><div><b>${G.n}</b><div class="nota" style="font-size:12px">${G.d}</div></div></div>`);
  }

  for (const t of TOKENS.radius.tokens) {
    if (t.name === 'angolo-10') continue; // vecchio: solo per le tavole delle app di prima
    const r = t.value === '999px' ? '36px' : t.value, w = t.value.endsWith('%') ? '72px' : '100%';
    add('#angoli', `<div class="angolo-c"><div class="forma" style="border-radius:${r};width:${w}"></div><b style="font-size:13px">${{ '26%': 'tessera · 26%', '999px': 'pillola', '50%': 'tondo' }[t.value] || parseInt(t.value) + ' punti'}</b><span class="nota" style="font-size:12px;line-height:16px">${t.usage}</span></div>`);
  }
  for (const [l, n] of [['giorno', 'Giorno'], ['sera', 'Sera'], ['notte', 'Notte']]) add('#livelli', `<div class="livello cielo" data-theme="${l}">
    <div class="foglio hk" style="position:absolute;left:22px;top:22px;width:200px;height:150px"><div class="intestazione"><span class="comandi dietro"><i class="comando chiudi"></i><i class="comando riduci"></i><i class="comando ingrandisci"></i></span><span class="nome">Dietro</span></div></div>
    <div class="foglio davanti hk" style="position:absolute;left:120px;top:62px;width:230px;height:140px"><div class="intestazione"><span class="comandi"><i class="comando chiudi"></i><i class="comando riduci"></i><i class="comando ingrandisci"></i></span><span class="nome">Davanti</span></div></div>
    <div class="menu hk" style="position:absolute;left:250px;top:120px;min-width:0;width:130px"><div class="voce prima">Apri</div><div class="voce">Rinomina</div></div>
    <span class="etichetta" style="position:absolute;left:14px;bottom:12px">${n}</span></div>`);
  for (const t of TOKENS.durata.tokens) {
    const ms = t.value.endsWith('ms') ? parseInt(t.value) : null;
    add('#durate', `<div class="durata"><code>${t.name.replace('durata-', '')}</code><b>${t.value.replace('ms', ' ms').replace(/(\d)s$/, '$1 s')}</b>${ms ? `<span style="display:flex;gap:10px;align-items:center"><i style="width:${ms * .4}px;flex:none"></i><span class="nota" style="font-size:12px">${t.usage}</span></span>` : `<span class="nota" style="font-size:12px">${t.usage}</span>`}</div>`);
  }
  [[0, 0, 8], [60, .65, 3], [120, 1, 0]].forEach(([ms, o, y]) => add('#posa', `<div style="flex:1"><div class="cielo" style="height:110px;border-radius:var(--angolo-6);position:relative;overflow:hidden"><div class="foglio" style="position:absolute;left:24px;right:24px;top:${22 + y}px;height:70px;opacity:${o};box-shadow:var(--alone-foglio)"></div></div><div class="nota" style="margin-top:6px">${ms} ms · ${Math.round(o * 100)}%, ${y} punti più in basso</div></div>`));

  // ── icone: costruzione ────────────────────────────────────────────────────────────────
  const KEY = { tondo: '<circle cx="8" cy="8" r="6"/>', sdraiato: '<rect x="1.5" y="3" width="13" height="10" rx="1"/>', piedi: '<rect x="3" y="1.5" width="10" height="13" rx="1"/>', quadrato: '<rect x="2" y="2" width="12" height="12" rx="1"/>' };
  const griglia = () => { let g = ''; for (let i = 0; i <= 16; i++) g += `M${i} 0V16M0 ${i}H16`; return `<path d="${g}" stroke="${val('linea')}" stroke-width=".04"/>`; };
  [['cerca', 'tondo', 'Tondo, raggio 6'], ['cartella', 'sdraiato', 'Sdraiato, 13×10'], ['documenti', 'piedi', 'In piedi, 10×13'], ['impostazioni', 'quadrato', 'Quadrato, 12']].forEach(([id, k, d]) =>
    add('#costruzione', `<div class="schema-segno"><svg viewBox="-.5 -.5 17 17" width="230" height="230" style="background:var(--carta);box-shadow:0 0 0 1px var(--linea)">
      <path d="M0 0h16v16H0zM1 1v14h14V1z" fill="${val('pigmento-sabbia')}" fill-rule="evenodd" opacity=".55"/>${griglia()}
      <g fill="none" stroke="${val('sigillo')}" stroke-width=".08" stroke-dasharray=".25 .15">${KEY[k]}</g>
      <g fill="none" stroke="${val('inchiostro')}" stroke-width="1" stroke-linecap="round" stroke-linejoin="round" color="${val('inchiostro')}" opacity=".9">${segno(id)}</g></svg>
      <div style="display:flex;gap:14px;align-items:center">${S(id, 16)}${S(id, 24)}${S(id, 32)}<span><b style="font-size:13px;display:block">${nomeSegno(id)}</b><span class="nota" style="font-size:12px">${d}</span></span></div></div>`));
  add('#costruzione', '');
  const NOSTRI = [['menu', 'Il ☰', 'Tre righe lunghe 5, 7 e 5 come i versi del logo.'], ['indice', 'Indice', 'Il logo in un segno: tre versi e il sole.'], ['sigillo-chiudi', 'Sigillo', 'Chiude e sigilla una versione, al posto della ×.'],
    ['angolo', 'Angolo piegato', 'Posa il foglio sull’Orizzonte.'], ['orizzonte', 'Orizzonte', 'Una riga di linguette di carta.'], ['tavoli', 'Tavoli', 'Più tavoli di lavoro, uno davanti.'],
    ['foglio-del-giorno', 'Foglio del giorno', 'I ritagli posati sul tavolo.'], ['cartellino', 'Cartellino', 'Qualcosa di insolito sta succedendo.'], ['penna', 'Penna', 'L’assistente o uno script al lavoro: sempre col sigillo.'], ['diario', 'Diario', 'I biglietti passati.']];
  for (const [id, n, d] of NOSTRI) add('#nostri', `<div class="nostro"><span style="display:grid;place-items:center;width:40px;height:40px;border-radius:var(--angolo-6);background:var(--carta-incavo)">${S(id, 24)}</span><span><b>${n}</b>${d}</span></div>`);

  // ── icone: catalogo ───────────────────────────────────────────────────────────────────
  $('#catalogo-conto').insertAdjacentHTML('afterbegin', `${SEGNI.length} segni in ${GRUPPI.length} gruppi. `);
  GRUPPI.forEach((g, k) => { const v = SEGNI.filter(s => s[2] === k); add('#segni', `<div class="gruppo-segni"><h4 class="sez">${g} · ${v.length}</h4><div class="griglia-segni">${v.map(([id, n]) => `<div class="cella-segno"><div class="due">${S(id, 24)}${S(id, 16)}</div><span>${n.replace(/ \(.*\)$/, '')}</span><code>${id}</code></div>`).join('')}</div></div>`); });

  // ── icone: prove ──────────────────────────────────────────────────────────────────────
  const PROVA = ['cerca', 'menu', 'indice', 'cartella', 'posta', 'calendario', 'impostazioni', 'wifi', 'batteria', 'microfono', 'bussola', 'regola'];
  for (const z of [12, 16, 20, 24, 32, 48]) add('#misure', `<div class="misure-riga"><span class="nota" style="font-size:12px">${z} punti</span>${PROVA.map(id => `<span>${S(id, z)}</span>`).join('')}</div>`);
  [['giorno', 'Carta', ''], ['giorno', 'Carta incavata', 'background:var(--carta-incavo);color:var(--inchiostro-2)'], ['giorno', 'Accento', 'background:var(--accento);color:var(--su-accento);border-color:var(--accento)'],
   ['sera', 'Sera', ''], ['notte', 'Notte', ''], ['contrasto', 'Contrasto alto', '']].forEach(([l, n, st]) =>
    add('#fondi', `<div><div class="fondo" data-theme="${l}" style="${st}">${PROVA.map(id => S(id, 16)).join('')}</div><div class="nota" style="margin-top:6px;font-size:12px">${n}</div></div>`));
  const UNBIT = ['indietro', 'menu', 'cerca', 'chiudi', 'sigillo-chiudi', 'cartella', 'file', 'posta', 'messaggio', 'chiama', 'calendario', 'orologio', 'impostazioni', 'wifi', 'batteria', 'volume', 'microfono', 'fotocamera', 'cestino', 'preferito', 'blocca', 'indice', 'bussola', 'regola'];
  const inchiostro = val('inchiostro'), cartaV = val('carta');
  for (const id of UNBIT) {
    const img = new Image(); img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(SVG16(segno(id), ' width="16" height="16" color="#000" shape-rendering="crispEdges"'));
    await img.decode();
    const c = document.createElement('canvas'); c.width = c.height = 16; const x = c.getContext('2d'); x.drawImage(img, 0, 0, 16, 16);
    const d = x.getImageData(0, 0, 16, 16).data, Z = 4, big = document.createElement('canvas'); big.width = big.height = 16 * Z;
    const y = big.getContext('2d'); y.fillStyle = cartaV; y.fillRect(0, 0, 64, 64); y.fillStyle = inchiostro;
    for (let p = 0; p < 256; p++) if (d[p * 4 + 3] >= 128) y.fillRect((p % 16) * Z, (p >> 4) * Z, Z, Z);
    const w = document.createElement('div'); w.className = 'unbit'; w.append(big); w.insertAdjacentHTML('beforeend', `<span>${id}</span>`); $('#unbit').append(w);
  }
  [['scrivania', 'Scrivania', 'Sembrava una A maiuscola: ora uno schermo sul suo piede, con due finestre.'], ['orizzonte', 'Orizzonte', 'A 16 punti era una macchia: ora una riga di base e due linguette.'],
   ['schede', 'Schede', 'Si confondeva con la cartella: ora due linguette sopra il foglio.'], ['fatto', 'Fatto', 'Troppo leggero accanto agli altri: spunta più lunga e più aperta.']].forEach(([id, n, d]) =>
    add('#corretti', `<div class="corretto"><span style="display:flex;gap:10px;align-items:center">${S(id, 16)}${S(id, 24)}${S(id, 32)}</span><span><b>${n}</b> · ${d}</span></div>`));

  // ── tessere, file e cartelle ─────────────────────────────────────────────────────────
  const tes = id => TESSERE.find(t => t[0] === id);
  add('#tessera-schema', `<div style="display:flex;gap:18px;align-items:flex-start"><svg viewBox="0 0 48 48" width="240" height="240" style="background:var(--carta-incavo);border-radius:4px">
    ${tessera(tes('posta'), TINTE.giorno).replace(/^<svg[^>]*>/, '').replace(/<\/svg>$/, '')}
    <rect x="4" y="4" width="40" height="40" rx="10.4" fill="none" stroke="${val('sigillo')}" stroke-width=".2" stroke-dasharray=".8 .5"/>
    <rect x="12" y="12" width="24" height="24" fill="none" stroke="${val('accento-luce')}" stroke-width=".2" stroke-dasharray=".8 .5"/>
    <path d="M0 4H48M0 44H48M4 0V48M44 0V48" stroke="${val('linea-forte')}" stroke-width=".1"/></svg></div>
    <ol class="dieci" style="margin-top:16px;font-size:13px;line-height:19px"><li><b>Tessera piena 40 su 48</b> nel pigmento della famiglia, angolo 26%, senza filo.</li><li><b>Segno ×1,5</b> nel quadrato di 24, bianco (quasi nero di sera): tratto 2 a 48 punti.</li><li><b>Macchia</b> un tono più profonda sotto il tratto, spostata di 0,75 in basso a destra.</li><li><b>Niente</b> sfumature, ombre o lettere.</li></ol>`);
  const FAMS = ['sabbia', 'lago', 'salvia', 'glicine', 'ardesia'];
  for (const p of FAMS) add('#famiglie', `<div class="famiglia"><div class="testa-fam"><i style="background:${val('pigmento-' + p)}"></i>${FAM[p]}</div><div class="voci">${TESSERE.filter(t => t[3] === p).map(t => `<div class="tessera-nome">${dim(tessera(t, TINTE.giorno), 56)}<span>${t[1]}</span></div>`).join('')}</div></div>`);
  for (const t of TESSERE) add('#tessere-notte', `<div class="tessera-nome" style="width:64px;color:var(--inchiostro-2)">${dim(tessera(t, TINTE.notte), 48)}<span style="font-size:11px">${t[1]}</span></div>`);
  add('#tessera-misure', `<div class="tessera-nome">${S('posta', 16)}<span class="nota">16 · segno</span></div>` + [24, 32, 48, 64, 96].map(z => `<div class="tessera-nome">${dim(tessera(tes('posta'), TINTE.giorno), z)}<span class="nota">${z}</span></div>`).join(''));
  const gioco = (a, b) => `<svg width="72" height="72" viewBox="0 0 48 48"><defs><clipPath id="g${a}"><rect x="4" y="4" width="40" height="40" rx="10.4"/></clipPath></defs><g clip-path="url(#g${a})">${b}</g><rect x="4" y="4" width="40" height="40" rx="10.4" fill="none" stroke="#D5D8DC"/></svg>`;
  add('#giochi', `<div class="tessera-nome">${dim(tessera(tes('giochi'), TINTE.giorno), 72)}<span>Giochi</span></div>
    <div class="tessera-nome">${gioco(1, `<rect width="48" height="48" fill="${val('accento-luce', 'notte')}"/><circle cx="32" cy="17" r="6" fill="${val('sigillo')}"/><path d="M0 34q12-10 24 0t24 0V48H0z" fill="${val('accento-mare')}"/><path d="M0 40q14-6 28 0t20 0V48H0z" fill="${val('pigmento-salvia')}"/>`)}<span>Esempio</span></div>
    <div class="tessera-nome">${gioco(2, `<rect width="48" height="48" fill="${val('inchiostro')}"/><g fill="${val('sabbia')}"><rect x="10" y="12" width="8" height="8" rx="1"/><rect x="20" y="12" width="8" height="8" rx="1"/><rect x="20" y="22" width="8" height="8" rx="1"/></g><g fill="${val('sigillo')}"><rect x="30" y="22" width="8" height="8" rx="1"/><rect x="30" y="32" width="8" height="8" rx="1"/></g><rect x="10" y="32" width="8" height="8" rx="1" fill="${val('pigmento-lago')}"/>`)}<span>Esempio</span></div>`);
  add('#ospiti', `<div class="tessera-nome"><svg width="72" height="72" viewBox="0 0 48 48"><rect x="4" y="4" width="40" height="40" rx="10.4" fill="#fff" stroke="#D5D8DC"/><g transform="translate(10.5 10.5) scale(.5625)"><circle cx="24" cy="24" r="22" fill="#3B7DD8"/><path d="M14 30l10-16 10 16z" fill="#fff"/></g><circle cx="38" cy="38" r="7" fill="${val('carta')}" stroke="#D5D8DC"/><g transform="translate(33 33) scale(.625)" fill="none" stroke="${val('inchiostro')}" stroke-linecap="round" stroke-linejoin="round" color="${val('inchiostro')}">${segno('pacchetto')}</g></svg><span>App ospite</span></div>`);
  for (const f of FOGLI) add('#tipi', `<div class="tessera-nome">${dim(foglio(f, TINTE.giorno), 64)}<span style="font-size:12px;line-height:15px">${f[1].replace(' (', '<br><span class="nota">(').replace(/\)$/, ')</span>')}</span></div>`);
  for (const k of CARTELLE) add('#cartelle', `<div class="tessera-nome">${dim(cartella(k, TINTE.giorno), 64)}<span>${k[1]}</span></div>`);
  for (const f of FOGLI) add('#fogli-notte', dim(foglio(f, TINTE.notte), 36));
  for (const k of CARTELLE) add('#fogli-notte', dim(cartella(k, TINTE.notte), 36));
  add('#foglio-misure', `<div class="tessera-nome">${S('testo', 16)}<span class="nota">16 · segno</span></div>` + [24, 32, 48, 64].map(z => `<div class="tessera-nome">${dim(foglio(FOGLI[0], TINTE.giorno), z)}<span class="nota">${z}</span></div>`).join('') +
    `<div class="tessera-nome"><svg width="96" height="96" viewBox="0 0 48 48"><defs><clipPath id="pf"><path d="${FOGLIO48}"/></clipPath></defs><g clip-path="url(#pf)"><rect width="48" height="48" fill="${val('accento-luce', 'notte')}"/><circle cx="21" cy="21" r="4" fill="${val('sigillo')}"/><path d="M8 36q10-9 20-2t20-2V48H8z" fill="${val('accento-mare')}"/></g><path d="${FOGLIO48}" fill="none" stroke="#D5D8DC"/><path d="${PIEGA48}" fill="${val('pigmento-glicine')}" stroke="#D5D8DC" stroke-linejoin="round"/></svg><span class="nota">96 · anteprima</span></div>`);

  if ($('#n-colori')) $('#n-colori').textContent = TOKENS.color.tokens.length;
  // ── componenti ────────────────────────────────────────────────────────────────────────
  const KIND = [['principale', 'Principale', 'Apri'], ['', 'Normale', 'Annulla'], ['quieto', 'Quieto', 'Mostra tutto'], ['grave', 'Grave', 'Svuota il Cestino']];
  add('#pulsanti', '<tr><th></th><th>Riposo</th><th>Passaggio</th><th>Premuto</th><th>Fuoco</th><th>Spento</th></tr>' +
    KIND.map(([k, n, t]) => `<tr><td>${n}</td>${['', 'passa', 'preme', 'fuoco', 'spento'].map(s => `<td><span class="pulsante ${k} ${s}">${t}</span></td>`).join('')}</tr>`).join(''));
  [['', 'Scrivania · 28'], ['tocco', 'Telefono e tablet · 44'], ['tasti', 'Tastierino · 22'], ['tv', 'TV e console · 48']].forEach(([c, n]) =>
    add('#misure-pulsanti', `<div class="misura-forma hk ${c}"><span style="display:flex;gap:8px"><span class="pulsante">Annulla</span><span class="pulsante principale">Apri</span></span><span class="nota">${n}</span></div>`));
  const FILE = [['k', 'cartella', 'Progetti'], ['k', 'cartella', 'Ricette'], ['f', 'documento', 'Relazione'], ['f', 'foglio-calcolo', 'Spese 2026'], ['f', 'immagine', 'Mare', 1], ['f', 'pdf', 'Lezione 4'],
    ['f', 'testo-semplice', 'Note'], ['f', 'audio', 'Canzone'], ['f', 'presentazione', 'Riunione'], ['f', 'contatto', 'Amici'], ['f', 'archivio', 'Foto 2025'], ['f', 'codice', 'script.py']];
  for (const el of $$('.contenuto')) for (const [t, id, n, si] of FILE) add(el, `<div class="voce-file${si ? ' si' : ''}"><i data-${t}="${id}" data-z="48"></i><span>${n}</span></div>`);
  const MENU12 = [['messaggi', 'Messaggi', 1], ['contatti', 'Contatti'], ['telefono', 'Telefono'], ['calendario', 'Calendario'], ['orologio', 'Orologio'], ['calcolatrice', 'Calcolatrice'], ['testo', 'Testo'], ['foto', 'Foto'], ['musica', 'Musica'], ['strumenti', 'Strumenti'], ['dizionario', 'Dizionario'], ['impostazioni', 'Impostazioni']];
  for (const [id, n, si] of MENU12) add('#menu-icone', `<div${si ? ' class="si"' : ''}><i data-t="${id}" data-z="34"></i>${n}</div>`);

  // ── terminale 80×24 ──────────────────────────────────────────────────────────────────
  {
    const W = 80, Hc = 24, P = ANSI.giorno, g = [...Array(Hc)].map(() => [...Array(W)].map(() => ({ c: ' ', f: 0, b: 7, w: 0 })));
    const put = (x, y, s, f, b, w = 0) => [...s].forEach((ch, i) => { if (x + i < W && x + i >= 0) Object.assign(g[y][x + i], { c: ch, f, b, w }); });
    const rect = (x, y, w, h, b) => { for (let j = y; j < y + h; j++) put(x, j, ' '.repeat(w), 0, b); };
    const box = (x, y, w, h, title, extra = '') => {
      rect(x, y, w, h, 15);
      put(x, y, '┌' + '─'.repeat(w - 2) + '┐', 8, 15); for (let j = y + 1; j < y + h - 1; j++) { put(x, j, '│', 8, 15); put(x + w - 1, j, '│', 8, 15); } put(x, y + h - 1, '└' + '─'.repeat(w - 2) + '┘', 8, 15);
      put(x + 2, y, ' ' + title + ' ', 0, 15, 1); if (extra) put(x + w - 2 - extra.length, y, extra, 0, 15);
    };
    put(0, 0, ' '.repeat(80), 0, 15); put(1, 0, 'Lavoro', 0, 15, 1); put(31, 0, 'gio 17 dic · 17:16', 0, 15); put(57, 0, 'Wi-Fi  Vol 45%  82%  ≡', 0, 15);
    box(46, 2, 32, 11, 'Lettera ad Anna', ' ☰ × ');
    ['Cara Anna,', '', 'ti scrivo dal treno, che è', 'sempre in ritardo. Ho finito', 'la nostra relazione e te la', 'mando già stasera.'].forEach((s, i) => put(48, 3 + i, s, 0, 15));
    box(2, 4, 56, 17, 'Documenti', ' Nuova cartella · Ordina · Cerca  ☰ × ');
    for (let j = 5; j < 19; j++) { put(3, j, ' '.repeat(14), 0, 7); put(17, j, '│', 8, 15); }
    put(4, 6, 'Luoghi', 8, 7); ['Casa', 'Scrivania', 'Documenti', 'Scaricati', 'Immagini', 'Musica'].forEach((s, i) => put(4, 7 + i, (i === 2 ? '› ' : '  ') + s, 0, 7, i === 2 ? 1 : 0));
    put(4, 14, 'Dispositivi', 8, 7); put(4, 15, '  Chiavetta', 0, 7);
    const riga = (n, d, z) => n.padEnd(17) + d.padEnd(12) + z.padStart(7);
    put(19, 5, riga('Nome', 'Modificato', 'Dimens.'), 8, 15);
    [['▸ Progetti', 'oggi 12:40', '—'], ['▸ Ricette', 'ieri', '—'], ['  Relazione.hdoc', 'oggi 12:40', '24 kB'], ['  Spese 2026.ods', 'lun', '12 kB'], ['  Mare.png', '15/12', '2,1 MB'], ['  Lezione 4.pdf', '14/12', '840 kB'], ['  Note.txt', '12/12', '2 kB'], ['  Canzone.ogg', '10/12', '4,8 MB']]
      .forEach(([n, d, z], i) => { const sel = i === 4; put(19, 6 + i, riga(n, d, z), sel ? 15 : 0, sel ? 4 : 15, sel ? 1 : 0); });
    rect(3, 19, 54, 1, 7); put(4, 19, 'F2 Rinomina  Maiusc+F10 Menu', 8, 7); put(45, 19, '14 elementi', 0, 7);
    put(30, 11, '┌' + '─'.repeat(24) + '┐', 8, 15);
    [['Apri', 'Invio', 1], ['Apri con', '›'], ['─'], ['Duplica', 'Ctrl+D'], ['Comprimi', '', 0, 1], ['Proprietà', 'Alt+Inv']].forEach(([a, b = '', w = 0, sel = 0], i) => {
      const y = 12 + i; if (a === '─') return put(30, y, '├' + '─'.repeat(24) + '┤', 8, 15);
      put(30, y, '│', 8, 15); put(31, y, (' ' + a).padEnd(14) + b.padStart(9) + ' ', 0, sel ? 7 : 15, w); put(55, y, '│', 8, 15);
    });
    put(30, 18, '└' + '─'.repeat(24) + '┘', 8, 15);
    put(0, 23, ' '.repeat(80), 0, 7); put(1, 23, '[Indice]', 0, 7, 1); put(11, 23, '│', 8, 7); put(13, 23, ' Documenti ', 0, 15, 1); put(25, 23, ' Lettera ad Anna ', 8, 7); put(43, 23, ' Musica ', 8, 7); put(61, 23, 'Ctrl+Spazio Indice', 8, 7);
    $('#celle').innerHTML = g.map(r => { let s = '', run = null; for (const c of r) { const k = c.f + ',' + c.b + ',' + c.w; if (!run || run.k !== k) { if (run) s += `<span style="color:${P[run.f]};background:${P[run.b]}${run.w ? ';font-weight:700' : ''}">${run.t}</span>`; run = { k, f: c.f, b: c.b, w: c.w, t: '' }; } run.t += c.c.replace('&', '&amp;').replace('<', '&lt;'); } return s + `<span style="color:${P[run.f]};background:${P[run.b]}${run.w ? ';font-weight:700' : ''}">${run.t}</span>`; }).join('\n');
    const RUOLI = ['inchiostro', 'sigillo', 'bene', 'avviso', 'luce', 'viola', 'mare', 'incavo', 'inchiostro 3', '', '', '', '', '', '', 'carta'];
    for (const l of ['giorno', 'notte']) add('#ansi', `<div class="ansi-riga"><span>${cap(l)}</span>${ANSI[l].map((h, i) => `<i style="background:${h};color:${cr(h, '#000000') > cr(h, '#FFFFFF') ? '#000' : '#fff'}">${i}</i>`).join('')}</div>`);
    add('#ansi', `<p class="didascalia">0 inchiostro · 1 sigillo · 2 bene · 3 avviso · 4 luce (scelta) · 5 viola · 6 mare · 7 carta incavata · 8 inchiostro 3 · 9–14 le stesse più leggibili · 15 carta. Ogni colore di testo regge 4,5:1 sul fondo della sua luce.</p>`);
  }

  // ── scrittura e accessibilità ─────────────────────────────────────────────────────────
  const ES = [['Errore', '«Non trovo la chiavetta. È ancora collegata?» <span class="pulsante" style="height:24px">Riprova</span>', '«Errore 0x80070015: dispositivo non pronto.»'],
    ['Vuoto', '«Nessun messaggio. Quelli nuovi arrivano qui.» <span class="pulsante" style="height:24px">Scrivi a qualcuno</span>', '«Nessun elemento da visualizzare.»'],
    ['Fatto', '«Sigillato alle 12:45.»', '«Operazione completata con successo!»'],
    ['Permesso', '«Registratore vuole usare il microfono.» <span class="pulsante" style="height:24px">Solo ora</span> <span class="pulsante" style="height:24px">Sempre</span> <span class="pulsante" style="height:24px">No</span>', '«Consentire all’applicazione l’accesso al dispositivo di input audio?»'],
    ['Attesa', '«Copio 12 file in Chiavetta. Mancano 2 minuti.»', '«Attendere prego…»'],
    ['Domanda', '«Svuotare il Cestino? I 12 elementi spariranno per sempre.» <span class="pulsante" style="height:24px">Annulla</span> <span class="pulsante grave" style="height:24px">Svuota il Cestino</span>', '«Sei sicuro?» <span class="pulsante" style="height:24px">Sì</span> <span class="pulsante" style="height:24px">No</span>']];
  for (const [t, si, no] of ES) add('#esempi', `<div><h4 class="sez" style="margin-bottom:6px">${t}</h4><div class="si-no hk"><div class="si"><b class="esito">${S('riuscito', 14)} Così</b>${si}</div><div class="no"><b class="esito">${S('errore', 14)} Non così</b>${no}</div></div></div>`);
  add('#glossario', '<tr><th>Invece di</th><th>Diciamo</th></tr>' + [['Finestra', 'Foglio'], ['Desktop virtuale, area di lavoro', 'Tavolo'], ['Dock, barra delle applicazioni', 'Orizzonte'], ['Start, Launchpad, menu delle app', 'Indice'], ['Spotlight, ricerca', 'Cerca'],
    ['Widget', 'Ritaglio'], ['Notifica', 'Biglietto'], ['Centro notifiche', 'Diario'], ['Salva', 'si salva da sola · Sigilla una versione'], ['Chiudi, riduci, ingrandisci', 'I tre cerchi: corallo, ambra, luce'], ['Menu hamburger', '☰, si legge «Menu»'], ['Impostazioni rapide', 'Regolazioni (pannello rapido)'],
    ['Utente, account', 'Persona'], ['Cartella Home', 'Casa'], ['Download', 'Scaricati'], ['Badge', 'Distintivo'], ['Rubrica (sul tastierino)', 'Contatti, come dappertutto']].map(([a, b]) => `<tr><td style="color:var(--inchiostro-3)">${a}</td><td><b>${b}</b></td></tr>`).join(''));
  const IMP = [['mostra', 'Contrasto', 'Testo almeno 4,5:1, segni e bordi 3:1, Contrasto alto 7:1.', '318 prove su 6 luci'], ['mouse', 'Bersagli', '24 punti col puntatore, 44 col dito, il fuoco sulla TV.', 'Misure per forma, tavola 06'],
    ['tastiera', 'Tastiera dappertutto', 'Tutto si raggiunge con Tab, frecce, Invio ed Esc; il fuoco si vede sempre.', 'Anello di 2 punti, 3:1'], ['etichetta', 'Mai solo colore', 'Ogni stato ha un segno e una parola.', 'Etichette, biglietti, terminale'],
    ['zoom-avanti', 'Testo più grande', 'Fino al 200%: crescono anche righe e bersagli, i fogli scorrono.', 'Nessuna parola tagliata'], ['ferma', 'Movimento ridotto', 'Tutte le durate a zero, niente che scorre da solo.', 'durata-* = 0'],
    ['info', 'Lettore di schermo', 'Ogni segno ha il nome del suo cartellino; l’ordine di lettura è quello del fuoco.', 'Nomi in icone.js'], ['persona', 'Mano sinistra', 'Tasti del mouse scambiati, pollice a sinistra sul telefono.', 'Impostazioni › Persone'],
    ['campana', 'Suoni con parole', 'Ogni suono ha un biglietto o un cartellino.', 'Allarme: anche il filo'], ['orologio', 'Tempo per leggere', 'Ciò che chiede qualcosa non sparisce; «Annulla» resta 8 s, poi Ctrl+Z.', 'durata-biglietto, durata-annulla']];
  for (const [s, t, d, p] of IMP) add('#impegni', `<div class="impegno">${S(s, 24)}<b>${t}</b><span>${d}</span><span class="prova">Prova: ${p}</span></div>`);
  const M = { Deuteranopia: [[.367322, .860646, -.227968], [.280085, .672501, .047413], [-.01182, .04294, .968881]], Protanopia: [[.152286, 1.052583, -.204868], [.114503, .786281, .099216], [-.003882, -.048116, 1.051998]], Tritanopia: [[1.255528, -.076749, -.178779], [-.078411, .930809, .147602], [.004733, .691367, .3039]] };
  const gam = v => { v = Math.min(1, Math.max(0, v)); return Math.round(255 * (v <= .0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - .055)); };
  const sim = (h, m) => { const c = rgb(h).map(lin); return '#' + m.map(r => gam(r[0] * c[0] + r[1] * c[1] + r[2] * c[2]).toString(16).padStart(2, '0')).join(''); };
  const COL = ['sigillo', 'bene', 'avviso', 'accento-luce', 'inchiostro'];
  add('#daltonismo', `<div class="cvd"><span></span>${COL.map(c => `<span class="nota">${c.replace('accento-', '')}</span>`).join('')}</div>`);
  add('#daltonismo', `<div class="cvd"><span>Normale</span>${COL.map(c => `<i style="background:${val(c)}"></i>`).join('')}</div>`);
  for (const k in M) add('#daltonismo', `<div class="cvd"><span>${k}</span>${COL.map(c => `<i style="background:${sim(val(c), M[k])}"></i>`).join('')}</div>`);
  add('#mappa', '<tr><th>theme.rs</th><th>Oggi</th><th>Token</th><th>Nuovo</th></tr>' + [['window', '#FFFDF8', 'carta'], ['text', '#102139', 'inchiostro'], ['text2', '#646E7C', 'inchiostro-2'], ['text3', '#9CA2A9', 'inchiostro-3'], ['sep', '#E5E5E3', 'linea'],
    ['control, field', '#FFFFFF', 'carta-viva'], ['(bordo dei controlli)', '—', 'linea-forte'], ['hover', 'inchiostro 14/255', 'velo'], ['sel_soft', 'inchiostro 20/255', 'accento-velo'], ['seal', '#DE7B63', 'sigillo'], ['red', '#C8553D', 'sigillo-testo'],
    ['yellow', '#D9A441', 'avviso · avviso-testo'], ['green', '#5E9B62', 'bene · bene-testo'], ['shadow', 'alone 110/255', 'alone-foglio · alone-menu'], ['glass, glass_border', 'vetro', 'tolti']].map(([a, b, c]) => {
      const nuovo = c.split(' · ').map(n => n === 'alone-menu' ? '' : n.startsWith('alone') ? (c => `<span style="display:inline-flex;gap:4px;align-items:center;margin-right:8px"><i style="display:inline-block;width:12px;height:12px;border-radius:3px;background:${c}"></i><code>${c.replace(/ /g, '')}</code></span>`)(TOKENS.shadow.tokens.find(t => t.name === n).value.giorno.match(/rgba\([^)]*\)/)[0]) : T(n) ? `<span style="display:inline-flex;gap:4px;align-items:center"><i style="display:inline-block;width:12px;height:12px;border-radius:3px;background:${val(n)};box-shadow:inset 0 0 0 1px rgba(0,0,0,.15)"></i><code>${val(n)}</code></span>` : '').join(' ');
      return `<tr><td><code>${a}</code></td><td>${b[0] === '#' ? `<span style="display:inline-flex;gap:4px;align-items:center"><i style="display:inline-block;width:12px;height:12px;border-radius:3px;background:${b};box-shadow:inset 0 0 0 1px rgba(0,0,0,.15)"></i><code>${b}</code></span>` : `<span class="nota">${b}</span>`}</td><td><b>${c}</b></td><td>${nuovo}</td></tr>`;
    }).join(''));

  // ── icone segnaposto, alla fine perché le tavole sopra ne aggiungono ────────────────────
  $$('i[data-s]').forEach(i => i.innerHTML = S(i.dataset.s, +i.dataset.z || 16, !!i.dataset.z));
  $$('i[data-t]').forEach(i => i.innerHTML = dim(tessera(tes(i.dataset.t), TINTE[tema(i)]), +i.dataset.z || 48));
  // Isole in basso: tessere tonde; Scaricati è la cartella d'ambra col segno scuro, l'Indice il logo.
  const LOGO = '<svg viewBox="0 0 100 100"><defs><linearGradient id="lg" x2="0" y2="1"><stop offset="0" stop-color="#1B2A4A"/><stop offset="1" stop-color="#34507F"/></linearGradient></defs><circle cx="50" cy="50" r="50" fill="url(#lg)"/><rect x="22" y="34" width="30" height="9" rx="4.5" fill="#F4EFE6"/><rect x="22" y="50" width="46" height="9" rx="4.5" fill="#F4EFE6"/><rect x="22" y="66" width="30" height="9" rx="4.5" fill="#F2CC8F"/><circle cx="70" cy="36" r="10" fill="#E07A5F"/></svg>';
  const SCARICATI = c => '<svg viewBox="0 0 28 28"><circle cx="14" cy="14" r="14" fill="' + c.cartella + '"/><g transform="translate(5.5 5.5) scale(1.0625)" fill="none" stroke="rgba(0,0,0,.6)" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" color="rgba(0,0,0,.6)"><style>.p{fill:currentColor;stroke:none}.pf{fill:currentColor}.v{stroke-width:2}</style>' + segno('scarica') + '</g></svg>';
  $$('i[data-tt]').forEach(i => {
    const c = TINTE[tema(i)], t = i.dataset.tt;
    i.innerHTML = dim(t === 'logo' ? LOGO : t === 'scaricati' ? SCARICATI(c) : tonda(tes(t), c), +i.dataset.z || 28);
  });
  $$('i[data-f]').forEach(i => i.innerHTML = dim(foglio(FOGLI.find(f => f[0] === i.dataset.f), TINTE[tema(i)]), +i.dataset.z || 48));
  $$('i[data-k]').forEach(i => i.innerHTML = dim(cartella(CARTELLE.find(k => k[0] === i.dataset.k), TINTE[tema(i)]), +i.dataset.z || 48));
  // Foto del sistema vero (tavola 16): le rifà design/banco/fai.sh.
  for (const im of document.images) await im.decode().catch(() => { throw new Error('manca ' + im.getAttribute('src') + ': prima design/banco/fai.sh'); });
  await document.fonts.ready;
  document.documentElement.dataset.pronto = '1';
})().catch(e => { document.documentElement.dataset.pronto = 'errore: ' + e.message; console.error(e); });
