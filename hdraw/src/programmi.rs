//! I programmi con cui una scheda video dipinge l'elenco ([`crate::Scheda`]): le stesse formule di `tela.rs`, gli stessi bit.
use haiku_gpu::typed::{Buf, Shader, Writer, V};
use haiku_gpu::AtomOp;

type U<'a> = V<'a, u32>;

/// Voci di una tessera in un lancio, al massimo.
pub(crate) const VOCI: u32 = 2048;

// Una voce dice da che parola dell'elenco comincia il suo comando e, nei due bit alti, di che genere è.
/// Una forma dagli angoli tondi, di un colore solo…
pub(crate) const FORMA: u32 = 0;
/// …o con un colore da calcolare.
pub(crate) const PITTA: u32 = 1 << 30;
/// Una lettera: cinque parole, le altre ne hanno sedici.
pub(crate) const LETTERA: u32 = 2 << 30;
pub(crate) const ALTRO: u32 = 3 << 30;

// Che cosa fa: il byte basso della prima parola del comando. Chi calcola il colore…
pub(crate) const SFUMA: u32 = 1;
pub(crate) const POSA: u32 = 2;
pub(crate) const STIRA: u32 = 3;
pub(crate) const VETRO: u32 = 4;
pub(crate) const FILM: u32 = 8;
// …e gli altri. Nei due byte alti, di quanto si sposta dopo un `inverso`, in largo e in alto.
pub(crate) const PRENDI: u32 = 5;
pub(crate) const RENDI: u32 = 6;
pub(crate) const ASTA: u32 = 7;
/// Lontano dagli angoli la forma è tutta piena…
pub(crate) const PIENA: u32 = 1 << 8;
/// …e con un colore già pronto, che copre ciò che c'è sotto.
pub(crate) const COPRE: u32 = 1 << 9;
/// Un filmato che copre ciò che c'è sotto: dove è solo lo fa [`PROIETTA`].
pub(crate) const SCHERMO: u32 = 1 << 10;

/// Due coordinate stanno in una parola, quella in largo nei 16 bit bassi. Se `a` ha accesi questi due bit, in `a - b` lo restano
/// dove `a` non è più piccola: si confrontano insieme. Di un rettangolo si tengono il primo pixel e l'ultimo, con questi accesi.
pub(crate) const G: u32 = 0x8000_8000;

/// Due numeri con cui `v / d` diventa `(v · m >> 32) >> s`, per `v` sotto 2²⁷ e `d` da 2 in su (Granlund e Montgomery).
pub(crate) fn inverso(d: u32) -> (u32, u32) {
    let s = (32 - (d - 1).leading_zeros()).saturating_sub(5);
    (((1u64 << (32 + s)) / d as u64 + 1) as u32, s)
}

fn parti(a: U) -> U {
    a + (a >> 7)
}
fn su255(v: U) -> U {
    (v + 128) * 257 >> 16
}
fn verso<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    let u = 256 - t;
    let rb = ((a & 0xFF_00FF) * u + (b & 0xFF_00FF) * t + 0x80_0080) >> 8 & 0xFF_00FF;
    let ag = ((a >> 8 & 0xFF_00FF) * u + (b >> 8 & 0xFF_00FF) * t + 0x80_0080) & 0xFF00_FF00;
    rb | ag
}
/// `verso` fra due colori opachi.
fn sopra<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    let u = 256 - t;
    let due = |m: u32, mezzo: u32| ((a & m) * u + (b & m) * t + mezzo) >> 8 & m;
    due(0xFF_00FF, 0x80_0080) | due(0xFF00, 0x8000) | 0xFF00_0000
}
fn mix<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    let due = |s: u32| {
        let v = (a >> s & 0xFF_00FF) * (255 - t) + (b >> s & 0xFF_00FF) * t;
        (v + 0x1_0001 + (v >> 8 & 0xFF_00FF)) >> 8 & 0xFF_00FF
    };
    due(0) | due(8) << 8
}
fn velata<'a>(c: U<'a>, k: U<'a>) -> U<'a> {
    c & 0xFF_FFFF | su255((c >> 24) * k) << 24
}
/// `riga::vicini`.
fn vicini<'a>(f: U<'a>, n: U<'a>) -> (U<'a>, U<'a>) {
    let i = (f.i() >> 8).clamp(0, n.i() - 2);
    (i.u(), (f.i() - (i << 8)).clamp(0, 256).u())
}
/// Fra il pixel `a` e il pixel `b` c'è qualcosa del rettangolo `r`? Con `a` e `b` scambiati: ci sta tutto quanto dentro?
fn tocca<'a>(a: U<'a>, b: U<'a>, r: [U<'a>; 2]) -> V<'a, bool> {
    (((b | G) - r[0]) & (r[1] - a) & G).eq(G)
}

