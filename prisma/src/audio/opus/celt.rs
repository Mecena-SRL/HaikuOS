//! Strato CELT di Opus (RFC 6716 §4.3), scritto dalla specifica.
use super::mdct::Dct4;
use super::pvq::*;
use super::rc::Rc;
use super::tab::*;
use crate::audio::math::{exp2, sin, sqrt};
use alloc::{vec, vec::Vec};

pub const OVERLAP: usize = 120;
const NB: usize = 21;
const HIST: usize = 1024;
/// Scala dell'IMDCT (da calibrare con i fixture).
const SYNTH_SCALE: f32 = 1.0 / 32768.0;

struct Pf {
    period: usize,
    gain: f32,
    tapset: usize,
}

pub struct Celt {
    ch: usize,
    old_e: [[f32; NB]; 2],
    log_e: [[f32; NB]; 2],
    log_e2: [[f32; NB]; 2],
    seed: u32,
    pf: Pf,
    pf_old: Pf,
    tail: [[f32; OVERLAP]; 2],
    hist: [Vec<f32>; 2],
    deemph: [f32; 2],
    dct: [Dct4; 4],
    window: [f32; OVERLAP],
    pvq: Pvq,
}

struct Alloc {
    pulses: [i32; NB],
    fine_bits: [i32; NB],
    fine_prio: [bool; NB],
    coded_bands: usize,
    intensity: usize,
    dual: bool,
    spread: u32,
    anticollapse_rsv: i32,
    balance: i32,
}

struct Qc<'a, 'b> {
    rc: &'b mut Rc<'a>,
    pvq: &'b Pvq,
    seed: u32,
    rem2: i32,
    spread: u32,
    tf: [i32; NB],
    intensity: usize,
    lm: i32,
}

impl Qc<'_, '_> {
    fn rng(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        self.seed
    }
}

fn qn_for(n: i32, b: i32, offset: i32, pulse_cap: i32, stereo: bool) -> i32 {
    let mut n2 = 2 * n - 1;
    if stereo && n == 2 {
        n2 -= 1;
    }
    let qb = (b - pulse_cap - (4 << 3)).min((b + n2 * offset) / n2).min(8 << 3);
    if qb < (1 << 3 >> 1) {
        1
    } else {
        ((((CELT_QN_EXP2[(qb & 7) as usize] as i32) >> (14 - (qb >> 3))) + 1) >> 1) << 1
    }
}

