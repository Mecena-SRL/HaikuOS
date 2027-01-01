//! Da YUV 4:2:0 a pixel ARGB, nella misura in cui si vedono. Prima si riduce o si ingrandisce, una riga per volta, e solo
//! alla fine si cambiano i colori: il costo segue i pixel dello schermo, non quelli del filmato.
//!
//! A grandezza naturale la crominanza è interpolata 9-3-3-1 e i conti sono quelli di libwebp, bit per bit. Se no ogni
//! pixel è la media pesata dei campioni che copre: a triangolo fino a dimezzare, piatta oltre. Di solito prima fra le righe e
//! poi lungo la riga; se le righe dello schermo sono più di quelle del filmato al contrario, così ogni riga già allargata serve a
//! tutte quelle che ne nascono.

use crate::simd::V;
use crate::{Frame, Team};
use alloc::vec;
use alloc::vec::Vec;

/// Fotogramma YUV 4:2:0 da dipingere, di chiunque siano i piani.
#[derive(Clone, Copy)]
pub struct Yuv<'a> {
    pub w: usize,
    pub h: usize,
    pub p: [&'a [u8]; 3],
    /// Campioni per riga: luma, crominanza.
    pub s: [usize; 2],
    pub bt709: bool,
    pub full: bool,
}

impl Frame {
    pub fn yuv(&self) -> Yuv<'_> {
        Yuv { w: self.w, h: self.h, p: [&self.p[0].d, &self.p[1].d, &self.p[2].d], s: [self.p[0].s, self.p[1].s], bt709: self.bt709, full: self.full }
    }
}

/// Fattori di Y, V→R, U→G, V→G, U→B in 1/16384 e quanto togliere a R, aggiungere a G, togliere a B in 1/64.
type Matrix = ([u16; 5], [i16; 3]);
/// BT.601 e BT.709, ognuna 16-235 e piena. La prima è quella di libwebp.
const MATRICES: [Matrix; 4] = [
    ([19077, 26149, 6419, 13320, 33050], [14234, 8708, 17685]),
    ([16384, 22970, 5638, 11700, 29032], [11453, 8700, 14484]),
    ([19077, 29372, 3494, 8731, 34610], [15846, 4952, 18465]),
    ([16384, 25802, 3069, 7670, 30402], [12869, 5400, 15169]),
];

/// Una riga di pixel da campioni con 8 bit di frazione (le righe `y`, `u`, `v` hanno 8 campioni di avanzo).
fn pixels((k, o): &Matrix, [y, u, v]: [&[i16]; 3], out: &mut [u32]) {
    let o = o.map(V::all);
    let eight = |s: &[i16]| V::load(s.try_into().unwrap());
    let one = |((y, u), v): ((&[i16], &[i16]), &[i16]), px: &mut [u32; 8]| {
        let (y, u, v) = (eight(y).mulhu(k[0]), eight(u), eight(v));
        let r = y.sub(o[0]).add(v.mulhu(k[1])).shr::<6>();
        let g = y.add(o[1]).sub(u.mulhu(k[2]).add(v.mulhu(k[3]))).shr::<6>();
        let b = y.addsu(u.mulhu(k[4])).subsu(o[2]).shru::<6>();
        V::argb(r, g, b, px);
    };
    let mut src = y.chunks_exact(8).zip(u.chunks_exact(8)).zip(v.chunks_exact(8));
    let mut px = out.chunks_exact_mut(8);
    for (d, s) in px.by_ref().zip(src.by_ref()) {
        one(s, d.try_into().unwrap());
    }
    let d = px.into_remainder();
    if let (false, Some(s)) = (d.is_empty(), src.next()) {
        let mut t = [0; 8];
        one(s, &mut t);
        d.copy_from_slice(&t[..d.len()]);
    }
}

/// `f` riceve i campioni a otto per volta (l'ultimo gruppo finito di zeri) e scrive in `out`, che ne ha 8 di avanzo.
#[inline(always)]
fn eights(len: usize, out: &mut [i16], f: impl Fn(usize, Option<usize>) -> V) {
    for (i, o) in out.chunks_exact_mut(8).take(len.div_ceil(8)).enumerate() {
        let left = len - i * 8;
        f(i * 8, (left < 8).then_some(left)).save(o.try_into().unwrap());
    }
}

