//! Filtri finali: antiblocchi, direzionale (CDEF), ingrandimento e ripristino (sezioni 7.14–7.17).
use super::obu::{Hdr, Lr, Seq};
use super::tab::{SGR, UPSCALE};
use super::tile::{Mi, Unit, Units, BH, BW};
use super::txfm::{H2, W2};
use super::{Band, Pic};
use alloc::{vec, vec::Vec};

// ---- Antiblocchi ----

/// Filtra quattro campioni di un bordo; `s` attraversa il bordo, `t` lo segue.
#[allow(clippy::too_many_arguments)]
fn edge<const LEN: usize>(p: &mut [u16], at: usize, s: usize, t: usize, lvl: i32, lim: i32, bd: u32) {
    let sh = bd - 8;
    let n = [0, 0, 0, 0, 2, 0, 3, 0, 4, 0, 0, 0, 0, 0, 7][LEN];
    let (blim, thr) = ((2 * (lvl + 2) + lim) << sh, (lvl >> 4) << sh);
    let (lim, one) = (lim << sh, 1 << sh);
    let from = at - n * s;
    let p = &mut p[from..from + 3 * t + (2 * n - 1) * s + 1];
    for i in 0..4 {
        let o = i * t;
        // v[n - 1 - i] = p_i, v[n + i] = q_i
        let mut v = [0i32; 14];
        for (k, v) in v[..2 * n].iter_mut().enumerate() {
            *v = p[o + k * s] as i32;
        }
        let d = |a: usize, b: usize| (v[a] - v[b]).abs();
        let (p0, q0) = (n - 1, n);
        let mut over = d(p0 - 1, p0) > lim || d(q0 + 1, q0) > lim || d(p0, q0) * 2 + d(p0 - 1, q0 + 1) / 2 > blim;
        if LEN >= 6 {
            over |= d(p0 - 2, p0 - 1) > lim || d(q0 + 2, q0 + 1) > lim;
        }
        if LEN >= 8 {
            over |= d(p0 - 3, p0 - 2) > lim || d(q0 + 3, q0 + 2) > lim;
        }
        if over {
            continue;
        }
        let flat = |r: core::ops::Range<usize>| r.into_iter().all(|k| d(p0 - k, p0) <= one && d(q0 + k, q0) <= one);
        if LEN >= 6 && flat(1..if LEN == 6 { 3 } else { 4 }) {
            if LEN == 14 && flat(4..7) {
                let mut sum = v[0] * 7 + v[1] * 2 + v[2] * 2 + v[3] + v[4] + v[5] + v[6];
                // finestra di 13 col centro (e i vicini) doppio
                for k in 1..13 {
                    let c = |j: isize| v[(k as isize + j).clamp(0, 13) as usize];
                    if k == 1 {
                        sum = (-6..=6).map(|j: isize| c(j) * if j.abs() <= 1 { 2 } else { 1 }).sum();
                    } else {
                        sum += c(6) - c(-7) + c(1) - c(-2);
                    }
                    p[o + k * s] = ((sum + 8) >> 4) as u16;
                }
            } else if LEN == 6 {
                let [p2, p1, p0, q0, q1, q2, ..] = v;
                p[o + s] = ((p2 * 3 + p1 * 2 + p0 * 2 + q0 + 4) >> 3) as u16;
                p[o + 2 * s] = ((p2 + p1 * 2 + p0 * 2 + q0 * 2 + q1 + 4) >> 3) as u16;
                p[o + 3 * s] = ((p1 + p0 * 2 + q0 * 2 + q1 * 2 + q2 + 4) >> 3) as u16;
                p[o + 4 * s] = ((p0 + q0 * 2 + q1 * 2 + q2 * 3 + 4) >> 3) as u16;
            } else {
                let b = n - 4;
                let u: [i32; 8] = core::array::from_fn(|k| v[b + k]);
                for k in 1..7usize {
                    let sum: i32 = (0..7).map(|j| u[(k + j).saturating_sub(3).min(7)]).sum::<i32>() + u[k];
                    p[o + (b + k) * s] = ((sum + 4) >> 3) as u16;
                }
            }
            continue;
        }
        let hev = d(p0 - 1, p0) > thr || d(q0 + 1, q0) > thr;
        let (lo, hi) = (-(1 << (bd - 1)), (1 << (bd - 1)) - 1);
        let mid = 128 << sh;
        let c = |x: i32| x.clamp(lo, hi);
        let (vp1, vp0, vq0, vq1) = (v[p0 - 1] - mid, v[p0] - mid, v[q0] - mid, v[q0 + 1] - mid);
        let f = c(if hev { c(vp1 - vq1) } else { 0 } + 3 * (vq0 - vp0));
        let (f1, f2) = (c(f + 4) >> 3, c(f + 3) >> 3);
        p[o + q0 * s] = (c(vq0 - f1) + mid) as u16;
        p[o + p0 * s] = (c(vp0 + f2) + mid) as u16;
        if !hev {
            let f = (f1 + 1) >> 1;
            p[o + (q0 + 1) * s] = (c(vq1 - f) + mid) as u16;
            p[o + (p0 - 1) * s] = (c(vp1 + f) + mid) as u16;
        }
    }
}

