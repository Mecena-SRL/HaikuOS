// La mano che mostra: una freccia che fa ogni gesto davvero, con gli stessi eventi del puntatore. La scena torna com'era, poi il gesto; appena tocchi tu, si ferma.
// La chiama la pagina «Moviola, tre blocchi alla volta» con postMessage({ mostra: nome }). Aperta con #finestra, #gruppi o #schermi, la prova comincia da quella scena e non salva niente.
const FERMO = Symbol(), mano1 = document.createElement('div'), M1 = { giro: 0, x: 0, y: 0, giu: 0, alt: false, passa: null, viva: 0 };
mano1.id = 'mano1'; mano1.innerHTML = '<svg viewBox="-2 -2 18 24"><polygon points="0,0 0,17 4.2,13 7,19.5 9.6,18.4 6.9,12.2 12.5,12.2"/></svg><kbd></kbd>'; document.body.append(mano1);
const mandaE = (tipo, piu = {}) => { const { x, y, giu, alt } = M1, el = document.elementFromPoint(x, y) || document.body; el.dispatchEvent(new (/click|menu/.test(tipo) ? MouseEvent : PointerEvent)(tipo, { bubbles: true, cancelable: true, view: window, clientX: x, clientY: y, buttons: giu, altKey: alt, pointerId: 1, pointerType: 'mouse', isPrimary: true, ...piu })); return el; };
function segna1(x, y) { Object.assign(M1, { x, y }); mano1.style.transform = 'translate(' + x + 'px,' + y + 'px)'; const c = mandaE('pointermove').closest('.testa-t,.barra-b,.bordo,.voce,.lib > span'); if (c !== M1.passa) { M1.passa?.classList.remove('passa'); (M1.passa = c)?.classList.add('passa'); } }
const lascia1 = () => { if (M1.giu) { M1.giu = 0; mandaE('pointercancel'); } M1.alt = false; M1.passa?.classList.remove('passa'); M1.passa = null; M1.viva = 0; mano1.className = ''; clearTimeout(V.attesa); clearTimeout(V.attesa2); cart.style.display = 'none'; };
// Dove andare: il nome di un pannello, un punto dentro un pannello, un comando.
const sulNome = id => () => { const r = q('[data-sch="' + id + '"]').getBoundingClientRect(); return [r.left + Math.min(26 * Z, r.width / 2), r.top + r.height * .55]; }, dentroA = (id, u = .5, v = .5) => () => { const r = N[id].getBoundingClientRect(); return [r.left + r.width * u, r.top + r.height * v]; }, sul = (s, u = .5, v = .5) => () => { const e = qq(s).find(e => e.getClientRects().length); if (!e) throw new Error('manca ' + s); const r = e.getBoundingClientRect(); return [r.left + r.width * u, r.top + r.height * v]; }, scosta = (dx, dy) => () => [M1.x + dx * Z, M1.y + dy * Z];
const mano = g => {
  const vivo = () => { if (g !== M1.giro) throw FERMO; }, h = {
    sosta: async ms => { await new Promise(r => setTimeout(r, ms)); vivo(); },
    va: async (a, ms = 700) => { await h.sosta(0); const [x, y] = a(), x0 = M1.x, y0 = M1.y, t0 = performance.now(); for (let u = 0; u < 1;) { await new Promise(requestAnimationFrame); vivo(); u = Math.min(1, (performance.now() - t0) / ms); const k = u < .5 ? 2 * u * u : 1 - (2 - 2 * u) ** 2 / 2; segna1(x0 + (x - x0) * k, y0 + (y - y0) * k); } },
    giu: async () => { M1.giu = 1; mano1.classList.add('giu'); mandaE('pointerdown'); await h.sosta(160); }, su: async () => { M1.giu = 0; mano1.classList.remove('giu'); mandaE('pointerup'); await h.sosta(120); },
    porta: async (a, ms = 1100) => { await h.giu(); await h.va(a, ms); await h.sosta(420); await h.su(); }, clic: async a => { if (a) await h.va(a); await h.sosta(140); await h.giu(); await h.su(); mandaE('click'); await h.sosta(260); },
    due: async () => { await h.giu(); await h.su(); await h.giu(); await h.su(); mandaE('dblclick'); await h.sosta(200); },
    tasto: async (t, f, ms = 900) => { q('kbd', mano1).textContent = t; mano1.classList.add('k'); await h.sosta(350); f(); await h.sosta(ms); mano1.classList.remove('k'); await h.sosta(120); }, alt: si => { M1.alt = !!si; q('kbd', mano1).textContent = 'Alt'; mano1.classList.toggle('k', !!si); },
    scegli: async (s, t) => { await h.va(() => { const e = qq(s).find(e => e.textContent.includes(t)); const r = e.getBoundingClientRect(); return [r.left + r.width * .4, r.top + r.height / 2]; }, 500); await h.clic(); },
  }; return h;
};