/// `Asta`: quanto dista dal segmento di parole `p`, al quadrato, il punto (`x`, `y`) in sedicesimi di pixel.
fn lontano<'a>(p: impl Fn(u32) -> U<'a>, x: U<'a>, y: U<'a>) -> V<'a, f32> {
    let [dx, dy, inv] = [7, 8, 9].map(|k| p(k).bits::<f32>());
    let [px, py] = [x - p(5), y - p(6)].map(|v| v.i().f());
    let t = ((px * dx + py * dy) * inv).clamp(0.0, 1.0);
    let (qx, qy) = (px - dx * t, py - dy * t);
    qx * qx + qy * qy
}

/// I programmi, nell'ordine di [`DIPINGE`], [`STENDE`], [`CELLE`], [`SFOCA`] e [`PROIETTA`].
pub(crate) fn programmi() -> [Shader; 5] {
    let tutti: [fn(&Writer); 5] = [dipingi, stendi, celle, sfoca, proietta];
    tutti.map(|f| Shader::write(64, f))
}
pub(crate) const DIPINGE: usize = 0;
pub(crate) const STENDE: usize = 1;
pub(crate) const CELLE: usize = 2;
pub(crate) const SFOCA: usize = 3;
pub(crate) const PROIETTA: usize = 4;

/// Il colore in (`x`, `y`) di una voce che copre.
fn pronto<'a>(g: &'a Writer, lista: Buf<'a>, foto: Buf<'a>, v: U<'a>, x: U<'a>, y: U<'a>) -> U<'a> {
    let p = |k: u32| lista.at(v + k);
    g.either(v.lt(PITTA), || p(3), || foto.at(p(9) + y * p(10) + x))
}

/// Le tessere con una voce sola che le copre tutte, come lo sfondo e il foglio di una finestra. Memorie e misure di [`dipingi`].
fn stendi<'a>(g: &'a Writer) {
    tessera(g, |v, x, y| pronto(g, g.buf(1), g.buf(3), v, x, y));
}

/// Come [`stendi`], con un filmato.
fn proietta<'a>(g: &'a Writer) {
    tessera(g, |v, x, y| {
        let lista = g.buf(1);
        film(g, g.buf(3), |k| lista.at(v + k), x, y)
    });
}

fn tessera<'a>(g: &'a Writer, colore: impl FnOnce(U<'a>, U<'a>, U<'a>) -> U<'a>) {
    let [larga, alta, passo, tessere] = g.params();
    let (schermo, lista, i) = (g.buf(0), g.buf(1), g.gid());
    let t = (i >> 12) * 4 + tessere;
    let xy = lista.at(t) + (i & 63) + ((i & 0xFC0) << 10);
    let (x, y) = (xy & 0xFFFF, xy >> 16);
    g.when(x.lt(larga) & y.lt(alta), || schermo.put(y * passo + x, colore(lista.at(t + 1), x, y)));
}

