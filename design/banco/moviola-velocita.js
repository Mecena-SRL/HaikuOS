// La velocità: una linea sola sopra l'immagine. In alto va veloce, nel mezzo com'è stata girata, più giù piano fino a Fermo; sotto, torna indietro.
// Cambia quanto durano le cose che si vedono, mai quali: punti, cose attaccate e testina seguono l'immagine.
// c.v.vel = una velocità per tutto il pezzo: 0 è fermo, sotto zero va al contrario. c.tv = tratti [da, velocità, quanto è larga la pendenza che ci
// porta], in fotogrammi del pezzo; il primo vale da sempre, e quelli rimasti fuori dai bordi tornano se lo riallunghi. c.in = la ripresa all'inizio.
const RAMPA = 12, tratti = c => c.tv || [[0, c.v.vel ?? 100, 0]], strana = c => c.tv ? pezziV(c).some(p => p.v !== 100) : (c.v.vel ?? 100) !== 100, n2V = x => Math.round(x * 100) / 100;
// Quanta ripresa passa da 0 a x. Una pendenza è larga uguale di qua e di là dal confine: allargarla non sposta quello che viene dopo.
const pend = u => (u = stringi(u, 0, 1)) * u * u * (1 - u / 2) - Math.max(0, u - .5), corsaV = (c, x) => !c.tv ? x * (c.v.vel ?? 100) / 100 : c.tv.reduce((s, [a, v, r], i, T) => { const lo = i ? a : -1e9, hi = T[i + 1]?.[0] ?? 1e9; return s + v * (stringi(x, lo, hi) - stringi(0, lo, hi)) + (i && r ? (v - T[i - 1][1]) * r * (pend((x - a) / r + .5) - pend(-a / r + .5)) : 0); }, 0) / 100;
const alla = (c, x) => c.in + corsaV(c, x), velA = (c, x) => { const T = tratti(c), i = Math.max(0, T.findLastIndex((t, i) => !i || t[0] <= x)); for (const j of [i, i + 1]) { const [a, w, r] = T[j] || []; if (j && r && Math.abs(x - a) < r / 2) return T[j - 1][1] + (w - T[j - 1][1]) * facile(0, (x - a) / r + .5); } return T[i][1]; };
const confiniV = c => [0, ...tratti(c).slice(1).map(t => t[0]).filter(a => a > 0 && a < c.d), c.d];
// Da che fotogramma a che fotogramma della ripresa si vede, e quanti sono.
const presoV = c => confiniV(c).reduce(([lo, hi], x, i, B) => { if (!i) return [lo, hi]; const a = alla(c, B[i - 1]), b = alla(c, x); return [Math.min(lo, b < a ? b + 1 : a), Math.max(hi, b > a ? b : a + 1)]; }, [1e9, -1e9]), largo = c => { const [a, b] = presoV(c); return b - a; };
// Il punto del pezzo dove si vede per la prima volta il fotogramma s della ripresa.
function quando(c, s) {
  const B = confiniV(c), prima = velA(c, 0), poi = velA(c, c.d - .01), n = s - c.in, m = s - alla(c, c.d);
  if (c.tv) for (let i = 1; i < B.length; i++) { let a = B[i - 1], b = B[i]; const p = alla(c, a) - s; if (Math.abs(p) < .01) return a; if (p * (alla(c, b) - s) > 0) continue; for (let j = 0; j < 24; j++) { const z = (a + b) / 2; (alla(c, z) - s) * p > 0 ? a = z : b = z; } return b; }
  return n * prima < 0 || !c.tv && prima ? n * 100 / prima : m * poi > 0 ? c.d + m * 100 / poi : Math.abs(n) < 1 ? 0 : n < 0 ? -1e6 : 1e6;
}
// Quanto film c'è ancora da tirare fuori a destra (1) o a sinistra (-1), passando anche per i tratti nascosti.
function restaV(c, su) {
  const F = tetto(c), T = tratti(c), x0 = su > 0 ? c.d : 0; let x = x0; if (F > 1e5) return 1e6;
  for (const b of [...T.slice(1).map(t => t[0]).filter(a => su > 0 ? a > c.d : a < 0).sort((a, b) => (a - b) * su), su * 1e7]) { const v = (T.findLast(t => su > 0 ? t[0] <= x : t[0] < x) || T[0])[1] * su, n = v ? Math.max(0, ((v > 0 ? F - (su < 0) : -(su > 0)) - alla(c, x)) * 100 / v) : 1e7; if (n < Math.abs(b - x)) return Math.floor(Math.abs(x - x0) + n + 1e-6); x = b; }
  return 1e6;
}
const spostaIn = (c, n) => { const [a, b] = presoV(c); c.in += Math.round(stringi(n, -a, Math.max(-a, tetto(c) - Math.ceil(b)))); };