// Le scene: sempre le stesse, così ogni gesto parte dallo stesso posto.
const daCapo = (nome = 'Montaggio', f) => { chiudiMenu(); Object.assign(V, { bloccato: false, lente: null, passi: [], misF: {}, nasF: 0, piena: null, miei: [] }); modalita('Pro'); schermi(1); for (const k of ['Montaggio', 'Libero']) ORA.Pro[k] = copia(BANCHI.Pro[k]); if (f) { ORA.Pro[nome].a = [null]; ORA.Pro[nome].f = f; } disponi(nome); }, LS = (n, z, piu) => ({ ...T(n), z, i: 0, ...piu });
const fuoriDa = (id, r) => { const n = trova(k => k.s?.includes(id))[0], da = daDove(n, [id]), [W, H] = areaT(0); leva(n, [id]); libera([id], 0, [r[0] * W, r[1] * H, r[2] * W, r[3] * H], da); posa(); tutto(); };
const sciolte = piu => daCapo('Libero', [LS('visore', [.05, .1, .42, .56]), LS('aspetto', [.66, .24, .25, .62]), ...(piu || [])]), legate = () => { sciolte(); const [a, b] = liberi(), r = rett(a); poni(b, [r[0] + r[2] + 1, r[1], 280, r[3]]); posa(); attacca(b, { g: a, lato: 'd' }); posa(); tutto(); };
const accanto = () => { const [a, t] = ['visore', 'aspetto'].map(k => q('[data-sch="' + k + '"]').closest('.tessera').getBoundingClientRect()); return [M1.x + a.right + 9 * Z - t.left, M1.y + a.top + 26 * Z - t.top]; };
const MOSTRE = {
  // La finestra
  stacca: [() => daCapo(), async h => { await h.va(sulNome('mixer')); await h.porta(dentroA('visore', .34, .5), 1300); }],
  rientra: [() => { daCapo(); fuoriDa('mixer', [.3, .3, .42, .5]); }, async h => { await h.va(sulNome('mixer')); await h.clic(sul('.libera [data-f="rientra"]')); }],
  piena: [() => daCapo(), async h => { await h.va(sulNome('visore')); await h.due(); await h.sosta(1300); await h.va(sulNome('visore'), 500); await h.due(); }],
  nascondi: [() => { daCapo(); fuoriDa('mixer', [.06, .12, .4, .5]); fuoriDa('aspetto', [.58, .3, .26, .56]); }, async h => { await h.va(dentroA('tempo', .4, .1)); await h.tasto('F10', () => COMF['nascondi-f'](), 1100); await h.tasto('F10', () => COMF['nascondi-f'](), 700); }],
  testata: [() => daCapo(), async h => { await h.va(sulNome('materiale'), 900); await h.sosta(700); await h.clic(sul('.testa-t.passa [data-f="menu-tessera"]')); for (const t of ['Tutto il banco', 'Lascia libera', 'Chiudi']) { await h.va(() => { const r = qq('#menu .voce').find(e => e.textContent.includes(t)).getBoundingClientRect(); return [r.left + 60, r.top + r.height / 2]; }, 450); await h.sosta(350); } chiudiMenu(); }],
  ferma: [() => daCapo(), async h => { await h.clic(sul('[data-f="disposizioni"]')); await h.scegli('#menu .voce', 'Ferma tutti'); await h.va(sulNome('mixer')); await h.porta(dentroA('tempo', .5, .16), 1100); }],
  // Calamita e gruppi
  calamita: [() => sciolte(), async h => { await h.va(sulNome('aspetto')); await h.porta(accanto, 1300); }],
  alt: [() => sciolte(), async h => { await h.va(sulNome('aspetto')); h.alt(1); await h.porta(accanto, 1300); h.alt(0); }],
  gruppo: [legate, async h => { await h.va(sul('.barra-b', .4)); await h.giu(); await h.va(scosta(150, 110), 1000); await h.va(scosta(-60, -40), 700); await h.sosta(250); await h.su(); }],
  fuori: [legate, async h => { await h.va(sulNome('aspetto')); await h.porta(scosta(170, 130), 1100); }],
  giunto: [legate, async h => { await h.va(sul('.bordo.v', .5, .7)); await h.giu(); await h.va(scosta(-130, 0), 900); await h.va(scosta(70, 0), 600); await h.sosta(200); await h.su(); }],
  catena: [legate, async h => { await h.va(sul('.bordo.v', .5, .5), 900); await h.sosta(500); await h.clic(); }],
  impila: [() => sciolte([LS('mixer', [.16, .62, .34, .34])]), async h => { await h.va(sulNome('mixer')); await h.porta(() => { const r = q('[data-sch="aspetto"]').getBoundingClientRect(); return [r.right + 26 * Z, r.top + 12 * Z]; }, 1300); }],
  arrotola: [legate, async h => { await h.va(sul('.barra-b', .4)); await h.clic(sul('.barra-b [data-f="arrotola"]')); await h.sosta(900); await h.clic(sul('.barra-b [data-f="arrotola"]')); }],
  miei: [legate, async h => { await h.va(sul('.barra-b', .4)); await h.clic(sul('.barra-b [data-f="menu-blocco"]')); await h.scegli('#menu .voce', 'Tieni fra'); const i = q('#menu input'); i.value = 'Film e aspetto'; await h.sosta(500); i.onkeydown({ key: 'Enter', stopPropagation() {} }); await h.sosta(400); disponi('Montaggio'); await h.sosta(300); await h.va(sulNome('materiale')); await h.clic(sul('.testa-t.passa [data-f="biblioteca"]')); await h.va(sul('#menu [data-mio]')); await h.sosta(500); await h.clic(); }],
  // Gli schermi
  piu: [() => daCapo('Libero'), async h => { await h.clic(sul('.modo-b')); await h.clic(sul('[data-schermi="3"]')); }],
  passa: [() => { daCapo('Libero'); schermi(3); }, async h => { await h.va(sul('#app2 .barra-b', .3)); await h.giu(); await h.va(() => { const r = q('#app3 .banco').getBoundingClientRect(); return [r.left + r.width * .31, r.top + r.height * .3]; }, 1700); await h.sosta(350); await h.su(); }],
  meno: [() => { daCapo('Libero'); schermi(3); }, async h => { await h.sosta(500); schermi(1); await h.sosta(900); await h.clic(sul('[data-tav="1"]')); await h.sosta(600); await h.clic(sul('[data-tav="2"]')); await h.sosta(600); await h.clic(sul('[data-tav="0"]')); }],
  manda: [() => daCapo('Libero'), async h => { await h.va(sulNome('raccolte')); await h.porta(sul('[data-tav="1"]'), 1200); }],
  ricorda: [() => { daCapo('Libero'); schermi(3); const f = liberi().find(f => idDi(f).includes('ruote')); f.i = 2; f.z = [.1, .2, f.z[2], f.z[3]]; davanti(f); posa(); tutto(); }, async h => { await h.sosta(900); schermi(1); await h.sosta(1300); schermi(3); await h.sosta(600); }],
};
async function mostra1(nome) {
  if (!MOSTRE[nome]) return; const g = ++M1.giro; lascia1(); const [scena, gesto1] = MOSTRE[nome]; scena(); const h = mano(g); let finito = 0;
  try { await h.sosta(350); M1.viva = 1; if (!M1.x) segna1(innerWidth * .5, innerHeight * .72); mano1.className = 'si'; await gesto1(h); await h.sosta(500); finito = 1; } catch (e) { if (e !== FERMO) console.error(e); }
  if (g === M1.giro) { lascia1(); parent.postMessage({ mostrata: nome, finito }, '*'); }
}
// Tocchi tu: la mano lascia tutto dov'è e il tuo gesto comincia subito. Intanto che mostra, il puntatore vero non si mette in mezzo.
addEventListener('pointermove', e => { if (M1.viva && e.isTrusted) e.stopImmediatePropagation(); }, true); addEventListener('pointerdown', e => { if (!M1.viva || !e.isTrusted) return; M1.giro++; lascia1(); parent.postMessage({ mostrata: '', finito: 0 }, '*'); }, true);
addEventListener('message', e => { if (e.source !== parent || parent === window) return; if (e.data?.k) mano1.style.setProperty('--k', e.data.k); if (e.data?.mostra) mostra1(e.data.mostra); });
const SCENA0 = { finestra: () => daCapo(), gruppi: () => sciolte(), schermi: () => { daCapo('Libero'); schermi(3); } }[location.hash.slice(1)]; if (SCENA0) { document.body.classList.add('vetrina'); if (!V.tel) SCENA0(); } if (parent !== window) parent.postMessage({ pronto: 1 }, '*');