/// Otto campioni di `r` da `i`, o solo i `last` che restano.
#[inline(always)]
fn read(r: &[u8], i: usize, last: Option<usize>) -> V {
    let mut t = [0; 8];
    let s: &[u8] = match last {
        None => &r[i..i + 8],
        Some(n) => {
            t[..n].copy_from_slice(&r[i..i + n]);
            &t
        }
    };
    // SAFETY: `s` ha 8 byte.
    unsafe { V::load8(s.as_ptr()) }
}

/// Una riga di crominanza al doppio della larghezza: tre quarti del campione vicino e un quarto di quello accanto, fra le
/// righe (`near`, `far`) e fra le colonne. `t` ha 24 numeri più di `near`, `out` 16 più del doppio.
fn double(near: &[u8], far: &[u8], t: &mut [i16], out: &mut [i16]) {
    let n = near.len();
    eights(n, &mut t[1..], |i, last| {
        let a = read(near, i, last);
        a.add(a).add(a).add(read(far, i, last))
    });
    (t[0], t[n + 1]) = (t[1], t[n]);
    let at = |i: usize| V::load(t[i..i + 8].try_into().unwrap());
    for (i, o) in out.chunks_exact_mut(16).take(n.div_ceil(8)).enumerate() {
        let c = at(8 * i + 1);
        let c = c.add(c).add(c).add(V::all(8));
        let (a, b) = c.add(at(8 * i)).shru::<4>().zip(c.add(at(8 * i + 2)).shru::<4>());
        let (l, h) = o.split_at_mut(8);
        a.shl::<8>().save(l.try_into().unwrap());
        b.shl::<8>().save(h.try_into().unwrap());
    }
}

/// Media pesata di alcune righe con 7 bit di frazione: i pesi sommano a 256. `out` ha 8 numeri di avanzo.
fn blend(rows: &[(&[u8], V)], len: usize, out: &mut [i16]) {
    let last = rows.len().div_ceil(4) - 1;
    for (g, rows) in rows.chunks(4).enumerate() {
        for i in (0..len).step_by(8) {
            let o: &mut [i16; 8] = (&mut out[i..i + 8]).try_into().unwrap();
            let left = (len - i < 8).then_some(len - i);
            let t = if g == 0 { V::all(0) } else { V::load(o) };
            let t = rows.iter().fold(t, |t, r| t.add(read(r.0, i, left).mul(r.1)));
            if g == last { t.shru::<1>() } else { t }.save(o);
        }
    }
}

/// Un asse da ridurre o ingrandire: il pixel `i` è la somma di `n` campioni da `at[i]`, coi pesi `k`, a gruppi di 4 (prima
/// il gruppo 0 di tutti i pixel, poi il gruppo 1…).
struct Axis {
    n: usize,
    at: Vec<u32>,
    k: Vec<i16>,
}

impl Axis {
    /// I pixel `from..from + len` di un asse lungo `size` su cui si portano `have` campioni. Coprono `half` mezzi
    /// campioni: per la crominanza di un lato dispari non è il doppio. I pesi sommano a `one`.
    fn new(have: usize, half: usize, size: usize, from: usize, len: usize, one: i64) -> Axis {
        const F: i64 = 1 << 16;
        let (half, size) = (half as i64, size as i64);
        // Campioni per pixel: il triangolo ne tocca il doppio, la media piatta uno in più.
        let r = (half * F / (2 * size)).max(F);
        let (reach, top) = if r < 2 * F { (r, r) } else { ((r + F) / 2, F) };
        let n = (((2 * reach + F - 1) / F) as usize).next_multiple_of(4);
        let w = len.next_multiple_of(8);
        let (mut at, mut k, mut raw) = (vec![0; w], vec![0; w * n], vec![0; n]);
        for i in 0..w {
            let x = (from + i.min(len - 1)) as i64;
            let c = (2 * x + 1) * half * (F / 4) / size - F / 2;
            let first = (c - reach).div_euclid(F) + 1;
            let start = first.clamp(0, have.saturating_sub(n) as i64);
            raw.fill(0);
            for s in first..first + n as i64 {
                // Oltre i bordi vale il campione del bordo.
                raw[(s.clamp(0, have as i64 - 1) - start) as usize] += (reach - (s * F - c).abs()).clamp(0, top);
            }
            let sum: i64 = raw.iter().sum();
            let (mut so_far, mut given) = (0, 0);
            for (j, v) in raw.iter().enumerate() {
                so_far += v;
                let q = (so_far * one + sum / 2) / sum - given;
                k[(j / 4 * w + i) * 4 + j % 4] = q as i16;
                given += q;
            }
            at[i] = start as u32;
        }
        Axis { n, at, k }
    }

