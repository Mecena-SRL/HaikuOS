//! VP9: filtro di deblocking dopo la ricostruzione del fotogramma.
//! Maschere dei bordi e ordine delle passate seguono libvpx (BSD-3-Clause, vedi prisma/data/NOTICE-vp9.txt).
use super::recon::Pic;
use super::tile::{uv_tx, Mi, BH, BW};
use super::Hdr;

const LEFT_TX: [u64; 4] = [!0, !0, 0x5555_5555_5555_5555, 0x1111_1111_1111_1111];
const ABOVE_TX: [u64; 4] = [!0, !0, 0x00ff_00ff_00ff_00ff, 0x0000_00ff_0000_00ff];
const LEFT_TX_UV: [u16; 4] = [0xffff, 0xffff, 0x5555, 0x1111];
const ABOVE_TX_UV: [u16; 4] = [0xffff, 0xffff, 0x0f0f, 0x000f];

/// Rettangolo w×h nell'angolo di una griglia larga `row`.
const fn rect(w: usize, h: usize, row: usize) -> u64 {
    let mut m = 0;
    let mut r = 0;
    while r < h {
        m |= ((1u64 << w) - 1) << (r * row);
        r += 1;
    }
    m
}

/// Bordi di un superblocco: indice 0 = 4 pixel, 1 = 8, 2 = 16 (e più).
struct Masks {
    left: [u64; 4],
    above: [u64; 4],
    int: u64,
    left_uv: [u16; 4],
    above_uv: [u16; 4],
    int_uv: u16,
    lvl: [u8; 64],
}

/// Soglie di un livello.
#[derive(Clone, Copy, Default)]
struct Lim {
    lim: i32,
    mblim: i32,
    hev: i32,
}

fn levels(h: &Hdr) -> [[[u8; 2]; 4]; 8] {
    let base = h.lf_level as i32;
    let sc = 1 << (base >> 5);
    core::array::from_fn(|s| {
        let mut l = base;
        if let (true, Some(v)) = (h.seg.enabled, h.seg.data[s][1]) {
            l = if h.seg.abs { v } else { base + v }.clamp(0, 63);
        }
        core::array::from_fn(|r| {
            core::array::from_fn(|m| {
                if !h.lf_delta {
                    return l as u8;
                }
                let mode = if r > 0 { h.mode_delta[m] as i32 } else { 0 };
                (l + (h.ref_delta[r] as i32 + mode) * sc).clamp(0, 63) as u8
            })
        })
    })
}

pub fn frame(pic: &mut Pic, mi: &[Mi], rows: usize, cols: usize, h: &Hdr) {
    let lv = levels(h);
    let sharp = h.sharpness as i32;
    let lims: [Lim; 64] = core::array::from_fn(|l| {
        let l = l as i32;
        let mut lim = l >> ((sharp > 0) as i32 + (sharp > 4) as i32);
        if sharp > 0 {
            lim = lim.min(9 - sharp);
        }
        let lim = lim.max(1);
        Lim { lim, mblim: 2 * (l + 2) + lim, hev: l >> 4 }
    });
    for r in (0..rows).step_by(8) {
        for c in (0..cols).step_by(8) {
            let mut m = Masks { left: [0; 4], above: [0; 4], int: 0, left_uv: [0; 4], above_uv: [0; 4], int_uv: 0, lvl: [0; 64] };
            build(&mut m, mi, rows, cols, r, c, &lv);
            adjust(&mut m, rows - r, cols - c, c);
            luma(pic, &m, r, c, (rows - r).min(8), &lims);
            chroma(pic, &m, r, c, (rows - r).min(8), &lims);
        }
    }
}

