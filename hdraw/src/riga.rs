//! I conti delle righe di pixel, tutti con una formula sola: `(d·(256 − a) + s·a + 128) / 256`, con `a` da 0 a 256
//! ([`parti`]), così il niente e il tutto non sono casi a parte. Coi vettori (SSE2, NEON) si fanno quattro pixel per giro, senza
//! uno: gli stessi bit.
use crate::geom::{over, parti, su255, verso, Color};
use alloc::vec::Vec;
use hvideo::V;

/// Il processore ha i vettori. Se no `V` sono otto numeri qualunque, e conviene un pixel per volta.
const VETTORI: bool = cfg!(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon")));

/// La riga a gruppi di quattro, e quel che avanza.
fn gruppi(riga: &mut [u32]) -> (&mut [[u32; 4]], &mut [u32]) {
    let n = if VETTORI { riga.len() & !3 } else { 0 };
    let (a, b) = riga.split_at_mut(n);
    (a.as_chunks_mut().0, b)
}

/// `c` in due pixel.
#[inline(always)]
fn due(c: Color) -> V {
    let [b, g, r, a] = c.to_le_bytes().map(|v| v as i16);
    V::load(&[b, g, r, a, b, g, r, a])
}

/// [`verso`] per due pixel, ogni numero con le sue parti.
#[inline(always)]
fn verso2(d: V, s: V, a: V) -> V {
    d.shl::<8>().add(s.sub(d).mul(a)).add(V::all(128)).shru::<8>()
}

/// Le parti di otto alfa moltiplicate per `k` / 255.
#[inline(always)]
fn parti8(a: V, k: V) -> V {
    let t = a.mul(k).add(V::all(128));
    let a = t.add(t.shru::<8>()).shru::<8>();
    a.add(a.shru::<7>())
}

/// Quattro pixel, due per parte.
#[inline(always)]
fn coppie(p: &[u32; 4]) -> [V; 2] {
    // SAFETY: sono sedici byte.
    unsafe { V::load16(p.as_ptr().cast()) }
}

/// Quattro pixel di `p`, due per volta: `f` riceve i pixel e quale coppia è.
#[inline(always)]
fn a_coppie(p: &mut [u32; 4], mut f: impl FnMut(V, usize) -> V) {
    let [a, b] = coppie(p);
    // SAFETY: sono sedici byte.
    unsafe { V::store16([f(a, 0), f(b, 1)], p.as_mut_ptr().cast()) }
}

/// Tutta la riga `c`. Coi vettori scritti a mano: il kernel si compila per lo spazio, e lì il compilatore non ne mette.
pub(crate) fn riempi(riga: &mut [u32], c: Color) {
    let (sedici, resto) = riga.as_chunks_mut::<16>();
    let v = [due(c); 2];
    for p in sedici {
        // SAFETY: sono sedici byte.
        p.as_chunks_mut::<4>().0.iter_mut().for_each(|p| unsafe { V::store16(v, p.as_mut_ptr().cast()) });
    }
    resto.fill(c);
}

/// `c`, con la sua alfa, su tutta la riga.
pub(crate) fn stendi(riga: &mut [u32], c: Color) {
    let (a, c) = (parti(c >> 24), c | 0xFF00_0000);
    match a {
        0 => return,
        256 => return riempi(riga, c),
        _ => {}
    }
    let (quattro, resto) = gruppi(riga);
    let (u, s) = (V::all(256 - a as i16), due(c).mul(V::all(a as i16)).add(V::all(128)));
    quattro.iter_mut().for_each(|p| a_coppie(p, |d, _| d.mul(u).add(s).shru::<8>()));
    resto.iter_mut().for_each(|p| *p = verso(*p, c, a));
}

/// Le parti di quattro pixel coperti così da un colore di alfa `alfa`.
#[inline(always)]
fn alfe(k: &[u8; 4], alfa: V) -> [V; 2] {
    // SAFETY: quattro numeri.
    let a = parti8(unsafe { V::load4(k.as_ptr()) }, alfa);
    let a = a.zip(a).0;
    a.zip(a).into()
}

/// `c`, con la sua alfa, su ogni pixel per quanto dice `copre`.
pub(crate) fn tingi(riga: &mut [u32], c: Color, copre: &[u8]) {
    let (quattro, resto) = gruppi(riga);
    let (k4, k1) = copre.split_at(4 * quattro.len());
    let (alfa, s) = (V::all((c >> 24) as i16), due(c | 0xFF00_0000));
    for (p, k) in quattro.iter_mut().zip(k4.as_chunks::<4>().0) {
        match u32::from_ne_bytes(*k) {
            0 => {}
            u32::MAX if c >> 24 == 255 => *p = [c; 4],
            _ => {
                let a = alfe(k, alfa);
                a_coppie(p, |d, i| verso2(d, s, a[i]));
            }
        }
    }
    resto.iter_mut().zip(k1).for_each(|(p, &k)| *p = over(*p, c, k as u32));
}

/// Lo stesso su più righe coperte tutte allo stesso modo (i fianchi di un'ombra): dei primi 64 pixel si fa una volta sola quel che
/// non dipende da ciò che c'è sotto.
pub(crate) fn tingi_tutte<'a>(righe: impl Iterator<Item = &'a mut [u32]>, c: Color, copre: &[u8]) {
    let mut pronti = [[[V::all(0); 2]; 2]; 16];
    let n = if VETTORI { (copre.len() / 4).min(16) } else { 0 };
    let (alfa, s) = (V::all((c >> 24) as i16), due(c | 0xFF00_0000));
    for (p, k) in pronti.iter_mut().zip(&copre.as_chunks::<4>().0[..n]) {
        let a = alfe(k, alfa);
        *p = [a.map(|a| V::all(256).sub(a)), a.map(|a| s.mul(a).add(V::all(128)))];
    }
    for riga in righe {
        let (quattro, resto) = riga.split_at_mut(4 * n);
        for (p, [u, s]) in quattro.as_chunks_mut().0.iter_mut().zip(&pronti) {
            a_coppie(p, |d, i| d.mul(u[i]).add(s[i]).shru::<8>());
        }
        tingi(resto, c, &copre[4 * n..]);
    }
}