// ---- Una modifica lavora sui tratti che si vedono, come lunghezze {L, v, r}; quelli fuori dai bordi viaggiano con loro (prima, poi).
function pezziV(c) {
  const T = tratti(c), i0 = T.findLastIndex((t, i) => !i || t[0] <= 0), n = T.findLastIndex((t, i) => i <= i0 || t[0] < c.d), P = T.slice(i0, n + 1).map(([a, v, r], i, Q) => ({ L: (Q[i + 1]?.[0] ?? c.d) - (i ? a : 0), v, r: i ? r : 0 }));
  P.prima = T.slice(0, i0 + 1); P.poi = T.slice(n + 1).map(([a, ...x]) => [a - c.d, ...x]); return P;
}
function daPezziV(c, P) {
  const v = [], F = tetto(c), [z, ...altri] = [...P.prima || [[0, 100, 0]]].reverse(); let s = c.in, a = 0;
  for (const p of P) { if (p.v && F < 1e5) p.L = Math.min(p.L, (p.v > 0 ? F - s : s + 1) * 100 / Math.abs(p.v)); if (!(p.L >= .5)) continue; s += p.L * p.v / 100; const u = v.at(-1); u && Math.abs(u.v - p.v) < .01 ? u.L += p.L : v.push({ ...p }); }
  if (!v.length) v.push({ L: 5, v: 100 }); const T = [...altri.reverse(), [z[0], v[0].v, z[2]]]; v.forEach((p, i) => { if (i) T.push([n2V(a), p.v, Math.round(Math.min(p.r || 0, v[i - 1].L, p.L))]); a += p.L; });
  c.d = Math.max(5, Math.round(a)); T.push(...(P.poi || []).map(([x, ...r]) => [c.d + x, ...r])); const U = T.filter((t, i) => !i || t[1] !== T[i - 1][1]); delete c.tv; delete c.v.vel; if (U.length > 1) c.tv = U; else if (U[0][1] !== 100) c.v.vel = U[0][1];
}
const indV = (P, x) => { let a = 0; const i = P.findIndex(p => (a += p.L) > x + .01); return i < 0 ? P.length - 1 : i; }, daP = (P, i) => P.slice(0, i).reduce((s, p) => s + p.L, 0), quiV = c => indV(pezziV(c), stringi(V.t - c.a, 0, c.d - 1));
const tagliaV = (P, x) => { if (x < .5) return 0; const i = indV(P, x), a = daP(P, i), p = P[i]; if (x >= a + p.L - .5) return i + 1; if (x < a + .5) return i; P.splice(i, 1, { ...p, L: x - a }, { ...p, L: a + p.L - x, r: undefined }); return i + 1; };
// Da a a b un tratto solo, con la velocità media se ce n'era più d'una.
const ritagliaV = (P, a, b) => { const i = tagliaV(P, a), j = tagliaV(P, b), v = P.slice(i, j), L = v.reduce((s, p) => s + p.L, 0); if (P[j]) P[j].r ??= RAMPA; P.splice(i, j - i, { L, v: n2V(v.reduce((s, p) => s + p.L * p.v, 0) / L), r: v[0].r ?? RAMPA }); return i; };
// Chi viene dopo e va avanti si prende, o lascia, D fotogrammi di ripresa: così il pezzo finisce sempre sulla stessa immagine.
const dopoV = (P, k, D) => { for (; k < P.length && Math.abs(D) > .01; k++) if (P[k].v > 0) { const g = Math.min(D, P[k].L * P[k].v / 100); P[k].L -= g * 100 / P[k].v; D -= g; } };
// Il tratto j va a v, o dura L. Fermandolo l'azione riparte da lì e non si perde niente; sotto zero torna sui suoi passi e riparte. Dice qual è adesso.
function metteV(c, P, j, v, L) {
  const p = P[j], n = p.L * p.v / 100; v ??= p.v ? stringi(Math.abs(n) * 100 / L, 5, 1000) * Math.sign(p.v) : 0; if (P.length < 2 && (v <= 0 || p.v <= 0)) return tuttoV(c, P, v, L);
  if (p.v * v > 0) { p.L = n * 100 / v; p.v = v; return j; } if (p.v > 0) { P.splice(j, 1, ...v ? [p] : [], { L: L || (v ? -n * 100 / v : p.L), v, r: v ? RAMPA : p.r || RAMPA }, { ...p, r: RAMPA }); return j + !!v; }
  p.L = L || p.L; p.v = v; dopoV(P, j + 1, p.L * v / 100 - n); return j;
}
// Una velocità sola: resta tutta la ripresa che si vedeva. Fermo tiene l'immagine che hai davanti.
function tuttoV(c, P, v, L) {
  const [lo, hi] = presoV(c), n = hi - lo; if (!v) c.in = Math.round(alla(c, stringi(V.t - c.a, 0, c.d - 1))); else if (n > 1) c.in = v > 0 ? lo : hi - 1;
  P.splice(0, P.length, { L: L || (v && n > 1 ? n * 100 / Math.abs(v) : c.d), v, r: 0 }); P.prima = P.poi = null; return 0;
}
const rovesciaV = (c, P) => { const R = P.map(p => p.r), z = alla(c, c.d); c.in = n2V(z - Math.sign(z - c.in)); P.reverse().forEach((p, i) => { p.v = -p.v; p.r = i ? R[P.length - i] : 0; }); P.prima = P.poi = null; };
const allungaV = (P, L) => { const v = P.filter(p => p.v).map(p => Math.abs(p.v)), k = stringi(L / daP(P, P.length), Math.max(...v, 0) / 1000, Math.min(...v, 1e4) / 5); P.forEach(p => { p.L *= k; p.v = n2V(p.v / k); p.r *= k; }); };
function cambiaV(c, f) {
  const era = copia(c), anc = ancore(), t = V.t - c.a, P = pezziV(c), r = f(P); daPezziV(c, P); const gira = (alla(era, era.d) - era.in) * (alla(c, c.d) - c.in) < 0;
  const dove = x => x < c.d && x >= 0 && Math.abs(alla(c, x) - alla(era, x)) < .6 ? x : !gira && x <= 0 ? x : !gira && x >= era.d - 1 ? x - era.d + c.d : Math.round(stringi(quando(c, alla(era, x)), 0, c.d - 1)); spostaK(c, dove); if (gira) for (const K of [c.k, ...[...c.g, ...c.fx].map(x => x.kk)]) for (const p in K) K[p].sort((a, b) => a[0] - b[0]);
  for (const a of anc) if (a[1] === c.id) a[2] = dove(a[2]); if (c.tr === 'film' && modo() === 'Spinge') inFila(film()); else if (c.d > era.d) fatePosto(c.tr, [c]); riporta(anc); if (t >= 0 && t < era.d) V.t = c.a + dove(t); return r;
}

