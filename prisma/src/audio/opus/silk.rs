//! Strato SILK di Opus (RFC 6716 §4.2), scritto dalla specifica. La sintesi è in virgola mobile.
use super::rc::{ilog, Rc};
use super::tab::*;
use alloc::{vec, vec::Vec};

pub const HIST: usize = 328;
const MAX_LAG: usize = 288 + 2;
const LTP_ORDER: usize = 5;

struct Frame {
    coded: bool,
    log_gain: i32,
    nlsf: [i16; 16],
    lpc: [f32; 16],
    output: Vec<f32>,
    lpc_hist: Vec<f32>,
    primary_lag: i32,
    prev_voiced: bool,
}

impl Frame {
    fn new() -> Frame {
        Frame { coded: false, log_gain: 0, nlsf: [0; 16], lpc: [0.0; 16], output: vec![0.0; 2 * HIST], lpc_hist: vec![0.0; 2 * HIST], primary_lag: 0, prev_voiced: false }
    }
    fn flush(&mut self) {
        if !self.coded {
            return;
        }
        *self = Frame::new();
    }
}

pub struct Silk {
    frame: [Frame; 2],
    prev_w: [f32; 2],
    w: [f32; 2],
    midonly: bool,
    prev_coded: usize,
    subframes: usize,
    sflength: usize,
    flength: usize,
    interp: i32,
    bw: usize,
    wb: bool,
}

fn mulh(a: i64, b: i64) -> i64 {
    (a * b) >> 32
}
fn round_mull(a: i64, b: i64, s: u32) -> i64 {
    (((a * b) >> (s - 1)) + 1) >> 1
}

fn stabilize_lsf(nlsf: &mut [i16; 16], order: usize, min_delta: &[u16]) {
    let md = |i: usize| min_delta[i] as i32;
    for _pass in 0..20 {
        let mut min_diff = 0;
        let mut k = 0;
        for i in 0..=order {
            let low = if i != 0 { nlsf[i - 1] as i32 } else { 0 };
            let high = if i != order { nlsf[i] as i32 } else { 32768 };
            let diff = (high - low) - md(i);
            if diff < min_diff {
                min_diff = diff;
                k = i;
            }
        }
        if min_diff == 0 {
            return;
        }
        if k == 0 {
            nlsf[0] = md(0) as i16;
        } else if k == order {
            nlsf[order - 1] = (32768 - md(order)) as i16;
        } else {
            let mut min_center = 0;
            let mut max_center = 32768;
            for i in 0..k {
                min_center += md(i);
            }
            min_center += md(k) >> 1;
            for i in (k + 1..=order).rev() {
                max_center -= md(i);
            }
            max_center -= md(k) >> 1;
            let mut center = nlsf[k - 1] as i32 + nlsf[k] as i32;
            center = (center >> 1) + (center & 1);
            center = max_center.min(min_center.max(center));
            nlsf[k - 1] = (center - (md(k) >> 1)) as i16;
            nlsf[k] = (nlsf[k - 1] as i32 + md(k)) as i16;
        }
    }
    for i in 1..order {
        let v = nlsf[i];
        let mut j = i as isize - 1;
        while j >= 0 && nlsf[j as usize] > v {
            nlsf[j as usize + 1] = nlsf[j as usize];
            j -= 1;
        }
        nlsf[(j + 1) as usize] = v;
    }
    if (nlsf[0] as i32) < md(0) {
        nlsf[0] = md(0) as i16;
    }
    for i in 1..order {
        nlsf[i] = (nlsf[i] as i32).max((nlsf[i - 1] as i32 + md(i)).min(32767)) as i16;
    }
    if nlsf[order - 1] as i32 > 32768 - md(order) {
        nlsf[order - 1] = (32768 - md(order)) as i16;
    }
    for i in (0..order - 1).rev() {
        if nlsf[i] as i32 > nlsf[i + 1] as i32 - md(i + 1) {
            nlsf[i] = (nlsf[i + 1] as i32 - md(i + 1)) as i16;
        }
    }
}

