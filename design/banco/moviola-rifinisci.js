// Il taglio fine. Il punto gira e intanto lo sposti; ogni punto che hai guardato resta segnato, come le prove della voce, e li confronti. Sotto le due
// immagini ci sono le parole vicine: ne tocchi una e si taglia lì. Quando la ripresa finisce si può rallentarla o tenerla ferma.
V.proveK = {}; V.seguito = 0;

// ---- Le prove di un taglio. Un punto si ricorda dalla ripresa, non dal film: resta giusto anche se nel frattempo cambia altro.
const segnoK = K => { const c = clip(K.id); return K.lato === 'suono' ? coda(c) : K.lato === 'sx' ? c.in : alla(c, c.d); }, daQuiK = (K, s) => { const c = clip(K.id); return K.lato === 'suono' ? s - coda(c) : Math.round(quando(c, s) - (K.lato === 'sx' ? 0 : c.d)); };
const proveK = K => V.proveK[K.id + K.lato] ||= [segnoK(K)], vistoK = K => { const v = proveK(K), s = segnoK(K); if (v.some(x => Math.abs(x - s) < (K.lato === 'suono' ? .01 : .5))) return; v.push(s); if (v.length > 5) v.splice(1, 1); barraT(); };
// Ognuna detta da quanto dista dalla prima; quella di adesso c'è anche se non l'hai ancora guardata.
function elencoK(K) { const v = proveK(K), qui = -daQuiK(K, v[0]), P = v.map(s => daQuiK(K, s) + qui); if (!P.some(n => Math.abs(n - qui) < .01)) P.push(qui); return [P.sort((a, b) => a - b), qui]; }
const vaiK = n => { const K = V.taglio; if (!K?.v) return; fatta('prove12'); ritocca(n - elencoK(K)[1]); if (V.suona) vai(postoT(V.taglio) - 50, 1); }, provaK = d => { const [P, qui] = elencoK(V.taglio), i = P.findIndex(n => Math.abs(n - qui) < .01); if (P.length < 2) return dice('Di questo taglio hai guardato un punto solo'); vaiK(P[(i + d + P.length) % P.length]); };

// ---- Più bordi insieme: ognuno dal suo lato, tutti della stessa misura. Se a uno finisce la ripresa si fermano tutti lì.
const stessoK = (a, b) => a.id === b.id && a.lato === b.lato, gruppoK = T => { const K = V.taglio, v = K ? [K, ...K.altri || []] : []; return v.length > 1 && v.some(t => stessoK(t, T)) ? { ...T, altri: v.filter(t => !stessoK(t, T)).map(({ id, lato }) => ({ id, lato })) } : T; };
const altriK = (c, l, solo) => !!V.taglio?.altri?.some(t => (t.lato !== 'suono' || solo) && (t.id === c.id ? t.lato === l || l === 'dx' && !/x$/.test(t.lato) : l === 'sx' && !/x$/.test(t.lato) && vicino(clip(t.id), 'dx')?.id === c.id));
function tiranoK(T, n) { const v = [T, ...(T.altri || []).filter(t => clip(t.id))]; if (v.length < 2) return tira1(T, n); const p = JSON.stringify(M); for (let g = 0; n && g < 5; g++) { const m = v.map(t => tira1(t, n)).reduce((a, b) => Math.abs(b) < Math.abs(a) ? b : a, n); if (m === n) return n; daPrima(p); n = m; } return 0; }
const chiudiK = T => [T, ...T.altri || []].forEach(t => clip(t.id) && chiudiT(t));
function altroK(T) { const K = V.taglio, v = K.altri ||= []; K.v = 1; const i = v.findIndex(t => stessoK(t, T)); if (stessoK(K, T)) { if (!v.length) return; V.taglio = { ...dueT(v[0]), altri: v.slice(1), v: 1 }; } else i < 0 ? v.push({ id: T.id, lato: T.lato }) : v.splice(i, 1); fatta('insieme12'); tutto(); const n = V.taglio.altri.length; dice(n ? n + 1 + ' bordi si muovono insieme, ognuno dal suo lato' : 'Di nuovo un bordo solo'); }