// ---- Il suono di una ripresa rallentata: «Se regge» lo tiene intonato finché si capisce, poi tace. E i fotogrammi che la camera non ha girato.
const reggeV = v => v < 100 ? stringi((v - 67) / 13, 0, 1) : stringi((150 - v) / 25, 0, 1), suonaV = (c, x) => { if (!visiva(c) || !strana(c)) return 1; const v = velA(c, x), s = c.v.sv; return s === 'Sempre' ? +(Math.abs(v) > 1) : s === 'Mai' ? +(Math.abs(v - 100) < 1) : reggeV(v); };
const veraV = c => 100 * FPS / tecn(c.src)[2], pocaV = c => pezziV(c).some(p => p.v && Math.abs(p.v) < veraV(c)), vistoV = (c, f) => { if (!strana(c)) return f; f = stringi(f, 0, tetto(c) - 1); const n = 100 / veraV(c); return c.v.ff === 'Ripeti' ? Math.floor(f * n + .01) / n : f; };
const sfumaV = (e, e2, c) => { if (!c || c.v.ff !== 'Sfuma' || !strana(c)) return 0; const n = 100 / veraV(c), f = nelTempo(c) * n, u = f % 1; if (u < .03) return 0; livello(e, c, Math.floor(f) / n, '', appare(c)); livello(e2, c, Math.ceil(f) / n, '', u * appare(c)); return 1; };
// L'onda di un pezzo che cambia velocità si disegna nel tempo del film; dove il suono tace resta un filo.
function ondaV(c, bu, da, lu, prima) { const p = passo(), k = seme(c.src), id = 'v' + p + JSON.stringify([c.src, c.in, c.tv, c.v.vel, c.v.sv, da, lu, bu.length && [bu, c.a]]); if (id === prima) return [id]; let su = '', giu = ''; for (let i = 0, n = Math.ceil(lu / FPS / p); i <= n; i++) { const x = da + i * p * FPS, s = alla(c, x) / FPS, j = Math.round(s / p), a = (ampio(c.src, s) * suonaV(c, x) + .02) * dal(-fosso(bu, c.a + x)); su += 'L' + x.toFixed(2) + ' ' + (-a * (.45 + .55 * rum(k, j))).toFixed(2); giu = 'L' + x.toFixed(2) + ' ' + (a * (.45 + .55 * rum(k + 9, j))).toFixed(2) + giu; } return [id, 'M' + da + ' 0' + su + giu + 'z']; }
COMF['senti-v'] = () => { const c = clip(V.taceV); if (c) azione('Suono della ripresa', () => { c.v.sv = 'Sempre'; }); }; V.taciuti = new Set();
const taceV = id => { const c = clip(id); if (!c || c.tr !== 'film' || c.v.sv || V.taciuti.has(id) || M.mix.film.m || leggi(c, 'vol') < 3 || !pezziV(c).some(p => reggeV(p.v) < .5)) return; V.taciuti.add(V.taceV = id); pillola('Così il suono di questa ripresa tace', 'senti-v', 'Fallo sentire'); };

// ---- Come si legge: in Semplice con le parole, altrove coi numeri.
const PAROLE_V = { 25: 'Un quarto', 50: 'A metà', 100: 'Normale', 200: 'Il doppio', 400: 'Quattro volte', 0: 'Fermo' }, parolaV = v => !v ? 'Fermo' : V.m === 'Semplice' ? v < 0 ? 'Al contrario' : PAROLE_V[v] || Math.round(v) + '%' : meno(Math.round(v)) + '%';
const nomeV = c => { if (!strana(c)) return ''; const P = pezziV(c), v = P[0].v; return ' · ' + (P.length > 1 ? 'varia' : !v ? 'fermo' : v < 0 ? 'al contrario' + (v === -100 ? '' : ' ' + Math.round(-v) + '%') : Math.round(v) + '%'); };
const leggiV = (s, p) => { s = s.toLowerCase().replace('−', '-'); const n = parseFloat(s.replace(',', '.').replace(/^[^\d]+/, '')); if (/ferm|stop/.test(s)) return [0]; if (/:|\d\s*s/.test(s)) return [undefined, Math.max(5, /:/.test(s) ? daCifre(cifre(s)) : sec(n))]; const v = isNaN(n) ? Math.abs(p.v) || 100 : stringi(/[x×]/.test(s) ? n * 100 : n, 5, 1000); return isNaN(n) && !/contr|indietro/.test(s) ? null : [/^-|contr|indietro/.test(s) ? -Math.min(v, 400) : v]; };

