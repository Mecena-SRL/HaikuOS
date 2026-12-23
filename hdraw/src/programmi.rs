//! I programmi con cui una scheda video dipinge l'elenco ([`crate::Scheda`]): le stesse formule di `tela.rs`, gli stessi bit.
use crate::geom::Rect;
use haiku_gpu::typed::{Shader, Writer, V};
use haiku_gpu::AtomOp;

type U<'a> = V<'a, u32>;

/// Voci di una tessera in un lancio, al massimo.
pub(crate) const VOCI: u32 = 2048;
/// La voce è una lettera (quattro parole) e non un comando (sedici).
pub(crate) const LETTERA: u32 = 1 << 31;

// Che cosa fa un comando: i quattro bit bassi della sua prima parola…
pub(crate) const TINTA: u32 = 0;
pub(crate) const SFUMA: u32 = 1;
pub(crate) const PRENDI: u32 = 2;
pub(crate) const RENDI: u32 = 3;
pub(crate) const ASTA: u32 = 4;
pub(crate) const POSA: u32 = 5;
pub(crate) const STIRA: u32 = 6;
pub(crate) const VETRO: u32 = 7;
// …e altri segni in quelli dopo. Dal bit 8 e dal 13, di quanto si sposta dopo un `inverso`, in largo e in alto; dal 24 l'opacità.
/// Lontano dagli angoli copre del tutto ciò che c'è sotto.
pub(crate) const COPRE: u32 = 1 << 4;
/// Dentro il cuore non dipinge; gli altri lì, e fra un angolo e l'altro, coprono dappertutto lo stesso.
pub(crate) const BUCO: u32 = 1 << 5;

/// Il fondo di una tessera è già sullo schermo.
pub(crate) const SOTTO: u32 = 0xF_FFFF;

/// Un punto in una parola: x nei 16 bit bassi, y negli altri. Il bit in cima di ognuna resta libero: con questi due accesi si
/// confrontano x e y insieme, e nessuna presta all'altra.
const G: u32 = 0x8000_8000;
/// Oltre questa misura uno schermo non sta in 15 bit.
pub(crate) const MISURA: i32 = 1 << 14;

/// Un rettangolo dentro lo schermo: il primo punto, e l'ultimo coi due bit già accesi. Vuoto, non ci sta nessun punto.
pub(crate) fn lati(r: Rect) -> [u32; 2] {
    if r.is_empty() {
        return [0x7FFF_7FFF, G];
    }
    [r.x as u32 | (r.y as u32) << 16, (r.r() - 1) as u32 | ((r.b() - 1) as u32) << 16 | G]
}

/// `q` sta nel rettangolo di lati `r`, che è il ritaglio di un comando, e lontano dagli angoli secondo il suo `cuore`?
pub(crate) fn liscio(q: Rect, r: &[u32], cuore: &[u32]) -> bool {
    let [da, a] = lati(q);
    let dentro = |r: &[u32]| ((da | G) - r[0]) & (r[1] - (a & !G)) & G;
    dentro(r) == G && dentro(cuore) != 0
}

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
/// Quali misure dei punti da `da` ad `a` stanno fra i lati `r` di un rettangolo: un bit per x e uno per y, tutti e due se ci stanno
/// tutti.
fn fra<'a>(da: U<'a>, a: U<'a>, r: [U<'a>; 2]) -> U<'a> {
    ((da | G) - r[0]) & (r[1] - a) & G
}