/// I pixel di `s`, ognuno con la sua alfa per `k` / 255.
pub(crate) fn posa(riga: &mut [u32], s: &[u32], k: u32) {
    let (quattro, resto) = gruppi(riga);
    let (s4, s1) = s.split_at(4 * quattro.len());
    let (alfa, pieno) = (V::all(k as i16), due(0xFF00_0000));
    for (p, s) in quattro.iter_mut().zip(s4.as_chunks::<4>().0) {
        match s.iter().fold((0, u32::MAX), |(o, e), s| (o | s >> 24, e & s >> 24)) {
            (0, _) => {}
            (_, 255) if k == 255 => *p = *s,
            _ => {
                let s = coppie(s);
                a_coppie(p, |d, i| verso2(d, s[i].or(pieno), parti8(s[i].alphas(), alfa)))
            }
        }
    }
    resto.iter_mut().zip(s1).for_each(|(p, &s)| *p = over(*p, s, k));
}

/// La riga verso i pixel opachi di `s`, di `a` parti.
pub(crate) fn fondi(riga: &mut [u32], s: &[u32], a: u32) {
    match a {
        0 => return,
        256 => return riga.copy_from_slice(s),
        _ => {}
    }
    let (quattro, resto) = gruppi(riga);
    let (s4, s1) = s.split_at(4 * quattro.len());
    let t = V::all(a as i16);
    for (p, s) in quattro.iter_mut().zip(s4.as_chunks::<4>().0) {
        let s = coppie(s);
        a_coppie(p, |d, i| verso2(d, s[i], t));
    }
    resto.iter_mut().zip(s1).for_each(|(p, &s)| *p = verso(*p, s, a));
}