// ---- La linea. La scala raddoppia a passi uguali: 400% in alto, 100% poco sopra la metà, 25% più giù; poi Fermo, e sotto indietro.
const suV = v => v > 0 ? v >= 25 ? stringi(.42 - Math.log2(v / 100) * .155, .02, .73) : .73 + (25 - v) * .004 : v ? stringi(.86 + Math.log2(-v / 25) * .035, .86, 1) : .83, FERME_V = [400, 200, 100, 50, 25, 0, -100];
const tiraV = (v0, dy, ev) => { const y = stringi(suV(v0) + dy * (ev.shiftKey ? .2 : 1) / 120, .06, 1), vicina = FERME_V.reduce((a, b) => Math.abs(suV(b) - y) < Math.abs(suV(a) - y) ? b : a); if (V.m === 'Semplice' || !ev.shiftKey && Math.abs(suV(vicina) - y) < .034) return vicina; const v = y < .73 ? 100 * 2 ** ((.42 - y) / .155) : y < .81 ? 25 - (y - .73) * 250 : y < .845 ? 0 : -25 * 2 ** ((Math.max(y, .86) - .86) / .035); return v > 100 || v < 0 ? Math.round(v / 5) * 5 : Math.round(v); };
const accesaV = () => V.m === 'Semplice' ? V.verbo === 'velocita' : V.velo, vivaV = c => accesaV() && mio()?.id === c.id;
function htmlV(c, sx, h, vivo) {
  const P = pezziV(c), X = f => n1K(f * sx), Y = v => n1K(3 + suV(v) * (h - 6)), sem = V.m === 'Semplice', Q = vivo && quadraV(c), vera = V.tiraV && veraV(c) < 100 && veraV(c); let a = 0, d = '', t = '', u = ''; const x0 = (passaggioDi(c, 'i')?.d || 0) / 2 * sx;
  P.forEach((p, i) => {
    const y0 = i && Y(P[i - 1].v), y = Y(p.v), r = p.r / 2; d += !i ? 'M0 ' + y : 'H' + X(a - r) + (r * sx < 1.5 ? 'L' + X(a + r) + ' ' + y : 'C' + [X(a), y0, X(a), y, X(a + r), y].join(' '));
    if (vivo) { t += '<i class="tratto-v" data-tocca="tratto-v" data-v="' + i + '" style="left:' + X(a) + 'px;width:' + X(p.L) + 'px">' + (p.L * sx > 34 && !(sem && p.v === 100 && (Q || P.length > 1)) ? '<b data-clic="numero-v" data-v="' + i + '" class="' + (p.v === 100 ? 'pari' : '') + '" style="left:' + ((i ? +X(r) : x0) + 6) + 'px;top:' + (y > 18 ? y - 18 : y + 3) + 'px">' + parolaV(p.v) + '</b>' : '') + '</i>'; if (i && !sem) u += '<u class="salto-v" data-tocca="pendenza" data-due-clic="pendenza" data-v="' + i + '" style="left:' + X(a) + 'px">' + [[-1, y0], [1, y]].map(([k, z]) => '<s data-k="' + k + '" style="left:' + X(k * r) + 'px;top:' + z + 'px"></s>').join('') + '</u>'; } a += p.L;
  });
  d += 'H' + X(c.d); const y1 = Y(100); return '<svg width="' + X(c.d) + '" height="' + h + '"><path class="ri" d="M0 ' + y1 + 'H' + X(c.d) + '"/><path class="ar" d="M0 ' + y1 + 'L' + d.slice(1) + 'V' + y1 + 'z"/>' + (vera ? '<path class="ve" d="M0 ' + Y(vera) + 'H' + X(c.d) + '"/>' : '') + '<path class="li" d="' + d + '"/></svg>' + t + u + (Q ? '<i class="qua-v" style="left:' + X(Q[0]) + 'px;width:' + X(Q[1] - Q[0]) + 'px"><u data-tocca="quadra-v" data-k="0"></u><u data-tocca="quadra-v" data-k="1"></u></i>' : '') + (vera ? '<em style="top:' + (Y(vera) + 2) + 'px">fin qui sono fotogrammi veri</em>' : '');
}
// Sul pezzo: la linea che si tira è di quello scelto, o di quello che vedi; gli altri mostrano la loro solo se non vanno normali.
function lineaV(e, c, r) {
  const vivo = vivaV(c), h = (r === 'sopra' ? V.alte.sopra - 4 - NB : V.fh) || V.alte[r] - 4 - NB, si = accesaV() && r === c.tr && visiva(c) && c.src !== 'vuoto' && h > 15 && (vivo || strana(c)), sx = V.s / FPS, k = si && h + (vivo ? ' v' : ' ') + sx + htmlV(c, sx, h, vivo); let l = q('.linea-v', e); e.classList.toggle('velo', !!(si && vivo)); if (!si) return l?.remove();
  if (!l) { l = document.createElement('div'); q('.dentro', e).append(l); } if (l._k === k) return; l._k = k; l._sx = sx; l.className = 'linea-v' + (vivo ? ' tira' : ''); l.style.cssText = 'top:' + NB + 'px;height:' + h + 'px'; l.innerHTML = k.slice(k.indexOf('<')) + (vivo && c.d * sx > 60 && V.m !== 'Semplice' ? '<span class="stira-v" data-tocca="stira-v" data-nome="Quanto dura" data-dice="Tirandolo il pezzo resta lo stesso e cambia velocità. Il bordo invece lo accorcia.">' + S('velocita', 12) + (c.d * sx > 236 ? breve(c.d) : '') + '</span>' : '');
}
// Sul telefono il pezzo si avvicina finché lavori sulla sua velocità; poi la riga torna com'era.
const vicinoV = v => { const c = v === 'velocita' && V.tel && mio(), R = scorre?.getBoundingClientRect(); if (c) { V.eraV ||= [V.s, scorre.scrollLeft]; ingrandisci(R.width * .8 / Z * FPS / c.d); scorre.scrollLeft = V.auto = scorre.scrollLeft + (aX(c.a + c.d / 2) - R.left - R.width / 2) / Z; } else if (V.eraV) { const [s, x] = V.eraV; V.eraV = 0; ingrandisci(s); scorre.scrollLeft = V.auto = x; } };
const seguiV = () => { if (accesaV() && V.guardaV !== [mio()?.id, quadraV(mio())].join() && !V.tiene) { V.guardaV = [mio()?.id, quadraV(mio())].join(); disegna(1); rifai1('verbi'); } };