/// `Asta`: quanto dista dal segmento di parole `p`, al quadrato, il punto (`x`, `y`) in sedicesimi di pixel.
fn lontano<'a>(p: impl Fn(u32) -> U<'a>, x: U<'a>, y: U<'a>) -> V<'a, f32> {
    let [dx, dy, inv] = [8, 9, 10].map(|k| p(k).bits::<f32>());
    let [px, py] = [x - p(6), y - p(7)].map(|v| v.i().f());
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
/// che toccano il blocco, poi ogni filo le passa in ordine sul suo pixel. Dove c'è solo il fondo non passa niente.
///
/// Memorie: 0 lo schermo, 1 l'elenco, 2 le forme (a byte), 3 le immagini, 4 i vetri, 5 gli angoli messi via.
fn dipingi<'a>(g: &'a Writer) {
    let [larga, fine, tessere, lettere] = g.params();
    let [schermo, lista, forme, foto, vetri, angoli] = [0, 1, 2, 3, 4, 5].map(|i| g.buf(i));
    let (blocco, l) = (g.block(), g.lid());
    let t = (blocco >> 6) * 4 + tessere;
    let (dove, da, n) = (lista.at(t), lista.at(t + 1), lista.at(t + 2));
    let (n, passo) = (n & 0xFFF, n >> 12);
    let b = dove + ((blocco & 7) << 3 | (blocco & 56) << 16);
    let b7 = b + 0x7_0007;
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
        let vede = [p(1), p(2)];
        g.next_if(fra(b7, b, vede).ne(G));
        g.when(!lettera, || {
            let segni = p(0);
            let tipo = segni & 15;
            g.when(tipo.eq(ASTA), || {
                // Dal centro del blocco: cinque pixel e mezzo fino agli angoli.
                let r = (p(11) + 96).f();
                g.next_if(lontano(p, ((b & 0xFFFF) + 4) << 4, ((b >> 16) + 4) << 4).gt(r * r));
            });
            g.when(tipo.eq(PRENDI) | tipo.eq(RENDI), || messi.put(0, 1u32));
            g.when((segni & (COPRE | BUCO)).ne(0), || {
                let cuore = fra(b, b7, [p(4), p(5)]);
                g.when((segni & BUCO).ne(0), || g.next_if(cuore.eq(G)));
                g.when((segni & COPRE).ne(0) & cuore.ne(0) & fra(b, b7, vede).eq(G), || {
                    copre.atom(AtomOp::Max, 0, k);
                });
            });
        });
        toccano.atom(AtomOp::Or, k >> 5, g.k(1u32) << (k & 31));
    });
    g.barrier();

    let q = b + ((l & 7) | (l & 56) << 13);
    g.when(((fine - q) & G).eq(G), || {
        let (x, y) = (q & 0xFFFF, q >> 16);
        let at = y * larga + x;
        let a = lista.at(t + 3);
        let c = g.var(g.either(passo.eq(SOTTO), || schermo.at(at), || {
            g.either(passo.eq(0), || a, || foto.at(a + y * passo + x))
        }));
        g.when(n.ne(0), || {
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
                    g.next_if(fra(q, q, [p(1), p(2)]).ne(G));
                    // Il colore con la sua alfa, da dare per `cov` / 255.
                    let (s, cov) = (g.var(p(3)), g.var(255u32));
                    g.when(lettera, || {
                        let w = s.get();
                        s.set(lista.at((w & 0xFFFF) << 4 | 3));
                        cov.set(forme.byte(p(0) + y * (w >> 16) + x));
                    });
                    g.when(!lettera, || {
                        let segni = p(0);
                        let tipo = segni & 15;
                        // Tutti tranne tre hanno una forma, che conta solo vicino agli angoli.
                        g.when(tipo.lt(PRENDI) | tipo.ge(POSA), || {
                            let cuore = fra(q, q, [p(4), p(5)]);
                            let buco = (segni & BUCO).ne(0);
                            g.next_if(buco & cuore.eq(G));
                            g.when(buco | cuore.eq(0), || {
                                let (dx, dy, n) = (x - p(6), y - p(7), p(11));
                                let (i, j) = (dx.min(p(8) - 1 - dx).min(n), dy.min(p(9) - 1 - dy).min(n));
                                cov.set(forme.byte(p(10) + j * (n + 1) + i));
                            });
                        });
                        g.when(tipo.ne(TINTA), || {
                            let (sx, sy, op) = (segni >> 8 & 31, segni >> 13 & 31, segni >> 24);
                            g.when(tipo.eq(ASTA), || {
                                let (d, e) = (lontano(p, (x << 4) + 8, (y << 4) + 8).u().isqrt(), p(11));
                                cov.set((e - d.min(e)).min(16) * 255 >> 4);
                            });
                            g.when(tipo.eq(PRENDI) | tipo.eq(RENDI), || {
                                // Un comando per angolo: dove stanno il pixel messo via e la sua copertura si ricava da x e y.
                                let (di, suo) = (x * p(7), p(6));
                                let suo = suo + di + y * p(8);
                                g.when(tipo.eq(PRENDI), || angoli.put(suo, c.get()));
                                g.when(tipo.eq(RENDI), || {
                                    let k = forme.byte(p(9) + di + y * p(10));
                                    c.set(verso(c.get(), angoli.at(suo), parti(255 - k)));
                                });
                                g.next_if(g.k(true));
                            });
                            g.when(tipo.eq(SFUMA), || {
                                let t = ((y - p(7)) * 255).mul_hi(p(13)) >> sx;
                                s.set(velata(mix(s.get(), p(12), t), op));
                            });
                            g.when(tipo.ge(POSA), || {
                                g.when(tipo.eq(POSA), || s.set(foto.at(p(12) + y * p(13) + x)));
                                // Fra quattro vicini: prima in giù, poi di lato, come il processore.
                                g.when(tipo.eq(STIRA), || {
                                    // (i·2 + 1)·n·128 / d − 128, in due passi: intero il prodotto non sta in 32 bit.
                                    let dove = |i: U<'a>, n: U<'a>, d: U<'a>, m: U<'a>, s: U<'a>| {
                                        let (a, d) = ((i * 4 + 2) * n, d * 2);
                                        let q = a.mul_hi(m) >> s;
                                        (q << 7) + (((a - q * d) << 7).mul_hi(m) >> s) - 128
                                    };
                                    let (bw, bh) = (p(13) & 0xFFFF, p(13) >> 16);
                                    let (i, tx) = vicini(dove(x - p(6), bw, p(8), p(14), sx), bw.max(2));
                                    let (j, ty) = vicini(dove(y - p(7), bh, p(9), p(15), sy), bh.max(2));
                                    let (a, giu, lato) = (p(12) + j * bw + i, (j + 1).lt(bh).sel(bw, 0u32), (i + 1).lt(bw).sel(1u32, 0u32));
                                    let sotto = |a: U<'a>| verso(foto.at(a), foto.at(a + giu), ty);
                                    s.set(verso(sotto(a), sotto(a + lato), tx));
                                });
                                g.when(tipo.eq(VETRO), || {
                                    let (gw, gh, tinta, da) = (p(13) & 0xFFFF, p(13) >> 16, s.get(), q + 0x80_0080 - p(15));
                                    let dove = |x: U<'a>| ((x << 8).mul_hi(p(14)) >> sx) - 128;
                                    let ((i, tx), (j, ty)) = (vicini(dove(da & 0xFFFF), gw), vicini(dove(da >> 16), gh));
                                    let a = p(12) + j * gw + i;
                                    let sotto = |a: U<'a>| verso(verso(vetri.at(a), vetri.at(a + gw), ty), tinta | 0xFF00_0000, parti(tinta >> 24));
                                    s.set(verso(sotto(a), sotto(a + 1), tx));
                                });
                                s.set(velata(s.get(), cov.get()));
                                cov.set(op);
                            });
                        });
                    });
                    let s = s.get();
                    let (t, s) = (parti(su255((s >> 24) * cov.get())), s | 0xFF00_0000);
                    c.set(g.either(t.eq(256), || s, || verso(c.get(), s, t)));
                });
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
