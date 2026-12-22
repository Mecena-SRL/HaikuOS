//! I programmi con cui una scheda video dipinge l'elenco ([`crate::Scheda`]): le stesse formule di `tela.rs`, gli stessi bit.
use haiku_gpu::typed::{Shader, Writer, V};
use haiku_gpu::AtomOp;

type U<'a> = V<'a, u32>;

/// Voci di una tessera in un lancio, al massimo.
pub(crate) const VOCI: u32 = 2048;
/// La voce è una lettera (quattro parole) e non un comando (sedici).
pub(crate) const LETTERA: u32 = 1 << 31;

// Che cosa fa un comando: il byte basso della sua prima parola…
pub(crate) const TINTA: u32 = 0;
pub(crate) const SFUMA: u32 = 1;
pub(crate) const POSA: u32 = 2;
pub(crate) const STIRA: u32 = 3;
pub(crate) const VETRO: u32 = 4;
pub(crate) const PRENDI: u32 = 5;
pub(crate) const RENDI: u32 = 6;
pub(crate) const ASTA: u32 = 7;
// …e altri segni nel secondo. Nei due sopra, di quanto si sposta dopo un `inverso`, in largo e in alto.
/// Lontano dagli angoli copre del tutto ciò che c'è sotto.
pub(crate) const COPRE: u32 = 1 << 8;
/// Nel rettangolo delle parole 11 e 12 non dipinge.
pub(crate) const BUCO: u32 = 1 << 9;

/// Due numeri con cui `v / d` diventa `(v · m >> 32) >> s`, per `v` sotto 2²⁷ e `d` da 2 in su (Granlund e Montgomery).
pub(crate) fn inverso(d: u32) -> (u32, u32) {
    let s = (32 - (d - 1).leading_zeros()).saturating_sub(5);
    (((1u64 << (32 + s)) / d as u64 + 1) as u32, s)
}

fn parti(a: U) -> U {
    a + (a >> 7)
}
fn su255(v: U) -> U {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}
fn verso<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    let u = 256 - t;
    let rb = ((a & 0xFF_00FF) * u + (b & 0xFF_00FF) * t + 0x80_0080) >> 8 & 0xFF_00FF;
    let ag = ((a >> 8 & 0xFF_00FF) * u + (b >> 8 & 0xFF_00FF) * t + 0x80_0080) & 0xFF00_FF00;
    rb | ag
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
/// `v` sta fra i due numeri di `t`: il primo nei 16 bit bassi, l'altro escluso?
fn fra<'a>(v: U<'a>, t: U<'a>) -> V<'a, bool> {
    let da = t & 0xFFFF;
    (v - da).lt((t >> 16) - da)
}
/// Non ci sta nessuno degli otto pixel da `b`?
fn fuori<'a>(b: U<'a>, t: U<'a>) -> V<'a, bool> {
    (b + 8).le(t & 0xFFFF) | b.ge(t >> 16)
}
/// Ci stanno tutti gli otto pixel da `b`?
fn intero<'a>(b: U<'a>, t: U<'a>) -> V<'a, bool> {
    b.ge(t & 0xFFFF) & (b + 8).le(t >> 16)
}

/// `Asta`: quanto dista dal segmento di parole `p`, al quadrato, il punto (`x`, `y`) in sedicesimi di pixel.
fn lontano<'a>(p: impl Fn(u32) -> U<'a>, x: U<'a>, y: U<'a>) -> V<'a, f32> {
    let [dx, dy, inv] = [7, 8, 9].map(|k| p(k).bits::<f32>());
    let [px, py] = [x - p(5), y - p(6)].map(|v| v.i().f());
    let t = ((px * dx + py * dy) * inv).clamp(0.0, 1.0);
    let (qx, qy) = (px - dx * t, py - dy * t);
    qx * qx + qy * qy
}

/// I programmi, nell'ordine di [`DIPINGE`], [`CELLE`] e [`SFOCA`].
pub(crate) fn programmi() -> [Shader; 3] {
    let tutti: [fn(&Writer); 3] = [dipingi, celle, sfoca];
    tutti.map(|f| Shader::write(64, f))
}
pub(crate) const DIPINGE: usize = 0;
pub(crate) const CELLE: usize = 1;
pub(crate) const SFOCA: usize = 2;