/// Un vettore di banda (o metà/canale di essa). Vedi RFC 6716 §4.3.4.
#[allow(clippy::too_many_arguments)]
fn quant_band(
    q: &mut Qc,
    band: usize,
    x: &mut [f32],
    y: Option<&mut [f32]>,
    n: usize,
    mut b: i32,
    mut blocks: usize,
    mut lowband: Option<Vec<f32>>,
    mut duration: i32,
    mut lowband_out: Option<&mut [f32]>,
    level: usize,
    gain: f32,
    mut fill: u32,
) -> u32 {
    let stereo = y.is_some();
    let mut split = stereo;
    let n0 = n;
    let mut n_b = n / blocks;
    let mut n_b0 = n_b;
    let mut b0 = blocks;
    let mut time_divide = 0usize;
    let mut recombine = 0usize;
    let mut inv = false;
    let longblocks = b0 == 1;
    let mut cm = 0u32;
    let mut n = n;
    let x = x;
    let mut y = y;

    if n == 1 {
        for c in 0..(if stereo { 2 } else { 1 }) {
            let mut sign = 0u32;
            if q.rem2 >= 1 << 3 {
                sign = q.rc.raw(1);
                q.rem2 -= 1 << 3;
            }
            let v = 1.0 - 2.0 * sign as f32;
            if c == 0 {
                x[0] = v;
            } else if let Some(yy) = y.as_deref_mut() {
                yy[0] = v;
            }
        }
        if let Some(lo) = lowband_out {
            lo[0] = x[0];
        }
        return 1;
    }

    if !stereo && level == 0 {
        let tf_change = q.tf[band];
        if tf_change > 0 {
            recombine = tf_change as usize;
        }
        let mut tfc = tf_change;
        for k in 0..recombine {
            if let Some(lb) = lowband.as_deref_mut() {
                haar1(lb, n >> k, 1 << k);
            }
            fill = (CELT_BIT_INTERLEAVE[(fill & 0xF) as usize] as u32) | ((CELT_BIT_INTERLEAVE[((fill >> 4) & 0xF) as usize] as u32) << 2);
        }
        blocks >>= recombine;
        n_b <<= recombine;
        while n_b & 1 == 0 && tfc < 0 {
            if let Some(lb) = lowband.as_deref_mut() {
                haar1(lb, n_b, blocks);
            }
            fill |= fill << blocks;
            blocks <<= 1;
            n_b >>= 1;
            time_divide += 1;
            tfc += 1;
        }
        b0 = blocks;
        n_b0 = n_b;
        if b0 > 1 {
            if let Some(lb) = lowband.as_deref_mut() {
                deinterleave_hadamard(lb, n_b >> recombine, b0 << recombine, longblocks);
            }
        }
    }

    let cache_off = CELT_CACHE_INDEX[((duration + 1) as usize) * NB + band] as usize;
    let cache = &CELT_CACHE_BITS[cache_off..];
    if !stereo && duration >= 0 && b > cache[cache[0] as usize] as i32 + 12 && n > 2 {
        n >>= 1;
        split = true;
        duration -= 1;
        if blocks == 1 {
            fill = (fill & 1) | (fill << 1);
        }
        blocks = (blocks + 1) >> 1;
    }

    if split {
        let (xs, yv): (&mut [f32], &mut [f32]) = if stereo { (&mut *x, y.take().unwrap()) } else { x.split_at_mut(n) };
        let pulse_cap = CELT_LOG_FREQ_RANGE[band] as i32 + duration * 8;
        let offset = (pulse_cap >> 1) - if stereo && n == 2 { 16 } else { 4 };
        let qn = if stereo && band >= q.intensity { 1 } else { qn_for(n as i32, b, offset, pulse_cap, stereo) };
        let tell = q.rc.tell_frac();
        let mut itheta: i32 = 0;
        if qn != 1 {
            itheta = if stereo && n > 2 {
                q.rc.uint_step((qn / 2) as u32) as i32
            } else if stereo || b0 > 1 {
                q.rc.uint((qn + 1) as u32) as i32
            } else {
                q.rc.uint_tri(qn as u32) as i32
            };
            itheta = itheta * 16384 / qn;
        } else if stereo {
            inv = if b > 2 << 3 && q.rem2 > 2 << 3 { q.rc.bit_log(2) } else { false };
        }
        let qalloc = q.rc.tell_frac() - tell;
        b -= qalloc;
        let orig_fill = fill;
        let (imid, iside, mut delta);
        if itheta == 0 {
            imid = 32767;
            iside = 0;
            fill &= (1u32 << blocks) - 1;
            delta = -16384;
        } else if itheta == 16384 {
            imid = 0;
            iside = 32767;
            fill &= ((1u32 << blocks) - 1) << blocks;
            delta = 16384;
        } else {
            imid = celt_cos(itheta);
            iside = celt_cos(16384 - itheta);
            delta = ((((n as i32 - 1) << 7) * log2tan(iside, imid)) + 16384) >> 15;
        }
        let mid = imid as f32 / 32768.0;
        let side = iside as f32 / 32768.0;

        if n == 2 && stereo {
            let sbits = if itheta != 0 && itheta != 16384 { 1 << 3 } else { 0 };
            let mbits = b - sbits;
            let c = itheta > 8192;
            q.rem2 -= qalloc + sbits;
            let mut sign = 0u32;
            if sbits != 0 {
                sign = q.rc.raw(1);
            }
            let sg = 1.0 - 2.0 * sign as f32;
            {
                let (x2, y2): (&mut [f32], &mut [f32]) = if c { (&mut yv[..], &mut xs[..]) } else { (&mut xs[..], &mut yv[..]) };
                cm = quant_band(q, band, x2, None, n, mbits, blocks, lowband.take(), duration, lowband_out.take(), level, gain, orig_fill);
                y2[0] = -sg * x2[1];
                y2[1] = sg * x2[0];
            }
            xs[0] *= mid;
            xs[1] *= mid;
            yv[0] *= side;
            yv[1] *= side;
            let t = xs[0];
            xs[0] = t - yv[0];
            yv[0] = t + yv[0];
            let t = xs[1];
            xs[1] = t - yv[1];
            yv[1] = t + yv[1];
        } else {
            if b0 > 1 && !stereo && (itheta & 0x3fff) != 0 {
                if itheta > 8192 {
                    delta -= delta >> (4 - duration);
                } else {
                    delta = (delta + (((n as i32) << 3) >> (5 - duration))).min(0);
                }
            }
            let mut mbits = ((b - delta) / 2).clamp(0, b);
            let mut sbits = b - mbits;
            q.rem2 -= qalloc;
            let (lb_mid, lb_side): (Option<Vec<f32>>, Option<Vec<f32>>) = match lowband.take() {
                None => (None, None),
                Some(l) => {
                    if stereo {
                        (Some(l), None)
                    } else {
                        let tail = l[n..].to_vec();
                        (Some(l), Some(tail))
                    }
                }
            };
            let (out_mid, next_level): (Option<&mut [f32]>, usize) = if stereo { (lowband_out.take(), 0) } else { (None, level + 1) };
            let mut out_mid = out_mid;
            let rebalance0 = q.rem2;
            let sh = if stereo { 0 } else { (b0 >> 1) as u32 };
            if mbits >= sbits {
                cm = quant_band(q, band, xs, None, n, mbits, blocks, lb_mid, duration, out_mid.take(), next_level, if stereo { 1.0 } else { gain * mid }, fill);
                let rebalance = mbits - (rebalance0 - q.rem2);
                if rebalance > 3 << 3 && itheta != 0 {
                    sbits += rebalance - (3 << 3);
                }
                let cmt = quant_band(q, band, &mut *yv, None, n, sbits, blocks, lb_side, duration, None, next_level, gain * side, fill >> blocks);
                cm |= cmt << sh;
            } else {
                let mut cmt = quant_band(q, band, &mut *yv, None, n, sbits, blocks, lb_side, duration, None, next_level, gain * side, fill >> blocks);
                cmt <<= sh;
                let rebalance = sbits - (rebalance0 - q.rem2);
                if rebalance > 3 << 3 && itheta != 16384 {
                    mbits += rebalance - (3 << 3);
                }
                cm = cmt | quant_band(q, band, xs, None, n, mbits, blocks, lb_mid, duration, out_mid.take(), next_level, if stereo { 1.0 } else { gain * mid }, fill);
            }
        }
        if stereo {
            if n > 2 {
                stereo_merge(xs, yv, mid, n);
            }
            if inv {
                for v in yv[..n].iter_mut() {
                    *v = -*v;
                }
            }
        }
    } else {
        let mut qp = bits2pulses(cache, b);
        let mut curr = pulses2bits(cache, qp);
        q.rem2 -= curr;
        while q.rem2 < 0 && qp > 0 {
            q.rem2 += curr;
            qp -= 1;
            curr = pulses2bits(cache, qp);
            q.rem2 -= curr;
        }
        if qp != 0 {
            let k = if qp < 8 { qp } else { (8 + (qp & 7)) << ((qp >> 3) - 1) };
            cm = q.pvq.unquant(q.rc, x, n, k, q.spread, blocks, gain);
        } else {
            let cm_mask = (1u32 << blocks) - 1;
            fill &= cm_mask;
            if fill != 0 {
                match lowband.as_ref() {
                    None => {
                        for i in 0..n {
                            x[i] = ((q.rng() as i32) >> 20) as f32;
                        }
                        cm = cm_mask;
                    }
                    Some(lb) => {
                        for i in 0..n {
                            let r = q.rng();
                            x[i] = lb[i] + if r & 0x8000 != 0 { 1.0 / 256.0 } else { -1.0 / 256.0 };
                        }
                        cm = fill;
                    }
                }
                renormalize(x, n, gain);
            } else {
                for v in x[..n].iter_mut() {
                    *v = 0.0;
                }
            }
        }
    }

    if !stereo && level == 0 {
        let xfull: &mut [f32] = x;
        if b0 > 1 {
            interleave_hadamard(xfull, n_b >> recombine, b0 << recombine, longblocks);
        }
        let mut nb = n_b0;
        let mut bl = b0;
        for _ in 0..time_divide {
            bl >>= 1;
            nb <<= 1;
            cm |= cm >> bl;
            haar1(xfull, nb, bl);
        }
        for k in 0..recombine {
            cm = CELT_BIT_DEINTERLEAVE[(cm & 0xF) as usize] as u32;
            haar1(xfull, n0 >> k, 1 << k);
        }
        bl <<= recombine;
        if let Some(lo) = lowband_out {
            let nn = sqrt(n0 as f32);
            for i in 0..n0 {
                lo[i] = nn * xfull[i];
            }
        }
        cm &= (1u32 << bl) - 1;
    }
    cm
}