/// Somma i pixel di `s` a quelli di `o`, che hanno sedici bit per numero e sono un multiplo di quattro.
pub(crate) fn somma(o: &mut [u64], s: &[u32]) {
    let somma4 = |o: &mut [u64; 4], p: &[u32; 4]| {
        // SAFETY: quattro pixel da otto byte.
        let o: &mut [[i16; 8]; 2] = unsafe { &mut *o.as_mut_ptr().cast() };
        o.iter_mut().zip(coppie(p)).for_each(|(o, p)| V::load(o).add(p).save(o));
    };
    let ((quattro, resto), o) = (s.as_chunks(), o.as_chunks_mut().0);
    quattro.iter().zip(&mut *o).for_each(|(p, o)| somma4(o, p));
    if !resto.is_empty() {
        let mut p = [0; 4];
        p[..resto.len()].copy_from_slice(resto);
        somma4(&mut o[quattro.len()], &p);
    }
}

/// L'alfa dei pixel di `s` per quanto dice `copre`.
pub(crate) fn vela(s: &mut [u32], copre: &[u8]) {
    s.iter_mut().zip(copre).for_each(|(p, &k)| *p = *p & 0xFF_FFFF | su255((*p >> 24) * k as u32) << 24);
}

/// I due vicini del punto `f` (in 256esimi di pixel dal centro del primo) in una fila di `n`, almeno due: il primo, e quante parti
/// dell'altro.
pub(crate) fn vicini(f: i32, n: i32) -> (usize, u32) {
    let i = (f >> 8).clamp(0, n - 2);
    (i as usize, (f - i * 256).clamp(0, 256) as u32)
}

/// Da dove si prende ogni pixel di una riga stirata: i due [`vicini`] in una fila di `n`.
pub(crate) struct Passi {
    n: usize,
    da: Vec<u32>,
    t: Vec<[i16; 4]>,
}

impl Passi {
    pub fn di(n: i32, f: impl Iterator<Item = i32>) -> Passi {
        let (da, t) = f.map(|f| vicini(f, n)).map(|(i, t)| (i as u32, [t as i16; 4])).unzip();
        Passi { n: n as usize, da, t }
    }

    /// I pixel della fila che servono.
    pub fn tratto(&self) -> core::ops::Range<usize> {
        self.da.first().map_or(0..0, |a| *a as usize..self.da[self.da.len() - 1] as usize + 2)
    }

