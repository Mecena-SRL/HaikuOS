//! CELT (RFC 6716 §4.3, con le correzioni di RFC 8251), in virgola mobile come libopus:
//! energia grossa/fine, allocazione, TF, PVQ con spreading, stereo intensità/doppio,
//! anti-collasso, IMDCT con finestra di 2,5 ms, postfiltro a pettine e de-enfasi.
//! Perdita: solo l'occultamento a rumore (energie che decadono).
use super::rc::{ilog, Rc};
use super::tab::*;
use crate::audio::math::{cos, exp2, sqrt};
use alloc::{vec, vec::Vec};
use core::f32::consts::PI;

const NB: usize = 21;
const BUF: usize = 2048;
const OV: usize = 120;
const PREEMPH: f32 = 0.850_006_1;
const TRIM: [u8; 11] = [126, 124, 119, 109, 87, 41, 19, 9, 4, 2, 0];
const SPREAD: [u8; 4] = [25, 23, 2, 0];
const TAPSET: [u8; 3] = [2, 1, 0];
const TF_SEL: [[i8; 8]; 4] = [[0, -1, 0, -1, 0, -1, 0, -1], [0, -1, 0, -2, 1, 0, 1, -1], [0, -2, 0, -3, 2, 0, 1, -1], [0, -2, 0, -3, 3, 0, 1, -1]];
const LOG2_FRAC: [u8; 24] = [0, 8, 13, 16, 19, 21, 23, 24, 26, 27, 28, 29, 30, 31, 32, 32, 33, 34, 34, 35, 36, 36, 37, 37];
const E_MEANS: [f32; 21] = [6.4375, 6.25, 5.75, 5.3125, 5.0625, 4.8125, 4.5, 4.375, 4.875, 4.6875, 4.5625, 4.4375, 4.875, 4.625, 4.3125, 4.5, 4.375, 4.625, 4.75, 4.4375, 3.75];
const PRED: [f32; 4] = [29440. / 32768., 26112. / 32768., 21248. / 32768., 16384. / 32768.];
const BETA: [f32; 4] = [30147. / 32768., 22282. / 32768., 12124. / 32768., 6554. / 32768.];

/// U(N,K) di PVQ (combinazioni), righe min(N,K) ≤ 14: calcolata a tempo di compilazione.
const PVQ_U: [[u32; 178]; 15] = {
    let mut u = [[0u32; 178]; 15];
    u[0][0] = 1;
    let mut r = 1;
    while r < 15 {
        let mut c = r;
        while c < 178 {
            let a = u[r - 1][c];
            let b = if c > r { u[r][c - 1] } else { u[c - 1][r] };
            let d = if c > r - 1 { u[r - 1][c - 1] } else { u[c - 1][r - 1] };
            u[r][c] = a.wrapping_add(b).wrapping_add(d);
            c += 1;
        }
        r += 1;
    }
    u
};

fn pvq_u(n: usize, k: usize) -> u32 {
    PVQ_U.get(n.min(k)).map_or(u32::MAX, |r| r[n.max(k).min(177)])
}

fn eb(i: usize) -> usize {
    EBANDS[i] as usize
}

fn lcg(s: u32) -> u32 {
    s.wrapping_mul(1664525).wrapping_add(1013904223)
}

fn frac_mul16(a: i32, b: i32) -> i32 {
    (16384 + (a as i16 as i32) * (b as i16 as i32)) >> 15
}

fn bitexact_cos(x: i32) -> i32 {
    let x2 = (4096 + x * x) >> 13;
    1 + (32767 - x2) + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2)))
}

fn log2tan(isin: i32, icos: i32) -> i32 {
    let (lc, ls) = (ilog(icos as u32), ilog(isin as u32));
    let (c, s) = (icos << (15 - lc), isin << (15 - ls));
    (ls - lc) * 2048 + frac_mul16(s, frac_mul16(s, -2597) + 7932) - frac_mul16(c, frac_mul16(c, -2597) + 7932)
}

fn isqrt(mut v: u32) -> u32 {
    let (mut g, mut sh) = (0u32, (ilog(v) - 1) >> 1);
    let mut b = 1u32 << sh;
    loop {
        let t = ((g << 1) + b) << sh;
        if t <= v { g += b; v -= t }
        b >>= 1;
        if sh == 0 { return g }
        sh -= 1;
    }
}

fn renorm(x: &mut [f32], gain: f32) {
    let e = 1e-15 + x.iter().map(|v| v * v).sum::<f32>();
    let g = gain / sqrt(e);
    x.iter_mut().for_each(|v| *v *= g);
}

fn haar1(x: &mut [f32], n0: usize, stride: usize) {
    for i in 0..stride {
        for j in 0..n0 >> 1 {
            let (a, b) = (x[stride * 2 * j + i] * 0.707_106_77, x[stride * (2 * j + 1) + i] * 0.707_106_77);
            x[stride * 2 * j + i] = a + b;
            x[stride * (2 * j + 1) + i] = a - b;
        }
    }
}

const ORDERY: [usize; 30] = [1, 0, 3, 0, 2, 1, 7, 0, 4, 3, 6, 1, 5, 2, 15, 0, 8, 7, 12, 3, 11, 4, 14, 1, 9, 6, 13, 2, 10, 5];

/// Riordino Hadamard: `inv` falso = deinterleave, vero = interleave.
fn hadamard(x: &mut [f32], n0: usize, stride: usize, had: bool, inv: bool) {
    let mut t = vec![0f32; n0 * stride];
    for i in 0..stride {
        let o = if had { ORDERY[stride - 2 + i] } else { i };
        for j in 0..n0 {
            if inv { t[j * stride + i] = x[o * n0 + j] } else { t[o * n0 + j] = x[j * stride + i] }
        }
    }
    x[..n0 * stride].copy_from_slice(&t);
}

fn exp_rot1(x: &mut [f32], len: usize, stride: usize, c: f32, s: f32) {
    for i in 0..len - stride {
        let (a, b) = (x[i], x[i + stride]);
        x[i + stride] = c * b + s * a;
        x[i] = c * a - s * b;
    }
    if len > 2 * stride {
        for i in (0..len - 2 * stride).rev() {
            let (a, b) = (x[i], x[i + stride]);
            x[i + stride] = c * b + s * a;
            x[i] = c * a - s * b;
        }
    }
}

fn exp_rotation(x: &mut [f32], len: usize, stride: usize, k: usize, spread: usize) {
    if 2 * k >= len || spread == 0 {
        return;
    }
    let f = [15, 10, 5][spread - 1];
    let gain = len as f32 / (len + f * k) as f32;
    let th = 0.5 * gain * gain;
    let (c, s) = (cos(0.5 * PI * th), cos(0.5 * PI * (1.0 - th)));
    let mut s2 = 0;
    if len >= 8 * stride {
        s2 = 1;
        while (s2 * s2 + s2) * stride + (stride >> 2) < len {
            s2 += 1;
        }
    }
    let l = len / stride;
    for i in 0..stride {
        let x = &mut x[i * l..(i + 1) * l];
        if s2 != 0 { exp_rot1(x, l, s2, s, c) }
        exp_rot1(x, l, 1, c, s);
    }
}

