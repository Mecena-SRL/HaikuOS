//! Dai macroblocchi letti (`mb`) ai pixel, una riga di macroblocchi per processore, mentre un altro legge ancora
//! le righe dopo.
//!
//! La predizione dal moto legge solo immagini finite, quindi le righe non si aspettano. Un blocco intra legge
//! invece i pixel della riga sopra: chi sta sotto trova l'ultima linea di quella riga in [`Wave`], e aspetta
//! che sia scritta («onda»).
use super::dsp::{self, Plane};
use super::mb::{blk_xy, zidx, MbInfo, Pic, Row, SliceInfo};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use hvideo::Hand;

/// Linee di pixel passate da una riga a quella sotto, e quanti macroblocchi ha finito ogni riga.
pub struct Wave {
    px: Vec<AtomicU8>,
    row: usize,
    done: Vec<AtomicUsize>,
}

impl Wave {
    pub fn new() -> Wave {
        Wave { px: Vec::new(), row: 0, done: Vec::new() }
    }

    /// Prepara `rows` righe da `row` byte.
    pub fn start(&mut self, rows: usize, row: usize) {
        self.row = row;
        self.px.resize_with(rows * row, || AtomicU8::new(0));
        self.done.clear();
        self.done.resize_with(rows, || AtomicUsize::new(0));
    }

    pub fn put(&self, r: usize, at: usize, s: &[u8]) {
        for (d, &v) in self.px[r * self.row + at..][..s.len()].iter().zip(s) {
            d.store(v, Ordering::Relaxed);
        }
    }

    pub fn get(&self, r: usize, at: usize, o: &mut [u8]) {
        let s = &self.px[r * self.row + at..][..o.len()];
        for (d, s) in o.iter_mut().zip(s) {
            *d = s.load(Ordering::Relaxed);
        }
    }

    /// La riga `r` ha finito `n` macroblocchi: ciò che ha scritto prima si vede da chi aspetta.
    pub fn step(&self, r: usize, n: usize) {
        self.done[r].store(n, Ordering::Release);
    }

    pub fn wait(&self, r: usize, n: usize) {
        while self.done[r].load(Ordering::Acquire) < n {
            core::hint::spin_loop();
        }
    }

    /// Alla fine della riga, comunque ci si arrivi, nessuno resta ad aspettarla.
    pub fn guard(&self, r: usize) -> Guard<'_> {
        Guard(self, r)
    }
}

pub struct Guard<'a>(&'a Wave, usize);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.step(self.1, usize::MAX);
    }
}

/// I pixel di una riga di macroblocchi: 16 linee di luma e 8 per ogni croma.
pub struct Band<'a> {
    pub r: usize,
    pub y: &'a mut [u8],
    pub c: [&'a mut [u8]; 2],
}

/// L'immagine divisa in righe di macroblocchi larghe `w` pixel.
pub fn bands<'a>(w: usize, y: &'a mut [u8], u: &'a mut [u8], v: &'a mut [u8]) -> Vec<Band<'a>> {
    let c = u.chunks_mut(w * 4).zip(v.chunks_mut(w * 4));
    y.chunks_mut(w * 16).zip(c).enumerate().map(|(r, (y, (u, v)))| Band { r, y, c: [u, v] }).collect()
}

/// Ciò che le righe leggono: qui si ricostruiscono, in `deblock` si filtrano.
pub struct View<'a> {
    pub rows: &'a [Hand<Row>],
    pub slices: &'a [SliceInfo],
    pub mbw: usize,
    pub mbh: usize,
    /// L'ultima linea di ogni riga, prima del filtro: `w` byte di luma e `w / 2` per ogni croma.
    pub lines: &'a Wave,
    /// Le linee che il filtro passa alla riga sotto.
    pub edges: &'a Wave,
    /// Da qui si copiano i macroblocchi mai arrivati.
    pub last: Option<&'a Pic>,
}

/// Il moto di un blocco 4×4: riferimento e vettore di ogni lista.
type Motion = [(i8, [i16; 2]); 2];