    /// Peso del campione `at[i] + j`.
    fn weight(&self, i: usize, j: usize) -> i16 {
        self.k[(j / 4 * self.at.len() + i) * 4 + j % 4]
    }

    /// Una riga dal pixel `da` (di otto in otto): `src` comincia dal campione `lo` e ha 7 bit di frazione, in uscita ne ha `N` in più.
    fn row<const N: i32>(&self, src: &[i16], lo: usize, da: usize, out: &mut [i16]) {
        let (at, len) = (&self.at[da..da + out.len()], self.at.len());
        // `at` non torna mai indietro: bastano il primo e l'ultimo.
        assert!(out.len() % 8 == 0 && da % 8 == 0 && at.first().is_some_and(|&a| a as usize >= lo) && at.last().is_some_and(|&a| a as usize - lo + self.n <= src.len()));
        let src = src.as_ptr().wrapping_sub(lo);
        for (i, (at, o)) in (da / 8..).zip(at.chunks_exact(8).zip(out.chunks_exact_mut(8))) {
            // SAFETY: da ogni `at` ci sono `n` numeri; di pesi ce ne sono `n` per ogni `at`.
            unsafe { V::gather(src, at.try_into().unwrap(), self.k.as_ptr().add(i * 32), self.n / 4, len) }.shl::<N>().save(o.try_into().unwrap());
        }
    }

    /// I primi `len` pixel per una scheda video: per ognuno il primo campione e `n` pesi, due per parola, senza gli zeri che
    /// non servono a nessuno. Ritorna `n`; `have` sono i campioni che ci sono, `via` i bit che i pesi hanno di troppo.
    fn words(&self, len: usize, have: usize, via: u32, out: &mut Vec<u32>) -> u32 {
        let used = |i: usize| {
            let mut w = (0..self.n).filter(|&j| self.weight(i, j) != 0);
            let a = w.next().unwrap_or(0);
            (a, w.last().unwrap_or(a) + 1)
        };
        let n = (0..len).map(used).map(|(a, b)| b - a).max().unwrap_or(1);
        for i in 0..len {
            let at = (self.at[i] as usize + used(i).0).min(have - n);
            let w = |k: usize| (at + k).checked_sub(self.at[i] as usize).filter(|&j| k < n && j < self.n).map_or(0, |j| self.weight(i, j) as u32 >> via);
            out.push(at as u32);
            out.extend((0..n).step_by(2).map(|k| w(k) | w(k + 1) << 16));
        }
        n as u32
    }
}

/// Come un fotogramma va in un pezzo di schermo: si calcola una volta per misura, e vale per ogni riga e ogni fotogramma.
pub struct Pieghe {
    video: (usize, usize),
    /// Il pezzo: x, y, larghezza, altezza.
    r: [usize; 4],
    /// Luma e crominanza, in orizzontale e in verticale: solo se la misura cambia.
    axes: Option<[[Axis; 2]; 2]>,
    /// Prima lungo la riga e poi fra le righe: conviene quando le righe crescono.
    lungo: bool,
}

/// Bit in più dei pesi che sommano a 2^8, quando servono a [`Axis::row`] che ne vuole 2^14.
const DI_PIU: u32 = 6;

/// Lo spazio per dipingere una riga: si riusa per le altre dello **stesso fotogramma**, di cui tiene qualche conto.
#[derive(Default)]
pub struct Riga {
    line: [Vec<i16>; 3],
    t: Vec<i16>,
    /// Le ultime due righe di ogni piano già allargate, e quali sono: riga, primo pixel, quanti.
    larghe: [[Larga; 2]; 3],
}

type Larga = (Option<[usize; 3]>, Vec<i16>);

impl Pieghe {
    /// Il pezzo `r` (x, y, w, h) di un fotogramma `video` portato a `size`. `None` se è vuoto o ne esce.
    pub fn new(video: (usize, usize), size: (usize, usize), r: [usize; 4]) -> Option<Pieghe> {
        let [px, py, pw, ph] = r;
        if video.0 == 0 || video.1 == 0 || pw == 0 || ph == 0 || px + pw > size.0 || py + ph > size.1 {
            return None;
        }
        let lungo = size.1 > video.1;
        let (ox, oy) = if lungo { (1 << 8, 1 << 14) } else { (1 << 14, 1 << 8) };
        let axes = (size != video).then(|| {
            let two = |len: usize, size: usize, from: usize, n: usize, one: i64| [2 * len, len].map(|half| Axis::new(half.div_ceil(2), half, size, from, n, one));
            let mut x = two(video.0, size.0, px, pw, ox);
            if lungo {
                x.iter_mut().flat_map(|a| &mut a.k).for_each(|k| *k <<= DI_PIU);
            }
            [x, two(video.1, size.1, py, ph, oy)]
        });
        Some(Pieghe { video, r, axes, lungo })
    }

