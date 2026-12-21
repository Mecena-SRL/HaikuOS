// L'Indice aperto: un disegno solo per la tavola S3 (indice-grande.html) e per la prova che si muove
// (indice-aperto-prova.html). Vuole prima icone.js. La regola e le misure sono in docs/manuale-design.md,
// «Superfici del sistema»; i tempi dell'apertura sono qui, in `APERTURE`.
const TT = id => '<b data-tt="' + id + '"></b>', T = id => '<b data-t="' + id + '"></b>', F = id => '<b data-f="' + id + '"></b>', K = id => '<b data-k="' + id + '"></b>', S = id => '<i data-s="' + id + '"></i>';
const riga2 = ([f, n, d]) => '<div class="riga due">' + F(f) + '<span class="testi">' + n + '<small>' + d + '</small></span></div>';
const gruppo = n => '<div class="gruppo">' + n + '</div>';
const RECENTI = [['Oggi', [['documento', 'Lettera al condominio', 'Documenti · 10 min fa'], ['foglio-calcolo', 'Conti di dicembre', 'Griglia · un\'ora fa'], ['testo-semplice', 'Lista dei regali', 'Testo · alle 9:40']]],
  ['Ieri', [['pdf', 'Preventivo cucina', 'Anteprima · ieri'], ['presentazione', 'Vacanze in Puglia', 'Scena · ieri'], ['immagine', 'Albero di Natale', 'Foto · ieri']]],
  ['Questa settimana', [['audio', 'Canto di Natale', 'Musica · lunedì'], ['evento', 'Cena di Natale', 'Calendario · lunedì']]]];
const NUOVO = [['testo-semplice', 'Testo'], ['documento', 'Documento'], ['foglio-calcolo', 'Foglio di calcolo'], ['presentazione', 'Presentazione'], ['evento', 'Evento'], ['contatto', 'Contatto']];
const LUOGHI = [['casa', 'Casa'], ['documenti', 'Documenti'], ['scaricati', 'Scaricati'], ['immagini', 'Immagini'], ['musica', 'Musica']];
// Uno scaffale è [nome, voci]; una voce è l'id di un'app o una cartella [nome, id…].
const UFFICIO = ['Ufficio', 'documenti', 'griglia', 'scena', 'calcolatrice'];
const FAMIGLIE = [['Scrivere e file', ['file', UFFICIO, 'testo', 'dizionario', 'caratteri']], ['Parlare', ['posta', 'messaggi', 'telefono', 'browser', 'contatti']],
  ['Tempo e strumenti', ['calendario', 'orologio', 'strumenti']], ['Guardare e giocare', ['foto', 'musica', 'fotocamera', 'anteprima', 'giochi', 'studio']],
  ['Sistema', ['impostazioni', 'installa', 'aiuto', 'informazioni', 'dischi', 'server', 'terminale']]];
const TUA = [['Ogni giorno', ['posta', 'calendario', 'browser', 'messaggi', 'foto', 'musica', 'file']], ['Lavoro', [UFFICIO, 'contatti', 'telefono', 'testo', 'anteprima']],
  ['Tempo libero', ['giochi', 'studio', 'fotocamera', 'dizionario', 'orologio']], ['Il resto', ['impostazioni', 'installa', 'aiuto', ['Tecniche', 'terminale', 'dischi', 'server', 'informazioni', 'strumenti', 'caratteri']]]];