pub fn deblock(h: &Hdr, s: &Seq, pic: &mut Pic, mi: &[Mi], mst: usize, txs: &[Vec<u8>; 2]) {
    if h.lf[0] | h.lf[1] == 0 {
        return;
    }
    let shift = (h.sharp > 0) as u32 + (h.sharp > 4) as u32;
    let limit = |l: i32| {
        let v = l >> shift;
        if h.sharp > 0 { v.min(9 - h.sharp as i32) } else { v }.max(1)
    };
    // Righe `y` (in quadretti) del piano `p`; `buf` comincia dalla riga di campioni `top`.
    let run = |p: usize, pass: usize, ys: core::ops::Range<usize>, buf: &mut [u16], top: usize, st: usize| {
        let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
        let cols = h.w.div_ceil(4).div_ceil(1 << sx);
        let txs = &txs[(p > 0) as usize];
        let ix = if p == 0 { pass } else { p + 1 };
        let tl = if pass == 0 { &W2 } else { &H2 };
        for y in ys {
            let mrow = &mi[((y << sy) | sy) * mst..][..mst];
            let trow = &txs[y * mst..][..mst];
            let (up, tup) = if pass == 1 { (&mi[(((y - 1) << sy) | sy) * mst..][..mst], &txs[(y - 1) * mst..][..mst]) } else { (mrow, trow) };
            let mut x = 0;
            while x < cols {
                let mc = (x << sx) | sx;
                let tx = trow[x] as usize;
                let step = if pass == 0 { 1 << W2[tx] >> 2 } else { 1 };
                let here = x;
                x += step;
                let (pos, prev, ptx) = if pass == 0 {
                    if here == 0 {
                        continue;
                    }
                    (here, &mrow[mc - (1 << sx)], trow[here - 1] as usize)
                } else {
                    if y & ((1 << H2[tx] >> 2) - 1) != 0 {
                        continue;
                    }
                    (y, &up[mc], tup[here] as usize)
                };
                let m = &mrow[mc];
                if m.skip && m.refs[0] > 0 {
                    // dentro un blocco saltato non ci sono residui
                    let l = if pass == 0 { (BW[m.bs as usize] as usize).saturating_sub(sx) } else { (BH[m.bs as usize] as usize).saturating_sub(sy) };
                    if pos & ((1 << l) - 1) != 0 {
                        continue;
                    }
                }
                let mut l = m.lvl[ix] as i32;
                if l == 0 {
                    l = prev.lvl[ix] as i32;
                }
                if l == 0 {
                    continue;
                }
                let at = (y * 4 - top) * st + here * 4;
                let (a, b) = if pass == 0 { (1, st) } else { (st, 1) };
                let lim = limit(l);
                match (tl[tx].min(tl[ptx]), p) {
                    (2, _) => edge::<4>(buf, at, a, b, l, lim, s.bd),
                    (3, 0) => edge::<8>(buf, at, a, b, l, lim, s.bd),
                    (_, 0) => edge::<14>(buf, at, a, b, l, lim, s.bd),
                    _ => edge::<6>(buf, at, a, b, l, lim, s.bd),
                }
            }
        }
    };
    let rows = |sy: usize| h.h.div_ceil(4).div_ceil(1 << sy);
    let planes = [0, 1, 2].map(|p| (p == 0 || (!s.mono && h.lf[1 + p] != 0)).then_some(if p > 0 { s.ssy } else { 0 }));
    let st = pic.st;
    let mut bands = pic.bands(h.h, 0);
    let cuts: Vec<usize> = bands.iter().map(|b| b.y).collect();
    // Un filtro non tocca mai più di mezza trasformata per parte: dentro una fascia non si esce dalla fascia.
    hvideo::share(&mut bands, |b| {
        for (p, sy) in planes.iter().enumerate().filter_map(|(p, v)| v.map(|v| (p, v))) {
            let (from, to) = (b.y >> 2 + sy, if b.last { rows(sy) } else { b.end >> 2 + sy });
            run(p, 0, from..to, b.p[p], b.y >> sy, st[p]);
            run(p, 1, from + 1..to, b.p[p], b.y >> sy, st[p]);
        }
    });
    drop(bands);
    // I bordi fra una fascia e l'altra.
    for &y in &cuts[1..] {
        for (p, sy) in planes.iter().enumerate().filter_map(|(p, v)| v.map(|v| (p, v))) {
            run(p, 1, y >> 2 + sy..(y >> 2 + sy) + 1, &mut pic.p[p], 0, st[p]);
        }
    }
}

