//! Sintesi della grana di pellicola (sezione 7.18.3).
use super::obu::{Grain, Seq};
use super::tab::GAUSS;
use super::Pic;
use alloc::{vec, vec::Vec};

struct Rng(u16);

impl Rng {
    fn get(&mut self, n: u32) -> usize {
        let r = self.0;
        let b = (r ^ r >> 1 ^ r >> 3 ^ r >> 12) & 1;
        self.0 = r >> 1 | b << 15;
        (self.0 >> (16 - n)) as usize & ((1 << n) - 1)
    }
}

fn round2(v: i32, n: u32) -> i32 {
    (v + (1 << n >> 1)) >> n
}

const GW: usize = 82;

fn table(pts: &[(u8, u8)]) -> [i32; 257] {
    let mut t = [0; 257];
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else { return t };
    t[..first.0 as usize].fill(first.1 as i32);
    for p in pts.windows(2) {
        let (dx, dy) = (p[1].0 as i32 - p[0].0 as i32, p[1].1 as i32 - p[0].1 as i32);
        let d = dy * ((65536 + (dx >> 1)) / dx);
        for x in 0..dx {
            t[(p[0].0 as i32 + x) as usize] = p[0].1 as i32 + ((x * d + 32768) >> 16);
        }
    }
    t[last.0 as usize..].fill(last.1 as i32);
    t
}