// Chi ha tante app: quarantasei in più, coi nomi inventati («Nome:segno»), nel colore della loro famiglia.
const TANTE = [
  'sabbia Appunti:modifica Bozze:penna Etichette:etichetta Moduli:vista-elenco Ricette:diario Scansioni:cattura Lavagna:presenta Archivi:archivio Firme:sigilla Stampe:stampa Traduci:inoltra Ritagli:ritaglia Schemi:dividi Codice:codice',
  'lago Riunioni:videocamera Segreteria:microfono Vicinato:persone Bacheca:vassoio Notizie:foglio-del-giorno Inviti:aggiungi-persona Mappe:posizione Interprete:cuffie Sondaggi:vista-dettagli',
  'salvia Meteo:sole Sveglie:sveglia Timer:timer Cronometro:cronometro Abitudini:ripeti Luna:luna Energia:batteria-carica Spese:regola Promemoria:campana',
  'glicine Podcast:radio Cinema:filmati Disegno:zoom-avanti Registratore:registra Karaoke:volume Album:preferito Cielo:tramonto Solitario:schede Scacchi:vista-griglia',
  'ardesia Password:chiave Protezione:scudo Rete:rete Copie:copia Schermi:schermo',
].map((r, i) => {
  const [pigmento, ...v] = r.split(' ');
  return [FAMIGLIE[i][0], FAMIGLIE[i][1].concat(v.map(a => { const [n, s] = a.split(':'); TESSERE.push([n, n, s, pigmento, '']); return n; }))];
});
const nome = id => TESSERE.find(t => t[0] === id)[1];
const cella = (v, extra = '', st = '', cl = '') => '<div class="t ' + cl + '" style="' + st + '"' + (Array.isArray(v) ? ' data-cartella="' + v.join(' ') + '"><span class="cart-app">' + v.slice(1, 5).map(TT).join('') + '</span>' + v[0] : '>' + T(v) + nome(v)) + extra + '</div>';
const aperta = (v, x, y) => '<div class="aperta" style="left:' + (x - 6) + 'px;top:' + (y - 38) + 'px"><div class="fondo"></div><div class="nome">' + v[0] + '</div><div class="celle">' + v.slice(1).map(i => cella(i)).join('') + '</div></div>';

// Le pagine: scaffali interi, uno dopo l'altro; quello che non ci sta comincia la pagina dopo.
const inPagine = (s, alta = 598) => s.reduce((p, sc) => {
  const h = 24 + Math.ceil(sc[1].length / 7) * 92, u = p[p.length - 1];
  if (u && u.h + h <= alta) { u.h += h; u.s.push(sc); } else p.push({ h, s: [sc] });
  return p;
}, []);
const pallini = (n, cl) => '<span class="tavoli ' + cl + '"><i class="qui"></i>' + '<i></i>'.repeat(n - 1) + '</span>';
const barraAlta = '<div class="isole"><span class="isola"><b>Indice</b><span class="segno riduci">' + S('esci-schermo-intero') + '</span></span><span class="isola ora">mar 1 dic&nbsp; 12:30</span>' +
  '<span class="isola stato"><span class="segno">' + S('cerca') + '</span><span class="segni">' + S('wifi') + S('volume') + S('batteria') + '</span><span class="spegni">' + S('spegni') + '</span></span></div>';
const fisse = (a, b = []) => '<span class="isola-b"><span class="v davanti">' + TT('logo') + '</span>' + a.concat(b).map(i => '<span class="v">' + TT(i) + '</span>').join('') + '</span>';
const FISSE = ['file', 'browser', 'testo', 'musica'];
// Ogni nome tiene il posto del suo grassetto: cambiando foglio l'isola non si muove. Sulla pagina il foglio dov'eri perde il
// velo e resta in grassetto: è lì che si torna chiudendo.
const VOCI = [['file', 'Documenti'], ['file', 'Immagini'], ['terminale', 'utente', ' ridotto'], ['musica', 'Musica'], ['testo', 'Leggimi.txt', ' davanti']];
const barraBassa = (sopra = '') => '<div class="isole-basso">' + fisse(FISSE) + sopra + '<span class="isola-b centro">' + VOCI.map(([t, n, c = '']) => '<span class="v n' + c + '">' + TT(t) + '<span data-nome="' + n + '">' + n + '</span></span>').join('') + '</span>' +
  '<span class="isola-b destra"><span class="v">' + TT('scaricati') + '</span><span class="v">' + TT('cestino') + '</span></span></div>';
const scaffale = passa => ([n, v]) => gruppo(n) + '<div class="celle">' + v.map(i => cella(i, i === 'fotocamera' ? '<span class="nuova"></span>' : i === passa ? '<span class="cartellino-aiuto">Brani e album</span>' : '', '', i === passa ? 'passa' : '')).join('') + '</div>';
const colonne = (pagine, passa) => '<div class="col sx"><div class="ct">Recenti</div>' + RECENTI.map(([g, r]) => gruppo(g) + r.map(riga2).join('')).join('') + '</div>' +
  '<div class="col app"><div class="ct">App</div>' + pagine.map(p => '<div class="una-pagina">' + p.s.map(scaffale(passa)).join('') + '</div>').join('') + '</div>' +
  '<div class="col dx"><div class="ct">Nuovo</div>' + NUOVO.map(([f, n]) => '<div class="riga">' + F(f) + n + '</div>').join('') + '<div class="ct" style="margin-top:14px">Luoghi</div>' + LUOGHI.map(([k, n]) => '<div class="riga">' + K(k) + n + '</div>').join('') + '</div>';