/// Decodifica PVQ (CWRS) di K impulsi su N posizioni, normalizzata a `gain`; maschera di collasso.
fn alg_unquant(x: &mut [f32], n: usize, k: usize, spread: usize, b: usize, rc: &mut Rc, gain: f32) -> u32 {
    let mut iy = [0i32; 176];
    let mut i = rc.uint(pvq_u(n, k).wrapping_add(pvq_u(n, k + 1)));
    let (mut nn, mut kk, mut yy, mut p) = (n, k, 0f32, 0usize);
    while nn > 2 {
        let val;
        if kk >= nn {
            let pp = pvq_u(nn, kk + 1);
            let s = if i >= pp { i -= pp; -1 } else { 0 };
            let k0 = kk;
            let q = pvq_u(nn, nn);
            let mut pv;
            if q > i {
                kk = nn;
                loop {
                    kk -= 1;
                    pv = pvq_u(kk, nn);
                    if pv <= i { break }
                }
            } else {
                pv = pvq_u(nn, kk);
                while pv > i {
                    kk -= 1;
                    pv = pvq_u(nn, kk);
                }
            }
            i -= pv;
            val = (k0 as i32 - kk as i32 + s) ^ s;
        } else {
            let pv = pvq_u(kk, nn);
            let q = pvq_u(kk + 1, nn);
            if pv <= i && i < q {
                i -= pv;
                val = 0;
            } else {
                let s = if i >= q { i -= q; -1 } else { 0 };
                let k0 = kk;
                let mut pv;
                loop {
                    kk -= 1;
                    pv = pvq_u(kk, nn);
                    if pv <= i { break }
                }
                i -= pv;
                val = (k0 as i32 - kk as i32 + s) ^ s;
            }
        }
        iy[p] = val;
        p += 1;
        yy += (val * val) as f32;
        nn -= 1;
    }
    let pp = 2 * kk as u32 + 1;
    let s = if i >= pp { i -= pp; -1 } else { 0 };
    let k0 = kk;
    kk = ((i + 1) >> 1) as usize;
    if kk != 0 { i -= 2 * kk as u32 - 1 }
    iy[p] = (k0 as i32 - kk as i32 + s) ^ s;
    let s = -(i as i32);
    iy[p + 1] = (kk as i32 + s) ^ s;
    yy += (iy[p] * iy[p] + iy[p + 1] * iy[p + 1]) as f32;
    let g = gain / sqrt(yy);
    for j in 0..n {
        x[j] = g * iy[j] as f32;
    }
    exp_rotation(x, n, b, k, spread);
    if b <= 1 {
        return 1;
    }
    let n0 = n / b;
    (0..b).fold(0, |m, i| m | ((iy[i * n0..(i + 1) * n0].iter().any(|&v| v != 0) as u32) << i))
}

fn bits2pulses(band: usize, lm: i32, bits: i32) -> i32 {
    let c = &CACHE_BITS[CACHE_INDEX[(lm + 1) as usize * NB + band] as usize..];
    let (mut lo, mut hi) = (0usize, c[0] as usize);
    let bits = bits - 1;
    for _ in 0..6 {
        let mid = (lo + hi + 1) >> 1;
        if c[mid] as i32 >= bits { hi = mid } else { lo = mid }
    }
    if bits - (if lo == 0 { -1 } else { c[lo] as i32 }) <= c[hi] as i32 - bits { lo as i32 } else { hi as i32 }
}

fn pulses2bits(band: usize, lm: i32, q: i32) -> i32 {
    if q == 0 { 0 } else { CACHE_BITS[CACHE_INDEX[(lm + 1) as usize * NB + band] as usize + q as usize] as i32 + 1 }
}

/// Stato condiviso dalle bande (struct band_ctx).
struct Bands<'r, 'a> {
    rc: &'r mut Rc<'a>,
    i: usize,
    intensity: usize,
    spread: usize,
    tf: i32,
    rem: i32,
    seed: u32,
    /// Uscita mono: niente inversione di fase (si annullerebbe nel mix).
    no_inv: bool,
}

/// Risultato di compute_theta.
struct Split {
    inv: bool,
    imid: i32,
    iside: i32,
    delta: i32,
    itheta: i32,
    qalloc: i32,
}

impl Bands<'_, '_> {
    fn theta(&mut self, n: usize, b: &mut i32, bb: usize, b0: usize, lm: i32, stereo: bool, fill: &mut u32) -> Split {
        let i = self.i;
        let pulse_cap = LOGN[i] as i32 + lm * 8;
        let offset = (pulse_cap >> 1) - if stereo && n == 2 { 16 } else { 4 };
        // compute_qn
        let n2 = 2 * n as i32 - 1 - (stereo && n == 2) as i32;
        let num = *b + n2 * offset;
        let qb = (num / n2).min(*b - pulse_cap - 32).min(64);
        let mut qn = if qb < 4 { 1 } else { (([16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048][(qb & 7) as usize] >> (14 - (qb >> 3))) + 1) >> 1 << 1 };
        if stereo && i >= self.intensity {
            qn = 1;
        }
        let tell = self.rc.tell_frac();
        let (mut itheta, mut inv) = (0i32, false);
        if qn != 1 {
            let qn = qn as u32;
            if stereo && n > 2 {
                let (p0, x0) = (3u32, qn / 2);
                let ft = p0 * (x0 + 1) + x0;
                let fs = self.rc.decode(ft);
                let x = if fs < (x0 + 1) * p0 { fs / p0 } else { x0 + 1 + (fs - (x0 + 1) * p0) };
                let (fl, fh) = if x <= x0 { (p0 * x, p0 * (x + 1)) } else { (x - 1 - x0 + (x0 + 1) * p0, x - x0 + (x0 + 1) * p0) };
                self.rc.update(fl, fh, ft);
                itheta = x as i32;
            } else if b0 > 1 || stereo {
                itheta = self.rc.uint(qn + 1) as i32;
            } else {
                let h = qn >> 1;
                let ft = (h + 1) * (h + 1);
                let fm = self.rc.decode(ft);
                let (it, fs, fl);
                if fm < (h * (h + 1)) >> 1 {
                    it = (isqrt(8 * fm + 1) - 1) >> 1;
                    fs = it + 1;
                    fl = (it * (it + 1)) >> 1;
                } else {
                    it = (2 * (qn + 1) - isqrt(8 * (ft - fm - 1) + 1)) >> 1;
                    fs = qn + 1 - it;
                    fl = ft - (((qn + 1 - it) * (qn + 2 - it)) >> 1);
                }
                self.rc.update(fl, fl + fs, ft);
                itheta = it as i32;
            }
            itheta = itheta * 16384 / qn as i32;
        } else if stereo {
            inv = *b > 16 && self.rem > 16 && self.rc.bit_logp(2) && !self.no_inv;
        }
        let qalloc = self.rc.tell_frac() - tell;
        *b -= qalloc;
        let (imid, iside, delta) = if itheta == 0 {
            *fill &= (1 << bb) - 1;
            (32767, 0, -16384)
        } else if itheta == 16384 {
            *fill &= ((1 << bb) - 1) << bb;
            (0, 32767, 16384)
        } else {
            let (m, s) = (bitexact_cos(itheta), bitexact_cos(16384 - itheta));
            (m, s, frac_mul16(((n - 1) << 7) as i32, log2tan(s, m)))
        };
        Split { inv, imid, iside, delta, itheta, qalloc }
    }