// ---- I gesti ripartono ogni volta dal film com'era, testina compresa. Di lato, sul pezzo, si sposta il pezzo.
const sullaV = (e, x) => { const l = x.closest('.linea-v, .graf-v'); return [clip(x.closest('[data-id]').dataset.id), (e.clientX - l.getBoundingClientRect().left) / Z / l._sx, l._sx, !!x.closest('.graf-v')]; };
function gestoV(e, nome, c, cursore, f, clic, largo1) {
  const p = JSON.stringify(M), t0 = V.t, id = c.id, Q0 = copia(V.quiV || null); let via = 0; lasciaT(); if (!V.scelti.has(id)) { V.scelti = new Set([id]); }
  gesto(e, { soglia: 4, cursore, scorri: cursore === 'ew-resize' && !largo1, mossa(dx, dy, ev) { if (!via && cursore === 'ns-resize' && !largo1 && Math.abs(dx) > Math.abs(dy)) return ev => muovi(ev, clip(id)); if (!via) piano.classList.add('diretta'); via = V.mosso = V.tiraV = 1; daPrima(p); V.t = t0; V.quiV = copia(Q0); const t = f(clip(id), dx, dy, ev); disegna(); mostra(); valori(); disegnaK(); fumetto(t, ev.clientX, ev.clientY - 34); },
    fine(vivo, no, ev) { piano.classList.remove('diretta'); V.tiraV = 0; if (no) { daPrima(p); V.t = t0; V.quiV = Q0; } else if (vivo) fatta('linea12'); inStoria(nome, p, t0); if (!vivo && !no) clic?.(ev); tutto(); if (via && !no) taceV(id); } });
}
const secV = f => virg(f / FPS, 1, ' s').replace(',0 ', ' '), quantoV = (P, j) => parolaV(P[j].v) + ' · dura ' + (V.m === 'Semplice' ? secV(P[j].L) : breve(P[j].L)), mettiQui = (c, P, j, v, L) => { j = metteV(c, P, j, v, L); if (V.quiV && V.soloV) V.quiV = { id: c.id, a: daP(P, j), b: daP(P, j) + P[j].L }; return j; };
TOCCA['tratto-v'] = (e, x) => {
  const [c, f, , largo1] = sullaV(e, x), da = Math.max(0, (M.da ?? 0) - c.a), al = Math.min(c.d, (M.a ?? 1e9) - c.a), fra = V.m !== 'Semplice' && !e.altKey && (da > 0 || al < c.d) && f > da && f < al, Q = quadraV(c), j0 = +x.dataset.v, dove = P => Q ? ritagliaV(P, ...Q) : fra ? ritagliaV(P, da, al) : e.altKey ? (i => { if (P[i]) P[i].r ??= RAMPA; return Math.min(i, P.length - 1); })(tagliaV(P, f)) : j0;
  gestoV(e, 'Velocità', c, 'ns-resize', (c, dx, dy, ev) => cambiaV(c, P => { const j = dove(P); return quantoV(P, mettiQui(c, P, j, tiraV(P[j].v, dy, ev))); }), ev => { if (!e.target.closest('[data-clic]') && !largo1) vai(alTempo(ev)); }, largo1);
};
// Il confine si sposta e l'azione resta continua: quello che dà da una parte lo toglie dall'altra. I due punti lo allargano: quanto ci mette a cambiare.
const confineV = (P, i, n) => { const g = P[i - 1], resto = P.slice(i).reduce((s, p) => s + Math.max(0, p.v) * p.L / 100, 0); n = stringi(n, Math.min(0, 2 - g.L), g.v > 0 && resto ? Math.max(0, resto * 100 / g.v - 3) : 1e5); g.L += n; dopoV(P, i, n * g.v / 100); return daP(P, i); };
TOCCA.pendenza = (e, x) => {
  const [c, , sx, largo1] = sullaV(e, x), i = +x.dataset.v, k = +e.target.dataset.k || 0;
  gestoV(e, k ? 'Pendenza' : 'Dove cambia velocità', c, 'ew-resize', (c, dx) => cambiaV(c, P => {
    if (!k) return 'Cambia a ' + breve(c.a + confineV(P, i, dx / sx)); const r = stringi(P[i].r + 2 * k * dx / sx, 0, Math.min(P[i - 1].L, P[i].L)); P[i].r = r < 3 ? 0 : r; return r < 3 ? 'Di colpo' : 'Cambia in ' + breve(r);
  }), null, largo1);
};
CLIC.pendenza = x => { const i = +x.dataset.v; azione('Pendenza', () => cambiaV(clip(x.closest('[data-id]').dataset.id), P => { P[i].r = P[i].r ? 0 : RAMPA; })); };
TOCCA['stira-v'] = (e, x) => { const [c] = sullaV(e, x), d0 = c.d; gestoV(e, 'Quanto dura', c, 'ew-resize', (c, dx, dy, ev) => { let L = Math.max(5, d0 + dx * FPS / V.s); L += calamita([c.a + L], film().filter(k => k.a >= c.a).map(k => k.id).concat(c.id), ev); cambiaV(c, P => allungaV(P, L)); const P = pezziV(c); return 'Dura ' + breve(c.d) + (P.length > 1 ? '' : ' · ' + parolaV(P[0].v)); }); };
// I bordi di «Solo qui»: se lì la velocità è già cambiata si sposta dove cambia, se no si sceglie soltanto il tratto.
TOCCA['quadra-v'] = (e, x) => {
  const [c, , sx] = sullaV(e, x), k = +x.dataset.k, Q = quadraV(c); if (adessoV(c).v !== 100) return gestoV(e, 'Dove cambia velocità', c, 'ew-resize', (c, dx) => cambiaV(c, P => { let j = indV(P, (Q[0] + Q[1]) / 2); if (!k && !j) { P.unshift({ L: 0, v: 100 }); P[1].r = RAMPA; j = 1; } if (k && j > P.length - 2) P.push({ L: 0, v: 100, r: RAMPA }); confineV(P, j + k, dx / sx); V.quiV = { id: c.id, a: daP(P, j), b: daP(P, j + 1) }; return secV(P[j].L); }));
  gesto(e, { cursore: 'ew-resize', mossa(dx) { const v = [...Q]; v[k] = Math.round(k ? stringi(Q[1] + dx / sx, Q[0] + 5, c.d) : stringi(Q[0] + dx / sx, 0, Q[1] - 5)); V.quiV = { id: c.id, a: v[0], b: v[1] }; disegna(1); fumetto(secV(v[1] - v[0]), aX(c.a + v[k]), scorre.getBoundingClientRect().top - 2); }, fine: () => tutto() });
};
CLIC['numero-v'] = x => { if (V.mosso) return; const id = x.closest('[data-id]').dataset.id, j = +x.dataset.v, p = pezziV(clip(id))[j], r = x.getBoundingClientRect(); setTimeout(() => chiedi1(p.v ? Math.round(p.v) + '%' : breve(p.L), t => { const n = leggiV(t, p); if (!n) return dice('Scrivi 50%, 2x, 5s, fermo o contrario'); fatta('numero12'); azione('Velocità', () => cambiaV(clip(id), P => mettiQui(clip(id), P, j, ...n))); taceV(id); }, r.left - 14, r.bottom + 6), 0); };