const casella = t => '<div class="campo cerca' + (t ? ' attivo' : '') + '">' + S('cerca') + (t ? t + '<span class="cursore-testo"></span><span class="cancella">' + S('chiudi') + '</span>' : '<span class="vuoto">Cerca app, file e comandi</span>') + '</div>';

// I risultati: app, file e comandi con una parola che comincia così; il primo è già scelto.
const TROVABILI = RECENTI.flatMap(([, r]) => r.map(([f, n, d]) => [f, n, d.split(' · ')[0]])).concat([['pdf', 'calendario-2027.pdf', 'Scaricati'], ['foglio-calcolo', 'Calcolo mutuo', 'Documenti']]);
const COMANDI = [['Nuovo evento in Calendario', 'Ctrl N'], ['Nuovo messaggio in Posta', 'Ctrl N'], ['Metti in Silenzio', ''], ['Contrasto alto', ''], ['Sfondo della scrivania', '']];
const trovati = (q, scaffali) => {
  const re = new RegExp('(^|[ \'·-])(' + q.replace(/[^\p{L}\p{N} ]/gu, '\\$&') + ')', 'i'), M = t => t.replace(re, '$1<mark>$2</mark>');
  const app = scaffali.flatMap(s => s[1]).flatMap(v => Array.isArray(v) ? v.slice(1) : v).filter(i => re.test(nome(i))).slice(0, 5);
  const righe = [['App', app.map(i => [T(i), nome(i), i === 'calcolatrice' ? 'Conti e unità' : ''])], ['File', TROVABILI.filter(f => re.test(f[1])).slice(0, 4).map(([f, n, d]) => [F(f), n, d])],
    ['Comandi e impostazioni', COMANDI.filter(c => re.test(c[0])).slice(0, 3).map(([n, d]) => [S('indice'), n, d])]].filter(g => g[1].length);
  return righe.length ? righe.map(([g, r], j) => gruppo(g) + r.map(([s, n, d], k) => '<div class="riga' + (j + k ? '' : ' scelta-viva') + '" data-nome="' + n + '">' + s + '<span>' + M(n) + '</span><span class="dopo">' + (j + k ? d : 'Invio') + '</span></div>').join('')).join('') : gruppo('Niente con «' + q + '»');
};

const tinte = e => e.closest('[data-theme=sera]') ? TINTE.notte : TINTE.giorno;
const LOGO = '<svg viewBox="0 0 100 100"><defs><linearGradient id="lg" x2="0" y2="1"><stop offset="0" stop-color="#1B2A4A"/><stop offset="1" stop-color="#34507F"/></linearGradient></defs><circle cx="50" cy="50" r="50" fill="url(#lg)"/><rect x="22" y="34" width="30" height="9" rx="4.5" fill="#F4EFE6"/><rect x="22" y="50" width="46" height="9" rx="4.5" fill="#F4EFE6"/><rect x="22" y="66" width="30" height="9" rx="4.5" fill="#F2CC8F"/><circle cx="70" cy="36" r="10" fill="#E07A5F"/></svg>';
const SCARICATI = c => '<svg viewBox="0 0 28 28"><circle cx="14" cy="14" r="14" fill="' + c.cartella + '"/><g transform="translate(5.5 5.5) scale(1.0625)" fill="none" stroke="rgba(0,0,0,.6)" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" color="rgba(0,0,0,.6)">' + segno('scarica') + '</g></svg>';
/// Mette i segni, le tessere, i fogli e le cartelle nei posti lasciati sotto `radice`.
const riempi = (radice = document) => {
  const fai = (q, f) => radice.querySelectorAll(q).forEach(e => { e.innerHTML = f(e, tinte(e)); }), cerca = (a, id) => a.find(t => t[0] === id);
  fai('i[data-s]', e => SVG16(segno(e.dataset.s), ' class="s"'));
  fai('b[data-t]', (e, c) => tessera(cerca(TESSERE, e.dataset.t), c));
  fai('b[data-tt]', (e, c) => e.dataset.tt === 'logo' ? LOGO : e.dataset.tt === 'scaricati' ? SCARICATI(c) : tonda(cerca(TESSERE, e.dataset.tt), c));
  fai('b[data-f]', (e, c) => foglio(cerca(FOGLI, e.dataset.f), c));
  fai('b[data-k]', (e, c) => cartella(cerca(CARTELLE, e.dataset.k), c));
};