    fn n1(&mut self, x: &mut [f32], y: Option<&mut [f32]>, lowband_out: Option<&mut [f32]>) -> u32 {
        let one = |x: &mut [f32], me: &mut Self| {
            let mut s = false;
            if me.rem >= 8 {
                s = me.rc.bits(1) != 0;
                me.rem -= 8;
            }
            x[0] = if s { -1.0 } else { 1.0 };
        };
        one(x, self);
        if let Some(y) = y {
            one(y, self);
        }
        if let Some(o) = lowband_out {
            o[0] = x[0];
        }
        1
    }

    fn partition(&mut self, x: &mut [f32], n: usize, mut b: i32, mut bb: usize, lowband: Option<&[f32]>, lm: i32, gain: f32, mut fill: u32) -> u32 {
        let i = self.i;
        let cache = &CACHE_BITS[CACHE_INDEX[(lm + 1) as usize * NB + i] as usize..];
        if lm != -1 && b > cache[cache[0] as usize] as i32 + 12 && n > 2 {
            let n = n >> 1;
            let (xa, ya) = x.split_at_mut(n);
            let lm = lm - 1;
            let b0 = bb;
            if bb == 1 {
                fill = (fill & 1) | (fill << 1);
            }
            bb = (bb + 1) >> 1;
            let sp = self.theta(n, &mut b, bb, b0, lm, false, &mut fill);
            let (mid, side) = (sp.imid as f32 / 32768.0, sp.iside as f32 / 32768.0);
            let mut delta = sp.delta;
            if b0 > 1 && sp.itheta & 0x3fff != 0 {
                if sp.itheta > 8192 { delta -= delta >> (4 - lm) } else { delta = (delta + ((n as i32) << 3 >> (5 - lm))).min(0) }
            }
            let mut mbits = b.min((b - delta) / 2).max(0);
            let mut sbits = b - mbits;
            self.rem -= sp.qalloc;
            let lb2 = lowband.map(|l| &l[n..]);
            let rebal = self.rem;
            let mut cm;
            if mbits >= sbits {
                cm = self.partition(xa, n, mbits, bb, lowband, lm, gain * mid, fill);
                let r = mbits - (rebal - self.rem);
                if r > 24 && sp.itheta != 0 { sbits += r - 24 }
                cm |= self.partition(ya, n, sbits, bb, lb2, lm, gain * side, fill >> bb) << (b0 >> 1);
            } else {
                cm = self.partition(ya, n, sbits, bb, lb2, lm, gain * side, fill >> bb) << (b0 >> 1);
                let r = sbits - (rebal - self.rem);
                if r > 24 && sp.itheta != 16384 { mbits += r - 24 }
                cm |= self.partition(xa, n, mbits, bb, lowband, lm, gain * mid, fill);
            }
            return cm;
        }
        let mut q = bits2pulses(i, lm, b);
        let mut cur = pulses2bits(i, lm, q);
        self.rem -= cur;
        while self.rem < 0 && q > 0 {
            self.rem += cur;
            q -= 1;
            cur = pulses2bits(i, lm, q);
            self.rem -= cur;
        }
        if q != 0 {
            let k = if q < 8 { q } else { (8 + (q & 7)) << ((q >> 3) - 1) } as usize;
            return alg_unquant(x, n, k, self.spread, bb, self.rc, gain);
        }
        let mask = (1u32 << bb) - 1;
        fill &= mask;
        let x = &mut x[..n];
        if fill == 0 {
            x.fill(0.0);
            return 0;
        }
        let cm = match lowband {
            None => {
                for v in x.iter_mut() {
                    self.seed = lcg(self.seed);
                    *v = (self.seed as i32 >> 20) as f32;
                }
                mask
            }
            Some(l) => {
                for (v, l) in x.iter_mut().zip(l) {
                    self.seed = lcg(self.seed);
                    *v = l + if self.seed & 0x8000 != 0 { 1.0 / 256.0 } else { -1.0 / 256.0 };
                }
                fill
            }
        };
        renorm(x, gain);
        cm
    }

    fn band(&mut self, x: &mut [f32], n: usize, b: i32, mut bb: usize, mut lowband: Option<&mut [f32]>, lm: i32, lowband_out: Option<&mut [f32]>, gain: f32, mut fill: u32) -> u32 {
        let (n0, long) = (n, bb == 1);
        let mut nb = n / bb;
        if n == 1 {
            return self.n1(x, None, lowband_out);
        }
        let mut tf = self.tf;
        let recombine = tf.max(0) as usize;
        const BI: [u8; 16] = [0, 1, 1, 1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3];
        for k in 0..recombine {
            if let Some(l) = lowband.as_deref_mut() { haar1(l, n >> k, 1 << k) }
            fill = BI[(fill & 15) as usize] as u32 | (BI[(fill >> 4) as usize] as u32) << 2;
        }
        bb >>= recombine;
        nb <<= recombine;
        let mut tdiv = 0;
        while nb & 1 == 0 && tf < 0 {
            if let Some(l) = lowband.as_deref_mut() { haar1(l, nb, bb) }
            fill |= fill << bb;
            bb <<= 1;
            nb >>= 1;
            tdiv += 1;
            tf += 1;
        }
        let (bb0, nb0) = (bb, nb);
        if bb0 > 1 {
            if let Some(l) = lowband.as_deref_mut() { hadamard(l, nb >> recombine, bb0 << recombine, long, false) }
        }
        let mut cm = self.partition(x, n, b, bb, lowband.as_deref(), lm, gain, fill);
        if bb0 > 1 {
            hadamard(x, nb >> recombine, bb0 << recombine, long, true);
        }
        let (mut nb, mut bb) = (nb0, bb0);
        for _ in 0..tdiv {
            bb >>= 1;
            nb <<= 1;
            cm |= cm >> bb;
            haar1(x, nb, bb);
        }
        const BD: [u8; 16] = [0x00, 0x03, 0x0C, 0x0F, 0x30, 0x33, 0x3C, 0x3F, 0xC0, 0xC3, 0xCC, 0xCF, 0xF0, 0xF3, 0xFC, 0xFF];
        for k in 0..recombine {
            cm = BD[cm as usize] as u32;
            haar1(x, n0 >> k, 1 << k);
        }
        bb <<= recombine;
        if let Some(o) = lowband_out {
            let s = sqrt(n0 as f32);
            for j in 0..n0 {
                o[j] = s * x[j];
            }
        }
        cm & ((1 << bb) - 1)
    }