// ---- Le parole vicine, coi loro secondi: da una frase si ricavano lettera per lettera.
const PAROLE_K = {}, paroleDi = src => PAROLE_K[src] ||= (PARLATO[src] || []).flatMap(([a, b, t], f) => { const L = t.length + 1; let s = a; return t.split(' ').map(x => { const r = [s, s += (b - a) * (x.length + 1) / L, x, f]; return r; }); });
function paroleK(c, l, x) {
  if (!c || c.tr !== 'film' || c.off?.Volume || suonaV(c, x) < .3) return ''; const S = alla(c, x) / FPS, v = paroleDi(c.src).filter(w => w[1] > S - 6 && w[0] < S + 6); if (!v.length) return ''; const fuori = w => l === 'dx' ? (w[0] + w[1]) / 2 > S : (w[0] + w[1]) / 2 < S;
  const w1 = (w, i, z) => (i && z[i - 1][3] !== w[3] ? '<i>·</i>' : '') + '<u data-clic="parola-t" data-l="' + l + '" data-v="' + (l === 'dx' ? w[1] * FPS + 2 : w[0] * FPS - 2) + '" class="' + (fuori(w) ? 'no' : '') + '">' + puro(w[2]) + '</u>', P = v.filter(w => (w[0] + w[1]) / 2 <= S), D = v.filter(w => (w[0] + w[1]) / 2 > S); return '<span>' + P.map(w1).join(' ') + '</span><b></b><span>' + D.map(w1).join(' ') + '</span>';
}
// Tirando un bordo, la calamita sente anche dove una frase comincia o finisce.
const silenziK = T => { const D = dueT(T); return [[D.A, 'dx'], [D.B, 'sx']].flatMap(([id, l]) => { const c = clip(id); return c?.tr === 'film' && (!/x$/.test(T.lato) || T.lato === l) && !strana(c) ? (PARLATO[c.src] || []).flatMap(([a, b]) => [Math.round(c.a + quando(c, a * FPS - 3)), Math.round(c.a + quando(c, b * FPS + 3))]) : []; }); };

// ---- La barra del taglio: sotto le due immagini, o in fondo all'immagine mentre il punto gira.
const segnoN = n => { const a = Math.abs(n), i = Math.abs(a - Math.round(a)) < .01; return a < .01 ? '0' : (n > 0 ? '+' : '−') + (!i ? Math.round(a * 1000 / FPS) + ' ms' : a < FPS ? Math.round(a) : virg(a / FPS, 1, ' s')); };
const msK = s => { const f = Math.trunc(Math.abs(s) + .001), m = Math.round((Math.abs(s) - f) * 1000 / FPS); return Math.abs(s) < .001 ? 'Insieme' : [f && (f >= FPS ? breve(f) : f + (f === 1 ? ' fotogramma' : ' fotogrammi')), m && m + ' ms'].filter(Boolean).join(' e ') + (s < 0 ? ' prima' : ' dopo'); };
function barraT() {
  const e = q('.barra-t', quadro), K = V.taglio, si = K?.v && clip(K.id) && !V.tiene && !V.corre && (K.lato === 'suono' || seVede(clip(K.id))); let h = '', pa = ''; if (!e) return; if (V.trov && !clip(V.trov.id)) V.trov = 0; if (V.trov) h = barraTr(); else
  if (si) {
    const A = clip(K.A), B = clip(K.B), sem = V.m === 'Semplice', largo1 = V.q[0] > 440, G = giunti(), i = G.findIndex(c => c.id === K.A), [P, qui] = elencoK(K), su = K.lato === 'suono', s = su ? coda(A) : 0, o1 = (f, g, n, t = '', x = '') => '<span ' + f + ' class="' + x + '" data-nome="' + n + '"' + (t ? ' data-tasto="' + t + '"' : '') + '>' + S(g, 14) + '</span>';
    const pA = !V.suona && paroleK(A, 'dx', A?.d + s), pB = !V.suona && paroleK(B, 'sx', s); if (pA || pB) pa = '<div class="parole-t"><p>' + (pA || '') + '</p><p>' + (pB || '') + '</p></div>';
    h = pa + '<div class="passi-t">' + (sem || !largo1 ? '' : '<span class="va-t">' + (i < 0 ? '' : o1('data-f="inizio"', 'indietro', 'Il taglio prima', '↑')) + '<b>' + (K.altri?.length ? K.altri.length + 1 + ' bordi' : su ? msK(s) : i < 0 ? 'Bordo' : i + 1 + ' di ' + G.length) + '</b>' + (i < 0 ? '' : o1('data-f="prossimo"', 'avanti', 'Il taglio dopo', '↓')) + '</span>') +
      (V.tel && V.suona ? [-1, 0, 1] : [-10, -1, 0, 1, 10]).map(n => n ? '<span data-clic="ritocca" data-v="' + n + '">' + (n < 0 ? '−' : '+') + Math.abs(n) + '</span>' : o1('data-f="suona"', V.suona ? 'pausa' : 'riproduci', V.suona ? 'Ferma' : 'Fai girare questo punto', 'Spazio')).join('') +
      (P.length > 1 ? '<span class="prove-t" data-nome="I punti che hai guardato" data-dice="Toccane uno e il taglio va lì." data-tasto="Alt+↑ Alt+↓">' + (largo1 ? '<em>Prove</em>' : '') + P.map(n => '<b data-clic="prova-t" data-v="' + n + '" class="' + (Math.abs(n - qui) < .01 ? 'si' : '') + '">' + segnoN(n) + '</b>').join('') + '</span>' : '') +
      (A && B && !su && !(V.tel && V.suona) ? o1('data-clic="passa-t" data-dice="Una dissolvenza su questo taglio."', 'passaggio', 'Passaggio', '', 'st') : '') + (sem || !largo1 || i < 0 ? '' : o1('data-f="di-seguito" data-dice="Gira due secondi prima e due dopo ogni taglio, poi passa al prossimo. Se lo tocchi, resta lì."', 'successivo', 'Rivedi tutti', '', 'st' + (V.seguito ? ' acceso' : '')).replace('</span>', V.q[0] > 640 ? '<em>Rivedi tutti</em></span>' : '</span>')) + '</div>';
  }
  if (e._h !== h) { e._h = h; e.innerHTML = h; e.classList.toggle('va', !!h); }
}