// ---- L'apertura -------------------------------------------------------------------------------------------------
// Un tempo solo, in ms, da 0 (la scrivania) a `durata` (la pagina): si apre, si chiude all'indietro, si ferma a metà
// e si riprende da dove sta. La curva è quella della scrivania (`ease` in desk/src/desk.rs): parte svelta, si posa.
// Le tre isole in basso crescono ognuna dal suo posto (sinistra, centro, destra) fino alla sua colonna, i fogli tornano
// nei loro nomi, le isole si saldano in una pagina. Con le isole trasparenti la carta è un vetro: lo sfondo della
// scrivania sfocato e velato del colore del tema, calcolato una volta sola; finestre e icone restano sotto e spariscono.
const APERTURA = { durata: 420, parte: [70, 40, 90], larga: 170, alta: 280, salda: 270, saldata: 130, foglio: 220, passo: 22, inchiostro: 170 };
const fra = u => Math.max(0, Math.min(1, u)), E = u => 1 - (1 - fra(u)) ** 3, quando = y => 1 - Math.cbrt(1 - fra(y));
const mix = (a, b, e) => a.map((v, i) => v + (b[i] - v) * e);
// I fogli dal fondo in su: foto, posto, voce in basso, app e sezioni in alto.
const FOGLI_VERI = [['documenti', [132, 77, 920, 560], 0, 'File File Modifica Vista Vai'], ['immagini', [156, 101, 920, 560], 1, 'File File Modifica Vista Vai'],
  ['musica', [214, 142, 900, 580], 3, 'Musica Vai Controlli'], ['leggimi', [348, 200, 680, 480], 4, 'Testo Archivio Modifica Cerca Visualizza Strumenti']];
const FOTO = (sera, n) => 'vere/' + (sera ? 'sera' : 'giorno') + '/apertura_' + n + '_2560x1600.png';
const CELLE = [[0, 0, 289, 800], [289, 0, 702, 800], [991, 0, 289, 800]];