/// Aggiunge la grana a un'immagine `w`×`h`.
pub fn apply(g: &Grain, s: &Seq, pic: &mut Pic) {
    let (w, h, bd) = (pic.w, pic.h, s.bd);
    let mid = 128 << (bd - 8);
    let (lo, hi) = (-mid, (256 << (bd - 8)) - 1 - mid);
    let planes = if s.mono { 1 } else { 3 };
    let on = |p: usize| if p == 0 { !g.y.is_empty() } else { g.cfl || !g.uv[p - 1].is_empty() };
    // Campioni di grana di ogni piano.
    let mut grain: [Vec<i32>; 3] = core::array::from_fn(|_| vec![0; GW * 73]);
    for p in 0..planes {
        if !on(p) {
            continue;
        }
        let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
        let (gw, gh) = (if sx > 0 { 44 } else { 82 }, if sy > 0 { 38 } else { 73 });
        let mut rng = Rng(g.seed ^ [0, 0xb524, 0x49d8][p]);
        let (luma, own) = grain.split_at_mut(p.max(1));
        let (cur, luma) = if p == 0 { (&mut luma[0], &[][..]) } else { (&mut own[0], &luma[0][..]) };
        for y in 0..gh {
            for v in &mut cur[y * GW..][..gw] {
                *v = round2(GAUSS[rng.get(11)] as i32, 12 - bd + g.scale_shift);
            }
        }
        let c: &[i8] = if p == 0 { &g.ar_y } else { &g.ar_uv[p - 1] };
        let lag = g.lag;
        let n = 2 * lag * (lag + 1);
        for y in 3..gh {
            for x in 3..gw - 3 {
                let mut sum = 0;
                for (i, &c) in c[..n].iter().enumerate() {
                    let (dy, dx) = (i / (2 * lag + 1), i % (2 * lag + 1));
                    sum += cur[(y + dy - lag) * GW + x + dx - lag] * c as i32;
                }
                if p > 0 && !g.y.is_empty() {
                    let at = (((y - 3) << sy) + 3) * GW + ((x - 3) << sx) + 3;
                    let mut l = 0;
                    for i in 0..=sy {
                        for j in 0..=sx {
                            l += luma[at + i * GW + j];
                        }
                    }
                    sum += round2(l, (sx + sy) as u32) * c[n] as i32;
                }
                let at = y * GW + x;
                cur[at] = (cur[at] + round2(sum, g.ar_shift)).clamp(lo, hi);
            }
        }
    }
    let luts: [[i32; 257]; 3] = core::array::from_fn(|p| table(if p == 0 || g.cfl { &g.y } else { &g.uv[p - 1] }));
    let sh = bd - 8;
    let scale = |p: usize, v: i32| {
        let x = (v >> sh) as usize;
        let t = &luts[p];
        if sh == 0 || x == 255 {
            t[x]
        } else {
            t[x] + round2((t[x + 1] - t[x]) * (v & ((1 << sh) - 1)), sh)
        }
    };
    let (min, ymax, cmax) = if g.clip { (16 << sh, 235 << sh, if s.matrix == 0 { 235 } else { 240 } << sh) } else { (0, (256 << sh) - 1, (256 << sh) - 1) };
    let max = (1 << bd) - 1;
    let mix = |a: i32, b: i32, i: usize, half: bool| {
        let (x, y) = if half { (23, 22) } else { [(27, 17), (17, 27)][i] };
        round2(a * x + b * y, 5).clamp(lo, hi)
    };
    // Strisce di 32 righe di luma; le due in più si fondono con la striscia dopo.
    let sw = w + 64;
    let mut noise: [[Vec<i32>; 3]; 2] = core::array::from_fn(|_| core::array::from_fn(|_| vec![0; sw * 34]));
    for num in 0..h.div_ceil(32) {
        noise.swap(0, 1);
        let [cur, prev] = &mut noise;
        let mut rng = Rng(g.seed ^ ((num * 37 + 178) as u16 & 255) << 8 ^ ((num * 173 + 105) as u16 & 255));
        for x in (0..w.div_ceil(2)).step_by(16) {
            let r = rng.get(8);
            let (ox, oy) = (r >> 4, r & 15);
            for p in 0..planes {
                let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
                let o = |v: usize, ss: usize| if ss > 0 { 6 + v } else { 9 + v * 2 };
                let (gx, gy) = (o(ox, sx), o(oy, sy));
                let dx = x * 2 >> sx;
                for i in 0..34 >> sy {
                    let from = &grain[p][(gy + i) * GW + gx..][..34 >> sx];
                    let to = &mut cur[p][i * sw + dx..][..34 >> sx];
                    let n = if g.overlap && x > 0 { 2 >> sx } else { 0 };
                    for j in 0..n {
                        to[j] = mix(to[j], from[j], j, sx > 0);
                    }
                    to[n..].copy_from_slice(&from[n..]);
                }
            }
        }
        // Croma prima: serve la luma senza grana.
        for p in (0..planes).rev() {
            if !on(p) {
                continue;
            }
            let (sx, sy) = if p > 0 { (s.ssx, s.ssy) } else { (0, 0) };
            let (pw, ph) = ((w + sx) >> sx, (h + sy) >> sy);
            let y0 = num * 32 >> sy;
            let (lst, st) = (pic.st[0], pic.st[p]);
            let (l, q) = pic.p.split_at_mut(1);
            for i in 0..(32 >> sy).min(ph - y0) {
                let y = y0 + i;
                let blend = g.overlap && num > 0 && i < 2 >> sy;
                let pick = |x: usize| {
                    let v = cur[p][i * sw + x];
                    if blend {
                        mix(prev[p][(i + (32 >> sy)) * sw + x], v, i, sy > 0)
                    } else {
                        v
                    }
                };
                if p == 0 {
                    for (x, o) in l[0][y * st..][..pw].iter_mut().enumerate() {
                        let v = *o as i32;
                        *o = (v + round2(scale(0, v) * pick(x), g.scaling)).clamp(min, ymax) as u16;
                    }
                    continue;
                }
                let lr = &l[0][(y << sy) * lst..][..w];
                let m = &g.mult[p - 1];
                for (x, o) in q[p - 1][y * st..][..pw].iter_mut().enumerate() {
                    let v = *o as i32;
                    let lx = x << sx;
                    let mut a = lr[lx] as i32;
                    if sx > 0 {
                        a = (a + lr[(lx + 1).min(w - 1)] as i32 + 1) >> 1;
                    }
                    if !g.cfl {
                        a = (((a * m[1] + v * m[0]) >> 6) + (m[2] << sh)).clamp(0, max);
                    }
                    *o = (v + round2(scale(p, a) * pick(x), g.scaling)).clamp(min, cmax) as u16;
                }
            }
        }
    }
}