// ---- CDEF ----

/// Campione fuori dall'immagine: la sua differenza supera ogni soglia.
const OUT: u16 = 30000;
/// Passi (riga, colonna) delle otto direzioni.
const DIRS: [[[isize; 2]; 2]; 8] = [
    [[-1, 1], [-2, 2]],
    [[0, 1], [-1, 2]],
    [[0, 1], [0, 2]],
    [[0, 1], [1, 2]],
    [[1, 1], [2, 2]],
    [[1, 0], [2, 1]],
    [[1, 0], [2, 0]],
    [[1, 0], [2, -1]],
];

fn direction(p: &[u16], st: usize, sh: u32) -> (usize, i32) {
    const DIV: [i32; 9] = [0, 840, 420, 280, 210, 168, 140, 120, 105];
    let mut part = [[0i16; 15]; 8];
    for i in 0..8 {
        let row: &[u16; 8] = p[i * st..].first_chunk().unwrap();
        let x: [i16; 8] = core::array::from_fn(|j| (row[j] >> sh) as i16 - 128);
        let two: [i16; 4] = core::array::from_fn(|j| x[2 * j] + x[2 * j + 1]);
        let mut add = |d: usize, at: usize, v: &[i16]| part[d][at..at + v.len()].iter_mut().zip(v).for_each(|(p, v)| *p += v);
        add(0, i, &x);
        add(1, i, &two);
        add(2, i, &[two[0] + two[1] + two[2] + two[3]]);
        add(3, i, &[two[3], two[2], two[1], two[0]]);
        add(4, i, &[x[7], x[6], x[5], x[4], x[3], x[2], x[1], x[0]]);
        add(5, 3 - i / 2, &x);
        add(6, 0, &x);
        add(7, i / 2, &x);
    }
    let mut cost = [0i32; 8];
    let sq = |v: i16| v as i32 * v as i32;
    for d in [2, 6] {
        cost[d] = part[d][..8].iter().map(|&v| sq(v)).sum::<i32>() * 105;
    }
    for d in [0, 4] {
        cost[d] = (0..7).map(|i| (sq(part[d][i]) + sq(part[d][14 - i])) * DIV[i + 1]).sum::<i32>() + sq(part[d][7]) * 105;
    }
    for d in [1, 3, 5, 7] {
        cost[d] = part[d][3..8].iter().map(|&v| sq(v)).sum::<i32>() * 105 + (0..3).map(|j| (sq(part[d][j]) + sq(part[d][10 - j])) * DIV[2 * j + 2]).sum::<i32>();
    }
    let mut best = 0;
    for d in 1..8 {
        if cost[d] > cost[best] {
            best = d;
        }
    }
    (best, (cost[best] - cost[(best + 4) & 7]) >> 10)
}