    /// Lo stesso per una scheda video: i fattori dei colori in quattro parole, poi le colonne di luma e di crominanza e le
    /// righe di luma e di crominanza ([`Axis::words`]). Con le parole, quanti pesi hanno; zero a grandezza naturale. I pesi
    /// sommano a 2^8 per chi va prima e a 2^14 per chi va dopo: prima le righe, o le colonne se [`Pieghe::lungo`].
    pub fn words(&self, bt709: bool, full: bool) -> (Vec<u32>, [u32; 4]) {
        let (k, o) = matrix(bt709, full);
        let due = |a: u16, b: u16| a as u32 | (b as u32) << 16;
        let mut v = vec![due(k[0], k[1]), due(k[2], k[3]), due(k[4], o[0] as u16), due(o[1] as u16, o[2] as u16)];
        let mut n = [0; 4];
        if let Some([x, y]) = &self.axes {
            for (i, a) in x.iter().chain(y).enumerate() {
                let have = [self.video.0, self.video.1][i / 2];
                n[i] = a.words(self.r[2 + i / 2], if i % 2 == 0 { have } else { have.div_ceil(2) }, if self.lungo && i < 2 { DI_PIU } else { 0 }, &mut v);
            }
        }
        (v, n)
    }

    /// Si sommano prima le colonne, arrotondando per eccesso la metà, e poi le righe.
    pub fn lungo(&self) -> bool {
        self.lungo
    }
}

fn matrix(bt709: bool, full: bool) -> &'static Matrix {
    &MATRICES[bt709 as usize * 2 + full as usize]
}

/// Dove scrivono i lavori: ognuno le sue righe.
struct Out(*mut u32);
// SAFETY: i lavori scrivono righe diverse.
unsafe impl Sync for Out {}