/// Dipinge tessere di 64×64 pixel, 4096 fili l'una; un blocco di fili ne fa 8×8. Prima i fili si dividono le voci e segnano quelle
/// che toccano il blocco, poi ogni filo le passa in ordine sul suo pixel.
///
/// Memorie: 0 lo schermo, 1 l'elenco, 2 le forme (a byte), 3 le immagini, 4 i vetri, 5 gli angoli messi via.
fn dipingi<'a>(g: &'a Writer) {
    let [larga, alta, passo, tessere, lettere] = g.params();
    let [schermo, lista, forme, foto, vetri, angoli] = [0, 1, 2, 3, 4, 5].map(|i| g.buf(i));
    let (b, l) = (g.block(), g.lid());
    let t = (b >> 6) * 4 + tessere;
    let (dove, da, n) = (lista.at(t), lista.at(t + 1), lista.at(t + 2));
    let (bx, by) = ((dove & 0xFFFF) + ((b & 7) << 3), (dove >> 16) + ((b >> 3 & 7) << 3));
    // Se la voce è una lettera, e da che parola dell'elenco comincia. Lettere e comandi hanno nelle parole 1 e 2 dove si vedono.
    let voce = |i: U<'a>| {
        let v = lista.at(da + i);
        let lettera = v.ge(LETTERA);
        (lettera, lettera.sel((v << 2) + lettere, v << 4))
    };

    // Un bit per voce, l'ultima che copre tutto il blocco (di ciò che viene prima non importa), e se si mettono via angoli
    // (allora importa: torneranno).
    let (toccano, copre, messi) = (g.shared(VOCI / 32), g.shared(1), g.shared(1));
    let i = g.var(l);
    g.repeat(|| {
        let k = i.get();
        g.stop_if(k.ge(n));
        i.set(k + 64);
        let (lettera, v) = voce(k);
        let p = |k: u32| lista.at(v + k);
        let (cx, cy) = (p(1), p(2));
        g.next_if(fuori(bx, cx) | fuori(by, cy));
        g.when(!lettera, || {
            let (segni, n) = (p(0), p(10).i());
            let tipo = segni & 255;
            g.when(tipo.eq(ASTA), || {
                // Dal centro del blocco: cinque pixel e mezzo fino agli angoli.
                let r = (p(10) + 96).f();
                g.next_if(lontano(p, (bx + 4) << 4, (by + 4) << 4).gt(r * r));
            });
            // Il blocco tocca uno dei lati, dove la forma non è dritta?
            let lato = |b: U<'a>, da: U<'a>, lungo: U<'a>| {
                let i = (b - da).i();
                i.lt(n) | (i + 8).gt(lungo.i() - n)
            };
            let angolo = lato(bx, p(5), p(7)) & lato(by, p(6), p(8));
            g.next_if((segni & BUCO).ne(0) & intero(bx, p(11)) & intero(by, p(12)));
            g.when(tipo.eq(PRENDI) | tipo.eq(RENDI), || {
                g.next_if(!angolo);
                messi.put(0, 1u32);
            });
            g.when((segni & COPRE).ne(0) & intero(bx, cx) & intero(by, cy) & !angolo, || {
                copre.atom(AtomOp::Max, 0, k);
            });
        });
        toccano.atom(AtomOp::Or, k >> 5, g.k(1u32) << (k & 31));
    });
    g.barrier();

    let (x, y) = (bx + (l & 7), by + (l >> 3));
    g.when(x.lt(larga) & y.lt(alta), || {
        let at = y * passo + x;
        let c = g.var(schermo.at(at));
        let prima = messi.at(0).eq(0).sel(copre.at(0), 0u32);
        let (parola, buoni) = (g.var(prima >> 5), g.var(g.k(!0u32) << (prima & 31)));
        g.repeat(|| {
            let w = parola.get();
            g.stop_if((w << 5).ge(n));
            parola.set(w + 1);
            let resta = g.var(toccano.at(w) & buoni.get());
            buoni.set(!0u32);
            g.repeat(|| {
                let r = resta.get();
                g.stop_if(r.eq(0));
                resta.set(r & (r - 1));
                let (lettera, v) = voce((w << 5) + r.lsb());
                let p = |k: u32| lista.at(v + k);
                g.next_if(!(fra(x, p(1)) & fra(y, p(2))));
                // Il colore con la sua alfa, da dare per `cov` / 255.
                let (s, cov) = (g.var(p(3)), g.var(0u32));
                g.when(lettera, || {
                    let w = s.get();
                    s.set(lista.at((w & 0xFFFF) << 4 | 3));
                    cov.set(forme.byte(p(0) + y * (w >> 16) + x));
                });
                g.when(!lettera, || {
                    let segni = p(0);
                    let tipo = segni & 255;
                    g.when(tipo.eq(ASTA), || {
                        let (d, e) = (lontano(p, (x << 4) + 8, (y << 4) + 8).u().isqrt(), p(10));
                        cov.set((e - d.min(e)).min(16) * 255 >> 4);
                    });
                    g.when(tipo.ne(ASTA), || {
                        let (dx, dy, lw, lh, n) = (x - p(5), y - p(6), p(7), p(8), p(10));
                        let (i, j) = (dx.min(lw - 1 - dx).min(n), dy.min(lh - 1 - dy).min(n));
                        let k = forme.byte(p(9) + j * (n + 1) + i);
                        cov.set(k);
                        g.when(tipo.ge(PRENDI), || {
                            g.next_if(i.ge(n) | j.ge(n));
                            let quale = (dx.ne(i).sel(1u32, 0u32) | dy.ne(j).sel(2u32, 0u32)) * n;
                            let suo = p(11) + (quale + j) * n + i;
                            g.when(tipo.eq(PRENDI), || angoli.put(suo, c.get()));
                            g.when(tipo.eq(RENDI), || c.set(verso(c.get(), angoli.at(suo), parti(255 - k))));
                            g.next_if(g.k(true));
                        });
                        g.next_if((segni & BUCO).ne(0) & fra(x, p(11)) & fra(y, p(12)));
                        let (sx, sy) = (segni >> 16 & 31, segni >> 24);
                        g.when(tipo.eq(SFUMA), || {
                            let t = (dy * 255).mul_hi(p(12)) >> sx;
                            s.set(velata(mix(s.get(), p(4), t), p(11)));
                        });
                        g.when(tipo.eq(POSA), || s.set(foto.at(p(11) + y * p(12) + x)));
                        // Fra quattro vicini: prima in giù, poi di lato, come il processore.
                        g.when(tipo.eq(STIRA), || {
                            // (i·2 + 1)·n·128 / d − 128, in due passi: intero il prodotto non sta in 32 bit.
                            let dove = |i: U<'a>, n: U<'a>, d: U<'a>, m: U<'a>, s: U<'a>| {
                                let (a, d) = ((i * 4 + 2) * n, d * 2);
                                let q = a.mul_hi(m) >> s;
                                (q << 7) + (((a - q * d) << 7).mul_hi(m) >> s) - 128
                            };
                            let (bw, bh) = (p(12) & 0xFFFF, p(12) >> 16);
                            let (i, tx) = vicini(dove(dx, bw, lw, p(13), sx), bw.max(2));
                            let (j, ty) = vicini(dove(dy, bh, lh, p(14), sy), bh.max(2));
                            let (a, giu, lato) = (p(11) + j * bw + i, (j + 1).lt(bh).sel(bw, 0u32), (i + 1).lt(bw).sel(1u32, 0u32));
                            let sotto = |a: U<'a>| verso(foto.at(a), foto.at(a + giu), ty);
                            s.set(verso(sotto(a), sotto(a + lato), tx));
                        });
                        g.when(tipo.eq(VETRO), || {
                            let (gw, gh, tinta) = (p(12) & 0xFFFF, p(12) >> 16, s.get());
                            let dove = |x: U<'a>| ((x << 8).mul_hi(p(13)) >> sx) - 128;
                            let ((i, tx), (j, ty)) = (vicini(dove(x - p(14)), gw), vicini(dove(y - p(15)), gh));
                            let a = p(11) + j * gw + i;
                            let sotto = |a: U<'a>| verso(verso(vetri.at(a), vetri.at(a + gw), ty), tinta | 0xFF00_0000, parti(tinta >> 24));
                            s.set(verso(sotto(a), sotto(a + 1), tx));
                        });
                        g.when(tipo.ge(POSA), || {
                            s.set(velata(s.get(), k));
                            cov.set(p(4));
                        });
                    });
                });
                let s = s.get();
                c.set(verso(c.get(), s | 0xFF00_0000, parti(su255((s >> 24) * cov.get()))));
            });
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