    fn stereo(&mut self, x: &mut [f32], y: &mut [f32], n: usize, mut b: i32, bb: usize, lowband: Option<&mut [f32]>, lm: i32, lowband_out: Option<&mut [f32]>, mut fill: u32) -> u32 {
        if n == 1 {
            return self.n1(x, Some(y), lowband_out);
        }
        let orig = fill;
        let sp = self.theta(n, &mut b, bb, bb, lm, true, &mut fill);
        let (mid, side) = (sp.imid as f32 / 32768.0, sp.iside as f32 / 32768.0);
        let mut cm;
        if n == 2 {
            let sbits = if sp.itheta != 0 && sp.itheta != 16384 { 8 } else { 0 };
            let mbits = b - sbits;
            let c = sp.itheta > 8192;
            self.rem -= sp.qalloc + sbits;
            let (x2, y2) = if c { (&mut *y, &mut *x) } else { (&mut *x, &mut *y) };
            let sign = if sbits != 0 && self.rc.bits(1) != 0 { -1.0 } else { 1.0 };
            cm = self.band(x2, n, mbits, bb, lowband, lm, lowband_out, 1.0, orig);
            y2[0] = -sign * x2[1];
            y2[1] = sign * x2[0];
            let (a0, a1, b0, b1) = (mid * x[0], mid * x[1], side * y[0], side * y[1]);
            x[0] = a0 - b0;
            y[0] = a0 + b0;
            x[1] = a1 - b1;
            y[1] = a1 + b1;
        } else {
            let mut mbits = b.min((b - sp.delta) / 2).max(0);
            let mut sbits = b - mbits;
            self.rem -= sp.qalloc;
            let rebal = self.rem;
            if mbits >= sbits {
                cm = self.band(x, n, mbits, bb, lowband, lm, lowband_out, 1.0, fill);
                let r = mbits - (rebal - self.rem);
                if r > 24 && sp.itheta != 0 { sbits += r - 24 }
                cm |= self.band(y, n, sbits, bb, None, lm, None, side, fill >> bb);
            } else {
                cm = self.band(y, n, sbits, bb, None, lm, None, side, fill >> bb);
                let r = sbits - (rebal - self.rem);
                if r > 24 && sp.itheta != 16384 { mbits += r - 24 }
                cm |= self.band(x, n, mbits, bb, lowband, lm, lowband_out, 1.0, fill);
            }
            // stereo_merge
            let (mut xp, mut sd) = (0f32, 0f32);
            for j in 0..n {
                xp += y[j] * x[j];
                sd += y[j] * y[j];
            }
            xp *= mid;
            let (el, er) = (mid * mid + sd - 2.0 * xp, mid * mid + sd + 2.0 * xp);
            if er < 6e-4 || el < 6e-4 {
                y[..n].copy_from_slice(&x[..n]);
            } else {
                let (lg, rg) = (1.0 / sqrt(el), 1.0 / sqrt(er));
                for j in 0..n {
                    let (l, r) = (mid * x[j], y[j]);
                    x[j] = lg * (l - r);
                    y[j] = rg * (l + r);
                }
            }
        }
        if sp.inv {
            y[..n].iter_mut().for_each(|v| *v = -*v);
        }
        cm
    }
}

/// FFT complessa in avanti a radice mista (4, 2, 3, 5), non scalata.
fn fft(out: &mut [(f32, f32)], inp: &[(f32, f32)], is: usize, f: &[usize], ts: usize, tw: &[(f32, f32)]) {
    let p = f[0];
    let m = out.len() / p;
    if m == 1 {
        for j in 0..p {
            out[j] = inp[j * is];
        }
    } else {
        for q in 0..p {
            fft(&mut out[q * m..(q + 1) * m], &inp[q * is..], is * p, &f[1..], ts * p, tw);
        }
    }
    let nt = tw.len();
    let mut t = [(0f32, 0f32); 5];
    for k in 0..m {
        for r in 0..p {
            let (a, w) = (out[k + r * m], tw[(r * k * ts) % nt]);
            t[r] = (a.0 * w.0 - a.1 * w.1, a.0 * w.1 + a.1 * w.0);
        }
        for q in 0..p {
            let mut s = t[0];
            for r in 1..p {
                let w = tw[(r * q * m * ts) % nt];
                s.0 += t[r].0 * w.0 - t[r].1 * w.1;
                s.1 += t[r].0 * w.1 + t[r].1 * w.0;
            }
            out[k + q * m] = s;
        }
    }
}

pub struct Celt {
    cc: usize,
    pub c: usize,
    pub start: usize,
    pub end: usize,
    pub rng: u32,
    loss: u32,
    pf: [(usize, f32, usize); 2],
    preemph: [f32; 2],
    mem: [Vec<f32>; 2],
    old_e: [f32; 42],
    old_log: [f32; 42],
    old_log2: [f32; 42],
    bg: [f32; 42],
    trig: [Vec<f32>; 4],
    tw: Vec<(f32, f32)>,
}

impl Celt {
    pub fn new(cc: usize) -> Celt {
        let trig = core::array::from_fn(|s| {
            let n = 1920 >> s;
            (0..n / 2).map(|i| cos(2.0 * PI * (i as f32 + 0.125) / n as f32)).collect()
        });
        let tw = (0..480).map(|i| {
            let a = -2.0 * PI * i as f32 / 480.0;
            (cos(a), cos(a - PI / 2.0))
        });
        let mut c = Celt {
            cc, c: cc, start: 0, end: NB, rng: 0, loss: 0, pf: [(0, 0.0, 0); 2], preemph: [0.0; 2],
            mem: [vec![0.0; BUF + OV], vec![0.0; BUF + OV]], old_e: [0.0; 42], old_log: [0.0; 42], old_log2: [0.0; 42],
            bg: [0.0; 42], trig, tw: tw.collect(),
        };
        c.reset();
        c
    }

    pub fn reset(&mut self) {
        self.rng = 0;
        self.loss = 0;
        self.pf = [(0, 0.0, 0); 2];
        self.preemph = [0.0; 2];
        self.mem.iter_mut().for_each(|m| m.fill(0.0));
        self.old_e = [0.0; 42];
        self.bg = [0.0; 42];
        self.old_log = [-28.0; 42];
        self.old_log2 = [-28.0; 42];
    }

    /// IMDCT di un blocco: `inp` con passo `stride`, uscita sovrapposta in `out` (lunghezza N/2 + OV/2).
    fn imdct(&self, inp: &[f32], out: &mut [f32], shift: usize, stride: usize) {
        let n = 1920 >> shift;
        let (n2, n4) = (n / 2, n / 4);
        let t = &self.trig[shift];
        let z: Vec<(f32, f32)> = (0..n4)
            .map(|i| {
                let (x1, x2) = (inp[2 * i * stride], inp[(n2 - 1 - 2 * i) * stride]);
                (x1 * t[i] - x2 * t[n4 + i], x2 * t[i] + x1 * t[n4 + i])
            })
            .collect();
        let mut y = vec![(0f32, 0f32); n4];
        let f: &[usize] = match shift { 0 => &[4, 4, 2, 3, 5], 1 => &[4, 4, 3, 5], 2 => &[4, 2, 3, 5], _ => &[4, 3, 5] };
        fft(&mut y, &z, 1, f, 1 << shift, &self.tw);
        let o = &mut out[OV / 2..OV / 2 + n2];
        for (k, v) in y.iter().enumerate() {
            o[2 * k] = v.0;
            o[2 * k + 1] = v.1;
        }
        let (mut p0, mut p1) = (0, n2 - 2);
        for i in 0..(n4 + 1) >> 1 {
            let (re, im) = (o[p0 + 1], o[p0]);
            let (t0, t1) = (t[i], t[n4 + i]);
            let (yr, yi) = (re * t0 + im * t1, re * t1 - im * t0);
            let (re, im) = (o[p1 + 1], o[p1]);
            o[p0] = yr;
            o[p1 + 1] = yi;
            let (t0, t1) = (t[n4 - i - 1], t[n2 - i - 1]);
            let (yr, yi) = (re * t0 + im * t1, re * t1 - im * t0);
            o[p1] = yr;
            o[p0 + 1] = yi;
            p0 += 2;
            p1 = p1.wrapping_sub(2);
        }
        for i in 0..OV / 2 {
            let (x1, x2) = (out[OV - 1 - i], out[i]);
            let (w1, w2) = (WINDOW[i], WINDOW[OV - 1 - i]);
            out[i] = w2 * x2 - w1 * x1;
            out[OV - 1 - i] = w1 * x2 + w2 * x1;
        }
    }