// ---- I comandi. «Fermo qui» tiene l'immagine due secondi e poi l'azione riparte; «Rivedi» la rifà vedere piano, in un pezzo suo; «Riavvolgi» torna indietro e riparte.
const conV = (nome, f, eco, c = mio()) => { if (!c || !visiva(c) || c.src === 'vuoto') return dice('Serve una ripresa'); if (!V.scelti.has(c.id)) V.scelti = new Set([c.id]); azione(nome, () => f(c, V.t - c.a), eco); taceV(c.id); };
// Il tratto di cui si parla: i bordi di «Solo qui», i segni [ e ], o i due secondi prima della testina.
const qualeV = (c, t) => { const Q = quadraV(c), a = (M.da ?? 0) - c.a, b = (M.a ?? 1e9) - c.a; if (Q) return Q; if ((a > 0 || b < c.d) && b > 5 && a < c.d - 5) return [Math.max(0, a), Math.min(c.d, b)]; t = t > 0 && t < c.d ? t : c.d; return t < 12 ? [0, Math.min(c.d, 2 * FPS)] : [Math.max(0, t - 2 * FPS), t]; };
Object.assign(COMF, {
  velo: () => { fatta('velo12'); if (V.m === 'Semplice') return CLIC.verbo({ dataset: { v: V.verbo === 'velocita' ? '' : 'velocita' } }); V.velo = +!V.velo; tutto(); dice(V.velo ? 'La linea della velocità è sul pezzo scelto' : 'Linea della velocità nascosta'); },
  fermoqui: () => conV('Fermo qui', (c, t) => { fatta('fermo12'); if (V.m === 'Semplice') V.soloV = 1; if (velA(c, t) === 0) return dice('Qui è già fermo'); cambiaV(c, P => { const i = tagliaV(P, stringi(t, 0, c.d - 1)); P[i] && (P[i].r = 0); P.splice(i, 0, { L: 2 * FPS, v: 0, r: 0 }); if (V.soloV) V.quiV = { id: c.id, a: daP(P, i), b: daP(P, i + 1) }; }); }, 'Fermo per due secondi, poi riparte', inMano()),
  rivedi: () => conV('Rivedi', (c, t) => {
    const [a, b] = qualeV(c, t), n = Math.abs(alla(c, b) - alla(c, a)), r = { ...copia(c), id: 'c' + conta++, in: n2V(alla(c, a)), v: { ...c.v, vel: alla(c, b) < alla(c, a) ? -50 : 50 }, k: {}, d: Math.round(n * 2) }, anc = ancore(); delete r.tv; delete r.cs; if (n < 5) return; fatta('rivedi12'); const poi = spezza(c, c.a + Math.round(b)); r.a = c.a + c.d; M.clip.push(r);
    del(c.tr).forEach(x => { if (x !== r && x !== c && x.a >= r.a && (x === poi || c.tr === 'film')) x.a += r.d; }); if (c.tr !== 'film') fatePosto(c.tr, [r]); else { if (poi) anc.forEach(k => { if (k[1] === c.id && k[2] >= c.d) { k[1] = poi.id; k[2] -= c.d; } }); riporta(anc); } V.scelti = new Set([r.id]); V.t = r.a;
  }, 'Di nuovo, a metà velocità'),
  riavvolgi: () => conV('Riavvolgi', (c, t) => { fatta('riavvolgi12'); const [a, b] = qualeV(c, t); cambiaV(c, P => metteV(c, P, ritagliaV(P, a, b), -200)); }, 'Torna indietro e riparte'),
  contrario: () => conV('Al contrario', c => { const Q = quadraV(c); cambiaV(c, P => { if (!Q) return rovesciaV(c, P); const j = ritagliaV(P, ...Q); P[j].v < 0 ? (dopoV(P, j + 1, -P[j].L * P[j].v / 100), P.splice(j, 1), V.quiV = null) : mettiQui(c, P, j, -100); }); }), 'una-v': () => conV('Una velocità sola', c => cambiaV(c, P => tuttoV(c, P, 100))),
});
COM.push(['velo', 'Velocità: la linea sul pezzo', 'Ctrl+R', COMF.velo], ['fermoqui', 'Fermo immagine qui', 'Maiusc+H', COMF.fermoqui], ['rivedi', 'Rivedi, a metà velocità', '', COMF.rivedi], ['riavvolgi', 'Riavvolgi e riparti', '', COMF.riavvolgi], ['contrario', 'Al contrario', '', COMF.contrario], ['una-v', 'Una velocità sola', '', COMF['una-v']]);
const contraV = c => alla(c, c.d) < c.in, bottV = (f, n, t = '') => '<span class="pulsante" data-f="' + f + '"' + (t ? ' data-dice="' + t + '" data-nome="' + n + '"' : '') + '>' + n + '</span>';