impl Yuv<'_> {
    /// Campioni visibili per riga e righe del piano `k`.
    fn size(&self, k: usize) -> (usize, usize) {
        if k == 0 { (self.w, self.h) } else { (self.w.div_ceil(2), self.h.div_ceil(2)) }
    }

    fn row(&self, k: usize, y: usize) -> &[u8] {
        &self.p[k][y * self.s[k.min(1)]..][..self.size(k).0]
    }

    /// Dipinge il pezzo `[x, y, w, h]` del fotogramma portato a `size`, in `out` a righe di `stride` pixel. Non fa niente
    /// se il pezzo esce dal fotogramma o da `out`, o se i piani sono più corti di quanto dicono.
    pub fn paint(&self, size: (usize, usize), [px, py, pw, ph]: [usize; 4], out: &mut [u32], stride: usize, team: &dyn Team) {
        let fits = pw <= stride && ph > 0 && out.len() >= (ph - 1) * stride + pw;
        let Some(f) = Pieghe::new((self.w, self.h), size, [px, py, pw, ph]).filter(|_| fits && self.whole()) else { return };
        // Per un pezzo piccolo chiamare gli altri processori costa più che dipingerlo.
        let jobs = if team.cores() > 1 { (pw * ph / (1 << 15)).clamp(1, 4 * team.cores()).min(ph) } else { 1 };
        let out = Out(out.as_mut_ptr());
        let job = |j: usize| {
            let (out, mut riga) = (&out, Riga::default());
            for y in ph * j / jobs..ph * (j + 1) / jobs {
                // SAFETY: la riga sta in `out`, controllato sopra, ed è solo di questo lavoro.
                let d = unsafe { core::slice::from_raw_parts_mut(out.0.add(y * stride), pw) };
                self.riga(&f, &mut riga, (0, y), d);
            }
        };
        match jobs {
            1 => job(0),
            n => team.each(n, &job),
        }
    }

    /// I piani hanno tutti i campioni che dicono?
    pub fn whole(&self) -> bool {
        (0..3).all(|k| {
            let ((w, h), s) = (self.size(k), self.s[k.min(1)]);
            w > 0 && h > 0 && w <= s && self.p[k].len() >= (h - 1) * s + w
        })
    }

    /// I tre piani uno dietro l'altro in `out`, con righe da `passo` byte la luminanza e la metà i colori. Falso se non ci
    /// stanno.
    pub fn compatta(&self, passo: usize, out: &mut [u8]) -> bool {
        let (_, ch) = self.size(1);
        if !self.whole() || passo < self.w.next_multiple_of(2) || passo % 2 != 0 || out.len() < passo * self.h + passo / 2 * 2 * ch {
            return false;
        }
        let mut resto = out;
        for k in 0..3 {
            let ((w, h), s) = (self.size(k), if k == 0 { passo } else { passo / 2 });
            let (qui, dopo) = resto.split_at_mut(s * h);
            for (y, d) in qui.chunks_exact_mut(s).enumerate() {
                d[..w].copy_from_slice(self.row(k, y));
            }
            resto = dopo;
        }
        true
    }

    /// I pixel della riga `y` del pezzo di `f`, da `x` (di otto in otto) finché ce ne sono in `out`. I piani sono interi
    /// ([`Yuv::whole`]) e della misura di `f`.
    pub fn riga(&self, f: &Pieghe, Riga { line, t, larghe }: &mut Riga, (x, y): (usize, usize), out: &mut [u32]) {
        let n = out.len();
        assert!(f.video == (self.w, self.h) && x % 8 == 0 && x + n <= f.r[2] && y < f.r[3]);
        line.iter_mut().for_each(|l| l.resize(l.len().max(n + 32), 0));
        t.resize(t.len().max(self.w + 48), 0);
        // Colonna da cui comincia la riga di crominanza, rispetto a quella di luma.
        let mut c = 0;
        if let Some([ax, ay]) = &f.axes {
            for (k, line) in line.iter_mut().enumerate() {
                let (ax, ay) = (&ax[k.min(1)], &ay[k.min(1)]);
                let (lo, hi) = (ax.at[x] as usize, (ax.at[x + n - 1] as usize + ax.n).min(self.size(k).0));
                if f.lungo {
                    // Le righe crescono: ognuna nasce da due al massimo, e sono quasi sempre quelle di prima.
                    let mut due = (0..ay.n).filter(|&g| ay.weight(y, g) != 0).map(|g| (ay.at[y] as usize + g, ay.weight(y, g)));
                    let a = due.next().unwrap_or((0, 0));
                    let b = due.next().unwrap_or((a.0, 0));
                    let [prima, dopo] = &mut larghe[k];
                    if prima.0 != Some([a.0, x, n]) {
                        core::mem::swap(prima, dopo);
                    }
                    for ((quale, l), r) in [prima, dopo].into_iter().zip([a.0, b.0]) {
                        if *quale != Some([r, x, n]) {
                            let s = &self.row(k, r)[lo..hi];
                            eights(s.len(), t, |i, last| read(s, i, last).shl::<7>());
                            l.resize(n.next_multiple_of(8), 0);
                            ax.row::<0>(t, lo, x, l);
                            *quale = Some([r, x, n]);
                        }
                    }
                    let [(_, p), (_, q)] = &larghe[k];
                    for (o, (p, q)) in line.chunks_exact_mut(8).zip(p.chunks_exact(8).zip(q.chunks_exact(8))) {
                        let (p, q) = (V::load(p.try_into().unwrap()), V::load(q.try_into().unwrap()));
                        p.dot2(q, [a.1, b.1, 0, 0]).0.shl::<1>().save(o.try_into().unwrap());
                    }
                    continue;
                }
                let rows: Vec<_> = (0..ay.n).filter(|&g| ay.weight(y, g) != 0).map(|g| (&self.row(k, ay.at[y] as usize + g)[lo..hi], V::all(ay.weight(y, g)))).collect();
                blend(&rows, hi - lo, t);
                ax.row::<1>(t, lo, x, &mut line[..n.next_multiple_of(8)]);
            }
        } else {
            let (px, py) = (f.r[0] + x, f.r[1] + y);
            let l = &self.row(0, py)[px..px + n];
            eights(l.len(), &mut line[0], |i, last| read(l, i, last).shl::<8>());
            // Un campione in più per lato, dove c'è: così il taglio non si vede.
            let ((cw, ch), near) = (self.size(1), py / 2);
            let far = if py % 2 == 1 { (near + 1).min(ch - 1) } else { near.saturating_sub(1) };
            let (a, b) = ((px / 2).saturating_sub(1), ((px + n).div_ceil(2) + 1).min(cw));
            for (k, line) in line.iter_mut().enumerate().skip(1) {
                double(&self.row(k, near)[a..b], &self.row(k, far)[a..b], t, line);
            }
            c = px - 2 * a;
        }
        pixels(matrix(self.bt709, self.full), [&line[0], &line[1][c..], &line[2][c..]], out);
    }
}