impl View<'_> {
    pub fn recon(&self, b: &mut Band) {
        let _g = self.lines.guard(b.r);
        let row = self.rows[b.r].wait();
        let w = self.mbw * 16;
        for (x, m) in row.mb.iter().enumerate() {
            match m.kind {
                _ if m.slice < 0 => self.lost(x, b),
                0 => self.inter(row, m, x, b),
                4 => self.pcm(row, m, x, b),
                _ => self.intra(row, m, x, b),
            }
            if b.r + 1 < self.mbh {
                self.lines.put(b.r, x * 16, &b.y[15 * w + x * 16..][..16]);
                for p in 0..2 {
                    self.lines.put(b.r, w + p * w / 2 + x * 8, &b.c[p][7 * w / 2 + x * 8..][..8]);
                }
                self.lines.step(b.r, x + 1);
            }
        }
    }

    /// Un macroblocco mai arrivato: quello dell'ultimo riferimento, se c'è.
    fn lost(&self, x: usize, b: &mut Band) {
        let w = self.mbw * 16;
        let [u, v] = &mut b.c;
        for (k, d) in [&mut *b.y, u, v].into_iter().enumerate() {
            let (w, n) = if k == 0 { (w, 16) } else { (w / 2, 8) };
            for (j, d) in d.chunks_mut(w).enumerate() {
                let d = &mut d[x * n..][..n];
                match self.last {
                    Some(p) => d.copy_from_slice(&[&p.y, &p.u, &p.v][k][(b.r * n + j) * w + x * n..][..n]),
                    None => d.fill(if k == 0 { 0 } else { 128 }),
                }
            }
        }
    }

    fn pcm(&self, row: &Row, m: &MbInfo, x: usize, b: &mut Band) {
        let (w, d) = (self.mbw * 16, &row.coef[m.at as usize..]);
        let copy = |d: &[i32], o: &mut [u8]| o.iter_mut().zip(d).for_each(|(o, d)| *o = *d as u8);
        for j in 0..16 {
            copy(&d[j * 16..], &mut b.y[j * w + x * 16..][..16]);
        }
        for p in 0..2 {
            for j in 0..8 {
                copy(&d[256 + p * 64 + j * 8..], &mut b.c[p][j * w / 2 + x * 8..][..8]);
            }
        }
    }

    // ------------------------------------------------------------ residui

    /// Somma i residui di croma; `d` comincia dal primo blocco di croma.
    fn chroma(&self, m: &MbInfo, x: usize, b: &mut Band, mut d: &[i32]) {
        let w = self.mbw * 8;
        for k in 0..8 {
            if m.res >> (16 + k) & 1 == 1 {
                let q = k % 4;
                dsp::add4(&mut b.c[k / 4][(q >> 1) * 4 * w + x * 8 + (q & 1) * 4..], w, d);
                d = &d[16..];
            }
        }
    }

    // ------------------------------------------------------------ inter

    fn inter(&self, row: &Row, m: &MbInfo, x: usize, b: &mut Band) {
        let si = &self.slices[m.slice as usize];
        let (w4, w8) = (self.mbw * 4, self.mbw * 2);
        let (i4, i8) = (x * 4, x * 2);
        let at = |i: usize, j: usize| -> Motion { core::array::from_fn(|l| (row.mo.refi[l][i8 + (j >> 1) * w8 + (i >> 1)], row.mo.mv[l][i4 + j * w4 + i])) };
        if m.one {
            self.region(si, at(0, 0), x, b, [0, 0, 16, 16]);
        } else {
            // Si accorpano le aree con lo stesso moto: il risultato è lo stesso, con meno lavoro.
            let q: [Option<Motion>; 4] = core::array::from_fn(|k| {
                let (i, j) = ((k & 1) * 2, (k >> 1) * 2);
                let a = at(i, j);
                (a == at(i + 1, j) && a == at(i, j + 1) && a == at(i + 1, j + 1)).then_some(a)
            });
            match q {
                [Some(a), Some(c), Some(d), Some(e)] if a == c && d == e => {
                    self.region(si, a, x, b, [0, 0, 16, 8]);
                    self.region(si, d, x, b, [0, 8, 16, 8]);
                }
                [Some(a), Some(c), Some(d), Some(e)] if a == d && c == e => {
                    self.region(si, a, x, b, [0, 0, 8, 16]);
                    self.region(si, c, x, b, [8, 0, 8, 16]);
                }
                _ => {
                    for (k, q) in q.into_iter().enumerate() {
                        let (i, j) = ((k & 1) * 2, (k >> 1) * 2);
                        if let Some(a) = q {
                            self.region(si, a, x, b, [i * 4, j * 4, 8, 8]);
                            continue;
                        }
                        let (a, c, d, e) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
                        if a == c && d == e {
                            self.region(si, a, x, b, [i * 4, j * 4, 8, 4]);
                            self.region(si, d, x, b, [i * 4, j * 4 + 4, 8, 4]);
                        } else if a == d && c == e {
                            self.region(si, a, x, b, [i * 4, j * 4, 4, 8]);
                            self.region(si, c, x, b, [i * 4 + 4, j * 4, 4, 8]);
                        } else {
                            for (n, v) in [a, c, d, e].into_iter().enumerate() {
                                self.region(si, v, x, b, [i * 4 + (n & 1) * 4, j * 4 + (n >> 1) * 4, 4, 4]);
                            }
                        }
                    }
                }
            }
        }
        if m.res == 0 {
            return;
        }
        let w = self.mbw * 16;
        let mut d = &row.coef[m.at as usize..];
        for k in 0..16 {
            if m.res >> k & 1 == 1 {
                let (i, j) = blk_xy(k);
                let o = &mut b.y[j * 4 * w + x * 16 + i * 4..];
                let n = if m.t8 { 64 } else { 16 };
                if m.t8 {
                    dsp::add8(o, w, d);
                } else {
                    dsp::add4(o, w, d);
                }
                d = &d[n..];
            }
        }
        self.chroma(m, x, b, d);
    }

    /// Predice l'area `[x, y, larghezza, altezza]` del macroblocco `mx`.
    fn region(&self, si: &SliceInfo, mo: Motion, mx: usize, b: &mut Band, [ox, oy, w, h]: [usize; 4]) {
        let pw = self.mbw * 16;
        let (px, py) = ((mx * 16 + ox) as i32, (b.r * 16 + oy) as i32);
        let get = |l: usize| usize::try_from(mo[l].0).ok().and_then(|r| si.refs[l].get(r)).map(|p| (&**p, mo[l].1.map(i32::from)));
        let r = [get(0), get(1)];
        let wt = si.weight_mode(mo[0].0 as i32, mo[1].0 as i32);
        for c in 0..3 {
            // Il piano `c` visto dal riferimento, e dove va.
            let s = (c > 0) as usize;
            let (w, h, st) = (w >> s, h >> s, pw >> s);
            let at = (oy >> s) * st + ((mx * 16 + ox) >> s);
            let out = if c == 0 { &mut b.y[at..] } else { &mut b.c[c - 1][at..] };
            let pred = |(p, [mvx, mvy]): (&Pic, [i32; 2]), out: &mut [u8], os: usize| {
                let pl = Plane { d: [&p.y, &p.u, &p.v][c], stride: p.w >> s, w: (p.w >> s) as i32, h: (p.h >> s) as i32 };
                if c == 0 {
                    dsp::mc_luma(&pl, px + (mvx >> 2), py + (mvy >> 2), (mvx & 3) as usize, (mvy & 3) as usize, w, h, out, os);
                } else {
                    dsp::mc_chroma(&pl, px / 2 + (mvx >> 3), py / 2 + (mvy >> 3), (mvx & 7) as u16, (mvy & 7) as u16, w, h, out, os);
                }
            };
            match r {
                [Some(a), Some(z)] => {
                    let mut t = [[0u8; 256]; 2];
                    pred(a, &mut t[0], 16);
                    pred(z, &mut t[1], 16);
                    match &wt {
                        None => dsp::average(out, st, &t, w, h),
                        Some((lg, k)) => dsp::weigh2(out, st, &t, w, h, lg[c], [k[0][c], k[1][c]]),
                    }
                }
                [Some(a), None] | [None, Some(a)] => {
                    pred(a, out, st);
                    if let Some((lg, k)) = &wt {
                        dsp::weigh1(out, st, w, h, lg[c], k[r[0].is_none() as usize][c]);
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ intra

    fn intra(&self, row: &Row, m: &MbInfo, x: usize, b: &mut Band) {
        let (mbw, w, px) = (self.mbw, self.mbw * 16, x * 16);
        let ci = self.slices[m.slice as usize].pps.constrained_intra;
        let near = |n: Option<&MbInfo>| n.is_some_and(|n| n.slice == m.slice && (n.intra() || !ci));
        let up = if b.r > 0 { self.rows[b.r - 1].get() } else { None };
        let over_mb = |i: Option<usize>| near(up.zip(i).and_then(|(u, i)| u.mb.get(i)));
        let (hl, ht) = (near(x.checked_sub(1).map(|i| &row.mb[i])), over_mb(Some(x)));
        let (htl, htr) = (over_mb(x.checked_sub(1)), over_mb(Some(x + 1)));
        // La linea sopra: angolo, 16 pixel e 8 a destra.
        let mut above = [128u8; 25];
        let mut over = [[128u8; 9]; 2];
        if ht || htl || htr {
            self.lines.wait(b.r - 1, (x + 2).min(mbw));
            let l = (px > 0) as usize;
            let n = if x + 1 == mbw { 17 } else { 25 };
            self.lines.get(b.r - 1, px - l, &mut above[1 - l..n]);
            for p in 0..2 {
                self.lines.get(b.r - 1, w + p * w / 2 + px / 2 - l, &mut over[p][1 - l..]);
            }
        }
        let mut d = &row.coef[m.at as usize..];
        if m.kind == 3 {
            let mut top = [128i32; 17];
            let mut left = [128i32; 16];
            if ht {
                (0..16).for_each(|i| top[i + 1] = above[i + 1] as i32);
            }
            if hl {
                (0..16).for_each(|j| left[j] = b.y[j * w + px - 1] as i32);
            }
            if htl {
                top[0] = above[0] as i32;
            }
            let mut out = [0u8; 256];
            dsp::pred16(m.i16m, &top, &left, ht, hl, &mut out);
            for (j, o) in out.chunks_exact(16).enumerate() {
                b.y[j * w + px..][..16].copy_from_slice(o);
            }
            for k in 0..16 {
                if m.res >> k & 1 == 1 {
                    let (i, j) = blk_xy(k);
                    dsp::add4(&mut b.y[j * 4 * w + px + i * 4..], w, d);
                    d = &d[16..];
                }
            }
        } else {
            let n = if m.kind == 1 { 4 } else { 8 }; // lato dei blocchi
            for k in (0..16).step_by(n * n / 16) {
                let (bx, by) = blk_xy(k);
                let mode = m.ipm[by * 4 + bx] as u8;
                let (x0, y0) = (px + bx * 4, by * 4);
                let have_top = by > 0 || ht;
                let have_left = bx > 0 || hl;
                let have_tl = match (bx > 0, by > 0) {
                    (true, true) => true,
                    (true, false) => ht,
                    (false, true) => hl,
                    _ => htl,
                };
                let edge = bx * 4 + n == 16;
                let have_tr = if by == 0 {
                    if edge { htr } else { ht }
                } else {
                    !edge && if n == 4 { zidx(bx + 1, by - 1) < k } else { true }
                };
                let mut top = [128i32; 17];
                let mut left = [128i32; 8];
                let line: &[u8] = if by == 0 { &above[bx * 4 + 1..] } else { &b.y[(y0 - 1) * w + x0..] };
                if have_top {
                    let z = line[n - 1] as i32;
                    for i in 0..2 * n {
                        top[i + 1] = if i < n || have_tr { line[i] as i32 } else { z };
                    }
                }
                if have_left {
                    (0..n).for_each(|j| left[j] = b.y[(y0 + j) * w + x0 - 1] as i32);
                }
                if have_tl {
                    top[0] = if by == 0 { above[bx * 4] } else { b.y[(y0 - 1) * w + x0 - 1] } as i32;
                }
                if n == 8 {
                    dsp::filter8(&mut top, &mut left, have_top, have_left, have_tl);
                }
                let mut out = [0u8; 64];
                dsp::pred_nxn(n, mode, &top, &left, have_top, have_left, &mut out);
                for j in 0..n {
                    b.y[(y0 + j) * w + x0..][..n].copy_from_slice(&out[j * n..j * n + n]);
                }
                if m.res >> k & 1 == 1 {
                    let o = &mut b.y[y0 * w + x0..];
                    if n == 4 {
                        dsp::add4(o, w, d);
                    } else {
                        dsp::add8(o, w, d);
                    }
                    d = &d[n * n..];
                }
            }
        }
        // croma
        let (cw, cx) = (w / 2, px / 2);
        for p in 0..2 {
            let mut top = [128i32; 9];
            let mut left = [128i32; 8];
            if ht {
                (0..8).for_each(|i| top[i + 1] = over[p][i + 1] as i32);
            }
            if hl {
                (0..8).for_each(|j| left[j] = b.c[p][j * cw + cx - 1] as i32);
            }
            if htl {
                top[0] = over[p][0] as i32;
            }
            let mut out = [0u8; 64];
            dsp::pred_chroma(m.cmode, &top, &left, ht, hl, &mut out);
            for (j, o) in out.chunks_exact(8).enumerate() {
                b.c[p][j * cw + cx..][..8].copy_from_slice(o);
            }
        }
        self.chroma(m, x, b, d);
    }
}