const MAX_FINE_BITS: i32 = 8;

/// Allocazione dei bit (RFC 6716 §4.3.3): riempie `Alloc` leggendo dal range decoder
/// spread, rinforzi, trim, bande saltate, intensity e dual stereo.
fn bit_alloc(rc: &mut Rc, framebits: i32, lm: usize, c: usize, start: usize, end: usize, transient: bool) -> Alloc {
    let mut a = Alloc { pulses: [0; NB], fine_bits: [0; NB], fine_prio: [false; NB], coded_bands: end, intensity: 0, dual: false, spread: 2, anticollapse_rsv: 0, balance: 0 };
    if rc.tell() + 4 <= framebits {
        a.spread = rc.cdf(&CELT_MODEL_SPREAD) as u32;
    }
    let normc = |bits: i32| (bits << (c - 1) << lm) >> 2;
    let mut caps = [0i32; NB];
    for i in 0..NB {
        caps[i] = normc((CELT_STATIC_CAPS[lm * 42 + (c - 1) * 21 + i] as i32 + 64) * CELT_FREQ_RANGE[i] as i32);
    }
    let mut boost = [0i32; NB];
    let mut dynalloc = 6;
    let mut tbits8 = framebits << 3;
    for i in start..end {
        let mut quanta = (CELT_FREQ_RANGE[i] as i32) << (c - 1) << lm;
        let mut bd = dynalloc;
        quanta = (quanta << 3).min((6 << 3).max(quanta));
        while rc.tell_frac() + (bd << 3) < tbits8 && boost[i] < caps[i] {
            let is_boost = rc.bit_log(bd as u32);
            if !is_boost {
                break;
            }
            boost[i] += quanta;
            tbits8 -= quanta;
            bd = 1;
        }
        if boost[i] != 0 {
            dynalloc = (dynalloc - 1).max(2);
        }
    }
    let mut alloc_trim = 5;
    if rc.tell_frac() + (6 << 3) <= tbits8 {
        alloc_trim = rc.cdf(&CELT_MODEL_ALLOC_TRIM) as i32;
    }
    tbits8 = (framebits << 3) - rc.tell_frac() - 1;
    let mut anticollapse_needed = 0;
    if transient && lm >= 2 && tbits8 >= ((lm as i32 + 2) << 3) {
        anticollapse_needed = 1 << 3;
    }
    tbits8 -= anticollapse_needed;
    a.anticollapse_rsv = anticollapse_needed;
    let mut skip_bit = 0;
    if tbits8 >= 1 << 3 {
        skip_bit = 1 << 3;
    }
    tbits8 -= skip_bit;
    let mut intensity_bit = 0;
    let mut dual_bit = 0;
    if c == 2 {
        intensity_bit = CELT_LOG2_FRAC[end - start] as i32;
        if intensity_bit <= tbits8 {
            tbits8 -= intensity_bit;
            if tbits8 >= 1 << 3 {
                dual_bit = 1 << 3;
                tbits8 -= 1 << 3;
            }
        } else {
            intensity_bit = 0;
        }
    }
    let mut trim_offset = [0i32; NB];
    let mut threshold = [0i32; NB];
    for i in start..end {
        let trim = alloc_trim - 5 - lm as i32;
        let band = CELT_FREQ_RANGE[i] as i32 * (end - i - 1) as i32;
        let duration = lm as i32 + 3;
        let scale = duration + c as i32 - 1;
        threshold[i] = ((3 * CELT_FREQ_RANGE[i] as i32) << duration >> 4).max((c as i32) << 3);
        trim_offset[i] = trim * (band << scale) >> 6;
        if (CELT_FREQ_RANGE[i] as i32) << lm == 1 {
            trim_offset[i] -= (c as i32) << 3;
        }
    }
    const VECTORS: usize = 11;
    let sa = |v: usize, i: usize| CELT_STATIC_ALLOC[v * 21 + i] as i32;
    let mut low = 1usize;
    let mut high = VECTORS - 1;
    while low <= high {
        let center = (low + high) >> 1;
        let mut done = false;
        let mut total = 0;
        for i in (start..end).rev() {
            let mut bandbits = normc(CELT_FREQ_RANGE[i] as i32 * sa(center, i));
            if bandbits != 0 {
                bandbits = (bandbits + trim_offset[i]).max(0);
            }
            bandbits += boost[i];
            if bandbits >= threshold[i] || done {
                done = true;
                total += bandbits.min(caps[i]);
            } else if bandbits >= (c as i32) << 3 {
                total += (c as i32) << 3;
            }
        }
        if total > tbits8 {
            high = center - 1;
        } else {
            low = center + 1;
        }
    }
    high = low;
    low -= 1;
    let mut bits1 = [0i32; NB];
    let mut bits2 = [0i32; NB];
    let mut skip_startband = start;
    for i in start..end {
        bits1[i] = normc(CELT_FREQ_RANGE[i] as i32 * sa(low, i));
        bits2[i] = if high >= VECTORS { caps[i] } else { normc(CELT_FREQ_RANGE[i] as i32 * sa(high, i)) };
        if bits1[i] != 0 {
            bits1[i] = (bits1[i] + trim_offset[i]).max(0);
        }
        if bits2[i] != 0 {
            bits2[i] = (bits2[i] + trim_offset[i]).max(0);
        }
        if low != 0 {
            bits1[i] += boost[i];
        }
        bits2[i] += boost[i];
        if boost[i] != 0 {
            skip_startband = i;
        }
        bits2[i] = (bits2[i] - bits1[i]).max(0);
    }
    const STEPS: i32 = 6;
    let mut lo = 0i32;
    let mut hi = 1i32 << STEPS;
    for _ in 0..STEPS {
        let center = (lo + hi) >> 1;
        let mut done = false;
        let mut total = 0;
        for j in (start..end).rev() {
            let bandbits = bits1[j] + (center * bits2[j] >> STEPS);
            if bandbits >= threshold[j] || done {
                done = true;
                total += bandbits.min(caps[j]);
            } else if bandbits >= (c as i32) << 3 {
                total += (c as i32) << 3;
            }
        }
        if total > tbits8 {
            hi = center;
        } else {
            lo = center;
        }
    }
    let mut done = false;
    let mut total = 0;
    for i in (start..end).rev() {
        let mut bandbits = bits1[i] + (lo * bits2[i] >> STEPS);
        if bandbits >= threshold[i] || done {
            done = true;
        } else {
            bandbits = if bandbits >= (c as i32) << 3 { (c as i32) << 3 } else { 0 };
        }
        bandbits = bandbits.min(caps[i]);
        a.pulses[i] = bandbits;
        total += bandbits;
    }
    let fb = |i: usize| CELT_FREQ_BANDS[i] as i32;
    let mut coded = end;
    loop {
        let j = coded - 1;
        if j == skip_startband {
            tbits8 += skip_bit;
            break;
        }
        let mut remaining = tbits8 - total;
        let bandbits = remaining / (fb(j + 1) - fb(start));
        remaining -= bandbits * (fb(j + 1) - fb(start));
        let mut allocation = a.pulses[j] + bandbits * CELT_FREQ_RANGE[j] as i32;
        allocation += (remaining - (fb(j) - fb(start))).max(0);
        if allocation >= threshold[j].max((c as i32 + 1) << 3) {
            let do_not_skip = rc.bit_log(1);
            if do_not_skip {
                break;
            }
            total += 1 << 3;
            allocation -= 1 << 3;
        }
        total -= a.pulses[j];
        if intensity_bit != 0 {
            total -= intensity_bit;
            intensity_bit = CELT_LOG2_FRAC[j - start] as i32;
            total += intensity_bit;
        }
        a.pulses[j] = if allocation >= (c as i32) << 3 { (c as i32) << 3 } else { 0 };
        total += a.pulses[j];
        coded -= 1;
    }
    a.coded_bands = coded;
    a.intensity = 0;
    a.dual = false;
    if intensity_bit != 0 {
        a.intensity = start + rc.uint((coded + 1 - start) as u32) as usize;
    }
    if a.intensity <= start {
        tbits8 += dual_bit;
    } else if dual_bit != 0 {
        a.dual = rc.bit_log(1);
    }
    let mut remaining = tbits8 - total;
    let bandbits = remaining / (fb(coded) - fb(start));
    remaining -= bandbits * (fb(coded) - fb(start));
    for i in start..coded {
        let bits = remaining.min(CELT_FREQ_RANGE[i] as i32);
        a.pulses[i] += bits + bandbits * CELT_FREQ_RANGE[i] as i32;
        remaining -= bits;
    }
    let mut extrabits = 0i32;
    let mut i = start;
    while i < coded {
        let n = (CELT_FREQ_RANGE[i] as i32) << lm;
        let prev_extra = extrabits;
        a.pulses[i] += extrabits;
        if n > 1 {
            extrabits = (a.pulses[i] - caps[i]).max(0);
            a.pulses[i] -= extrabits;
            let dof = n * c as i32 + if c == 2 && n > 2 && !a.dual && i < a.intensity { 1 } else { 0 };
            let temp = dof * (CELT_LOG_FREQ_RANGE[i] as i32 + ((lm as i32) << 3));
            let mut offset = (temp >> 1) - dof * 21;
            if n == 2 {
                offset += dof << 1;
            }
            if a.pulses[i] + offset < 2 * (dof << 3) {
                offset += temp >> 2;
            } else if a.pulses[i] + offset < 3 * (dof << 3) {
                offset += temp >> 3;
            }
            let fine = (a.pulses[i] + offset + (dof << 2)) / (dof << 3);
            let max_bits = ((a.pulses[i] >> 3) >> (c - 1)).min(MAX_FINE_BITS).max(0);
            a.fine_bits[i] = fine.clamp(0, max_bits);
            a.fine_prio[i] = a.fine_bits[i] * (dof << 3) >= a.pulses[i] + offset;
            a.pulses[i] -= (a.fine_bits[i] << (c - 1)) << 3;
        } else {
            extrabits = (a.pulses[i] - ((c as i32) << 3)).max(0);
            a.pulses[i] -= extrabits;
            a.fine_bits[i] = 0;
            a.fine_prio[i] = true;
        }
        if extrabits > 0 {
            let fineextra = (extrabits >> (c + 2)).min(MAX_FINE_BITS - a.fine_bits[i]);
            a.fine_bits[i] += fineextra;
            let fe = fineextra << (c + 2);
            a.fine_prio[i] = fe >= extrabits - prev_extra;
            extrabits -= fe;
        }
        i += 1;
    }
    a.balance = extrabits;
    while i < end {
        a.fine_bits[i] = a.pulses[i] >> (c - 1) >> 3;
        a.pulses[i] = 0;
        a.fine_prio[i] = a.fine_bits[i] < 1;
        i += 1;
    }
    a
}