    /// Spettro → segnale: denormalizza, IMDCT e sovrapposizione nella memoria.
    fn synthesis(&mut self, x: &[f32], c: usize, n: usize, lm: usize, transient: bool, eff_end: usize, silence: bool) {
        let m = 1 << lm;
        let (b, nbk, shift) = if transient { (m, 120, 3) } else { (1, n, 3 - lm) };
        let denorm = |ch: usize, f: &mut [f32]| {
            f.fill(0.0);
            if silence {
                return;
            }
            for i in self.start..eff_end {
                let g = exp2((self.old_e[ch * NB + i] + E_MEANS[i]).min(32.0));
                for j in m * eb(i)..m * eb(i + 1) {
                    f[j] = x[ch * n + j] * g;
                }
            }
        };
        let mut freq = [vec![0f32; n], vec![0f32; n]];
        for (ch, f) in freq.iter_mut().enumerate().take(c) {
            denorm(ch, f);
        }
        let [f0, f1] = &mut freq;
        if self.cc == 1 && c == 2 {
            f0.iter_mut().zip(f1.iter()).for_each(|(a, b)| *a = 0.5 * *a + 0.5 * b);
        } else if c == 1 {
            f1.copy_from_slice(f0);
        }
        for ch in 0..self.cc {
            let freq = &freq[ch];
            let mut mem = core::mem::take(&mut self.mem[ch]);
            let o = BUF - n;
            for k in 0..b {
                self.imdct(&freq[k..], &mut mem[o + nbk * k..], shift, b);
            }
            self.mem[ch] = mem;
        }
    }

    /// Postfiltro a pettine (IIR, sul posto) da `o` per `n` campioni.
    fn comb(x: &mut [f32], o: usize, t0: usize, t1: usize, n: usize, g0: f32, g1: f32, tp0: usize, tp1: usize, mut ov: usize) {
        const G: [[f32; 3]; 3] = [[0.306_640_63, 0.217_041_02, 0.129_638_67], [0.463_867_19, 0.268_066_4, 0.0], [0.799_804_7, 0.100_097_66, 0.0]];
        if g0 == 0.0 && g1 == 0.0 {
            return;
        }
        let (t0, t1) = (t0.max(15), t1.max(15));
        let (a, b) = ([g0 * G[tp0][0], g0 * G[tp0][1], g0 * G[tp0][2]], [g1 * G[tp1][0], g1 * G[tp1][1], g1 * G[tp1][2]]);
        if g0 == g1 && t0 == t1 && tp0 == tp1 {
            ov = 0;
        }
        for i in o..o + n {
            let k = i - o;
            let p = |t: usize, d: isize| x[(i as isize - t as isize + d) as usize];
            let mut y = x[i] + b[0] * p(t1, 0) + b[1] * (p(t1, 1) + p(t1, -1)) + b[2] * (p(t1, 2) + p(t1, -2));
            if k < ov {
                let f = WINDOW[k] * WINDOW[k];
                y = x[i]
                    + (1.0 - f) * (a[0] * p(t0, 0) + a[1] * (p(t0, 1) + p(t0, -1)) + a[2] * (p(t0, 2) + p(t0, -2)))
                    + f * (b[0] * p(t1, 0) + b[1] * (p(t1, 1) + p(t1, -1)) + b[2] * (p(t1, 2) + p(t1, -2)));
            } else if g1 == 0.0 {
                return;
            }
            x[i] = y;
        }
    }

    /// Frame perso: rumore con le energie che decadono (occultamento a rumore di libopus).
    fn lost(&mut self, n: usize, lm: usize) {
        let c = self.cc;
        let eff = self.end.max(self.start);
        let decay = if self.loss == 0 { 1.5 } else { 0.5 };
        for ch in 0..c {
            for i in self.start..self.end {
                let k = ch * NB + i;
                self.old_e[k] = self.bg[k].max(self.old_e[k] - decay);
            }
        }
        let mut x = vec![0f32; c * n];
        let mut seed = self.rng;
        for ch in 0..c {
            for i in self.start..eff {
                let r = &mut x[n * ch + (eb(i) << lm)..n * ch + (eb(i + 1) << lm)];
                for v in r.iter_mut() {
                    seed = lcg(seed);
                    *v = (seed as i32 >> 20) as f32;
                }
                renorm(r, 1.0);
            }
        }
        self.rng = seed;
        for m in &mut self.mem[..c] {
            m.copy_within(n..BUF + OV / 2, 0);
        }
        self.synthesis(&x, c, n, lm, false, eff, false);
        self.loss += 1;
    }