fn build(m: &mut Masks, mi: &[Mi], rows: usize, cols: usize, r0: usize, c0: usize, lv: &[[[u8; 2]; 4]; 8]) {
    let mut done = 0u64;
    for r in 0..8.min(rows - r0) {
        for c in 0..8.min(cols - c0) {
            let sh = r * 8 + c;
            if done >> sh & 1 != 0 {
                continue;
            }
            let k = &mi[(r0 + r) * cols + c0 + c];
            let (w, h) = (BW[k.bs as usize] as usize, BH[k.bs as usize] as usize);
            let size = rect(w, h, 8);
            done |= size << sh;
            let l = lv[k.seg as usize & 7][k.rf[0].max(0) as usize & 3][(k.inter() && k.mode != super::probs::ZERO) as usize];
            if l == 0 {
                continue;
            }
            for y in r..(r + h).min(8) {
                m.lvl[y * 8 + c..][..w.min(8 - c)].fill(l);
            }
            let tx = k.tx as usize & 3;
            let quiet = k.skip && k.inter();
            m.above[tx] |= rect(w, 1, 8) << sh;
            m.left[tx] |= rect(1, h, 8) << sh;
            if !quiet {
                m.above[tx] |= (size & ABOVE_TX[tx]) << sh;
                m.left[tx] |= (size & LEFT_TX[tx]) << sh;
                if tx == 0 {
                    m.int |= size << sh;
                }
            }
            // la crominanza segue il primo blocco di ogni 16×16
            if (r | c) & 1 != 0 {
                continue;
            }
            let (w, h, sh) = (w.div_ceil(2), h.div_ceil(2), r / 2 * 4 + c / 2);
            let size = rect(w, h, 4) as u16;
            let tx = uv_tx(k.bs, k.tx) as usize;
            m.above_uv[tx] |= (rect(w, 1, 4) as u16) << sh;
            m.left_uv[tx] |= (rect(1, h, 4) as u16) << sh;
            if !quiet {
                m.above_uv[tx] |= (size & ABOVE_TX_UV[tx]) << sh;
                m.left_uv[tx] |= (size & LEFT_TX_UV[tx]) << sh;
                if tx == 0 {
                    m.int_uv |= size << sh;
                }
            }
        }
    }
}

/// `rows`/`cols`: quanti 8×8 restano fino al bordo del fotogramma.
fn adjust(m: &mut Masks, rows: usize, cols: usize, c0: usize) {
    const LB: u64 = 0x1111_1111_1111_1111;
    const AB: u64 = 0x0000_00ff_0000_00ff;
    m.left[2] |= m.left[3];
    m.above[2] |= m.above[3];
    m.left_uv[2] |= m.left_uv[3];
    m.above_uv[2] |= m.above_uv[3];
    // sui bordi dei 32×32 anche i 4×4 usano il filtro da 8
    m.left[1] |= m.left[0] & LB;
    m.left[0] &= !LB;
    m.above[1] |= m.above[0] & AB;
    m.above[0] &= !AB;
    m.left_uv[1] |= m.left_uv[0] & 0x1111;
    m.left_uv[0] &= !0x1111;
    m.above_uv[1] |= m.above_uv[0] & 0x000f;
    m.above_uv[0] &= !0x000f;
    if rows < 8 {
        let y = (1u64 << (rows * 8)) - 1;
        let uv = ((1u32 << (rows.div_ceil(2) * 4)) - 1) as u16;
        for i in 0..3 {
            m.left[i] &= y;
            m.above[i] &= y;
            m.left_uv[i] &= uv;
            m.above_uv[i] &= uv;
        }
        m.int &= y;
        m.int_uv &= uv;
        // l'ultima riga di crominanza è alta 4: il filtro da 16 non ci sta
        let far = match rows {
            1 => 0xffff,
            5 => 0xff00,
            _ => 0,
        };
        m.above_uv[1] |= m.above_uv[2] & far;
        m.above_uv[2] &= !far;
    }
    if cols < 8 {
        let y = ((1u64 << cols) - 1) * 0x0101_0101_0101_0101;
        let uv = ((1u16 << cols.div_ceil(2)) - 1) * 0x1111;
        for i in 0..3 {
            m.left[i] &= y;
            m.above[i] &= y;
            m.left_uv[i] &= uv;
            m.above_uv[i] &= uv;
        }
        m.int &= y;
        m.int_uv &= ((1u16 << (cols / 2)) - 1) * 0x1111;
        let far = match cols {
            1 => 0xffff,
            5 => 0xcccc,
            _ => 0,
        };
        m.left_uv[1] |= m.left_uv[2] & far;
        m.left_uv[2] &= !far;
    }
    if c0 == 0 {
        for i in 0..3 {
            m.left[i] &= 0xfefe_fefe_fefe_fefe;
            m.left_uv[i] &= 0xeeee;
        }
    }
}