impl Celt {
    pub fn new(ch: usize) -> Celt {
        let mut window = [0f32; OVERLAP];
        for (i, w) in window.iter_mut().enumerate() {
            let s = sin(core::f32::consts::PI * (i as f32 + 0.5) / (2.0 * OVERLAP as f32));
            *w = sin(core::f32::consts::FRAC_PI_2 * s * s);
        }
        Celt {
            ch,
            old_e: [[0.0; NB]; 2],
            log_e: [[-28.0; NB]; 2],
            log_e2: [[-28.0; NB]; 2],
            seed: 0,
            pf: Pf { period: 0, gain: 0.0, tapset: 0 },
            pf_old: Pf { period: 0, gain: 0.0, tapset: 0 },
            tail: [[0.0; OVERLAP]; 2],
            hist: [vec![0.0; HIST], vec![0.0; HIST]],
            deemph: [0.0; 2],
            dct: [Dct4::new(120), Dct4::new(240), Dct4::new(480), Dct4::new(960)],
            window,
            pvq: Pvq::new(),
        }
    }

    pub fn reset(&mut self) {
        let ch = self.ch;
        let dct = core::mem::replace(&mut self.dct, [Dct4::new(120), Dct4::new(240), Dct4::new(480), Dct4::new(960)]);
        let _ = dct;
        self.old_e = [[0.0; NB]; 2];
        self.log_e = [[-28.0; NB]; 2];
        self.log_e2 = [[-28.0; NB]; 2];
        self.seed = 0;
        self.pf = Pf { period: 0, gain: 0.0, tapset: 0 };
        self.pf_old = Pf { period: 0, gain: 0.0, tapset: 0 };
        self.tail = [[0.0; OVERLAP]; 2];
        for h in self.hist.iter_mut() {
            for v in h.iter_mut() {
                *v = 0.0;
            }
        }
        self.deemph = [0.0; 2];
        self.ch = ch;
    }