/// Il pixel (`x`, `y`) di un filmato, coi conti di `hvideo::color`. Parole del comando: 3 e 14 quanti pesi, di luma e di
/// colore, per le colonne e per le righe (zero: a grandezza naturale), 9 il primo byte dei campioni, 10 la misura del filmato e nell'ultimo bit chi si
/// somma prima (le righe; acceso, le colonne), 11 la prima parola delle pieghe, 12 il passo,
/// 13 l'angolo del rettangolo (più 32768: può essere fuori), 15 la sua misura.
fn film<'a>(g: &'a Writer, foto: Buf<'a>, p: impl Fn(u32) -> U<'a>, x: U<'a>, y: U<'a>) -> U<'a> {
    let (x, y, pesi, luma, pieghe, passo) = (x + 32768 - (p(13) & 0xFFFF), y + 32768 - (p(13) >> 16), p(3), p(9), p(11), p(12));
    let (w, h, meta) = (p(10) & 0xFFFF, p(10) >> 16 & 0x7FFF, passo >> 1);
    let (cw, ch) = ((w + 1) >> 1, (h + 1) >> 1);
    let blu = luma + passo * h;
    let rosso = blu + meta * ch;
    let c = g.either_all(pesi.eq(0), || {
        let (i, j) = (x >> 1, y >> 1);
        // Il campione accanto, dalla parte del pixel.
        let vicino = |i: U<'a>, x: U<'a>, n: U<'a>| (x & 1).ne(0).sel((i + 1).min(n - 1), i.max(1) - 1);
        let (i1, j1) = (vicino(i, x, cw), vicino(j, y, ch) * meta);
        let j = j * meta;
        let colore = |da: U<'a>| {
            let col = |i: U<'a>| foto.byte(da + j + i) * 3 + foto.byte(da + j1 + i);
            ((col(i) * 3 + col(i1) + 8) >> 4) << 8
        };
        alloc::vec![foto.byte(luma + y * passo + x) << 8, colore(blu), colore(rosso)]
    }, || {
        let (lx, cx, ly, cy) = (pesi & 0xFFFF, pesi >> 16, p(14) & 0xFFFF, p(14) >> 16);
        let voce = |n: U<'a>| ((n + 1) >> 1) + 1;
        let (larga, alta) = (p(15) & 0xFFFF, p(15) >> 16);
        let (a, b) = (pieghe + 4, voce(lx));
        let (c, d) = (a + larga * b, voce(cx));
        let (e, f) = (c + larga * d, voce(ly));
        let i = e + alta * f + y * voce(cy);
        // Il primo campione, e il peso `k`.
        let peso = |t: U<'a>, k: U<'a>| foto.at(t + 1 + (k >> 1)) >> (k << 4 & 16) & 0xFFFF;
        let lungo = p(10) >> 31;
        let somma = |da: U<'a>, passo: U<'a>, (tx, nx): (U<'a>, U<'a>), (ty, ny): (U<'a>, U<'a>)| {
            let (primo, tutto) = (da + foto.at(ty) * passo + foto.at(tx), g.var(1u32 << 13));
            let scambia = |a: U<'a>, b: U<'a>| (lungo.ne(0).sel(b, a), lungo.ne(0).sel(a, b));
            // Fuori chi si somma dopo, dentro chi si somma prima.
            let ((tf, td), (nf, nd)) = (scambia(tx, ty), scambia(nx, ny));
            let (sf, sd) = (lungo.ne(0).sel(passo, 1), lungo.ne(0).sel(1, passo));
            g.each(nf, |i| {
                let (col, qui) = (g.var(lungo), primo + i * sf);
                g.each(nd, |j| col.set(col.get() + foto.byte(qui + j * sd) * peso(td, j)));
                tutto.set(tutto.get() + (col.get() >> 1) * peso(tf, i));
            });
            (tutto.get() >> 14) << 1
        };
        let (cx, cy) = ((c + x * d, cx), (i, cy));
        alloc::vec![somma(luma, passo, (a + x * b, lx), (e + y * f, ly)), somma(blu, meta, cx, cy), somma(rosso, meta, cx, cy)]
    });
    let [k0, k1, k2, k3] = [0, 1, 2, 3].map(|k| foto.at(pieghe + k));
    let per = |v: U<'a>, k: U<'a>| (v * k >> 16).i();
    let (basso, alto) = (|k: U<'a>| k & 0xFFFF, |k: U<'a>| k >> 16);
    let l = per(c[0], basso(k0));
    let r = l - alto(k2).i() + per(c[2], alto(k0));
    let v = l + basso(k3).i() - per(c[1], basso(k1)) - per(c[2], alto(k1));
    let b = l + per(c[1], basso(k2)) - alto(k3).i();
    let byte = |v: V<'a, i32>| (v >> 6).clamp(0, 255).u();
    byte(r) << 16 | byte(v) << 8 | byte(b) | 0xFF00_0000
}