/// Riquadro 8×8 con due campioni di margine.
type Pad = [[u16; 16]; 12];

/// Filtra `N` campioni in righe da `W`; `EDGE`: ci sono vicini fuori dall'immagine.
#[allow(clippy::too_many_arguments)]
fn cdef_filter<const W: usize, const N: usize, const EDGE: bool>(t: &Pad, dst: &mut [u16], st: usize, pri: i32, sec: i32, damping: i32, dir: usize, sh: u32) {
    let load = |dy: isize, dx: isize| -> [i16; N] {
        let mut v = [0; N];
        for (i, o) in v.chunks_exact_mut(W).enumerate() {
            let r: &[u16; W] = t[(i as isize + 2 + dy) as usize][(2 + dx) as usize..].first_chunk().unwrap();
            for j in 0..W {
                o[j] = r[j] as i16;
            }
        }
        v
    };
    let x = load(0, 0);
    let (mut sum, mut lo, mut hi) = ([0i16; N], x, x);
    // Con una sola delle due forze il risultato sta già fra i vicini: niente limiti.
    let bound = pri > 0 && sec > 0;
    let mut tap = |d: usize, k: usize, w: i16, thr: i32| {
        let adj = (damping - thr.ilog2() as i32).max(0) as u32 & 15;
        let thr = thr as i16;
        let [dy, dx] = DIRS[d & 7][k];
        for s in [load(dy, dx), load(-dy, -dx)] {
            for j in 0..N {
                let d = s[j] - x[j];
                let a = d.max(-d);
                let m = (thr - (a >> adj)).max(0).min(a);
                // segno di d senza salti
                let g = d >> 15;
                sum[j] += w * ((m ^ g) - g);
            }
            if bound {
                for j in 0..N {
                    lo[j] = lo[j].min(s[j]);
                    hi[j] = hi[j].max(if EDGE && s[j] == OUT as i16 { 0 } else { s[j] });
                }
            }
        }
    };
    let taps = if pri >> sh & 1 != 0 { [3, 3] } else { [4, 2] };
    for k in 0..2 {
        if pri > 0 {
            tap(dir, k, taps[k], pri);
        }
        if sec > 0 {
            tap(dir + 2, k, 2 - k as i16, sec);
            tap(dir + 6, k, 2 - k as i16, sec);
        }
    }
    let mut v = [0u16; N];
    for j in 0..N {
        let r = x[j] + ((8 + sum[j] + (sum[j] >> 15)) >> 4);
        v[j] = if bound { r.max(lo[j]).min(hi[j]) } else { r } as u16;
    }
    for (i, r) in v.chunks_exact(W).enumerate() {
        dst[i * st..i * st + W].copy_from_slice(r);
    }
}

/// Scrive in `dst` l'immagine filtrata, leggendo dall'immagine prima del filtro.
pub fn cdef(h: &Hdr, s: &Seq, src: &Pic, dst: &mut Pic, mi: &[Mi], mst: usize, idx: &[i8]) {
    hvideo::share(&mut dst.bands(h.h, 0), |b| {
        b.copy(src);
        cdef_band(h, s, src, b, mi, mst, idx);
    });
}