    /// Decodifica un fotogramma CELT (`lm`: 0..=3 per 2,5/5/10/20 ms). `out[c]` riceve `120<<lm` campioni.
    pub fn decode(&mut self, rc: &mut Rc, lm: usize, start: usize, end: usize, out: &mut [Vec<f32>]) {
        let c = self.ch;
        let n = OVERLAP << lm;
        let total = rc.len_bits();
        let mut tell = rc.tell();
        let silence = if tell >= total {
            true
        } else if tell == 1 {
            rc.bit_log(15)
        } else {
            false
        };
        let mut freq = vec![vec![0f32; n]; c];
        let mut pf_pitch = 0usize;
        let mut pf_gain = 0f32;
        let mut pf_tapset = 0usize;
        let mut transient = false;
        if !silence {
            tell = rc.tell();
            if start == 0 && tell + 16 <= total && rc.bit_log(1) {
                let octave = rc.uint(6);
                pf_pitch = ((16u32 << octave) + rc.raw(4 + octave) - 1) as usize;
                let qg = rc.raw(3);
                if rc.tell() + 2 <= total {
                    pf_tapset = rc.cdf(&CELT_MODEL_TAPSET);
                }
                pf_gain = 0.09375 * (qg + 1) as f32;
            }
            tell = rc.tell();
            if lm > 0 && tell + 3 <= total {
                transient = rc.bit_log(3);
            }
            tell = rc.tell();
            let intra = tell + 3 <= total && rc.bit_log(3);
            self.coarse_energy(rc, lm, start, end, intra, total);
            let tf = tf_decode(rc, start, end, transient, lm, total);
            let a = bit_alloc(rc, total, lm, c, start, end, transient);
            self.fine_energy(rc, &a, start, end);
            // bande
            let blocks = if transient { 1usize << lm } else { 1 };
            let mut qc = Qc { rc, pvq: &self.pvq, seed: self.seed, rem2: 0, spread: a.spread, tf, intensity: a.intensity, lm: lm as i32 };
            let mut collapse = [[0u8; NB]; 2];
            quant_all_bands(&mut qc, &a, lm, c, start, end, blocks, total, &mut freq, &mut collapse);
            self.seed = qc.seed;
            let anticollapse = a.anticollapse_rsv != 0 && rc.raw(1) != 0;
            let bits_left = total - rc.tell();
            self.finalise_energy(rc, &a, start, end, bits_left);
            if anticollapse {
                self.anti_collapse(&mut freq, &collapse, &a, lm, start, end, blocks);
            }
            // denormalizzazione
            for ch in 0..c {
                for i in 0..NB {
                    let lo = (CELT_FREQ_BANDS[i] as usize) << lm;
                    let hi = (CELT_FREQ_BANDS[i + 1] as usize) << lm;
                    if i < start || i >= end {
                        for v in freq[ch][lo..hi].iter_mut() {
                            *v = 0.0;
                        }
                        continue;
                    }
                    let lg = (self.old_e[ch][i] + CELT_MEAN_ENERGY[i]).min(32.0);
                    let g = exp2(lg);
                    for v in freq[ch][lo..hi].iter_mut() {
                        *v *= g;
                    }
                }
            }
            // storia delle energie
            if transient {
                for ch in 0..2 {
                    for i in 0..NB {
                        self.log_e[ch][i] = self.log_e[ch][i].min(self.old_e[ch][i]);
                    }
                }
            } else {
                self.log_e2 = self.log_e;
                self.log_e = self.old_e;
            }
            for ch in 0..2 {
                for i in (0..start).chain(end..NB) {
                    self.old_e[ch][i] = 0.0;
                    self.log_e[ch][i] = -28.0;
                    self.log_e2[ch][i] = -28.0;
                }
            }
            if c == 1 {
                self.old_e[1] = self.old_e[0];
            }
        } else {
            self.old_e = [[-28.0; NB]; 2];
        }
        self.seed = rc.final_range();
        let _ = tell;
        for ch in 0..c {
            self.synthesize(ch, lm, transient, &freq[ch], pf_pitch, pf_gain, pf_tapset, &mut out[ch]);
        }
        self.pf_old = Pf { period: self.pf.period, gain: self.pf.gain, tapset: self.pf.tapset };
        self.pf = Pf { period: pf_pitch, gain: pf_gain, tapset: pf_tapset };
        if lm != 0 {
            self.pf_old = Pf { period: self.pf.period, gain: self.pf.gain, tapset: self.pf.tapset };
        }
    }