/// Una riga di 8×8 di un piano: i bordi in `e` (4, 8, 16) e quelli interni dei 4×4.
#[allow(clippy::too_many_arguments)]
fn line(d: &mut [u8], at: usize, st: usize, vert: bool, e: [u64; 3], int: u64, lvl: impl Fn(usize) -> u8, lims: &[Lim; 64]) {
    let mut any = e[0] | e[1] | e[2] | int;
    while any != 0 {
        let c = any.trailing_zeros() as usize;
        any &= any - 1;
        let l = &lims[lvl(c) as usize & 63];
        let p = at + c * 8;
        for (k, &m) in e.iter().enumerate() {
            if m >> c & 1 != 0 {
                edge(d, p, st, vert, k, l);
            }
        }
        if int >> c & 1 != 0 {
            edge(d, if vert { p + 4 } else { p + 4 * st }, st, vert, 0, l);
        }
    }
}

fn luma(pic: &mut Pic, m: &Masks, r0: usize, c0: usize, n: usize, lims: &[Lim; 64]) {
    let st = pic.stride[0];
    let at = r0 * 8 * st + c0 * 8;
    for (vert, e) in [(true, &m.left), (false, &m.above)] {
        for r in 0..n {
            let row = |v: u64| v >> (r * 8) & 0xff;
            let top = !vert && r0 + r == 0;
            let k = if top { [0; 3] } else { [row(e[0]), row(e[1]), row(e[2])] };
            line(&mut pic.p[0], at + r * 8 * st, st, vert, k, row(m.int), |c| m.lvl[r * 8 + c], lims);
        }
    }
}

fn chroma(pic: &mut Pic, m: &Masks, r0: usize, c0: usize, n: usize, lims: &[Lim; 64]) {
    let st = pic.stride[1];
    let at = r0 * 4 * st + c0 * 4;
    for p in 1..3 {
        for (vert, e) in [(true, &m.left_uv), (false, &m.above_uv)] {
            for r in 0..n.div_ceil(2) {
                let row = |v: u16| (v >> (r * 4) & 0xf) as u64;
                let top = !vert && r0 + r == 0;
                let k = if top { [0; 3] } else { [row(e[0]), row(e[1]), row(e[2])] };
                // con un numero dispari di righe l'ultima non ha il bordo interno
                let int = if !vert && 2 * r + 1 == n && n < 8 { 0 } else { row(m.int_uv) };
                line(&mut pic.p[p], at + r * 8 * st, st, vert, k, int, |c| m.lvl[r * 16 + c * 2], lims);
            }
        }
    }
}

/// Un bordo lungo 8 pixel. `kind`: 0 = filtro da 4, 1 = da 8, 2 = da 16.
fn edge(d: &mut [u8], at: usize, st: usize, vert: bool, kind: usize, l: &Lim) {
    let (step, next) = if vert { (1, st) } else { (st, 1) };
    let side = if kind == 2 { 8 } else { 4 };
    let from = at - side * step;
    let d = &mut d[from..];
    if vert {
        for i in 0..8 {
            let s = &mut d[i * next..][..2 * side];
            if side == 8 {
                px16(s, 1, l);
            } else {
                px8(s, 1, kind == 1, l);
            }
        }
    } else {
        // trasposto in un quadrato: così i pixel di ogni colonna stanno vicini
        let mut t = [0u8; 128];
        for k in 0..2 * side {
            for (i, &v) in d[k * step..][..8].iter().enumerate() {
                t[i * 16 + k] = v;
            }
        }
        for s in t.chunks_exact_mut(16) {
            if side == 8 {
                px16(s, 1, l);
            } else {
                px8(s, 1, kind == 1, l);
            }
        }
        for k in 1..2 * side - 1 {
            for (i, o) in d[k * step..][..8].iter_mut().enumerate() {
                *o = t[i * 16 + k];
            }
        }
    }
}