fn cdef_band(h: &Hdr, s: &Seq, src: &Pic, dst: &mut Band, mi: &[Mi], mst: usize, idx: &[i8]) {
    const UV: [[[u8; 8]; 2]; 2] = [[[0, 1, 2, 3, 4, 5, 6, 7], [1, 2, 2, 2, 3, 4, 6, 0]], [[7, 0, 2, 4, 5, 6, 6, 6], [0, 1, 2, 3, 4, 5, 6, 7]]];
    let ist = h.mi_cols.div_ceil(16).next_multiple_of(2);
    let sh = s.bd - 8;
    for r in (dst.y / 4..if dst.last { h.mi_rows } else { dst.end / 4 }).step_by(2) {
        for c in (0..h.mi_cols).step_by(2) {
            let i = idx[(r >> 4) * ist + (c >> 4)];
            let at = r * mst + c;
            if i < 0 || (mi[at].skip && mi[at + 1].skip && mi[at + mst].skip && mi[at + mst + 1].skip) {
                continue;
            }
            let st = h.cdef[i as usize & 7];
            if st == [0; 4] {
                continue;
            }
            let (dir, var) = direction(&src.p[0][r * 4 * src.st[0] + c * 4..], src.st[0], sh);
            for p in 0..if s.mono { 1 } else { 3 } {
                let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
                let o = 2 * (p > 0) as usize;
                let (mut pri, sec) = ((st[o] as i32) << sh, (st[o + 1] as i32) << sh);
                let d = if pri == 0 {
                    0
                } else if p > 0 {
                    UV[sx][sy][dir] as usize
                } else {
                    dir
                };
                if p == 0 {
                    let v = var >> 6;
                    pri = if var != 0 { (pri * (4 + if v != 0 { v.ilog2().min(12) as i32 } else { 0 }) + 8) >> 4 } else { 0 };
                }
                if pri | sec == 0 {
                    continue;
                }
                let (w, hh) = (8 >> sx, 8 >> sy);
                let (x, y) = (c * 4 >> sx, r * 4 >> sy);
                let (pw, ph) = (h.mi_cols * 4 >> sx, h.mi_rows * 4 >> sy);
                let sst = src.st[p];
                let mut t: Pad = [[OUT; 16]; 12];
                let inner = x > 0 && y > 0 && x + w < pw && y + hh < ph;
                if inner {
                    for (row, r) in t[..hh + 4].iter_mut().zip(src.p[p][(y - 2) * sst + x - 2..].chunks(sst)) {
                        let (row, r): (&mut [u16; 12], &[u16; 12]) = (row.first_chunk_mut().unwrap(), r.first_chunk().unwrap());
                        *row = *r;
                    }
                }
                let (l, e) = (if x > 0 { 0 } else { 2 }, if x + w < pw { w + 4 } else { w + 2 });
                for (i, row) in t.iter_mut().enumerate().take(if inner { 0 } else { hh + 4 }) {
                    let yy = y + i;
                    if yy >= 2 && yy - 2 < ph {
                        let from = (yy - 2) * sst + x + l - 2;
                        row[l..e].copy_from_slice(&src.p[p][from..from + e - l]);
                    }
                }
                let damping = h.cdef_damping + sh as i32 - (p > 0) as i32;
                let q = &mut dst.p[p][(y - (dst.y >> sy)) * sst + x..];
                let f = match (w, hh, inner) {
                    (8, 8, true) => cdef_filter::<8, 64, false>,
                    (8, 8, _) => cdef_filter::<8, 64, true>,
                    (8, ..) => cdef_filter::<8, 32, true>,
                    (_, 4, true) => cdef_filter::<4, 16, false>,
                    (_, 4, _) => cdef_filter::<4, 16, true>,
                    _ => cdef_filter::<4, 32, true>,
                };
                f(&t, q, sst, pri, sec, damping, d, sh);
            }
        }
    }
}