    fn coarse_energy(&mut self, rc: &mut Rc, lm: usize, start: usize, end: usize, intra: bool, budget: i32) {
        // `CELT_BETA_COEF` è già 1 - beta: la parte di `q` che passa alla banda successiva.
        let (coef, beta) = if intra { (0.0, 1.0 - 4915.0 / 32768.0) } else { (CELT_ALPHA_COEF[lm], CELT_BETA_COEF[lm]) };
        let model = &CELT_COARSE_ENERGY_DIST[(lm * 2 + intra as usize) * 42..];
        let mut prev = [0f32; 2];
        for i in start..end {
            for ch in 0..self.ch {
                let tell = rc.tell();
                let qi: i32 = if budget - tell >= 15 {
                    let pi = 2 * i.min(20);
                    rc.laplace((model[pi] as u32) << 7, (model[pi + 1] as u32) << 6)
                } else if budget - tell >= 2 {
                    let v = rc.cdf(&CELT_MODEL_ENERGY_SMALL) as i32;
                    (v >> 1) ^ -(v & 1)
                } else if budget - tell >= 1 {
                    -(rc.bit_log(1) as i32)
                } else {
                    -1
                };
                let q = qi as f32;
                let old = self.old_e[ch][i].max(-9.0);
                let tmp = (coef * old + prev[ch] + q).max(-28.0);
                self.old_e[ch][i] = tmp;
                prev[ch] += beta * q;
            }
        }
    }

    fn fine_energy(&mut self, rc: &mut Rc, a: &Alloc, start: usize, end: usize) {
        for i in start..end {
            let fb = a.fine_bits[i];
            if fb <= 0 {
                continue;
            }
            for ch in 0..self.ch {
                let q2 = rc.raw(fb as u32) as f32;
                let off = (q2 + 0.5) * (1u32 << (14 - fb)) as f32 / 16384.0 - 0.5;
                self.old_e[ch][i] += off;
            }
        }
    }