fn lpc_stable(lpc: &[i16; 16], order: usize) -> bool {
    let mut rows = [[0i64; 16]; 2];
    let mut dc = 0i32;
    for k in 0..order {
        dc += lpc[k] as i32;
        rows[0][k] = lpc[k] as i64 * 4096;
    }
    if dc >= 4096 {
        return false;
    }
    let mut total: i64 = 1 << 30;
    let mut cur = 0usize;
    let mut k = order - 1;
    loop {
        let row = rows[cur];
        if row[k].abs() > 16773022 {
            return false;
        }
        let rc = -(row[k] * 128);
        let gaindiv = (1i64 << 30) - mulh(rc, rc);
        total = (mulh(total, gaindiv) << 2) & 0xFFFF_FFFF;
        if total >= 1 << 31 {
            total -= 1 << 32;
        }
        if k == 0 {
            return total >= 107374;
        }
        let fbits = ilog(gaindiv as u32);
        let mut gain = ((1i64 << 29) - 1) / (gaindiv >> (fbits + 1 - 16));
        let error = (1i64 << 29) - (((gaindiv << (15 + 16 - fbits)) * gain) >> 16);
        gain = (gain << 16) + ((error * gain) >> 13);
        let next = 1 - cur;
        for j in 0..k {
            let x = (row[j] - round_mull(row[k - j - 1], rc, 31)).clamp(i32::MIN as i64, i32::MAX as i64);
            let tmp = round_mull(x, gain, fbits as u32);
            if tmp < i32::MIN as i64 || tmp > i32::MAX as i64 {
                return false;
            }
            rows[next][j] = tmp;
        }
        cur = next;
        k -= 1;
    }
}

fn lsp2poly(lsp: &[i32], pol: &mut [i32], half: usize, off: usize) {
    // lsp[off + 2*i]
    pol[0] = 65536;
    pol[1] = -lsp[off];
    for i in 1..half {
        pol[i + 1] = pol[i - 1] * 2 - round_mull(lsp[off + 2 * i] as i64, pol[i] as i64, 16) as i32;
        let mut j = i;
        while j > 1 {
            pol[j] += pol[j - 2] - round_mull(lsp[off + 2 * i] as i64, pol[j - 1] as i64, 16) as i32;
            j -= 1;
        }
        pol[1] -= lsp[off + 2 * i];
    }
}

fn lsf2lpc(nlsf: &[i16; 16], order: usize) -> [f32; 16] {
    let mut lsp = [0i32; 16];
    for k in 0..order {
        let index = (nlsf[k] >> 8) as usize;
        let offset = (nlsf[k] & 255) as i32;
        let k2 = if order == 10 { SILK_LSF_ORDERING_NBMB[k] } else { SILK_LSF_ORDERING_WB[k] } as usize;
        let mut v = SILK_COSINE[index] as i32 * 256;
        v += (SILK_COSINE[index + 1] as i32 - SILK_COSINE[index] as i32) * offset;
        lsp[k2] = (v + 4) >> 3;
    }
    let mut p = [0i32; 9];
    let mut q = [0i32; 9];
    lsp2poly(&lsp, &mut p, order >> 1, 0);
    lsp2poly(&lsp, &mut q, order >> 1, 1);
    let mut lpc32 = [0i32; 16];
    for k in 0..order >> 1 {
        let pt = p[k + 1] + p[k];
        let qt = q[k + 1] - q[k];
        lpc32[k] = -qt - pt;
        lpc32[order - k - 1] = qt - pt;
    }
    let mut lpc = [0i16; 16];
    let mut i = 0;
    while i < 10 {
        let mut maxabs = 0u32;
        let mut kk = 0usize;
        for j in 0..order {
            let x = lpc32[j].unsigned_abs();
            if x > maxabs {
                maxabs = x;
                kk = j;
            }
        }
        maxabs = (maxabs + 16) >> 5;
        if maxabs > 32767 {
            maxabs = maxabs.min(163838);
            let mut chirp_base = 65470 - ((((maxabs - 32767) as u64) << 14) / (((maxabs as u64) * (kk as u64 + 1)) >> 2)) as u32;
            let mut chirp = chirp_base;
            for k in 0..order {
                lpc32[k] = round_mull(lpc32[k] as i64, chirp as i64, 16) as i32;
                chirp = ((chirp_base as u64 * chirp as u64 + 32768) >> 16) as u32;
            }
            let _ = &mut chirp_base;
        } else {
            break;
        }
        i += 1;
    }
    if i == 10 {
        for k in 0..order {
            let x = (lpc32[k] + 16) >> 5;
            lpc[k] = x.clamp(-32768, 32767) as i16;
            lpc32[k] = (lpc[k] as i32) << 5;
        }
    } else {
        for k in 0..order {
            lpc[k] = ((lpc32[k] + 16) >> 5) as i16;
        }
    }
    let mut i = 1;
    while i <= 16 && !lpc_stable(&lpc, order) {
        let chirp_base = 65536u32 - (1 << i);
        let mut chirp = chirp_base;
        for k in 0..order {
            lpc32[k] = round_mull(lpc32[k] as i64, chirp as i64, 16) as i32;
            lpc[k] = ((lpc32[k] + 16) >> 5) as i16;
            chirp = ((chirp_base as u64 * chirp as u64 + 32768) >> 16) as u32;
        }
        i += 1;
    }
    let mut out = [0f32; 16];
    for k in 0..order {
        out[k] = lpc[k] as f32 / 4096.0;
    }
    out
}