// ---- Ingrandimento orizzontale ----

pub fn upscale(h: &Hdr, s: &Seq, src: &Pic, out: &mut Pic) {
    let ost = out.st;
    hvideo::share(&mut out.bands(h.h, 0), |b| upscale_band(h, s, src, b, ost));
}

fn upscale_band(h: &Hdr, s: &Seq, src: &Pic, out: &mut Band, ost: [usize; 3]) {
    let max = (1 << s.bd) - 1;
    for p in 0..if s.mono { 1 } else { 3 } {
        let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
        let (dw, uw) = (((h.w + sx) >> sx) as i32, ((h.up_w + sx) >> sx) as i32);
        let step = ((dw << 14) + uw / 2) / uw;
        let err = uw * step - (dw << 14);
        let init = ((-((uw - dw) << 13) + uw / 2) / uw + 128 - err / 2) & 0x3fff;
        let last = ((h.mi_cols >> sx) * 4 - 1) as i32;
        let top = out.y >> sy;
        for y in top..if out.last { (h.h + sy) >> sy } else { out.end >> sy } {
            let i = &src.p[p][y * src.st[p]..][..src.st[p]];
            let o = &mut out.p[p][(y - top) * ost[p]..][..uw as usize];
            for (x, o) in o.iter_mut().enumerate() {
                let sp = init + x as i32 * step - (1 << 14);
                let px = sp >> 14;
                let f = &UPSCALE[((sp & 0x3fff) >> 8) as usize];
                let sum: i32 = f.iter().enumerate().map(|(k, &f)| f as i32 * i[(px + k as i32 - 3).clamp(0, last) as usize] as i32).sum();
                *o = ((sum + 64) >> 7).clamp(0, max) as u16;
            }
        }
    }
}

// ---- Ripristino ----

const SW: usize = 400;
const SH: usize = 70;

struct Lrw {
    src: Vec<u16>,
    mid: Vec<i32>,
    a: [Vec<i32>; 2],
    flt: [Vec<i32>; 2],
}

/// `db`: dopo l'antiblocchi; `cd`: dopo il CDEF. Scrive in `out` l'immagine finale.
pub fn restore(h: &Hdr, s: &Seq, db: &Pic, cd: &Pic, units: &[Units; 3], out: &mut Pic) {
    // Le strisce del formato sono alte 64 righe e cominciano 8 righe prima.
    hvideo::share(&mut out.bands(h.h, 8), |b| {
        b.copy(cd);
        restore_band(h, s, db, cd, units, b);
    });
}