    fn finalise_energy(&mut self, rc: &mut Rc, a: &Alloc, start: usize, end: usize, mut bits_left: i32) {
        for prio in [false, true] {
            for i in start..end {
                if bits_left < self.ch as i32 {
                    break;
                }
                if a.fine_bits[i] >= MAX_FINE_BITS || a.fine_prio[i] != prio {
                    continue;
                }
                for ch in 0..self.ch {
                    let q2 = rc.raw(1) as f32;
                    let off = (q2 - 0.5) * (1u32 << (14 - a.fine_bits[i] - 1)) as f32 / 16384.0;
                    self.old_e[ch][i] += off;
                    bits_left -= 1;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn anti_collapse(&mut self, freq: &mut [Vec<f32>], collapse: &[[u8; NB]; 2], a: &Alloc, lm: usize, start: usize, end: usize, blocks: usize) {
        let c = self.ch;
        let mut seed = self.seed;
        for i in start..end {
            let n0 = (CELT_FREQ_BANDS[i + 1] - CELT_FREQ_BANDS[i]) as usize;
            let depth = ((1 + a.pulses[i]) / n0 as i32) >> lm;
            let thresh = 0.5 * exp2(-0.125 * depth as f32);
            let sqrt_1 = 1.0 / sqrt((n0 << lm) as f32);
            for ch in 0..c {
                let mut p1 = self.log_e[ch][i];
                let mut p2 = self.log_e2[ch][i];
                if c == 1 {
                    p1 = p1.max(self.log_e[1][i]);
                    p2 = p2.max(self.log_e2[1][i]);
                }
                let ediff = (self.old_e[ch][i] - p1.min(p2)).max(0.0);
                let mut r = 2.0 * exp2(-ediff);
                if lm == 3 {
                    r *= core::f32::consts::SQRT_2;
                }
                r = r.min(thresh) * sqrt_1;
                let base = (CELT_FREQ_BANDS[i] as usize) << lm;
                let mut renorm = false;
                for k in 0..(1usize << lm) {
                    if collapse[ch][i] & (1 << k) == 0 {
                        for j in 0..n0 {
                            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            freq[ch][base + (j << lm) + k] = if seed & 0x8000 != 0 { r } else { -r };
                        }
                        renorm = true;
                    }
                }
                if renorm {
                    renormalize(&mut freq[ch][base..base + (n0 << lm)], n0 << lm, 1.0);
                }
            }
        }
        let _ = blocks;
        self.seed = seed;
    }

    #[allow(clippy::too_many_arguments)]
    fn synthesize(&mut self, ch: usize, lm: usize, transient: bool, freq: &[f32], pitch: usize, gain: f32, tapset: usize, out: &mut Vec<f32>) {
        let n = OVERLAP << lm;
        out.clear();
        out.resize(n, 0.0);
        let (blocks, m) = if transient { (1usize << lm, OVERLAP) } else { (1, n) };
        let dct = &self.dct[if transient { 0 } else { lm }];
        let mut inp = vec![0f32; m];
        let mut u = vec![0f32; m];
        let a = (m - OVERLAP) / 2;
        for b in 0..blocks {
            for j in 0..m {
                inp[j] = freq[j * blocks + b];
            }
            dct.run(&inp, &mut u);
            // v[t] = w(t) * unfold(u)[t], solo la parte non nulla [a, a+m+OVERLAP)
            let o = &mut out[b * m..(b + 1) * m];
            for t in 0..m + OVERLAP {
                let tt = a + t;
                let raw = if tt < m / 2 {
                    u[tt + m / 2]
                } else if tt < 3 * m / 2 {
                    -u[3 * m / 2 - 1 - tt]
                } else {
                    -u[tt - 3 * m / 2]
                };
                let w = if t < OVERLAP {
                    self.window[t]
                } else if t < m {
                    1.0
                } else {
                    self.window[m + OVERLAP - 1 - t]
                };
                let v = raw * w * SYNTH_SCALE;
                if t < m {
                    o[t] = v + if t < OVERLAP { self.tail[ch][t] } else { 0.0 };
                } else {
                    self.tail[ch][t - m] = v;
                }
            }
        }
        // filtro di pitch (IIR sulla storia già filtrata)
        let mut buf = Vec::with_capacity(HIST + n);
        buf.extend_from_slice(&self.hist[ch]);
        buf.extend_from_slice(out);
        let t_old = self.pf_old.period.max(15);
        let t_cur = self.pf.period.max(15);
        let t_new = pitch.max(15);
        comb(&mut buf, HIST, OVERLAP.min(n), t_old, t_cur, self.pf_old.gain, self.pf.gain, self.pf_old.tapset, self.pf.tapset, &self.window);
        if lm != 0 {
            comb(&mut buf, HIST + OVERLAP, n - OVERLAP, t_cur, t_new, self.pf.gain, gain, self.pf.tapset, tapset, &self.window);
        }
        self.hist[ch].copy_from_slice(&buf[n..n + HIST]);
        // de-enfasi
        let mut mem = self.deemph[ch];
        for i in 0..n {
            let v = buf[HIST + i] + 0.850_006_1 * mem;
            mem = v;
            out[i] = v;
        }
        self.deemph[ch] = mem;
    }
}

/// Filtro a pettine sul tratto `[start, start+len)` di `buf` (sul posto): dissolvenza da (t0,g0)
/// a (t1,g1) nei primi OVERLAP campioni, poi solo (t1,g1).
#[allow(clippy::too_many_arguments)]
fn comb(buf: &mut [f32], start: usize, len: usize, t0: usize, t1: usize, g0: f32, g1: f32, ts0: usize, ts1: usize, window: &[f32; OVERLAP]) {
    if g0 == 0.0 && g1 == 0.0 {
        return;
    }
    let tp = |ts: usize, k: usize| CELT_POSTFILTER_TAPS[ts * 3 + k];
    let (g00, g01, g02) = (g0 * tp(ts0, 0), g0 * tp(ts0, 1), g0 * tp(ts0, 2));
    let (g10, g11, g12) = (g1 * tp(ts1, 0), g1 * tp(ts1, 1), g1 * tp(ts1, 2));
    let same = t0 == t1 && g0 == g1 && ts0 == ts1;
    for i in 0..len {
        let idx = start + i;
        let f = if i < OVERLAP && !same { window[i] * window[i] } else { 1.0 };
        let mut add = f * (g10 * buf[idx - t1] + g11 * (buf[idx - t1 + 1] + buf[idx - t1 - 1]) + g12 * (buf[idx - t1 + 2] + buf[idx - t1 - 2]));
        if f != 1.0 {
            add += (1.0 - f) * (g00 * buf[idx - t0] + g01 * (buf[idx - t0 + 1] + buf[idx - t0 - 1]) + g02 * (buf[idx - t0 + 2] + buf[idx - t0 - 2]));
        }
        buf[idx] += add;
    }
}

fn tf_decode(rc: &mut Rc, start: usize, end: usize, transient: bool, lm: usize, total: i32) -> [i32; NB] {
    let mut res = [0i32; NB];
    let mut budget = total;
    let mut tell = rc.tell();
    let mut logp = if transient { 2 } else { 4 };
    let sel_rsv = lm > 0 && tell + logp + 1 <= budget;
    if sel_rsv {
        budget -= 1;
    }
    let mut changed = 0usize;
    let mut curr = 0usize;
    for i in start..end {
        if tell + logp <= budget {
            curr ^= rc.bit_log(logp as u32) as usize;
            tell = rc.tell();
            changed |= curr;
        }
        res[i] = curr as i32;
        logp = if transient { 4 } else { 5 };
    }
    let tr = transient as usize;
    let at = |sel: usize, ch: usize| CELT_TF_SELECT[lm * 8 + tr * 4 + sel * 2 + ch] as i32;
    let mut sel = 0usize;
    if sel_rsv && at(0, changed) != at(1, changed) {
        sel = rc.bit_log(1) as usize;
    }
    for i in start..end {
        res[i] = at(sel, res[i] as usize);
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn quant_all_bands(q: &mut Qc, a: &Alloc, lm: usize, c: usize, start: usize, end: usize, blocks: usize, total_bits: i32, freq: &mut [Vec<f32>], collapse: &mut [[u8; NB]; 2]) {
    let total = (total_bits << 3) - a.anticollapse_rsv;
    let fb = |i: usize| CELT_FREQ_BANDS[i] as usize;
    let mut norm = vec![vec![0f32; 8 * 100 + 64]; 2];
    let mut update_lowband = true;
    let mut lowband_offset = 0usize;
    let mut remaining = a.balance;
    let mut dual = a.dual;
    for i in start..end {
        let mut cm = [(1u32 << blocks) - 1; 2];
        let band_offset = fb(i) << lm;
        let band_size = (CELT_FREQ_RANGE[i] as usize) << lm;
        let consumed = q.rc.tell_frac();
        let mut effective_lowband: Option<usize> = None;
        let mut b = 0;
        if i != start {
            remaining -= consumed;
        }
        q.rem2 = total - consumed - 1;
        if i < a.coded_bands {
            let curr_balance = remaining / (3.min(a.coded_bands - i) as i32);
            b = (q.rem2 + 1).min(a.pulses[i] + curr_balance).clamp(0, 16383);
        }
        if (fb(i) as i32 - CELT_FREQ_RANGE[i] as i32 >= fb(start) as i32 || i == start + 1) && (update_lowband || lowband_offset == 0) {
            lowband_offset = i;
        }
        if i == start + 1 {
            let count = ((CELT_FREQ_RANGE[i] - CELT_FREQ_RANGE[i - 1]) as usize) << lm;
            for ch in 0..c {
                let (src, dst) = (band_offset - count, band_offset);
                let tmp: Vec<f32> = norm[ch][src..src + count].to_vec();
                norm[ch][dst..dst + count].copy_from_slice(&tmp);
            }
        }
        if lowband_offset != 0 && (q.spread != 3 || blocks > 1 || q.tf[i] < 0) {
            let el = fb(start).max((fb(lowband_offset) as i32 - CELT_FREQ_RANGE[i] as i32).max(0) as usize);
            effective_lowband = Some(el);
            let mut foldstart = lowband_offset;
            loop {
                foldstart -= 1;
                if fb(foldstart) <= el {
                    break;
                }
            }
            let mut foldend = lowband_offset - 1;
            loop {
                foldend += 1;
                if !(foldend < i && fb(foldend) < el + CELT_FREQ_RANGE[i] as usize) {
                    break;
                }
            }
            cm = [0, 0];
            for j in foldstart..foldend {
                cm[0] |= collapse[0][j] as u32;
                cm[1] |= collapse[c - 1][j] as u32;
            }
        }
        if dual && i == a.intensity {
            dual = false;
            for j in (fb(start) << lm)..band_offset {
                norm[0][j] = (norm[0][j] + norm[1][j]) / 2.0;
            }
        }
        let lb = |ch: usize| effective_lowband.map(|e| norm[ch][e << lm..(e << lm) + band_size.max(1)].to_vec());
        let (xs, ys) = freq.split_at_mut(1);
        let x = &mut xs[0][band_offset..band_offset + band_size];
        if dual {
            let lb0 = lb(0);
            let lb1 = if c == 2 { lb(1) } else { None };
            let (n0s, n1s) = norm.split_at_mut(1);
            cm[0] = quant_band(q, i, x, None, band_size, b >> 1, blocks, lb0, lm as i32, Some(&mut n0s[0][band_offset..band_offset + band_size]), 0, 1.0, cm[0]);
            let y = &mut ys[0][band_offset..band_offset + band_size];
            cm[1] = quant_band(q, i, y, None, band_size, b >> 1, blocks, lb1, lm as i32, Some(&mut n1s[0][band_offset..band_offset + band_size]), 0, 1.0, cm[1]);
        } else {
            let lb0 = lb(0);
            let (n0s, _) = norm.split_at_mut(1);
            let y = if c == 2 { Some(&mut ys[0][band_offset..band_offset + band_size]) } else { None };
            cm[0] = quant_band(q, i, x, y, band_size, b, blocks, lb0, lm as i32, Some(&mut n0s[0][band_offset..band_offset + band_size]), 0, 1.0, cm[0] | cm[1]);
            cm[1] = cm[0];
        }
        collapse[0][i] = cm[0] as u8;
        collapse[c - 1][i] = cm[1] as u8;
        remaining += a.pulses[i] + consumed;
        update_lowband = b > (band_size as i32) << 3;
    }
    let _ = lm;
}