impl Silk {
    pub fn new() -> Silk {
        Silk { frame: [Frame::new(), Frame::new()], prev_w: [0.0; 2], w: [0.0; 2], midonly: false, prev_coded: 0, subframes: 4, sflength: 0, flength: 0, interp: 4, bw: 0, wb: false }
    }

    pub fn flush(&mut self) {
        self.frame[0].flush();
        self.frame[1].flush();
        self.prev_w = [0.0; 2];
    }

    fn decode_lpc(&mut self, ch: usize, rc: &mut Rc, voiced: bool) -> ([f32; 16], [f32; 16], bool, usize) {
        let wb = self.wb;
        let order = if wb { 16 } else { 10 };
        let lsf_i1 = rc.cdf(&SILK_MODEL_LSF_S1[((wb as usize) * 2 + voiced as usize) * 33..]);
        let mut i2 = [0i32; 16];
        for i in 0..order {
            let sel = if wb { SILK_LSF_S2_MODEL_SEL_WB[lsf_i1 * 16 + i] } else { SILK_LSF_S2_MODEL_SEL_NBMB[lsf_i1 * 10 + i] } as usize;
            let mut v = rc.cdf(&SILK_MODEL_LSF_S2[sel * 10..]) as i32 - 4;
            if v == -4 {
                v -= rc.cdf(&SILK_MODEL_LSF_S2_EXT) as i32;
            } else if v == 4 {
                v += rc.cdf(&SILK_MODEL_LSF_S2_EXT) as i32;
            }
            i2[i] = v;
        }
        let mut res = [0i32; 16];
        for i in (0..order).rev() {
            let qstep = if wb { 9830 } else { 11796 };
            let mut r = i2[i] * 1024;
            if i2[i] < 0 {
                r += 102;
            } else if i2[i] > 0 {
                r -= 102;
            }
            r = (r * qstep) >> 16;
            if i + 1 < order {
                let weight = if wb {
                    SILK_LSF_PRED_WEIGHTS_WB[SILK_LSF_WEIGHT_SEL_WB[lsf_i1 * 15 + i] as usize * 15 + i]
                } else {
                    SILK_LSF_PRED_WEIGHTS_NBMB[SILK_LSF_WEIGHT_SEL_NBMB[lsf_i1 * 9 + i] as usize * 9 + i]
                } as i32;
                r += (res[i + 1] * weight) >> 8;
            }
            res[i] = r;
        }
        let mut nlsf = [0i16; 16];
        for i in 0..order {
            let cb = |j: usize| -> i32 { (if wb { SILK_LSF_CODEBOOK_WB[lsf_i1 * 16 + j] } else { SILK_LSF_CODEBOOK_NBMB[lsf_i1 * 10 + j] }) as i32 };
            let cur = cb(i);
            let prev = if i > 0 { cb(i - 1) } else { 0 };
            let next = if i + 1 < order { cb(i + 1) } else { 256 };
            let weight_sq = (1024 / (cur - prev) + 1024 / (next - cur)) << 16;
            let ipart = ilog(weight_sq as u32);
            let fpart = (weight_sq >> (ipart - 8)) & 127;
            let y = (if ipart & 1 != 0 { 32768 } else { 46214 }) >> ((32 - ipart) >> 1);
            let weight = y + ((213 * fpart * y) >> 16);
            let value = cur * 128 + (res[i] * 16384) / weight;
            nlsf[i] = value.clamp(0, 32767) as i16;
        }
        stabilize_lsf(&mut nlsf, order, if wb { &SILK_LSF_MIN_SPACING_WB } else { &SILK_LSF_MIN_SPACING_NBMB });
        let mut leadin = [0f32; 16];
        let mut has_leadin = false;
        let body;
        let fr = &self.frame[ch];
        if self.subframes == 4 {
            let mut offset = rc.cdf(&SILK_MODEL_LSF_INTERPOLATION_OFFSET) as i32;
            if offset != 4 && fr.coded {
                if offset != 0 {
                    let mut lead = [0i16; 16];
                    for i in 0..order {
                        lead[i] = (fr.nlsf[i] as i32 + (((nlsf[i] as i32 - fr.nlsf[i] as i32) * offset) >> 2)) as i16;
                    }
                    leadin = lsf2lpc(&lead, order);
                } else {
                    leadin = fr.lpc;
                }
                has_leadin = true;
            } else {
                offset = 4;
            }
            self.interp = offset;
            body = lsf2lpc(&nlsf, order);
        } else {
            self.interp = 4;
            body = lsf2lpc(&nlsf, order);
        }
        let fr = &mut self.frame[ch];
        fr.nlsf = nlsf;
        fr.lpc = body;
        (leadin, body, has_leadin, order)
    }