// ---- Semplice: tutto il pezzo o solo qui, cinque velocità, fermo e rivedi. «Solo qui» sono due bordi intorno alla testina, o il tratto in cui si trova.
function quadraV(c) {
  if (!c || V.m !== 'Semplice' || V.verbo !== 'velocita' || !V.soloV || !visiva(c)) return null; const t = V.t - c.a, k = V.quiV; if (k?.id === c.id && (V.tiene || t >= k.a - 1 && t <= k.b + 1)) return [stringi(k.a, 0, c.d - 5), Math.min(k.b, c.d)];
  const P = pezziV(c), j = indV(P, stringi(t, 0, c.d - 1)), a = daP(P, j), u = stringi(t, 0, c.d); V.quiV = { id: c.id, ...P.length > 1 && P[j].v !== 100 ? { a, b: a + P[j].L } : { a: Math.max(0, Math.min(u - FPS, c.d - 2 * FPS)), b: Math.min(c.d, Math.max(u + FPS, 2 * FPS)) } }; return [V.quiV.a, V.quiV.b];
}
const adessoV = c => { const Q = quadraV(c), P = pezziV(c), j = Q ? indV(P, (Q[0] + Q[1]) / 2) : 0; return Q || P.length < 2 ? P[j] : { v: null, L: c.d }; };
const verboV = c => { const Q = quadraV(c), p = adessoV(c), fermo = p.v === 0; return segm('dove-v', [['', 'Tutto'], ['1', 'Solo qui']], Q ? '1' : '') + (fermo && Q ? segm('ferma-v', [[25, '1 s'], [50, '2 s'], [100, '4 s']], Math.round(p.L)) + bottV('togli-v', 'Togli') : segm('vel', [[25, '¼'], [50, '½'], [100, 'Normale'], [200, '2×'], [400, '4×']], Math.abs(p.v)) + interr('contrario', p.v < 0, 'Al contrario')) + bottV('fermoqui', 'Fermo qui') + bottV('rivedi', 'Rivedi'); };
Object.assign(CLIC, {
  contrario: () => COMF.contrario(), 'dove-v': x => { V.soloV = +x.dataset.v; V.quiV = null; fatta('soloqui12'); tutto(); }, 'ferma-v': x => conV('Quanto resta fermo', c => cambiaV(c, P => { const Q = quadraV(c); mettiQui(c, P, indV(P, (Q[0] + Q[1]) / 2), 0, +x.dataset.v); })),
  vel: x => { const v = +x.dataset.v; chiudiMenu(); fatta('cinque12'); conV('Velocità', c => { const Q = quadraV(c); if (V.m !== 'Semplice') return quelli().filter(visiva).forEach(c => scrivi(c, 'vel', v)); cambiaV(c, P => { if (!Q) return tuttoV(c, P, contraV(c) ? -v : v); const j = ritagliaV(P, ...Q); mettiQui(c, P, j, P[j].v < 0 ? -v : v); }); }); },
  'suona-v': x => azione('Suono della ripresa', () => quelli().forEach(c => { x.dataset.v === 'Se regge' ? delete c.v.sv : c.v.sv = x.dataset.v; })), 'crea-v': x => azione('Fotogrammi che mancano', () => quelli().forEach(c => { x.dataset.v === 'Crea' ? delete c.v.ff : c.v.ff = x.dataset.v; })),
  'va-v': (x, e) => { if (e.target.closest('.o-t')) return; const c = mio(); vai(c.a + Math.ceil(daP(pezziV(c), +x.dataset.v)), 1); disegna(); }, 'via-v': x => { const j = +x.closest('[data-v]').dataset.v; conV('Togli il tratto', c => cambiaV(c, P => { const p = P[j]; if (p.v > 0) return metteV(c, P, j, 100); dopoV(P, j + 1, -p.L * p.v / 100); P.splice(j, 1); })); },
});
COMF['togli-v'] = () => conV('Togli il fermo', c => { const Q = quadraV(c); cambiaV(c, P => { P.splice(indV(P, (Q[0] + Q[1]) / 2), 1); }); V.quiV = null; });