    /// Decodifica un frame di `n` campioni (120·2^LM) in `pcm` interlacciato a `cc` canali;
    /// `rc` None = frame perso.
    pub fn decode(&mut self, rc: Option<&mut Rc>, n: usize, pcm: &mut [f32]) {
        let lm = match n { 120 => 0, 240 => 1, 480 => 2, _ => 3 };
        let m = 1usize << lm;
        let (start, end, c) = (self.start, self.end, self.c);
        let rc = match rc {
            Some(r) if r.len() > 1 => r,
            _ => {
                self.lost(n, lm);
                return self.deemph(pcm, n);
            }
        };
        let len = rc.len() as i32;
        if c == 1 {
            for i in 0..NB {
                self.old_e[i] = self.old_e[i].max(self.old_e[NB + i]);
            }
        }
        let mut total = len * 8;
        let mut tell = rc.tell();
        let silence = if tell >= total { true } else if tell == 1 { rc.bit_logp(15) } else { false };
        if silence {
            rc.tot += len * 8 - rc.tell();
            tell = len * 8;
        }
        let (mut pf_t, mut pf_g, mut pf_tap) = (0usize, 0f32, 0usize);
        if start == 0 && tell + 16 <= total {
            if rc.bit_logp(1) {
                let oct = rc.uint(6);
                pf_t = ((16 << oct) + rc.bits(4 + oct) - 1) as usize;
                let qg = rc.bits(3);
                if rc.tell() + 2 <= total {
                    pf_tap = rc.icdf(&TAPSET, 2);
                }
                pf_g = 0.09375 * (qg + 1) as f32;
            }
            tell = rc.tell();
        }
        let transient = lm > 0 && tell + 3 <= total && rc.bit_logp(3);
        if lm > 0 && tell + 3 <= total {
            tell = rc.tell();
        }
        let intra = tell + 3 <= total && rc.bit_logp(3);
        // energia grossa
        let prob = &E_PROB[(lm * 2 + intra as usize) * 42..];
        let (coef, beta) = if intra { (0.0, 4915.0 / 32768.0) } else { (PRED[lm], BETA[lm]) };
        let mut prev = [0f32; 2];
        for i in start..end {
            for ch in 0..c {
                let left = total - rc.tell();
                let qi = if left >= 15 {
                    let pi = 2 * i.min(20);
                    rc.laplace((prob[pi] as u32) << 7, (prob[pi + 1] as u32) << 6)
                } else if left >= 2 {
                    let q = rc.icdf(&[2, 1, 0], 2) as i32;
                    (q >> 1) ^ -(q & 1)
                } else if left >= 1 {
                    -(rc.bit_logp(1) as i32)
                } else {
                    -1
                };
                let q = qi as f32;
                let e = &mut self.old_e[i + ch * NB];
                *e = e.max(-9.0);
                *e = (coef * *e + prev[ch] + q).max(-28.0);
                prev[ch] += q - beta * q;
            }
        }
        // TF
        let mut tf = [0i32; NB];
        {
            let mut budget = total;
            let mut tl = rc.tell();
            let mut logp = if transient { 2 } else { 4 };
            let rsv = lm > 0 && tl + logp < budget;
            budget -= rsv as i32;
            let (mut cur, mut changed) = (0, 0);
            for t in tf.iter_mut().take(end).skip(start) {
                if tl + logp <= budget {
                    cur ^= rc.bit_logp(logp as u32) as i32;
                    tl = rc.tell();
                    changed |= cur;
                }
                *t = cur;
                logp = if transient { 4 } else { 5 };
            }
            let tr = 4 * transient as usize;
            let sel = rsv && TF_SEL[lm][tr + changed as usize] != TF_SEL[lm][tr + 2 + changed as usize] && rc.bit_logp(1);
            for t in tf.iter_mut().take(end).skip(start) {
                *t = TF_SEL[lm][tr + 2 * sel as usize + *t as usize] as i32;
            }
        }
        let spread = if rc.tell() + 4 <= total { rc.icdf(&SPREAD, 5) } else { 2 };
        let cap: [i32; NB] = core::array::from_fn(|i| {
            let w = ((eb(i + 1) - eb(i)) << lm) as i32;
            ((CACHE_CAPS[NB * (2 * lm + c - 1) + i] as i32 + 64) * c as i32 * w) >> 2
        });
        // dynalloc
        let mut offsets = [0i32; NB];
        let mut dlogp = 6;
        total <<= 3;
        let mut tl = rc.tell_frac();
        for i in start..end {
            let w = ((c * (eb(i + 1) - eb(i))) << lm) as i32;
            let quanta = (w << 3).min((6 << 3).max(w));
            let (mut lp, mut boost) = (dlogp, 0);
            while tl + (lp << 3) < total && boost < cap[i] {
                let f = rc.bit_logp(lp as u32);
                tl = rc.tell_frac();
                if !f { break }
                boost += quanta;
                total -= quanta;
                lp = 1;
            }
            offsets[i] = boost;
            if boost > 0 {
                dlogp = (dlogp - 1).max(2);
            }
        }
        let trim = if tl + (6 << 3) <= total { rc.icdf(&TRIM, 7) as i32 } else { 5 };
        let mut bits = ((len * 8) << 3) - rc.tell_frac() - 1;
        let ac_rsv = if transient && lm >= 2 && bits >= (lm as i32 + 2) << 3 { 8 } else { 0 };
        bits -= ac_rsv;
        let mut al = Alloc::default();
        let coded = al.compute(start, end, &offsets, &cap, trim, bits, c, lm, rc);
        // energia fine
        for i in start..end {
            let f = al.fine[i];
            if f <= 0 { continue }
            for ch in 0..c {
                let q2 = rc.bits(f as u32);
                self.old_e[i + ch * NB] += (q2 as f32 + 0.5) * (1 << (14 - f)) as f32 / 16384.0 - 0.5;
            }
        }
        for m in &mut self.mem[..self.cc] {
            m.copy_within(n..BUF + OV / 2, 0);
        }
        // bande
        let mut x = vec![0f32; c * n];
        let mut cmask = [0u8; 2 * NB];
        {
            let (xs, ys) = x.split_at_mut(n);
            let y = if c == 2 { Some(ys) } else { None };
            self.all_bands(xs, y, &mut cmask, &al, transient, spread, &tf, len * 64 - ac_rsv, coded, rc, lm);
        }
        let ac_on = ac_rsv > 0 && rc.bits(1) != 0;
        // energia finale
        let mut left = len * 8 - rc.tell();
        for prio in 0..2 {
            for i in start..end {
                if left < c as i32 { break }
                if al.fine[i] >= 8 || al.prio[i] != prio { continue }
                for ch in 0..c {
                    let q2 = rc.bits(1) as f32;
                    self.old_e[i + ch * NB] += (q2 - 0.5) * (1 << (13 - al.fine[i])) as f32 / 16384.0;
                    left -= 1;
                }
            }
        }
        if ac_on {
            self.anti_collapse(&mut x, &cmask, lm, c, n, &al.pulses);
        }
        if silence {
            self.old_e[..c * NB].fill(-28.0);
        }
        self.synthesis(&x, c, n, lm, transient, end.min(NB), silence);
        let o = BUF - n;
        for ch in 0..self.cc {
            let (p0, p1) = (self.pf[0], self.pf[1]);
            let mem = &mut self.mem[ch];
            Self::comb(mem, o, p1.0, p0.0, 120, p1.1, p0.1, p1.2, p0.2, OV);
            if lm != 0 {
                Self::comb(mem, o + 120, p0.0, pf_t, n - 120, p0.1, pf_g, p0.2, pf_tap, OV);
            }
        }
        self.pf[1] = self.pf[0];
        self.pf[0] = (pf_t, pf_g, pf_tap);
        if lm != 0 {
            self.pf[1] = self.pf[0];
        }
        if c == 1 {
            self.old_e.copy_within(0..NB, NB);
        }
        if !transient {
            self.old_log2 = self.old_log;
            self.old_log = self.old_e;
            let inc = if self.loss < 10 { m as f32 * 0.001 } else { 1.0 };
            for i in 0..2 * NB {
                self.bg[i] = (self.bg[i] + inc).min(self.old_e[i]);
            }
        } else {
            for i in 0..2 * NB {
                self.old_log[i] = self.old_log[i].min(self.old_e[i]);
            }
        }
        for ch in 0..2 {
            for i in (0..start).chain(end..NB) {
                self.old_e[ch * NB + i] = 0.0;
                self.old_log[ch * NB + i] = -28.0;
                self.old_log2[ch * NB + i] = -28.0;
            }
        }
        self.rng = rc.rng();
        self.deemph(pcm, n);
        self.loss = 0;
    }

    fn deemph(&mut self, pcm: &mut [f32], n: usize) {
        let o = BUF - n;
        for ch in 0..self.cc {
            let mut m = self.preemph[ch];
            for j in 0..n {
                let t = self.mem[ch][o + j] + 1e-30 + m;
                m = PREEMPH * t;
                pcm[j * self.cc + ch] = t * (1.0 / 32768.0);
            }
            self.preemph[ch] = m;
        }
    }