    fn excitation(&mut self, rc: &mut Rc, out: &mut [f32], qoffset_high: usize, active: bool, voiced: bool) {
        let mut seed = rc.cdf(&SILK_MODEL_LCG_SEED) as u32;
        let blocks = SILK_SHELL_BLOCKS[self.bw * 2 + (self.subframes >> 2)] as usize;
        let rate = rc.cdf(&SILK_MODEL_EXC_RATE[(voiced as usize) * 10..]);
        let mut pulses = [0usize; 20];
        let mut lsbs = [0usize; 20];
        for i in 0..blocks {
            pulses[i] = rc.cdf(&SILK_MODEL_PULSE_COUNT[rate * 19..]);
            if pulses[i] == 17 {
                loop {
                    lsbs[i] += 1;
                    if lsbs[i] == 10 {
                        break;
                    }
                    pulses[i] = rc.cdf(&SILK_MODEL_PULSE_COUNT[9 * 19..]);
                    if pulses[i] != 17 {
                        break;
                    }
                }
                if lsbs[i] == 10 {
                    pulses[i] = rc.cdf(&SILK_MODEL_PULSE_COUNT[10 * 19..]);
                }
            }
        }
        let mut exc = [0i32; 320];
        let count_children = |rc: &mut Rc, model: usize, total: i32, child: &mut [i32; 2]| {
            if total != 0 {
                let off = model * 168 + ((((total - 1 + 5) * (total - 1)) >> 1) as usize);
                child[0] = rc.cdf(&SILK_MODEL_PULSE_LOCATION[off..]) as i32;
                child[1] = total - child[0];
            } else {
                *child = [0, 0];
            }
        };
        for i in 0..blocks {
            if pulses[i] == 0 {
                continue;
            }
            let loc = &mut exc[16 * i..16 * i + 16];
            let mut b0 = [0i32; 2];
            b0[0] = pulses[i] as i32;
            let mut b1 = [0i32; 2];
            count_children(rc, 0, b0[0], &mut b1);
            let mut pos = 0;
            for b in 0..2 {
                let mut b2 = [0i32; 2];
                count_children(rc, 1, b1[b], &mut b2);
                for c in 0..2 {
                    let mut b3 = [0i32; 2];
                    count_children(rc, 2, b2[c], &mut b3);
                    for d in 0..2 {
                        let mut ch = [0i32; 2];
                        count_children(rc, 3, b3[d], &mut ch);
                        loc[pos] = ch[0];
                        loc[pos + 1] = ch[1];
                        pos += 2;
                    }
                }
            }
        }
        for i in 0..blocks << 4 {
            for _ in 0..lsbs[i >> 4] {
                exc[i] = (exc[i] << 1) | rc.cdf(&SILK_MODEL_EXCITATION_LSB) as i32;
            }
        }
        for i in 0..blocks << 4 {
            if exc[i] != 0 {
                let idx = (((active as usize + voiced as usize) * 2 + qoffset_high) * 7 + pulses[i >> 4].min(6)) * 3;
                if rc.cdf(&SILK_MODEL_EXCITATION_SIGN[idx..]) == 0 {
                    exc[i] = -exc[i];
                }
            }
        }
        for i in 0..blocks << 4 {
            let value = exc[i];
            let mut e = value * 256 | SILK_QUANT_OFFSET[voiced as usize * 2 + qoffset_high] as i32;
            if value < 0 {
                e += 20;
            } else if value > 0 {
                e -= 20;
            }
            seed = seed.wrapping_mul(196314165).wrapping_add(907633515);
            if seed & 0x8000_0000 != 0 {
                e = -e;
            }
            seed = seed.wrapping_add(value as u32);
            out[i] = e as f32 / 8388608.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn decode_frame(&mut self, rc: &mut Rc, frame_num: usize, ch: usize, coded_channels: usize, active: bool, active1: bool, redundant: bool, out_channels: usize) {
        if coded_channels == 2 && ch == 0 {
            let n = rc.cdf(&SILK_MODEL_STEREO_S1) as i32;
            let wi0 = rc.cdf(&SILK_MODEL_STEREO_S2) as i32 + 3 * (n / 5);
            let ws0 = rc.cdf(&SILK_MODEL_STEREO_S3) as i32;
            let wi1 = rc.cdf(&SILK_MODEL_STEREO_S2) as i32 + 3 * (n % 5);
            let ws1 = rc.cdf(&SILK_MODEL_STEREO_S3) as i32;
            let mut w = [0i32; 2];
            for (i, (wi, ws)) in [(wi0, ws0), (wi1, ws1)].into_iter().enumerate() {
                let a = SILK_STEREO_WEIGHTS[wi as usize] as i32;
                let b = SILK_STEREO_WEIGHTS[wi as usize + 1] as i32;
                w[i] = a + (((b - a) * 6554) >> 16) * (ws * 2 + 1);
            }
            self.w[0] = (w[0] - w[1]) as f32 / 8192.0;
            self.w[1] = w[1] as f32 / 8192.0;
            self.midonly = if active1 { false } else { rc.cdf(&SILK_MODEL_MID_ONLY) != 0 };
        }
        let (qoffset_high, voiced);
        if !active {
            qoffset_high = rc.cdf(&SILK_MODEL_FRAME_TYPE_INACTIVE);
            voiced = false;
        } else {
            let t = rc.cdf(&SILK_MODEL_FRAME_TYPE_ACTIVE);
            qoffset_high = t & 1;
            voiced = t >> 1 != 0;
        }
        let mut gain = [0f32; 4];
        for i in 0..self.subframes {
            let mut log_gain: i32;
            let fr = &self.frame[ch];
            if i == 0 && (frame_num == 0 || !fr.coded) {
                let x = rc.cdf(&SILK_MODEL_GAIN_HIGHBITS[(active as usize + voiced as usize) * 9..]) as i32;
                log_gain = (x << 3) | rc.cdf(&SILK_MODEL_GAIN_LOWBITS) as i32;
                if fr.coded {
                    log_gain = log_gain.max(fr.log_gain - 16);
                }
            } else {
                let d = rc.cdf(&SILK_MODEL_GAIN_DELTA) as i32;
                log_gain = ((d << 1) - 16).max(fr.log_gain + d - 4).clamp(0, 63);
            }
            self.frame[ch].log_gain = log_gain;
            let lg = (log_gain * 0x1D1C71 >> 16) + 2090;
            let ipart = lg >> 7;
            let fpart = lg & 127;
            let lin = (1i64 << ipart) + (((-174 * fpart * (128 - fpart)) >> 16) + fpart) as i64 * ((1i64 << ipart) >> 7);
            gain[i] = lin as f32 / 65536.0;
        }
        let (leadin, body, has_leadin, order) = self.decode_lpc(ch, rc, voiced);

        let mut lag = [0usize; 4];
        let mut taps = [[0f32; 5]; 4];
        let mut ltpscale = 15565.0 / 16384.0;
        if voiced {
            let mut absolute = frame_num == 0 || !self.frame[ch].prev_voiced;
            let mut primary = 0i32;
            if !absolute {
                let delta = rc.cdf(&SILK_MODEL_PITCH_DELTA) as i32;
                if delta != 0 {
                    primary = self.frame[ch].primary_lag + delta - 9;
                } else {
                    absolute = true;
                }
            }
            if absolute {
                let high = rc.cdf(&SILK_MODEL_PITCH_HIGHBITS) as i32;
                let low = match self.bw {
                    0 => rc.cdf(&SILK_MODEL_PITCH_LOWBITS_NB),
                    1 => rc.cdf(&SILK_MODEL_PITCH_LOWBITS_MB),
                    _ => rc.cdf(&SILK_MODEL_PITCH_LOWBITS_WB),
                } as i32;
                primary = SILK_PITCH_MIN_LAG[self.bw] as i32 + high * SILK_PITCH_SCALE[self.bw] as i32 + low;
            }
            self.frame[ch].primary_lag = primary;
            let mut offs = [0i32; 4];
            if self.subframes == 2 {
                if self.bw == 0 {
                    let k = rc.cdf(&SILK_MODEL_PITCH_CONTOUR_NB10MS);
                    for j in 0..2 {
                        offs[j] = SILK_PITCH_OFFSET_NB10MS[k * 2 + j] as i32;
                    }
                } else {
                    let k = rc.cdf(&SILK_MODEL_PITCH_CONTOUR_MBWB10MS);
                    for j in 0..2 {
                        offs[j] = SILK_PITCH_OFFSET_MBWB10MS[k * 2 + j] as i32;
                    }
                }
            } else if self.bw == 0 {
                let k = rc.cdf(&SILK_MODEL_PITCH_CONTOUR_NB20MS);
                for j in 0..4 {
                    offs[j] = SILK_PITCH_OFFSET_NB20MS[k * 4 + j] as i32;
                }
            } else {
                let k = rc.cdf(&SILK_MODEL_PITCH_CONTOUR_MBWB20MS);
                for j in 0..4 {
                    offs[j] = SILK_PITCH_OFFSET_MBWB20MS[k * 4 + j] as i32;
                }
            }
            for i in 0..self.subframes {
                lag[i] = (primary + offs[i]).clamp(SILK_PITCH_MIN_LAG[self.bw] as i32, SILK_PITCH_MAX_LAG[self.bw] as i32) as usize;
            }
            let filt = rc.cdf(&SILK_MODEL_LTP_FILTER);
            for i in 0..self.subframes {
                let (idx, tp): (usize, &[i8]) = match filt {
                    0 => (rc.cdf(&SILK_MODEL_LTP_FILTER0_SEL), &SILK_LTP_FILTER0_TAPS),
                    1 => (rc.cdf(&SILK_MODEL_LTP_FILTER1_SEL), &SILK_LTP_FILTER1_TAPS),
                    _ => (rc.cdf(&SILK_MODEL_LTP_FILTER2_SEL), &SILK_LTP_FILTER2_TAPS),
                };
                for j in 0..5 {
                    taps[i][j] = tp[idx * 5 + j] as f32 / 128.0;
                }
            }
            if frame_num == 0 {
                ltpscale = SILK_LTP_SCALE_FACTOR[rc.cdf(&SILK_MODEL_LTP_SCALE_INDEX)] as f32 / 16384.0;
            }
        }
        let mut residual = vec![0f32; MAX_LAG + HIST];
        self.excitation(rc, &mut residual[MAX_LAG..], qoffset_high, active, voiced);
        if ch >= out_channels || redundant {
            return;
        }
        let sfl = self.sflength;
        let interp = self.interp;
        let fr = &mut self.frame[ch];
        for i in 0..self.subframes {
            let coef = if i < 2 && has_leadin { &leadin } else { &body };
            let dst_base = HIST + i * sfl;
            let res_base = MAX_LAG + i * sfl;
            if voiced {
                let (out_end, scale): (isize, f32) = if i < 2 || interp == 4 { (-((i * sfl) as isize), ltpscale) } else { (-(((i - 2) * sfl) as isize), 1.0) };
                let mut j = -(lag[i] as isize) - (LTP_ORDER / 2) as isize;
                while j < out_end {
                    let mut sum = fr.output[(dst_base as isize + j) as usize];
                    for k in 0..order {
                        sum -= coef[k] * fr.output[(dst_base as isize + j - k as isize - 1) as usize];
                    }
                    residual[(res_base as isize + j) as usize] = sum.clamp(-1.0, 1.0) * scale / gain[i];
                    j += 1;
                }
                if out_end != 0 {
                    let rescale = gain[i - 1] / gain[i];
                    for j in out_end..0 {
                        residual[(res_base as isize + j) as usize] *= rescale;
                    }
                }
                for j in 0..sfl {
                    let mut sum = residual[res_base + j];
                    for k in 0..LTP_ORDER {
                        sum += taps[i][k] * residual[(res_base + j) + LTP_ORDER / 2 - lag[i] - k];
                    }
                    residual[res_base + j] = sum;
                }
            }
            for j in 0..sfl {
                let mut sum = residual[res_base + j] * gain[i];
                for k in 1..=order {
                    sum += coef[k - 1] * fr.lpc_hist[dst_base + j - k];
                }
                fr.lpc_hist[dst_base + j] = sum;
                fr.output[dst_base + j] = sum.clamp(-1.0, 1.0);
            }
        }
        fr.prev_voiced = voiced;
        let fl = self.flength;
        fr.lpc_hist.copy_within(fl..fl + HIST, 0);
        fr.output.copy_within(fl..fl + HIST, 0);
        fr.coded = true;
    }

    /// Decodifica un super-fotogramma SILK (10-60 ms) a 8/12/16 kHz in `out[0..coded_channels]`.
    /// Stereo: uscita sinistra/destra; mono: solo `out[0]`. Ritorna i campioni per canale.
    pub fn decode(&mut self, rc: &mut Rc, bw: usize, coded: usize, duration_ms: usize, out: &mut [Vec<f32>; 2]) -> usize {
        let nb = 1 + (duration_ms > 20) as usize + (duration_ms > 40) as usize;
        self.subframes = duration_ms / nb / 5;
        self.sflength = 20 * (bw + 2);
        self.flength = self.sflength * self.subframes;
        self.bw = bw;
        self.wb = bw == 2;
        if coded > self.prev_coded {
            self.frame[1].flush();
        }
        self.prev_coded = coded;
        let mut active = [[false; 3]; 2];
        let mut redundancy = [0usize; 2];
        for i in 0..coded {
            for j in 0..nb {
                active[i][j] = rc.bit_log(1);
            }
            redundancy[i] = rc.bit_log(1) as usize;
        }
        for i in 0..coded {
            if redundancy[i] != 0 && duration_ms > 20 {
                redundancy[i] = rc.cdf(if duration_ms == 40 { &SILK_MODEL_LBRR_FLAGS_40[..] } else { &SILK_MODEL_LBRR_FLAGS_60[..] });
            }
        }
        for i in 0..nb {
            for j in 0..coded {
                if redundancy[j] & (1 << i) != 0 {
                    let active1 = !(j == 0 && redundancy[1] & (1 << i) == 0);
                    self.decode_frame(rc, i, j, coded, true, active1, true, 2);
                }
            }
            self.midonly = false;
        }
        for c in 0..2 {
            out[c].clear();
        }
        let fl = self.flength;
        for i in 0..nb {
            for j in 0..coded {
                if self.midonly {
                    break;
                }
                let a1 = active[1][i];
                self.decode_frame(rc, i, j, coded, active[j][i], a1, false, coded);
            }
            if self.midonly && self.frame[1].coded {
                self.frame[1].flush();
            }
            if coded == 1 {
                let m = &self.frame[0].output;
                // il canale mono è la media pesata di SILK ritardata di due campioni
                out[0].extend_from_slice(&m[HIST - fl - 2..HIST - 2]);
            } else {
                let mut l = vec![0f32; fl];
                let mut r = vec![0f32; fl];
                self.unmix(&mut l, &mut r);
                out[0].extend_from_slice(&l);
                out[1].extend_from_slice(&r);
            }
            self.midonly = false;
        }
        nb * fl
    }

    fn unmix(&mut self, l: &mut [f32], r: &mut [f32]) {
        let fl = self.flength;
        let mid = &self.frame[0].output;
        let side = &self.frame[1].output;
        let base = HIST - fl;
        let (w0p, w1p) = (self.prev_w[0], self.prev_w[1]);
        let (w0, w1) = (self.w[0], self.w[1]);
        let n1 = SILK_STEREO_INTERP_LEN[self.bw] as usize;
        for i in 0..fl {
            let (a0, a1) = if i < n1 { (w0p + i as f32 * (w0 - w0p) / n1 as f32, w1p + i as f32 * (w1 - w1p) / n1 as f32) } else { (w0, w1) };
            // la coppia stereo esce ritardata di due campioni, come il mono
            let m = |k: isize| mid[(base as isize + i as isize + k - 1) as usize];
            let s1 = side[base + i - 2];
            let p0 = 0.25 * (m(-2) + 2.0 * m(-1) + m(0));
            l[i] = ((1.0 + a1) * m(-1) + s1 + a0 * p0).clamp(-1.0, 1.0);
            r[i] = ((1.0 - a1) * m(-1) - s1 - a0 * p0).clamp(-1.0, 1.0);
        }
        self.prev_w = self.w;
    }
}