#[inline(always)]
fn diff(a: i32, b: i32) -> i32 {
    (a - b).abs()
}

/// Otto campioni attraverso il bordo: vero se il bordo va filtrato.
#[inline(always)]
fn active(v: &[i32; 8], l: &Lim) -> bool {
    diff(v[3], v[4]) * 2 + diff(v[2], v[5]) / 2 <= l.mblim
        && diff(v[2], v[3]) <= l.lim
        && diff(v[5], v[4]) <= l.lim
        && diff(v[1], v[2]) <= l.lim
        && diff(v[6], v[5]) <= l.lim
        && diff(v[0], v[1]) <= l.lim
        && diff(v[7], v[6]) <= l.lim
}

#[inline(always)]
fn flat(v: &[i32; 8]) -> bool {
    (0..3).all(|i| diff(v[i], v[3]) <= 1 && diff(v[7 - i], v[4]) <= 1)
}

#[inline(always)]
fn px8(d: &mut [u8], st: usize, wide: bool, l: &Lim) {
    let v: [i32; 8] = core::array::from_fn(|i| d[i * st] as i32);
    if !active(&v, l) {
        return;
    }
    if wide && flat(&v) {
        smooth8(d, st, &v);
    } else {
        narrow(d, st, &v, l);
    }
}

#[inline(always)]
fn smooth8(d: &mut [u8], st: usize, v: &[i32; 8]) {
    // somma mobile su sette campioni con i bordi ripetuti
    let mut s = 3 * v[0] + v[1] + v[2] + v[3] + v[4] + 4;
    for i in 1..7 {
        d[i * st] = ((s + v[i]) >> 3) as u8;
        s += v[(i + 4).min(7)] - v[i.saturating_sub(3)];
    }
}

#[inline(always)]
fn narrow(d: &mut [u8], st: usize, v: &[i32; 8], l: &Lim) {
    let c = |x: i32| x.clamp(-128, 127);
    let hev = diff(v[2], v[3]) > l.hev || diff(v[5], v[4]) > l.hev;
    let (p1, p0, q0, q1) = (v[2] - 128, v[3] - 128, v[4] - 128, v[5] - 128);
    let f = c(if hev { c(p1 - q1) } else { 0 } + 3 * (q0 - p0));
    let (f1, f2) = (c(f + 4) >> 3, c(f + 3) >> 3);
    d[4 * st] = (c(q0 - f1) + 128) as u8;
    d[3 * st] = (c(p0 + f2) + 128) as u8;
    if !hev {
        let f = (f1 + 1) >> 1;
        d[5 * st] = (c(q1 - f) + 128) as u8;
        d[2 * st] = (c(p1 + f) + 128) as u8;
    }
}

#[inline(always)]
fn px16(d: &mut [u8], st: usize, l: &Lim) {
    let v: [i32; 8] = core::array::from_fn(|i| d[(i + 4) * st] as i32);
    if !active(&v, l) {
        return;
    }
    if !flat(&v) {
        narrow(&mut d[4 * st..], st, &v, l);
        return;
    }
    let w: [i32; 16] = core::array::from_fn(|i| d[i * st] as i32);
    if !(0..4).all(|i| diff(w[i], w[7]) <= 1 && diff(w[15 - i], w[8]) <= 1) {
        smooth8(&mut d[4 * st..], st, &v);
        return;
    }
    let mut s = 7 * w[0] + w[1..9].iter().sum::<i32>() + 8;
    for i in 1..15 {
        d[i * st] = ((s + w[i]) >> 4) as u8;
        s += w[(i + 8).min(15)] - w[i.saturating_sub(7)];
    }
}