fn restore_band(h: &Hdr, s: &Seq, db: &Pic, cd: &Pic, units: &[Units; 3], out: &mut Band) {
    let v = |n: usize| vec![0; n];
    let mut k = Lrw { src: vec![0; SW * SH], mid: v(SW * SH), a: [v(SW * SH), v(SW * SH)], flt: [v(384 * 64), v(384 * 64)] };
    for p in 0..if s.mono { 1 } else { 3 } {
        if h.lr[p] == Lr::None {
            continue;
        }
        let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
        let (pw, ph) = ((h.up_w + sx) >> sx, (h.h + sy) >> sy);
        let u = &units[p];
        let (sz, off) = (1usize << h.lr_size[p], 8 >> sy);
        let top = out.y >> sy;
        let mut y = top;
        while y < if out.last { ph } else { out.end >> sy } {
            let end = (((y + off) / (64 >> sy) + 1) * (64 >> sy) - off).min(ph);
            let start = ((y + off) / (64 >> sy) * (64 >> sy)) as isize - off as isize;
            let stop = start + (64 >> sy) as isize - 1;
            let ur = ((y + off) / sz).min(u.rows - 1);
            for uc in 0..u.cols {
                let ty = u.u[ur * u.cols + uc];
                if matches!(ty, Unit::None) {
                    continue;
                }
                let (x, xe) = (uc * sz, if uc + 1 == u.cols { pw } else { (uc + 1) * sz });
                let (w, hh) = (xe - x, end - y);
                for i in 0..hh + 6 {
                    let yy = (y as isize + i as isize - 3).clamp(0, ph as isize - 1);
                    let (from, yy) = if yy < start {
                        (db, yy.max(start - 2))
                    } else if yy > stop {
                        (db, yy.min(stop + 2))
                    } else {
                        (cd, yy)
                    };
                    let row = &from.p[p][yy as usize * from.st[p]..][..pw];
                    let o = &mut k.src[i * SW..][..w + 6];
                    let l = if x > 0 { 0 } else { 3 };
                    let n = (w + 6 - l).min(pw - (x + l - 3));
                    o[l..l + n].copy_from_slice(&row[x + l - 3..][..n]);
                    o[..l].fill(row[0]);
                    o[l + n..].fill(row[pw - 1]);
                }
                let st = cd.st[p];
                let dst = &mut out.p[p][(y - top) * st + x..];
                match ty {
                    Unit::Wiener(c) => wiener(&mut k, &c, dst, st, w, hh, s.bd),
                    Unit::Sgr(set, x) => guided(&mut k, set, x, dst, st, w, hh, s.bd),
                    Unit::None => {}
                }
            }
            y = end;
        }
    }
}

fn wiener(k: &mut Lrw, c: &[[i32; 3]; 2], dst: &mut [u16], st: usize, w: usize, h: usize, bd: u32) {
    let taps = |c: [i32; 3]| [c[0], c[1], c[2], 128 - 2 * (c[0] + c[1] + c[2])];
    let (v, hz) = (taps(c[0]), taps(c[1]));
    let (r0, r1) = if bd == 12 { (5, 9) } else { (3, 11) };
    let off = 1 << (bd + 6 - r0);
    let lim = (1 << (bd + 8 - r0)) - 1 - off;
    for y in 0..h + 6 {
        let s = &k.src[y * SW..][..w + 6];
        let o = &mut k.mid[y * SW..][..w];
        for (o, s) in o.iter_mut().zip(s.windows(7)) {
            let g = |i: usize| s[i] as i32;
            let t = hz[3] * g(3) + hz[2] * (g(2) + g(4)) + hz[1] * (g(1) + g(5)) + hz[0] * (g(0) + g(6));
            *o = ((t + (1 << r0 >> 1)) >> r0).clamp(-off, lim);
        }
    }
    let max = (1 << bd) - 1;
    for y in 0..h {
        let r: [&[i32]; 7] = core::array::from_fn(|i| &k.mid[(y + i) * SW..][..w]);
        let o = &mut dst[y * st..][..w];
        for x in 0..w {
            let t = v[3] * r[3][x] + v[2] * (r[2][x] + r[4][x]) + v[1] * (r[1][x] + r[5][x]) + v[0] * (r[0][x] + r[6][x]);
            o[x] = ((t + (1 << r1 >> 1)) >> r1).clamp(0, max) as u16;
        }
    }
}