    fn anti_collapse(&self, x: &mut [f32], cm: &[u8], lm: usize, c: usize, n: usize, pulses: &[i32; NB]) {
        let mut seed = self.rng;
        for i in self.start..self.end {
            let n0 = eb(i + 1) - eb(i);
            let depth = ((1 + pulses[i]) as usize / n0) >> lm;
            let thresh = 0.5 * exp2(-0.125 * depth as f32);
            let sqrt_1 = 1.0 / sqrt((n0 << lm) as f32);
            for ch in 0..c {
                let (mut p1, mut p2) = (self.old_log[ch * NB + i], self.old_log2[ch * NB + i]);
                if c == 1 {
                    p1 = p1.max(self.old_log[NB + i]);
                    p2 = p2.max(self.old_log2[NB + i]);
                }
                let ediff = (self.old_e[ch * NB + i] - p1.min(p2)).max(0.0);
                let mut r = 2.0 * exp2(-ediff);
                if lm == 3 {
                    r *= core::f32::consts::SQRT_2;
                }
                let r = r.min(thresh) * sqrt_1;
                let xb = &mut x[ch * n + (eb(i) << lm)..ch * n + (eb(i + 1) << lm)];
                let mut re = false;
                for k in 0..1 << lm {
                    if cm[i * c + ch] & (1 << k) == 0 {
                        for j in 0..n0 {
                            seed = lcg(seed);
                            xb[(j << lm) + k] = if seed & 0x8000 != 0 { r } else { -r };
                        }
                        re = true;
                    }
                }
                if re {
                    renorm(xb, 1.0);
                }
            }
        }
    }

    fn all_bands(&mut self, xs: &mut [f32], mut ys: Option<&mut [f32]>, cmask: &mut [u8], al: &Alloc, transient: bool, spread: usize, tf: &[i32; NB], total: i32, coded: usize, rc: &mut Rc, lm: usize) {
        let (start, end) = (self.start, self.end);
        let m = 1 << lm;
        let bb = if transient { m } else { 1 };
        let c = if ys.is_some() { 2 } else { 1 };
        let noff = m * eb(start);
        let nlen = m * eb(NB - 1) - noff;
        let mut norm = vec![0f32; 2 * nlen];
        let mut ctx = Bands { rc, i: 0, intensity: al.intensity, spread, tf: 0, rem: 0, seed: self.rng, no_inv: self.cc == 1 };
        let mut dual = al.dual;
        let mut balance = al.balance;
        let (mut lowband_offset, mut update_lowband) = (0usize, true);
        for i in start..end {
            ctx.i = i;
            let last = i == end - 1;
            let (x0, x1) = (m * eb(i), m * eb(i + 1));
            let n = x1 - x0;
            let tell = ctx.rc.tell_frac();
            if i != start {
                balance -= tell;
            }
            let remaining = total - tell - 1;
            ctx.rem = remaining;
            let b = if i < coded {
                let d = (coded - i).min(3) as i32;
                (remaining + 1).min(al.pulses[i] + balance / d).clamp(0, 16383)
            } else {
                0
            };
            if (m * eb(i) >= n + m * eb(start) || i == start + 1) && (update_lowband || lowband_offset == 0) {
                lowband_offset = i;
            }
            if i == start + 1 {
                // special_hybrid_folding
                let (n1, n2) = (m * (eb(start + 1) - eb(start)), m * (eb(start + 2) - eb(start + 1)));
                if n2 > n1 {
                    norm.copy_within(2 * n1 - n2..n1, n1);
                    if dual {
                        norm.copy_within(nlen + 2 * n1 - n2..nlen + n1, nlen + n1);
                    }
                }
            }
            ctx.tf = tf[i];
            let mut eff = None;
            let (xcm, ycm);
            if lowband_offset != 0 && (spread != 3 || bb > 1 || tf[i] < 0) {
                let e = (m * eb(lowband_offset)).saturating_sub(noff + n);
                eff = Some(e);
                let mut fs = lowband_offset;
                loop {
                    fs -= 1;
                    if m * eb(fs) <= e + noff { break }
                }
                let mut fe = lowband_offset - 1;
                loop {
                    fe += 1;
                    if !(fe < i && m * eb(fe) < e + noff + n) { break }
                }
                let (mut a, mut b2) = (0u32, 0u32);
                for f in fs..fe {
                    a |= cmask[f * c] as u32;
                    b2 |= cmask[f * c + c - 1] as u32;
                }
                (xcm, ycm) = (a, b2);
            } else {
                (xcm, ycm) = ((1 << bb) - 1, (1 << bb) - 1);
            }
            if dual && i == al.intensity {
                dual = false;
                for j in 0..m * eb(i) - noff {
                    norm[j] = 0.5 * (norm[j] + norm[nlen + j]);
                }
            }
            let out_off = m * eb(i) - noff;
            let lb = |o: usize, norm: &[f32]| eff.map(|e| norm[o + e..o + e + n].to_vec());
            let (xb, yb) = (&mut xs[x0..x1], ys.as_deref_mut().map(|y| &mut y[x0..x1]));
            let (xc, yc);
            if dual {
                let (mut l1, mut l2) = (lb(0, &norm), lb(nlen, &norm));
                let (na, nb2) = norm.split_at_mut(nlen);
                xc = ctx.band(xb, n, b / 2, bb, l1.as_deref_mut(), lm as i32, (!last).then(|| &mut na[out_off..out_off + n]), 1.0, xcm);
                yc = ctx.band(yb.unwrap(), n, b / 2, bb, l2.as_deref_mut(), lm as i32, (!last).then(|| &mut nb2[out_off..out_off + n]), 1.0, ycm);
            } else {
                let mut l1 = lb(0, &norm);
                let lo = (!last).then(|| &mut norm[out_off..out_off + n]);
                xc = match yb {
                    Some(y) => ctx.stereo(xb, y, n, b, bb, l1.as_deref_mut(), lm as i32, lo, xcm | ycm),
                    None => ctx.band(xb, n, b, bb, l1.as_deref_mut(), lm as i32, lo, 1.0, xcm | ycm),
                };
                yc = xc;
            }
            cmask[i * c] = xc as u8;
            cmask[i * c + c - 1] = yc as u8;
            balance += al.pulses[i] + tell;
            update_lowband = b > (n << 3) as i32;
        }
        self.rng = ctx.seed;
    }
}

/// Allocazione dei bit (rate.c).
#[derive(Default)]
struct Alloc {
    pulses: [i32; NB],
    fine: [i32; NB],
    prio: [i32; NB],
    intensity: usize,
    dual: bool,
    balance: i32,
}