/// La scrivania vera e la pagina sopra; di sera se `ospite` ha `data-theme="sera"`; `sfondo` è una delle foto di `preview … apertura`.
function scena(ospite, { scaffali = FAMIGLIE, vetro = false, sfondo = '' } = {}) {
  const A = APERTURA, sera = ospite.dataset.theme === 'sera', pagine = inPagine(scaffali), DIV = (c, st = '') => '<div class="' + c + '" style="' + st + '"></div>';
  const foto = n => 'url(' + FOTO(sera, n) + ')', velato = 'linear-gradient(var(--velo-vetro), var(--velo-vetro)), ';
  ospite.innerHTML = '<div class="pag hk viva' + (vetro ? ' vetro ' + sfondo : '') + '">' + DIV('sfondo', 'background-image:' + foto('vuota' + sfondo)) + CELLE.map(() => DIV('carta', vetro ? 'background-image:' + velato + foto('vetro' + sfondo) : '')).join('') +
    '<div class="inchiostro-app">' + casella('').replace(/<span class="vuoto">.*<\/span>/, '<input placeholder="Cerca app, file e comandi" aria-label="Cerca" autocomplete="off" spellcheck="false">') + colonne(pagine) + '<div class="trovati"></div></div>' +
    FOGLI_VERI.map(([n, [x, y, w, h]]) => '<div class="foglio-vero"><b style="width:' + w + 'px;height:' + h + 'px;background-image:' + foto(n) + ';background-position:-' + x + 'px -' + y + 'px"><i style="background-image:' + foto(n + '_davanti') + '"></i></b></div>').join('') +
    barraAlta.replace('12:30', sera ? '22:00' : '12:30').replace('<span class="isola">', '<span class="isola di-prima"></span><span class="isola">') + barraBassa(pallini(3, 'di-prima') + (pagine.length > 1 ? pallini(pagine.length, 'pagine') : '')) + '</div>';
  riempi(ospite);
  const pag = ospite.firstChild, $ = q => pag.querySelector(q), $$ = q => [...pag.querySelectorAll(q)], voci = [...$('.centro').children];
  $('.centro').insertAdjacentHTML('afterbegin', '<i class="scorre"></i>');
  const o = pag.getBoundingClientRect(), k = o.width / 1280;
  const posto = e => { const r = e.getBoundingClientRect(); return [(r.left - o.left) / k, (r.top - o.top) / k, r.width / k, r.height / k]; };
  const carte = $$('.carta'), fogli = $$('.foglio-vero'), isole = $$('.isola-b').map(posto), fogliette = $$('.una-pagina'), pillole = voci.map(posto), tondo = $('.isola-b .davanti'), velo = $('.scorre'), campo = $('.campo'), alte = $$('.isole > .isola');
  // Quando la carta che cresce ha coperto la riga (x, y, w).
  const coperta = (x, y, w = 0) => { const i = CELLE.findIndex(c => x < c[0] + c[2]), [ix, iy, iw] = isole[i], [X, Y, W] = CELLE[i]; return A.parte[i] + Math.max(A.alta * quando((iy - y) / (iy - Y)), A.larga * quando(Math.max(x < ix ? (ix - x) / (ix - X) : 0, x + w > ix + iw ? (x + w - ix - iw) / (X + W - ix - iw) : 0))); };
  const inchiostro = $$('.gruppo, .ct, .riga, .t').filter(e => !e.closest('.trovati')).map(e => {
    const [x, y, w] = posto(e), [ix, , iw] = isole[x < 289 ? 0 : x < 991 ? 1 : 2];
    return { e, x, w, da: coperta(x, y, Math.min(w, 200)) + 8 + .05 * Math.abs(x + w / 2 - ix - iw / 2), tessera: e.className.startsWith('t '), p: e.closest('.una-pagina') };
  });
  const daCerca = coperta(624, 44, 32) + 10, daPallini = coperta(640, 738), daAlte = [48, 48, 640, 1198].map(x => coperta(x, 28));
  const stili = (e, s) => Object.assign(e.style, s), rett = ([x, y, w, h], r) => ({ left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px', borderRadius: r + 'px' });
  const su = { pagine, pag, fogli, voci, durata: () => A.durata, t: 0, qui: 0, pila: [0, 1, 2, 3] };

  /// Tutto com'è a `t` ms dall'inizio dell'apertura.
  su.muovi = t => {
    su.t = t;
    // Le isole; il vetro si posa sotto le voci nei primi 60 ms, e le voci in basso prendono il colore del tema.
    const m = 6 * (1 - E((t - A.salda) / A.saldata)), luce = fra(t / 60);
    carte.forEach((c, i) => {
      const [x, y, w, h] = CELLE[i], [ix, iy, iw, ih] = isole[i], tra = m / 2 - 2 * (1 - m / 6), sx = i ? tra : m, dx = i < 2 ? tra : m, ex = E((t - A.parte[i]) / A.larga), ey = E((t - A.parte[i]) / A.alta);
      const X = mix([ix, ix + iw], [x + sx, x + w - dx], ex), Y = mix([iy, iy + ih], [y + m, y + h - m], ey);
      stili(c, { ...rett([X[0], Y[0], X[1] - X[0], Y[1] - Y[0]], 22 * m / 6), opacity: vetro ? luce : 1, backgroundPosition: '0 0, ' + -X[0] + 'px ' + -Y[0] + 'px' });
    });
    pag.style.setProperty('--luce', luce * m / 6); pag.style.setProperty('--saldate', 1 - m / 6); pag.style.setProperty('--posato', luce);
    // I fogli, il primo davanti, tornano ognuno nel suo nome: la foto sbiadisce nella carta, la carta si posa.
    fogli.forEach((f, i) => {
      const [, r, v] = FOGLI_VERI[i], sopra = 3 - su.pila.indexOf(i), e = E((t - sopra * A.passo) / A.foglio), q = mix(r, pillole[v], e);
      stili(f, { ...rett(q, 20 - 2 * e), opacity: fra((1 - e) * 12), boxShadow: '0 0 0 1px color-mix(in srgb, var(--linea-forte) ' + 100 * fra(1.3 - 1.3 * e) + '%, transparent), 0 18px 40px -18px rgba(43,63,92,' + (sopra ? .35 : .5) * (1 - e) + ')' });
      stili(f.firstChild, { transform: 'scale(' + q[2] / r[2] + ')', opacity: 1 - fra((e - .62) / .33) });
    });
    // L'inchiostro: ogni riga compare quando la carta è arrivata al suo posto, le tessere crescono appena.
    inchiostro.forEach(r => {
      const q = E((t - r.da) / A.inchiostro);
      stili(r.e, { opacity: q * (r.v ?? 1), transform: q === 1 ? '' : 'translateY(' + (1 - q) * (r.tessera ? 16 : 8) + 'px)' + (r.tessera ? ' scale(' + (.8 + .2 * q) + ')' : '') });
    });
    // La Cerca nasce lente e si allarga sul posto, come quella del titolo.
    const c = t - daCerca;
    stili(campo, { width: 32 + 448 * E(c / 190) + 'px', opacity: fra(c / 50), padding: '0 ' + (7 + 5 * E(c / 190)) + 'px' });
    campo.lastChild.style.opacity = fra((c - 80) / 90);
    // Le barre: il velo dietro l'Indice si accende subito, quello del foglio dov'eri si spegne, i fili delle isole vanno via.
    const spenta = fra((t - 150) / 80), d = fra((t - daPallini) / 70);
    tondo.style.background = 'color-mix(in srgb, var(--velo-davanti) ' + 100 * luce + '%, transparent)'; velo.style.opacity = 1 - spenta;
    alte.forEach((a, i) => { const q = fra((t - daAlte[i]) / 70); a.style.setProperty('--filo', vetro ? 0 : 1 - q); a.style.setProperty('--posato', q); if (i < 2) a.style.opacity = fra(i ? 2 * q - 1 : 1 - 2 * q); });
    $('.tavoli.di-prima').style.opacity = 1 - d; if ($('.pagine')) $('.pagine').style.opacity = d;
    pag.classList.toggle('su', t > A.durata / 2);
  };

  /// Porta davanti il foglio `i`: sopra gli altri, coi colori accesi e il nome forte; il velo scorre fin dietro il suo nome.
  su.davanti = i => {
    const [, , v, a] = FOGLI_VERI[i], [app, ...sezioni] = a.split(' '), [x, , w] = pillole[v];
    su.pila = su.pila.filter(j => j !== i).concat(i); $('.isole').before(fogli[i]);
    fogli.forEach((f, j) => f.classList.toggle('davanti', j === i)); voci.forEach((e, j) => e.classList.toggle('davanti', j === v));
    stili(velo, { left: x - isole[1][0] + 'px', width: w + 'px' });
    $('.di-prima').innerHTML = '<b>' + app + '</b>' + (vetro ? sezioni.concat('Finestra', 'Aiuto').map(s => '<span class="voce">' + s + '</span>').join('') : '<span class="freccia">›</span>');
    su.muovi(su.t);
  };

  /// La pagina `x` (anche a metà tra due): ogni tessera si spegne vicino al bordo della colonna.
  su.volta = x => {
    su.x = x;
    inchiostro.forEach(r => { if (!r.p) return; const i = fogliette.indexOf(r.p), a = r.x - 304 + (i - x) * 672; r.v = fra(1 - Math.max(-a, a + Math.min(r.w, 96) - 672) / 64); r.e.style.visibility = r.v ? '' : 'hidden'; });
    fogliette.forEach((p, i) => { p.style.transform = 'translateX(' + (i - x) * 672 + 'px)'; });
    $$('.pagine i').forEach((p, i) => { const q = fra(1 - Math.abs(i - x)); stili(p, { width: 6 + 12 * q + 'px', background: 'color-mix(in srgb, var(--inchiostro) ' + (55 + 45 * q) + '%, transparent)' }); });
    su.muovi(su.t);
  };
  su.volta(0); su.davanti(3);
  return su;
}