/// Dipinge tessere di 64×64 pixel, 4096 fili l'una; un blocco di fili ne fa 8×8. Prima i fili si dividono le voci e segnano quelle
/// che toccano il blocco, poi ogni filo le passa in ordine sul suo pixel. Ciò che è uguale in tutto il blocco si guarda una volta.
///
/// Memorie: 0 lo schermo, 1 l'elenco, 2 le forme (a byte), 3 le immagini, 4 i vetri, 5 gli angoli messi via.
fn dipingi<'a>(g: &'a Writer) {
    let [larga, alta, passo, tessere] = g.params();
    let [schermo, lista, forme, foto, vetri, angoli] = [0, 1, 2, 3, 4, 5].map(|i| g.buf(i));
    let (b, l) = (g.block(), g.lid());
    let t = (b >> 6) * 4 + tessere;
    let (dove, da, n) = (lista.at(t), lista.at(t + 1), lista.at(t + 2));
    // Il primo pixel del blocco, e l'ultimo.
    let primo = dove + ((b & 7) << 3) + ((b & 0x38) << 16);
    let ultimo = primo + 0x7_0007;

    // Un bit per voce: chi tocca il blocco, e chi lo riempie tutto. Poi il numero, da 1, dell'ultima che lo copre: di ciò che viene
    // prima non importa. Più di 2³¹ se si mettono via angoli: allora importa, perché torneranno.
    let (toccano, piene, copre) = (g.shared(VOCI / 32), g.shared(VOCI / 32), g.shared(1));
    let i = g.var(l);
    g.repeat(|| {
        let k = i.get();
        g.stop_if(k.ge(n));
        i.set(k + 64);
        let v = lista.at(da + k);
        let p = |k: u32| lista.at(v + k);
        g.next_if(!tocca(primo, ultimo, [p(1), p(2)]));
        // Il blocco tocca uno dei quattro angoli? Tutto più 16, se no un lato a metà del blocco darebbe un numero negativo.
        let angolo = || {
            let d = primo + 0x10_0010 - p(5);
            let e = p(6) + 0x19_0019 - d;
            (d & 0xFFFF).min(e & 0xFFFF).max((d >> 16).min(e >> 16)).lt(p(7) + 16)
        };
        let (segni, bit) = (p(0), g.k(1u32) << k);
        g.when(v.lt(LETTERA), || {
            g.when(v.lt(PITTA), || g.next_if(tocca(ultimo, primo, [p(9), p(10)])));
            g.when((segni & PIENA).ne(0) & tocca(ultimo, primo, [p(1), p(2)]) & !angolo(), || {
                piene.atom(AtomOp::Or, k >> 5, bit);
                g.when((segni & COPRE).ne(0), || {
                    copre.atom(AtomOp::Max, 0, k + 1);
                });
            });
        });
        g.when(v.ge(ALTRO), || {
            let asta = (segni & 255).eq(ASTA);
            g.when(asta, || {
                // Dal centro del blocco: cinque pixel e mezzo fino agli angoli.
                let r = (p(10) + 96).f();
                g.next_if(lontano(p, ((primo & 0xFFFF) + 4) << 4, ((primo >> 16) + 4) << 4).gt(r * r));
            });
            g.when(!asta, || {
                g.next_if(!angolo());
                copre.atom(AtomOp::Max, 0, 1u32 << 31);
            });
        });
        toccano.atom(AtomOp::Or, k >> 5, bit);
    });
    g.barrier();

    let xy = primo + (l & 7) + ((l & 0x38) << 13);
    let (x, y) = (xy & 0xFFFF, xy >> 16);
    g.when(x.lt(larga) & y.lt(alta), || {
        let at = y * passo + x;
        let prima = copre.at(0).i().max(0).u();
        let c = g.var(g.either(prima.eq(0), || schermo.at(at), || pronto(g, lista, foto, lista.at(da + prima - 1), x, y)));
        // Le voci dopo, trentadue alla volta.
        let (w, resta) = (g.var(prima & !31), g.var(toccano.at(prima >> 5) & g.k(!0u32) << prima));
        let qui = xy | G;
        g.repeat(|| {
            let w0 = w.get();
            g.repeat(|| {
                let r = resta.get();
                g.stop_if(r.eq(0));
                let poi = r & (r - 1);
                resta.set(poi);
                let v = lista.at(da + w0 + r.lsb());
                let p = |k: u32| lista.at(v + k);
                // Quanto dista il pixel dal lato sinistro e da quello in alto, dal lato più vicino (al massimo `n`), e che cosa
                // dice la forma lì.
                let forma = || {
                    let d = xy - p(5);
                    let (e, n) = (p(6) - d, p(7));
                    let (dx, dy) = (d & 0xFFFF, d >> 16);
                    let (i, j) = (dx.min(e & 0xFFFF).min(n), dy.min(e >> 16).min(n));
                    (dx, dy, i, j, n, forme.byte(p(8) + j * (n + 1) + i))
                };
                // Quanto è coperto, su 255.
                let cov = g.var(g.either((piene.at(w0 >> 5) & (r ^ poi)).ne(0), || 255u32, || {
                    g.next_if(!tocca(xy, qui, [p(1), p(2)]));
                    g.either(v.lt(LETTERA), || {
                        // Il buco: chi non ce l'ha, ne ha uno dove non c'è nessun pixel.
                        g.when(v.lt(PITTA), || g.next_if(tocca(xy, qui, [p(9), p(10)])));
                        forma().5
                    }, || g.either(v.lt(ALTRO), || forme.byte(p(0) + y * p(4) + x), || {
                        let tipo = p(0) & 255;
                        g.either(tipo.eq(ASTA), || {
                            let (d, e) = (lontano(p, (x << 4) + 8, (y << 4) + 8).u().isqrt(), p(10));
                            (e - d.min(e)).min(16) * 255 >> 4
                        }, || {
                            let (dx, dy, i, j, n, k) = forma();
                            g.next_if(i.ge(n) | j.ge(n));
                            let quale = (dx.ne(i).sel(1u32, 0u32) | dy.ne(j).sel(2u32, 0u32)) * n;
                            let suo = p(9) + (quale + j) * n + i;
                            g.when(tipo.eq(PRENDI), || angoli.put(suo, c.get()));
                            g.when(tipo.eq(RENDI), || c.set(sopra(c.get(), angoli.at(suo), parti(255 - k))));
                            0u32
                        })
                    }))
                }));
                g.next_if(cov.get().eq(0));
                // Il colore con la sua alfa, da dare per `cov` / 255.
                let s = g.var(p(3));
                g.when((v ^ PITTA).lt(PITTA), || {
                    let segni = p(0);
                    let (tipo, sx, sy) = (segni & 255, segni >> 16 & 31, segni >> 24);
                    g.when(tipo.eq(SFUMA), || {
                        let t = ((y - p(11)) * 255).mul_hi(p(10)) >> sx;
                        s.set(velata(mix(s.get(), p(4), t), p(9)));
                    });
                    g.when(tipo.eq(POSA), || s.set(foto.at(p(9) + y * p(10) + x)));
                    // Fra quattro vicini: prima in giù, poi di lato, come il processore.
                    g.when(tipo.eq(STIRA), || {
                        // (i·2 + 1)·n·128 / d − 128, in due passi: intero il prodotto non sta in 32 bit.
                        let dove = |i: U<'a>, n: U<'a>, d: U<'a>, m: U<'a>, s: U<'a>| {
                            let (a, d) = ((i * 4 + 2) * n, d * 2);
                            let q = a.mul_hi(m) >> s;
                            (q << 7) + (((a - q * d) << 7).mul_hi(m) >> s) - 128
                        };
                        let (bw, bh) = (p(10) & 0xFFFF, p(10) >> 16);
                        let (i, tx) = vicini(dove(x - p(13), bw, p(15), p(11), sx), bw.max(2));
                        let (j, ty) = vicini(dove(y - p(14), bh, p(3), p(12), sy), bh.max(2));
                        let (a, giu, lato) = (p(9) + j * bw + i, (j + 1).lt(bh).sel(bw, 0u32), (i + 1).lt(bw).sel(1u32, 0u32));
                        let sotto = |a: U<'a>| verso(foto.at(a), foto.at(a + giu), ty);
                        s.set(verso(sotto(a), sotto(a + lato), tx));
                    });
                    g.when(tipo.eq(FILM), || s.set(film(g, foto, p, x, y)));
                    g.when(tipo.eq(VETRO), || {
                        let (gw, gh, tinta) = (p(10) & 0xFFFF, p(10) >> 16, s.get());
                        let dove = |x: U<'a>| ((x << 8).mul_hi(p(11)) >> sx) - 128;
                        let ((i, tx), (j, ty)) = (vicini(dove(x - p(12)), gw), vicini(dove(y - p(13)), gh));
                        let a = p(9) + j * gw + i;
                        let sotto = |a: U<'a>| verso(verso(vetri.at(a), vetri.at(a + gw), ty), tinta | 0xFF00_0000, parti(tinta >> 24));
                        s.set(verso(sotto(a), sotto(a + 1), tx));
                    });
                    g.when(tipo.ge(POSA), || {
                        s.set(velata(s.get(), cov.get()));
                        cov.set(p(4));
                    });
                });
                let s = s.get();
                c.set(sopra(c.get(), s, parti(su255((s >> 24) * cov.get()))));
            });
            let dopo = w0 + 32;
            g.stop_if(dopo.ge(n));
            w.set(dopo);
            resta.set(toccano.at(dopo >> 5));
        });
        schermo.put(at, c.get());
    });
}