/// Filtro autoguidato: medie su riquadri di raggio 2 (righe alterne) e 1.
#[allow(clippy::too_many_arguments)]
fn guided(k: &mut Lrw, set: usize, xq: [i32; 2], dst: &mut [u16], st: usize, w: usize, h: usize, bd: u32) {
    let par = &SGR[set];
    for pass in 0..2 {
        let (r, eps) = (par[2 * pass] as usize, par[2 * pass + 1] as u32);
        if r == 0 {
            continue;
        }
        let side = 2 * r + 1;
        let n = (side * side) as u32;
        let n2e = n * n * eps;
        let s = ((1 << 20) + n2e / 2) / n2e;
        let one = (4096 + n / 2) / n;
        let sh = bd - 8;
        // riga i di A e B = riga i - 1 del riquadro; colonna j idem
        let mut i = 0;
        while i < h + 2 {
            let base = (i + 2 - r) * SW + 2 - r;
            let (mut sq, mut su) = ([0u32; SW], [0u32; SW]);
            for y in 0..side {
                let row = &k.src[base + y * SW..][..w + 2 + 2 * r];
                for ((q, u), &c) in sq.iter_mut().zip(&mut su).zip(row) {
                    *q += c as u32 * c as u32;
                    *u += c as u32;
                }
            }
            let (qa, qb) = k.a.split_at_mut(1);
            let (oa, ob) = (&mut qa[0][i * SW..][..w + 2], &mut qb[0][i * SW..][..w + 2]);
            for j in 0..w + 2 {
                let (mut a, mut b) = (0, 0);
                for x in j..j + side {
                    a += sq[x];
                    b += su[x];
                }
                let a = (a + (1 << (2 * sh) >> 1)) >> (2 * sh);
                let d = (b + (1 << sh >> 1)) >> sh;
                let p = (a * n).saturating_sub(d * d);
                let z = (p.wrapping_mul(s).wrapping_add(1 << 19)) >> 20;
                let a2 = if z >= 255 {
                    256
                } else if z == 0 {
                    1
                } else {
                    ((z << 8) + z / 2) / (z + 1)
                };
                oa[j] = a2 as i32;
                ob[j] = ((256 - a2).wrapping_mul(b).wrapping_mul(one).wrapping_add(2048) >> 12) as i32;
            }
            i += 2 - pass;
        }
        for y in 0..h {
            let src = &k.src[(y + 3) * SW + 3..][..w];
            let out = &mut k.flt[pass][y * 384..][..w];
            let row = |t: usize, d: usize| &k.a[t][(y + d) * SW..][..w + 2];
            if pass == 0 && y & 1 != 0 {
                let (a, b) = (row(0, 1), row(1, 1));
                for x in 0..w {
                    let f = |a: &[i32]| 6 * a[x + 1] + 5 * (a[x] + a[x + 2]);
                    out[x] = (f(a) * src[x] as i32 + f(b) + 128) >> 8;
                }
                continue;
            }
            let (a0, a1, a2) = (row(0, 0), row(0, 1), row(0, 2));
            let (b0, b1, b2) = (row(1, 0), row(1, 1), row(1, 2));
            for x in 0..w {
                let f = |t: &[i32], m: &[i32], u: &[i32]| {
                    if pass == 0 {
                        6 * (t[x + 1] + u[x + 1]) + 5 * (t[x] + t[x + 2] + u[x] + u[x + 2])
                    } else {
                        4 * (t[x + 1] + u[x + 1] + m[x] + m[x + 1] + m[x + 2]) + 3 * (t[x] + t[x + 2] + u[x] + u[x + 2])
                    }
                };
                out[x] = (f(a0, a1, a2) * src[x] as i32 + f(b0, b1, b2) + 256) >> 9;
            }
        }
    }
    let (w0, w1) = (xq[0], xq[1]);
    let w2 = 128 - w0 - w1;
    let max = (1 << bd) - 1;
    for y in 0..h {
        let src = &k.src[(y + 3) * SW + 3..][..w];
        let (f0, f1) = (&k.flt[0][y * 384..][..w], &k.flt[1][y * 384..][..w]);
        let o = &mut dst[y * st..][..w];
        for x in 0..w {
            let u = (src[x] as i32) << 4;
            let v = w1 * u + w0 * if par[0] > 0 { f0[x] } else { u } + w2 * if par[2] > 0 { f1[x] } else { u };
            o[x] = ((v + 1024) >> 11).clamp(0, max) as u16;
        }
    }
}