// ---- Un taglio dopo l'altro. ↑ e ↓ passano al vicino e, se il punto girava, gira quello. «Uno dopo l'altro» va avanti da solo, finché non ne tocchi uno.
function giraK(d) { const G = giunti(), K = V.taglio, n = G[G.findIndex(c => c.id === K?.A) + d]; if (!K || !n || !clip(K.A)) return 0; const lato = /x$/.test(K.lato) ? 'due' : K.lato; V.scelti.clear(); V.passa = null; V.taglio = { ...dueT({ id: n.id, lato }), v: 1 }; proveK(V.taglio); vai(postoT(V.taglio) - (V.suona ? 50 : 0), 1); tutto(); return 1; }
const finitoK = () => { const K = V.taglio; if (!V.seguito || K.s) return 0; if (giraK(1)) return 1; V.seguito = 0; suona(0); pillola('Tagli rivisti, dal primo all\'ultimo', ''); tutto(); return 1; };
COMF['di-seguito'] = () => { V.seguito = +!V.seguito; if (V.seguito) { fatta('seguito12'); const G = giunti(); if (!G.length) return; if (!V.taglio?.v) V.taglio = { ...dueT({ id: (G.find(c => c.a + c.d > V.t) || G[0]).id, lato: 'due' }), v: 1 }; V.taglio.s = 0; vai(postoT(V.taglio) - 50, 1); if (!V.suona) suona(1); } tutto(); };