/// Le celle di un vetro, un filo l'una, dai pixel che ha sotto (`Griglia::di`). Memorie: 0 lo schermo, 1 i vetri.
fn celle<'a>(g: &'a Writer) {
    let [larga, alta, passo, x, y, f, w, h, a] = g.params();
    let (schermo, vetri, t) = (g.buf(0), g.buf(1), g.gid());
    g.when(t.lt(w * h), || {
        let (x, y, lato) = (x + t % w * f, y + t / w * f, (f + 1) >> 1);
        let (rb, v, n) = (g.var(0u32), g.var(0u32), lato * lato);
        g.each(n, |k| {
            // Fuori dallo schermo vale il bordo.
            let su = |x: U<'a>, k: U<'a>, n: U<'a>| (x + k * 2).i().clamp(0, n.i() - 1).u();
            let p = schermo.at(su(y, k / lato, alta) * passo + su(x, k % lato, larga));
            rb.set(rb.get() + (p & 0xFF_00FF));
            v.set(v.get() + (p >> 8 & 255));
        });
        let rb = rb.get();
        vetri.put(a + t, (rb >> 16) / n << 16 | (v.get() / n) << 8 | (rb & 0xFFFF) / n | 0xFF00_0000);
    });
}

/// Una passata di sfocatura 3×3 dalle celle in `da` a quelle in `a`. Memoria 0: i vetri.
fn sfoca<'a>(g: &'a Writer) {
    let [w, h, da, a] = g.params();
    let (vetri, t) = (g.buf(0), g.gid());
    g.when(t.lt(w * h), || {
        let vicine = |v: U<'a>, n: U<'a>| [v.max(1) - 1, v, (v + 1).min(n - 1)].map(|v| v.bits::<u32>());
        let (mut rb, mut v) = (g.k(0u32), g.k(0u32));
        for y in vicine(t / w, h) {
            for x in vicine(t % w, w) {
                let p = vetri.at(da + y * w + x);
                (rb, v) = (rb + (p & 0xFF_00FF), v + (p >> 8 & 255));
            }
        }
        vetri.put(a + t, (rb >> 16) / 9 << 16 | (v / 9) << 8 | (rb & 0xFFFF) / 9 | 0xFF00_0000);
    });
}