impl Alloc {
    fn compute(&mut self, start: usize, end: usize, offsets: &[i32; NB], cap: &[i32; NB], trim: i32, total: i32, c: usize, lm: usize, rc: &mut Rc) -> usize {
        let ci = c as i32;
        let mut total = total.max(0);
        let skip_rsv = if total >= 8 { 8 } else { 0 };
        total -= skip_rsv;
        let (mut int_rsv, mut dual_rsv) = (0, 0);
        if c == 2 {
            int_rsv = LOG2_FRAC[end - start] as i32;
            if int_rsv > total {
                int_rsv = 0;
            } else {
                total -= int_rsv;
                dual_rsv = if total >= 8 { 8 } else { 0 };
                total -= dual_rsv;
            }
        }
        let mut thresh = [0i32; NB];
        let mut toff = [0i32; NB];
        for j in start..end {
            let w = (eb(j + 1) - eb(j)) as i32;
            thresh[j] = (ci << 3).max(((3 * w) << lm << 3) >> 4);
            toff[j] = (ci * w * (trim - 5 - lm as i32) * (end - j - 1) as i32 * (1 << (lm + 3))) >> 6;
            if w << lm == 1 {
                toff[j] -= ci << 3;
            }
        }
        // Oltre l'ultima riga della tabella c'è il tetto della banda; l'inclinazione vale anche lì.
        let bitsj = |v: usize, j: usize| {
            let b = if v >= 11 { cap[j] } else { (ci * (eb(j + 1) - eb(j)) as i32 * ALLOC[v * NB + j] as i32) << lm >> 2 };
            if b > 0 { (b + toff[j]).max(0) } else { b }
        };
        let (mut lo, mut hi) = (1usize, 10usize);
        while lo <= hi {
            let mid = (lo + hi) >> 1;
            let (mut done, mut psum) = (false, 0);
            for j in (start..end).rev() {
                let b = bitsj(mid, j) + offsets[j];
                if b >= thresh[j] || done {
                    done = true;
                    psum += b.min(cap[j]);
                } else if b >= ci << 3 {
                    psum += ci << 3;
                }
            }
            if psum > total { hi = mid - 1 } else { lo = mid + 1 }
        }
        let hi = lo;
        let lo = lo - 1;
        let (mut b1, mut b2) = ([0i32; NB], [0i32; NB]);
        let mut skip_start = start;
        for j in start..end {
            let mut x1 = bitsj(lo, j);
            let mut x2 = bitsj(hi, j);
            if lo > 0 {
                x1 += offsets[j];
            }
            x2 += offsets[j];
            if offsets[j] > 0 {
                skip_start = j;
            }
            b1[j] = x1;
            b2[j] = (x2 - x1).max(0);
        }
        self.interp(start, end, skip_start, &b1, &b2, &thresh, cap, total, skip_rsv, int_rsv, dual_rsv, c, lm, rc)
    }

    fn interp(&mut self, start: usize, end: usize, skip_start: usize, b1: &[i32; NB], b2: &[i32; NB], thresh: &[i32; NB], cap: &[i32; NB], mut total: i32, skip_rsv: i32, mut int_rsv: i32, mut dual_rsv: i32, c: usize, lm: usize, rc: &mut Rc) -> usize {
        let ci = c as i32;
        let floor = ci << 3;
        let stereo = (c > 1) as i32;
        let logm = (lm as i32) << 3;
        let (mut lo, mut hi) = (0, 64);
        for _ in 0..6 {
            let mid = (lo + hi) >> 1;
            let (mut psum, mut done) = (0, false);
            for j in (start..end).rev() {
                let t = b1[j] + ((mid * b2[j]) >> 6);
                if t >= thresh[j] || done {
                    done = true;
                    psum += t.min(cap[j]);
                } else if t >= floor {
                    psum += floor;
                }
            }
            if psum > total { hi = mid } else { lo = mid }
        }
        let bits = &mut self.pulses;
        let (mut psum, mut done) = (0, false);
        for j in (start..end).rev() {
            let mut t = b1[j] + ((lo * b2[j]) >> 6);
            if t < thresh[j] && !done {
                t = if t >= floor { floor } else { 0 };
            } else {
                done = true;
            }
            t = t.min(cap[j]);
            bits[j] = t;
            psum += t;
        }
        let w = |a: usize, b: usize| (eb(a) - eb(b)) as i32;
        let mut coded = end;
        loop {
            let j = coded - 1;
            if j <= skip_start {
                total += skip_rsv;
                break;
            }
            let mut left = total - psum;
            let pc = left / w(coded, start);
            left -= w(coded, start) * pc;
            let rem = (left - w(j, start)).max(0);
            let bw = w(coded, j);
            let mut bb = bits[j] + pc * bw + rem;
            if bb >= thresh[j].max(floor + 8) {
                if rc.bit_logp(1) {
                    break;
                }
                psum += 8;
                bb -= 8;
            }
            psum -= bits[j] + int_rsv;
            if int_rsv > 0 {
                int_rsv = LOG2_FRAC[j - start] as i32;
            }
            psum += int_rsv;
            if bb >= floor {
                psum += floor;
                bits[j] = floor;
            } else {
                bits[j] = 0;
            }
            coded -= 1;
        }
        self.intensity = if int_rsv > 0 { start + rc.uint((coded + 1 - start) as u32) as usize } else { 0 };
        if self.intensity <= start {
            total += dual_rsv;
            dual_rsv = 0;
        }
        self.dual = dual_rsv > 0 && rc.bit_logp(1);
        let mut left = total - psum;
        let pc = left / w(coded, start);
        left -= w(coded, start) * pc;
        for j in start..coded {
            bits[j] += pc * w(j + 1, j);
        }
        for j in start..coded {
            let t = left.min(w(j + 1, j));
            bits[j] += t;
            left -= t;
        }
        let mut balance = 0;
        let (eb_, pr) = (&mut self.fine, &mut self.prio);
        for j in start..coded {
            let n0 = w(j + 1, j);
            let n = n0 << lm;
            let bit = bits[j] + balance;
            let mut excess;
            if n > 1 {
                excess = (bit - cap[j]).max(0);
                bits[j] = bit - excess;
                let den = ci * n + (c == 2 && n > 2 && !self.dual && j < self.intensity) as i32;
                let nclogn = den * (LOGN[j] as i32 + logm);
                let mut off = (nclogn >> 1) - den * 21;
                if n == 2 {
                    off += den << 3 >> 2;
                }
                if bits[j] + off < (den * 2) << 3 {
                    off += nclogn >> 2;
                } else if bits[j] + off < (den * 3) << 3 {
                    off += nclogn >> 3;
                }
                eb_[j] = ((bits[j] + off + (den << 2)).max(0) / den) >> 3;
                if ci * eb_[j] > bits[j] >> 3 {
                    eb_[j] = bits[j] >> stereo >> 3;
                }
                eb_[j] = eb_[j].min(8);
                pr[j] = (eb_[j] * (den << 3) >= bits[j] + off) as i32;
                bits[j] -= (ci * eb_[j]) << 3;
            } else {
                excess = (bit - (ci << 3)).max(0);
                bits[j] = bit - excess;
                eb_[j] = 0;
                pr[j] = 1;
            }
            if excess > 0 {
                let ef = (excess >> (stereo + 3)).min(8 - eb_[j]);
                eb_[j] += ef;
                let eb2 = (ef * ci) << 3;
                pr[j] = (eb2 >= excess - balance) as i32;
                excess -= eb2;
            }
            balance = excess;
        }
        self.balance = balance;
        for j in coded..end {
            eb_[j] = bits[j] >> stereo >> 3;
            bits[j] = 0;
            pr[j] = (eb_[j] < 1) as i32;
        }
        coded
    }
}