// ---- Nell'Aspetto: quello che si vede solo quando serve. I tratti in fila, il suono se la velocità cambia, i fotogrammi se ne mancano.
const tempoV = c => { const P = pezziV(c), qui = quiV(c), si = strana(c); return '<div class="campi-l due-v">' + interr('contrario', contraV(c), 'Al contrario') + bottV('fermoqui', 'Fermo qui', 'L\'immagine sotto la testina resta due secondi, poi l\'azione riparte.') + bottV('rivedi', 'Rivedi', 'I due secondi prima della testina, di nuovo e a metà velocità.') + bottV('riavvolgi', 'Riavvolgi', 'Torna indietro di due secondi e riparte.') + '</div>' +
  (P.length < 2 ? '' : '<div class="tratti-v">' + P.map((p, i) => '<div data-clic="va-v" data-v="' + i + '" class="' + (i === qui ? 'qui' : '') + '"><em>' + breve(c.a + daP(P, i)) + '</em><b>' + (p.v < 0 ? 'Indietro ' + -p.v + '%' : parolaV(p.v)) + '</b><small>' + breve(p.L) + '</small>' + (p.v === 100 ? '<i></i>' : '<i class="o-t" data-clic="via-v" data-nome="Togli il tratto">' + S('chiudi', 12) + '</i>') + '</div>').join('') + '</div>') +
  (si && c.tr === 'film' ? '<div class="par seg-v"><span class="n">Suono</span>' + segm('suona-v', ['Se regge', 'Sempre', 'Mai'], c.v.sv || 'Se regge', ' data-nome="Il suono quando la velocità cambia" data-dice="Se regge: resta intonato fra 80 e 125%, poi tace."') + '</div>' : '') + (si && pocaV(c) ? '<div class="par seg-v"><span class="n">Fotogrammi</span>' + segm('crea-v', ['Ripeti', 'Sfuma', 'Crea'], c.v.ff || 'Crea', ' data-nome="I fotogrammi che la camera non ha girato" data-dice="Crea ne disegna di nuovi: mentre lavori li vedi sfumati, quelli buoni arrivano nella consegna."') + '</div>' : ''); };
// Nei Movimenti, in Pro: la stessa linea in grande, con la scala accanto.
const grafV = (c, w, h) => '<div class="graf-v" data-id="' + c.id + '" data-w="' + w + '" data-h="' + h + '"></div>', disegnaGV = () => { const g = inVista('punti') && q('.graf-v', N.punti), c = g && clip(g.dataset.id); if (!c) return; const w = +g.dataset.w - 62, h = +g.dataset.h, sx = w / c.d; g._sx = sx; g.innerHTML = '<div class="scala-v">' + [400, 200, 100, 50, 25, 0, -100].map(v => '<span style="top:' + (3 + suV(v) * (h - 6)) + 'px">' + (v < 0 ? 'Indietro' : parolaV(v)) + '</span>').join('') + '</div><div class="linea-v tira" data-id="' + c.id + '" style="left:56px;width:' + w + 'px;height:' + h + 'px">' + htmlV(c, sx, h, 1) + '<i class="ora-v"></i></div>'; q('.linea-v', g)._sx = sx; oraV(); }, oraV = () => { const o = inVista('punti') && q('.graf-v .ora-v', N.punti), c = o && mio(); if (c) o.style.left = stringi(V.t - c.a, 0, c.d - 1) * q('.graf-v', N.punti)._sx + 'px'; };
