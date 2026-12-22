//! Da YUV 4:2:0 a pixel ARGB, nella misura in cui si vedono. Prima si riduce o si ingrandisce, una riga per volta, e solo
//! alla fine si cambiano i colori: il costo segue i pixel dello schermo, non quelli del filmato.
//!
//! A grandezza naturale la crominanza è interpolata 9-3-3-1 e i conti sono quelli di libwebp, bit per bit. Se no ogni
//! pixel è la media pesata dei campioni che copre: a triangolo fino a dimezzare, piatta oltre.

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

    /// Una riga: `src` comincia dal campione `lo` e ha 7 bit di frazione, in uscita sono 8.
    fn row(&self, src: &[i16], lo: usize, out: &mut [i16]) {
        for (i, (at, o)) in self.at.chunks_exact(8).zip(out.chunks_exact_mut(8)).enumerate() {
            let at: [u32; 8] = core::array::from_fn(|j| at[j] - lo as u32);
            assert!(at.iter().all(|&a| a as usize + self.n <= src.len()));
            // SAFETY: da ogni `at` ci sono `n` numeri; di pesi ce ne sono `n` per ogni `at`.
            unsafe { V::gather(src.as_ptr(), &at, self.k.as_ptr().add(i * 32), self.n / 4, self.at.len()) }.shl::<1>().save(o.try_into().unwrap());
        }
    }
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
        let whole = |k: usize| {
            let (w, h) = self.size(k);
            w > 0 && h > 0 && w <= self.s[k.min(1)] && self.p[k].len() >= (h - 1) * self.s[k.min(1)] + w
        };
        let fits = pw > 0 && ph > 0 && px + pw <= size.0 && py + ph <= size.1 && pw <= stride && out.len() >= (ph - 1) * stride + pw;
        if !fits || !(0..3).all(whole) {
            return;
        }
        let m = &MATRICES[self.bt709 as usize * 2 + self.full as usize];
        // Assi di luma e crominanza, in orizzontale e in verticale: solo se la misura cambia.
        let axes = (size != (self.w, self.h)).then(|| {
            let two = |len: usize, size: usize, from: usize, n: usize, one: i64| [2 * len, len].map(|half| Axis::new(half.div_ceil(2), half, size, from, n, one));
            (two(self.w, size.0, px, pw, 1 << 14), two(self.h, size.1, py, ph, 1 << 8))
        });
        // Per un pezzo piccolo chiamare gli altri processori costa più che dipingerlo.
        let jobs = if team.cores() > 1 { (pw * ph / (1 << 15)).clamp(1, 4 * team.cores()).min(ph) } else { 1 };
        let out = Out(out.as_mut_ptr());
        let job = |j: usize| {
            let out = &out;
            let mut line = [(); 3].map(|_| vec![0i16; pw + 32]);
            let mut t = vec![0i16; self.w + 48];
            let mut rows = Vec::new();
            for y in ph * j / jobs..ph * (j + 1) / jobs {
                // Colonna da cui comincia la riga di luma e quella di crominanza.
                let mut from = [px; 2];
                if let Some((ax, ay)) = &axes {
                    for (k, line) in line.iter_mut().enumerate() {
                        let (ax, ay) = (&ax[k.min(1)], &ay[k.min(1)]);
                        let (lo, hi) = (ax.at[0] as usize, (ax.at[pw - 1] as usize + ax.n).min(self.size(k).0));
                        rows.clear();
                        rows.extend((0..ay.n).filter(|&g| ay.weight(y, g) != 0).map(|g| (&self.row(k, ay.at[y] as usize + g)[lo..hi], V::all(ay.weight(y, g)))));
                        blend(&rows, hi - lo, &mut t);
                        ax.row(&t, lo, line);
                    }
                } else {
                    let l = &self.row(0, py + y)[px..px + pw];
                    eights(l.len(), &mut line[0], |i, last| read(l, i, last).shl::<8>());
                    // Un campione in più per lato, dove c'è: così il taglio non si vede.
                    let ((cw, ch), near) = (self.size(1), (py + y) / 2);
                    let far = if (py + y) % 2 == 1 { (near + 1).min(ch - 1) } else { near.saturating_sub(1) };
                    let (a, b) = ((px / 2).saturating_sub(1), ((px + pw).div_ceil(2) + 1).min(cw));
                    for (k, line) in line.iter_mut().enumerate().skip(1) {
                        double(&self.row(k, near)[a..b], &self.row(k, far)[a..b], &mut t, line);
                    }
                    from[1] = 2 * a;
                }
                // SAFETY: la riga sta in `out`, controllato sopra, ed è solo di questo lavoro.
                let d = unsafe { core::slice::from_raw_parts_mut(out.0.add(y * stride), pw) };
                let c = px - from[1];
                pixels(m, [&line[0], &line[1][c..], &line[2][c..]], d);
            }
        };
        match jobs {
            1 => job(0),
            n => team.each(n, &job),
        }
    }
}