// ---- La ripresa è finita e ne servirebbe ancora: più lenta quel tanto che basta, o ferma sull'ultima immagine. Niente fotogrammi inventati.
function mancaK(K, x) {
  const sx = x < 0, c = clip(sx ? K.B : K.A), n = Math.abs(x); if (!c || !visiva(c) || !n || tetto(c) > 1e5 || K.lato === 'suono' || K.altri?.length || (sx ? restaS(c) : restaD(c))) return 0; V.mancaK = { id: c.id, x: n, sx, due: K.lato === 'due' && (sx ? K.A : K.B) };
  pillola(V.m === 'Semplice' ? 'La ripresa finisce qui' : n > 1 ? 'Mancano ' + n + ' fotogrammi' : 'Manca un fotogramma', 'rallenta-k', V.m === 'Semplice' ? 'Rallentala un po\'' : 'Rallenta al ' + Math.round(Math.abs(velA(c, 0)) * c.d / (c.d + n)) + '%', 'ferma-k', 'Tieni ferma l\'immagine'); return 1;
}
const colmaK = piano => { const { id, x, sx, due } = V.mancaK || {}, c = clip(id); pil.classList.remove('si'); if (!c) return; fatta('colma12'); azione(piano ? 'Rallenta fino al taglio' : 'Tieni ferma l\'immagine', () => { const libero = modo() !== 'Spinge'; if (sx && libero) c.a = Math.max(0, c.a - x); cambiaV(c, P => { piano ? allungaV(P, c.d + x) : P[sx ? 'unshift' : 'push']({ L: x, v: 0, r: 0 }); }); if (due && !libero) { const T = { id: due, lato: sx ? 'dx' : 'sx' }; tira1(T, sx ? -x : x); chiudiT(T); } }); if (V.taglio) { V.taglio.oltre = 0; if (V.taglio.v) V.proveK = {}; } tutto(); };
COMF['rallenta-k'] = () => colmaK(1); COMF['ferma-k'] = () => colmaK(0);

// ---- Avvicina: il taglio scelto, il pezzo o la testina prendono tutta la riga; di nuovo, e la riga torna com'era.
function vicinoA(a, b, k = .8) { const R = scorre.getBoundingClientRect(), w = R.width / Z - capoT(); V.eraV ||= [V.s, scorre.scrollLeft]; ingrandisci(w * k * FPS / (b - a)); if (!vista().centro) scorre.scrollLeft = V.auto = scorre.scrollLeft + (aX((a + b) / 2) - R.left) / Z - capoT() - w / 2; }
const lontanoA = () => { const [s, x] = V.eraV; V.eraV = 0; ingrandisci(s); if (!vista().centro) scorre.scrollLeft = V.auto = x; };
COMF.avvicina = () => { if (!scorre) return; fatta('avvicina12'); if (V.eraV) return lontanoA(); const K = V.taglio, c = scelti()[0], t = K && clip(K.id) ? postoT(K) : null; t === null ? c ? vicinoA(c.a, c.a + c.d) : vicinoA(V.t - 75, V.t + 75, 1) : vicinoA(t - 50, t + 50, 1); };

// ---- Il pezzo che scorre fra i vicini: lui non cambia, uno si allunga e l'altro si accorcia.
function fraVicini(k, n) { const A = vicino(k, 'sx'), B = vicino(k, 'dx'); if (!A || !B || A.a + A.d !== k.a || k.a + k.d !== B.a) return 0; n = Math.round(stringi(n, Math.max(5 - A.d, -restaS(B)), Math.min(restaD(A), B.d - 5))); bordoK(A, 'dx', () => { A.d += n; }); k.a += n; bordoK(B, 'sx', () => { B.in = n2V(alla(B, n)); B.a += n; B.d -= n; }); return n; }

Object.assign(CLIC, {
  'prova-t': x => vaiK(+x.dataset.v),
  'parola-t': x => { const l = x.dataset.l, s = +x.dataset.v; if (/x$/.test(V.taglio.lato) && V.taglio.lato !== l) CLIC.lato({ dataset: { v: l } }); const K = V.taglio, c = clip(l === 'dx' ? K.A : K.B), n = K.lato === 'suono' ? coda(clip(K.A)) : 0; fatta('parole12'); ritocca(Math.round(quando(c, s) - (l === 'dx' ? c.d : 0) - n)); if (V.suona) vai(postoT(V.taglio) - 50, 1); },
});
COM.push(['suono-1', 'Suono del taglio: un millesimo prima', 'Alt+,', () => milleK(-1)], ['suono+1', 'Suono del taglio: un millesimo dopo', 'Alt+.', () => milleK(1)], ['di-seguito', 'Rivedi i tagli, uno dopo l\'altro', '', COMF['di-seguito']], ['avvicina', 'Avvicina qui, o torna com\'era', 'Z', COMF.avvicina]);
const milleK = n => { if (V.taglio?.lato !== 'suono') return dice('Vale per il suono: tocca il suo bordo'); fatta('mille12'); ritocca(n * FPS / 1000); };