    /// I pixel dal numero `i` in poi, fra le file `s` e `t`, a `ty` parti dalla prima.
    pub fn tira(&self, o: &mut [u32], i: usize, s: &[u32], t: &[u32], ty: u32) {
        let (da, tx) = (&self.da[i..][..o.len()], &self.t[i..][..o.len()]);
        assert!(s.len() >= self.n && t.len() >= self.n);
        let (quattro, resto) = gruppi(o);
        let ((d4, d1), (t4, t1)) = (da.split_at(4 * quattro.len()), tx.split_at(4 * quattro.len()));
        let v = V::all(ty as i16);
        for ((p, d), tx) in quattro.iter_mut().zip(d4.as_chunks::<4>().0).zip(t4.as_chunks::<4>().0) {
            // SAFETY: ogni `d` è al più `n - 2`, e `tx` ha sedici numeri.
            let sotto = |k: usize| unsafe { verso2(V::load8(s.as_ptr().add(d[k] as usize).cast()), V::load8(t.as_ptr().add(d[k] as usize).cast()), v) };
            a_coppie(p, |_, k| {
                let (a, b) = sotto(2 * k).halves(sotto(2 * k + 1));
                verso2(a, b, V::load(unsafe { &*tx.as_ptr().add(2 * k).cast() }))
            });
        }
        for ((p, &i), tx) in resto.iter_mut().zip(d1).zip(t1) {
            let sotto = |i: usize| verso(s[i], t[i], ty);
            *p = verso(sotto(i as usize), sotto(i as usize + 1), tx[0] as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::mix;

    /// Righe a caso di ogni lunghezza: a gruppi o un pixel per volta, gli stessi numeri.
    #[test]
    fn i_vettori_danno_gli_stessi_bit() {
        let mut h = 1u64;
        let mut caso = || {
            h = crate::geom::trita(h, &[7]);
            (h >> 32) as u32
        };
        for giro in 0..20_000 {
            let n = (caso() % if giro % 8 == 0 { 90 } else { 41 }) as usize;
            let mut fila = |opachi: bool| -> Vec<u32> { (0..n).map(|_| caso() | if opachi { 0xFF00_0000 } else { 0 }).collect() };
            let (d, s, f) = (fila(true), fila(giro % 3 == 0), fila(true));
            // Spesso alfa piene o vuote, anche a gruppi: hanno la loro strada.
            let mut alfa = || [0, 255, caso() & 255, 128][(caso() % 4) as usize];
            let copre: Vec<u8> = (0..n.div_ceil(5)).flat_map(|_| [alfa(); 5]).take(n).map(|a| a as u8).collect();
            let (c, k) = (s.first().map_or(9, |c| *c & 0xFF_FFFF) | alfa() << 24, alfa());
            let prova = |nome: &str, f: &dyn Fn(&mut [u32]), uno: &dyn Fn(usize) -> u32| {
                let mut r = d.clone();
                f(&mut r);
                assert_eq!(r, (0..n).map(uno).collect::<Vec<_>>(), "{nome}, {n} pixel, giro {giro}");
            };
            prova("stendi", &|r| stendi(r, c), &|i| over(d[i], c, 255));
            prova("tingi", &|r| tingi(r, c, &copre), &|i| over(d[i], c, copre[i] as u32));
            prova("tingi_tutte", &|r| tingi_tutte([r].into_iter(), c, &copre), &|i| over(d[i], c, copre[i] as u32));
            prova("posa", &|r| posa(r, &s, k), &|i| over(d[i], s[i], k));
            prova("fondi", &|r| fondi(r, &f, parti(k)), &|i| verso(d[i], f[i], parti(k)));
            prova("vela", &|r| vela(r, &copre), &|i| d[i] & 0xFF_FFFF | (copre[i] as u32) << 24);
            if n > 1 {
                let punti: Vec<i32> = (0..n).map(|_| caso() as i32 % (300 * n as i32)).collect();
                let t = parti(k);
                prova("tira", &|r| Passi::di(n as i32, punti.iter().copied()).tira(r, 0, &s, &f, t), &|i| {
                    let (a, tx) = vicini(punti[i], n as i32);
                    let sotto = |a: usize| verso(s[a], f[a], t);
                    verso(sotto(a), sotto(a + 1), tx)
                });
            }
        }
        // Il niente non tocca, il tutto copre, in mezzo si arrotonda al più vicino.
        assert_eq!((over(0xFF12_3456, 0xFF65_4321, 0), over(0xFF12_3456, 0xFF65_4321, 255)), (0xFF12_3456, 0xFF65_4321));
        (0..=255 * 255).for_each(|v| assert_eq!(su255(v), (v + 127) / 255));
        // `mix` fa due canali per volta: gli stessi numeri di uno per volta, per difetto.
        let c = |v: u32| u32::from_le_bytes([v, 255 - v, 255 - v, v].map(|v| v as u8));
        for n in 0..1u32 << 24 {
            let [a, b, t, _] = n.to_le_bytes().map(u32::from);
            let uno = |a: u32, b: u32| (a * (255 - t) + b * t) / 255;
            let (dritto, inverso) = (uno(a, b), uno(255 - a, 255 - b));
            assert_eq!(mix(c(a), c(b), t), u32::from_le_bytes([dritto, inverso, inverso, dritto].map(|v| v as u8)));
        }
    }
}
