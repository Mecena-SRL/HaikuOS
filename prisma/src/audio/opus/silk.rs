//! SILK (RFC 6716 §4.2) in virgola fissa come libopus, quindi esatto al bit: indici, impulsi
//! (shell coder), NLSF → LPC con stabilizzazione, guadagni, pitch e LTP, sintesi, stereo
//! medio/laterale con predizione, frame LBRR letti e scartati. Il ricampionamento a 48 kHz è
//! quello di libopus (sovracampionamento ×2 IIR + interpolatore FIR a 12 fasi).
//! Perdita di pacchetto: niente PLC, chi chiama mette silenzio.
use super::rc::Rc;
use super::tab::*;

fn smulwb(a: i32, b: i32) -> i32 {
    ((a as i64 * (b as i16) as i64) >> 16) as i32
}
fn smlawb(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulwb(b, c))
}
fn smulww(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 16) as i32
}
fn smmul(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 32) as i32
}
fn rround(a: i32, s: u32) -> i32 {
    if s == 1 { (a >> 1) + (a & 1) } else { ((a >> (s - 1)) + 1) >> 1 }
}
fn rround64(a: i64, s: u32) -> i64 {
    if s == 1 { (a >> 1) + (a & 1) } else { ((a >> (s - 1)) + 1) >> 1 }
}
fn sat16(a: i32) -> i16 {
    a.clamp(-32768, 32767) as i16
}
fn lshift_sat(a: i32, s: u32) -> i32 {
    a.clamp(i32::MIN >> s, i32::MAX >> s) << s
}
fn clz(a: i32) -> i32 {
    a.unsigned_abs().leading_zeros() as i32
}
fn inverse_varq(b: i32, q: i32) -> i32 {
    let h = clz(b) - 1;
    let n = b << h;
    let inv = (i32::MAX >> 2) / (n >> 16);
    let r = inv << 16;
    let err = ((1 << 29) - smulwb(n, inv)) << 3;
    let r = r.wrapping_add(smulww(err, inv));
    let sh = 61 - h - q;
    if sh <= 0 { lshift_sat(r, -sh as u32) } else if sh < 32 { r >> sh } else { 0 }
}
fn div_varq(a: i32, b: i32, q: i32) -> i32 {
    let (ha, hb) = (clz(a) - 1, clz(b) - 1);
    let (an, bn) = (a << ha, b << hb);
    let inv = (i32::MAX >> 2) / (bn >> 16);
    let r = smulwb(an, inv);
    let an = an.wrapping_sub(smmul(bn, r).wrapping_shl(3));
    let r = smlawb(r, an, inv);
    let sh = 29 + ha - hb - q;
    if sh < 0 { lshift_sat(r, -sh as u32) } else if sh < 32 { r >> sh } else { 0 }
}
fn log2lin(x: i32) -> i32 {
    if x < 0 {
        return 0;
    }
    if x >= 3967 {
        return i32::MAX;
    }
    let out = 1 << (x >> 7);
    let f = x & 0x7F;
    let p = smlawb(f, f * (128 - f), -174);
    if x < 2048 { out + ((out * p) >> 7) } else { out + (out >> 7) * p }
}

/// Codebook NLSF (NB/MB o WB).
struct Nlsf {
    order: usize,
    step_q16: i32,
    cb1: &'static [u8],
    wght: &'static [i16],
    cb1_icdf: &'static [u8],
    pred: &'static [u8],
    sel: &'static [u8],
    icdf: &'static [u8],
    dmin: &'static [i16],
}
static NLSF_NB: Nlsf = Nlsf { order: 10, step_q16: 11796, cb1: &NB_CB1, wght: &NB_WGHT, cb1_icdf: &NB_CB1_ICDF, pred: &NB_PRED, sel: &NB_SEL, icdf: &NB_CB2_ICDF, dmin: &NB_DMIN };
static NLSF_WB: Nlsf = Nlsf { order: 16, step_q16: 9830, cb1: &WB_CB1, wght: &WB_WGHT, cb1_icdf: &WB_CB1_ICDF, pred: &WB_PRED, sel: &WB_SEL, icdf: &WB_CB2_ICDF, dmin: &WB_DMIN };

impl Nlsf {
    fn unpack(&self, idx: usize, ec_ix: &mut [usize; 16], pred: &mut [u8; 16]) {
        let o = self.order;
        for i in (0..o).step_by(2) {
            let e = self.sel[idx * o / 2 + i / 2] as usize;
            ec_ix[i] = ((e >> 1) & 7) * 9;
            pred[i] = self.pred[i + (e & 1) * (o - 1)];
            ec_ix[i + 1] = ((e >> 5) & 7) * 9;
            pred[i + 1] = self.pred[i + ((e >> 4) & 1) * (o - 1) + 1];
        }
    }
}

/// Ricampionatore SILK → 48 kHz (IIR_FIR di libopus).
#[derive(Clone, Default)]
struct Resampler {
    iir: [i32; 6],
    fir: [i16; 8],
    delay: [i16; 16],
    fs_in: usize,
    delay_n: usize,
    inv_q16: i32,
}

impl Resampler {
    fn new(fs_khz: usize) -> Resampler {
        let mut inv = (((fs_khz as i32 * 1000) << 15) / 48000) << 2;
        while smulww(inv, 48000) < (fs_khz as i32 * 1000) << 1 {
            inv += 1;
        }
        Resampler { fs_in: fs_khz, delay_n: match fs_khz { 8 => 0, 12 => 4, _ => 7 }, inv_q16: inv, ..Default::default() }
    }

    fn up2(&mut self, out: &mut [i16], inp: &[i16]) {
        let s = &mut self.iir;
        for (k, &x) in inp.iter().enumerate() {
            let x = (x as i32) << 10;
            for (h, c) in [(0, &UP2_0), (1, &UP2_1)] {
                let o = 3 * h;
                let y = x - s[o];
                let d = smulwb(y, c[0] as i32);
                let a = s[o] + d;
                s[o] = x + d;
                let y = a - s[o + 1];
                let d = smulwb(y, c[1] as i32);
                let b = s[o + 1] + d;
                s[o + 1] = a + d;
                let y = b - s[o + 2];
                let d = smlawb(y, y, c[2] as i32);
                let a = s[o + 2] + d;
                s[o + 2] = b + d;
                out[2 * k + h] = sat16(rround(a, 10));
            }
        }
    }

    fn iir_fir(&mut self, out: &mut [i16], mut inp: &[i16]) -> usize {
        let batch = self.fs_in * 10;
        let mut buf = [0i16; 2 * 160 + 8];
        buf[..8].copy_from_slice(&self.fir);
        let mut w = 0;
        loop {
            let n = inp.len().min(batch);
            self.up2(&mut buf[8..8 + 2 * n], &inp[..n]);
            let max = (n as i32) << 17;
            let mut idx = 0;
            while idx < max {
                let t = smulwb(idx & 0xFFFF, 12) as usize;
                let b = &buf[(idx >> 16) as usize..];
                let (f, g) = (&FIR12[t * 4..t * 4 + 4], &FIR12[(11 - t) * 4..(11 - t) * 4 + 4]);
                let mut r = 0i32;
                for j in 0..4 {
                    r += b[j] as i32 * f[j] as i32 + b[7 - j] as i32 * g[j] as i32;
                }
                out[w] = sat16(rround(r, 15));
                w += 1;
                idx += self.inv_q16;
            }
            inp = &inp[n..];
            buf.copy_within(2 * n..2 * n + 8, 0);
            if inp.is_empty() {
                break;
            }
        }
        self.fir.copy_from_slice(&buf[..8]);
        w
    }

    fn run(&mut self, out: &mut [i16], inp: &[i16]) -> usize {
        let (f, d) = (self.fs_in, self.delay_n);
        self.delay[d..f].copy_from_slice(&inp[..f - d]);
        let dl = self.delay;
        let w = self.iir_fir(out, &dl[..f]);
        let w = w + self.iir_fir(&mut out[w..], &inp[f - d..inp.len() - d]);
        self.delay[..d].copy_from_slice(&inp[inp.len() - d..]);
        w
    }
}

const INDEP: u8 = 0;
const INDEP_NO_LTP: u8 = 1;
const COND: u8 = 2;

#[derive(Default, Clone)]
struct Indices {
    signal: usize,
    qoff: usize,
    gains: [i32; 4],
    nlsf: [i32; 17],
    interp: i32,
    lag: i32,
    contour: usize,
    per: usize,
    ltp: [usize; 4],
    ltp_scale: usize,
    seed: i32,
}

/// Stato di un canale (silk_decoder_state, solo la parte che serve senza PLC/CNG).
#[derive(Clone)]
struct Chan {
    fs_khz: usize,
    nb_subfr: usize,
    subfr: usize,
    frame: usize,
    ltp_mem: usize,
    order: usize,
    prev_nlsf: [i16; 16],
    first: bool,
    last_gain: i32,
    prev_gain: i32,
    lag_prev: i32,
    prev_signal: usize,
    ec_prev_signal: usize,
    ec_prev_lag: i32,
    out_buf: [i16; 480],
    slpc: [i32; 16],
    exc: [i32; 320],
    vad: [bool; 3],
    lbrr: [bool; 3],
    per_packet: usize,
    decoded: usize,
    ix: Indices,
    res: Resampler,
}

impl Chan {
    fn new() -> Chan {
        Chan {
            fs_khz: 0, nb_subfr: 0, subfr: 0, frame: 0, ltp_mem: 0, order: 0, prev_nlsf: [0; 16], first: true, last_gain: 0,
            prev_gain: 65536, lag_prev: 0, prev_signal: 0, ec_prev_signal: 0, ec_prev_lag: 0, out_buf: [0; 480], slpc: [0; 16],
            exc: [0; 320], vad: [false; 3], lbrr: [false; 3], per_packet: 0, decoded: 0, ix: Indices::default(), res: Resampler::default(),
        }
    }

    fn set_fs(&mut self, fs: usize) {
        self.subfr = 5 * fs;
        let frame = self.nb_subfr * self.subfr;
        if self.fs_khz != fs {
            self.res = Resampler::new(fs);
            self.ltp_mem = 20 * fs;
            self.order = if fs == 16 { 16 } else { 10 };
            self.first = true;
            self.lag_prev = 100;
            self.last_gain = 10;
            self.prev_signal = 0;
            self.out_buf = [0; 480];
            self.slpc = [0; 16];
        }
        self.fs_khz = fs;
        self.frame = frame;
    }

    fn indices(&mut self, rc: &mut Rc, fi: usize, lbrr: bool, cond: u8) {
        let ix = &mut self.ix;
        let t = if lbrr || self.vad[fi] { rc.icdf(&TYPE_VAD, 8) + 2 } else { rc.icdf(&TYPE_NOVAD, 8) };
        ix.signal = t >> 1;
        ix.qoff = t & 1;
        ix.gains[0] = if cond == COND {
            rc.icdf(&DELTA_GAIN, 8) as i32
        } else {
            ((rc.icdf(&GAIN[ix.signal * 8..], 8) << 3) + rc.icdf(&[224, 192, 160, 128, 96, 64, 32, 0], 8)) as i32
        };
        for g in &mut ix.gains[1..self.nb_subfr] {
            *g = rc.icdf(&DELTA_GAIN, 8) as i32;
        }
        let cb = if self.order == 16 { &NLSF_WB } else { &NLSF_NB };
        ix.nlsf[0] = rc.icdf(&cb.cb1_icdf[(ix.signal >> 1) * 32..], 8) as i32;
        let (mut ec_ix, mut pred) = ([0usize; 16], [0u8; 16]);
        cb.unpack(ix.nlsf[0] as usize, &mut ec_ix, &mut pred);
        for i in 0..cb.order {
            let mut v = rc.icdf(&cb.icdf[ec_ix[i]..], 8) as i32;
            if v == 0 {
                v -= rc.icdf(&NLSF_EXT, 8) as i32;
            } else if v == 8 {
                v += rc.icdf(&NLSF_EXT, 8) as i32;
            }
            ix.nlsf[i + 1] = v - 4;
        }
        ix.interp = if self.nb_subfr == 4 { rc.icdf(&NLSF_INTERP, 8) as i32 } else { 4 };
        if ix.signal == 2 {
            let mut abs = true;
            if cond == COND && self.ec_prev_signal == 2 {
                let d = rc.icdf(&PITCH_DELTA, 8) as i32;
                if d > 0 {
                    ix.lag = self.ec_prev_lag + d - 9;
                    abs = false;
                }
            }
            if abs {
                let low: &[u8] = match self.fs_khz { 16 => &[224, 192, 160, 128, 96, 64, 32, 0], 12 => &[213, 171, 128, 85, 43, 0], _ => &[192, 128, 64, 0] };
                ix.lag = (rc.icdf(&PITCH_LAG, 8) * (self.fs_khz >> 1) + rc.icdf(low, 8)) as i32;
            }
            self.ec_prev_lag = ix.lag;
            let contour: &[u8] = match (self.fs_khz == 8, self.nb_subfr == 4) {
                (true, true) => &CONTOUR_NB,
                (true, false) => &CONTOUR_10_NB,
                (false, true) => &CONTOUR,
                _ => &CONTOUR_10,
            };
            ix.contour = rc.icdf(contour, 8);
            ix.per = rc.icdf(&LTP_PER, 8);
            let g: &[u8] = [&LTP_GAIN0[..], &LTP_GAIN1, &LTP_GAIN2][ix.per];
            for k in 0..self.nb_subfr {
                ix.ltp[k] = rc.icdf(g, 8);
            }
            ix.ltp_scale = if cond == INDEP { rc.icdf(&[128, 64, 0], 8) } else { 0 };
        }
        self.ec_prev_signal = ix.signal;
        ix.seed = rc.icdf(&[192, 128, 64, 0], 8) as i32;
    }

    fn pulses(rc: &mut Rc, p: &mut [i16; 320], signal: usize, qoff: usize, frame: usize) {
        let rate = rc.icdf(&RATE_LEVELS[(signal >> 1) * 9..], 8);
        let iter = frame.div_ceil(16);
        let (mut sum, mut nls) = ([0usize; 20], [0usize; 20]);
        for i in 0..iter {
            sum[i] = rc.icdf(&PULSES_BLOCK[rate * 18..], 8);
            while sum[i] == 17 {
                nls[i] += 1;
                sum[i] = rc.icdf(&PULSES_BLOCK[9 * 18 + (nls[i] == 10) as usize..], 8);
            }
        }
        for i in 0..iter {
            let q = &mut p[16 * i..16 * i + 16];
            if sum[i] == 0 {
                q.fill(0);
                continue;
            }
            // shell: albero binario di divisioni 16 → 8 → 4 → 2 → 1
            let split = |rc: &mut Rc, n: usize, t: &[u8]| -> (usize, usize) {
                if n == 0 { return (0, 0) }
                let a = rc.icdf(&t[SHELL_OFFS[n] as usize..], 8);
                (a, n - a)
            };
            let mut l3 = [0usize; 2];
            let mut l2 = [0usize; 4];
            let mut l1 = [0usize; 8];
            (l3[0], l3[1]) = split(rc, sum[i], &SHELL3);
            for a in 0..2 {
                (l2[2 * a], l2[2 * a + 1]) = split(rc, l3[a], &SHELL2);
                for b in 2 * a..2 * a + 2 {
                    (l1[2 * b], l1[2 * b + 1]) = split(rc, l2[b], &SHELL1);
                    for c in 2 * b..2 * b + 2 {
                        let (x, y) = split(rc, l1[c], &SHELL0);
                        (q[2 * c], q[2 * c + 1]) = (x as i16, y as i16);
                    }
                }
            }
        }
        for i in 0..iter {
            if nls[i] > 0 {
                for v in &mut p[16 * i..16 * i + 16] {
                    let mut a = *v as i32;
                    for _ in 0..nls[i] {
                        a = (a << 1) + rc.icdf(&[120, 0], 8) as i32;
                    }
                    *v = a as i16;
                }
                sum[i] |= nls[i] << 5;
            }
        }
        // segni
        let t = &SIGN[7 * (qoff + (signal << 1))..];
        for i in 0..(frame + 8) >> 4 {
            let s = sum[i];
            if s > 0 {
                let icdf = [t[(s & 0x1F).min(6)], 0];
                for v in &mut p[16 * i..16 * i + 16] {
                    if *v > 0 && rc.icdf(&icdf, 8) == 0 {
                        *v = -*v;
                    }
                }
            }
        }
    }

    /// silk_decode_parameters: guadagni, LPC (interpolate) e LTP.
    fn params(&mut self, cond: u8, gains: &mut [i32; 4], a: &mut [[i16; 16]; 2], pitch: &mut [i32; 4], ltp: &mut [i16; 20], ltp_scale: &mut i32) {
        let ix = &mut self.ix;
        for k in 0..self.nb_subfr {
            if k == 0 && cond != COND {
                self.last_gain = ix.gains[0].max(self.last_gain - 16);
            } else {
                let t = ix.gains[k] - 4;
                let thr = 2 * 36 - 64 + self.last_gain;
                self.last_gain += if t > thr { 2 * t - thr } else { t };
            }
            self.last_gain = self.last_gain.clamp(0, 63);
            gains[k] = log2lin((smulwb(1907825, self.last_gain) + 2090).min(3967));
        }
        let cb = if self.order == 16 { &NLSF_WB } else { &NLSF_NB };
        let o = cb.order;
        let (mut ec_ix, mut pred) = ([0usize; 16], [0u8; 16]);
        let i0 = ix.nlsf[0] as usize;
        cb.unpack(i0, &mut ec_ix, &mut pred);
        let mut res = [0i32; 16];
        let mut out = 0i32;
        for i in (0..o).rev() {
            let p = ((out as i16 as i32) * pred[i] as i32) >> 8;
            let mut v = ix.nlsf[i + 1] << 10;
            if v > 0 { v -= 102 } else if v < 0 { v += 102 }
            out = smlawb(p, v, cb.step_q16);
            res[i] = out as i16 as i32;
        }
        let mut nlsf = [0i16; 16];
        for i in 0..o {
            let v = ((res[i] << 14) / cb.wght[i0 * o + i] as i32) + ((cb.cb1[i0 * o + i] as i32) << 7);
            nlsf[i] = v.clamp(0, 32767) as i16;
        }
        stabilize(&mut nlsf[..o], cb.dmin);
        nlsf2a(&mut a[1], &nlsf[..o]);
        if self.first {
            ix.interp = 4;
        }
        if ix.interp < 4 {
            let mut n0 = [0i16; 16];
            for i in 0..o {
                n0[i] = self.prev_nlsf[i] + ((ix.interp * (nlsf[i] as i32 - self.prev_nlsf[i] as i32)) >> 2) as i16;
            }
            nlsf2a(&mut a[0], &n0[..o]);
        } else {
            a[0] = a[1];
        }
        self.prev_nlsf = nlsf;
        if ix.signal == 2 {
            // silk_decode_pitch
            let (cbk, n): (&[i8], usize) = match (self.fs_khz == 8, self.nb_subfr == 4) {
                (true, true) => (&LAGS2, 11),
                (true, false) => (&LAGS2_10, 3),
                (false, true) => (&LAGS3, 34),
                _ => (&LAGS3_10, 12),
            };
            let (min, max) = (2 * self.fs_khz as i32, 18 * self.fs_khz as i32);
            for k in 0..self.nb_subfr {
                pitch[k] = (min + ix.lag + cbk[k * n + ix.contour] as i32).clamp(min, max);
            }
            let vq: &[i8] = [&LTP_VQ0[..], &LTP_VQ1, &LTP_VQ2][ix.per];
            for k in 0..self.nb_subfr {
                for i in 0..5 {
                    ltp[k * 5 + i] = (vq[ix.ltp[k] * 5 + i] as i16) << 7;
                }
            }
            *ltp_scale = [15565, 12288, 8192][ix.ltp_scale];
        } else {
            *pitch = [0; 4];
            *ltp = [0; 20];
            ix.per = 0;
            *ltp_scale = 0;
        }
    }

    /// silk_decode_core: eccitazione, LTP e sintesi LPC.
    fn core(&mut self, xq: &mut [i16], pulses: &[i16; 320], gains: &[i32; 4], a: &[[i16; 16]; 2], pitch: &[i32; 4], ltp: &mut [i16; 20], ltp_scale: i32) {
        let ix = &self.ix;
        let (mem, fl, sl, ord) = (self.ltp_mem, self.frame, self.subfr, self.order);
        let off = QUANT_OFFS[(ix.signal >> 1) * 2 + ix.qoff] as i32;
        let interp = ix.interp < 4;
        let mut seed = ix.seed;
        for i in 0..fl {
            seed = seed.wrapping_mul(196314165).wrapping_add(907633515);
            let mut e = (pulses[i] as i32) << 14;
            if e > 0 { e -= 80 << 4 } else if e < 0 { e += 80 << 4 }
            e += off << 4;
            self.exc[i] = if seed < 0 { -e } else { e };
            seed = seed.wrapping_add(pulses[i] as i32);
        }
        let mut slpc = [0i32; 16 + 80];
        slpc[..16].copy_from_slice(&self.slpc);
        let mut s_ltp = [0i16; 320];
        let mut s_ltp_q15 = [0i32; 640];
        let mut res = [0i32; 80];
        let mut idx = mem;
        for k in 0..self.nb_subfr {
            let aq = &a[k >> 1][..ord];
            let b = &mut ltp[k * 5..k * 5 + 5];
            let signal = ix.signal;
            let gain_q10 = gains[k] >> 6;
            let mut inv = inverse_varq(gains[k], 47);
            let adj = if gains[k] != self.prev_gain {
                let adj = div_varq(self.prev_gain, gains[k], 16);
                for v in &mut slpc[..16] {
                    *v = smulww(adj, *v);
                }
                adj
            } else {
                1 << 16
            };
            self.prev_gain = gains[k];
            let exc = &self.exc[k * sl..(k + 1) * sl];
            if signal == 2 {
                let lag = pitch[k] as usize;
                if k == 0 || (k == 2 && interp) {
                    let start = mem - lag - ord - 2;
                    if k == 2 {
                        self.out_buf[mem..mem + 2 * sl].copy_from_slice(&xq[..2 * sl]);
                    }
                    // silk_LPC_analysis_filter
                    let inp = &self.out_buf[start + k * sl..];
                    for i in ord..mem - start {
                        let mut acc = 0i32;
                        for j in 0..ord {
                            acc = acc.wrapping_add(inp[i - 1 - j] as i32 * aq[j] as i32);
                        }
                        s_ltp[start + i] = sat16(rround(((inp[i] as i32) << 12).wrapping_sub(acc), 12));
                    }
                    s_ltp[start..start + ord].fill(0);
                    if k == 0 {
                        inv = smulwb(inv, ltp_scale) << 2;
                    }
                    for i in 0..lag + 2 {
                        s_ltp_q15[idx - i - 1] = smulwb(inv, s_ltp[mem - i - 1] as i32);
                    }
                } else if adj != 1 << 16 {
                    for i in 0..lag + 2 {
                        s_ltp_q15[idx - i - 1] = smulww(adj, s_ltp_q15[idx - i - 1]);
                    }
                }
                for i in 0..sl {
                    let p = idx - lag + 2;
                    let mut pred = 2;
                    for (j, &bj) in b.iter().enumerate() {
                        pred = smlawb(pred, s_ltp_q15[p - j], bj as i32);
                    }
                    res[i] = exc[i].wrapping_add(pred << 1);
                    s_ltp_q15[idx] = res[i] << 1;
                    idx += 1;
                }
            } else {
                res[..sl].copy_from_slice(exc);
            }
            for i in 0..sl {
                let mut p = (ord >> 1) as i32;
                for j in 0..ord {
                    p = smlawb(p, slpc[16 + i - 1 - j], aq[j] as i32);
                }
                slpc[16 + i] = res[i].saturating_add(lshift_sat(p, 4));
                xq[k * sl + i] = sat16(rround(smulww(slpc[16 + i], gain_q10), 8));
            }
            slpc.copy_within(sl..sl + 16, 0);
        }
        self.slpc.copy_from_slice(&slpc[..16]);
    }

    fn frame(&mut self, rc: &mut Rc, out: &mut [i16], cond: u8) {
        let fl = self.frame;
        self.indices(rc, self.decoded, false, cond);
        let mut p = [0i16; 320];
        Self::pulses(rc, &mut p, self.ix.signal, self.ix.qoff, fl);
        let (mut g, mut a, mut pitch, mut ltp, mut scale) = ([0; 4], [[0; 16]; 2], [0; 4], [0; 20], 0);
        self.params(cond, &mut g, &mut a, &mut pitch, &mut ltp, &mut scale);
        self.core(&mut out[..fl], &p, &g, &a, &pitch, &mut ltp, scale);
        self.prev_signal = self.ix.signal;
        self.first = false;
        let mv = self.ltp_mem - fl;
        self.out_buf.copy_within(fl..self.ltp_mem, 0);
        self.out_buf[mv..mv + fl].copy_from_slice(&out[..fl]);
        self.lag_prev = pitch[self.nb_subfr - 1];
    }
}

fn stabilize(n: &mut [i16], dmin: &[i16]) {
    let l = n.len();
    for _ in 0..20 {
        let mut md = n[0] as i32 - dmin[0] as i32;
        let mut im = 0;
        for i in 1..l {
            let d = n[i] as i32 - (n[i - 1] as i32 + dmin[i] as i32);
            if d < md {
                md = d;
                im = i;
            }
        }
        let d = (1 << 15) - (n[l - 1] as i32 + dmin[l] as i32);
        if d < md {
            md = d;
            im = l;
        }
        if md >= 0 {
            return;
        }
        if im == 0 {
            n[0] = dmin[0];
        } else if im == l {
            n[l - 1] = ((1 << 15) - dmin[l] as i32) as i16;
        } else {
            let mut minc: i32 = dmin[..im].iter().map(|&v| v as i32).sum();
            minc += dmin[im] as i32 >> 1;
            let mut maxc = 1 << 15;
            maxc -= dmin[im + 1..=l].iter().map(|&v| v as i32).sum::<i32>();
            maxc -= dmin[im] as i32 >> 1;
            let c = rround(n[im - 1] as i32 + n[im] as i32, 1);
            let c = if minc > maxc { c.clamp(maxc, minc) } else { c.clamp(minc, maxc) };
            n[im - 1] = (c - (dmin[im] as i32 >> 1)) as i16;
            n[im] = n[im - 1] + dmin[im];
        }
    }
    n.sort_unstable();
    n[0] = n[0].max(dmin[0]);
    for i in 1..l {
        n[i] = n[i].max(sat16(n[i - 1] as i32 + dmin[i] as i32));
    }
    n[l - 1] = n[l - 1].min(((1 << 15) - dmin[l] as i32) as i16);
    for i in (0..l - 1).rev() {
        n[i] = n[i].min(n[i + 1] - dmin[i + 1]);
    }
}

fn bwexpand32(a: &mut [i32], mut chirp: i32) {
    let m1 = chirp - 65536;
    let d = a.len();
    for v in &mut a[..d - 1] {
        *v = smulww(chirp, *v);
        chirp += rround(chirp * m1, 16);
    }
    a[d - 1] = smulww(chirp, a[d - 1]);
}

/// Guadagno inverso di predizione: 0 se il filtro è instabile.
fn inv_pred_gain(a: &[i16]) -> bool {
    const LIM: i32 = 16773022;
    let ord = a.len();
    let mut q = [0i32; 16];
    let mut dc = 0;
    for k in 0..ord {
        dc += a[k] as i32;
        q[k] = (a[k] as i32) << 12;
    }
    if dc >= 4096 {
        return false;
    }
    let mut inv = 1 << 30;
    for k in (0..ord).rev() {
        if q[k] > LIM || q[k] < -LIM {
            return false;
        }
        let rc = -(q[k] << 7);
        let m1 = (1 << 30) - smmul(rc, rc);
        inv = smmul(inv, m1) << 2;
        if inv < 107374 {
            return false;
        }
        if k == 0 {
            break;
        }
        let m2q = 32 - clz(m1);
        let m2 = inverse_varq(m1, m2q + 30);
        for n in 0..(k + 1) >> 1 {
            let (t1, t2) = (q[n], q[k - n - 1]);
            let f = |x: i32, y: i32| rround64(x.saturating_sub(rround64(y as i64 * rc as i64, 31) as i32) as i64 * m2 as i64, m2q as u32);
            let (v1, v2) = (f(t1, t2), f(t2, t1));
            if v1 > i32::MAX as i64 || v1 < i32::MIN as i64 || v2 > i32::MAX as i64 || v2 < i32::MIN as i64 {
                return false;
            }
            q[n] = v1 as i32;
            q[k - n - 1] = v2 as i32;
        }
    }
    true
}

fn nlsf2a(out: &mut [i16; 16], nlsf: &[i16]) {
    const O16: [usize; 16] = [0, 15, 8, 7, 4, 11, 12, 3, 2, 13, 10, 5, 6, 9, 14, 1];
    const O10: [usize; 10] = [0, 9, 6, 3, 4, 5, 8, 1, 2, 7];
    let d = nlsf.len();
    let ord: &[usize] = if d == 16 { &O16 } else { &O10 };
    let mut c = [0i32; 16];
    for k in 0..d {
        let fi = (nlsf[k] >> 8) as usize;
        let ff = nlsf[k] as i32 - ((fi as i32) << 8);
        let cv = LSF_COS[fi] as i32;
        let dl = LSF_COS[fi + 1] as i32 - cv;
        c[ord[k]] = rround((cv << 8) + dl * ff, 4);
    }
    let dd = d / 2;
    let poly = |o: usize| {
        let mut p = [0i32; 9];
        p[0] = 1 << 16;
        p[1] = -c[o];
        for k in 1..dd {
            let f = c[o + 2 * k] as i64;
            p[k + 1] = (p[k - 1] << 1) - rround64(f * p[k] as i64, 16) as i32;
            for n in (2..=k).rev() {
                p[n] += p[n - 2] - rround64(f * p[n - 1] as i64, 16) as i32;
            }
            p[1] -= f as i32;
        }
        p
    };
    let (p, q) = (poly(0), poly(1));
    let mut a = [0i32; 16];
    for k in 0..dd {
        let (pt, qt) = (p[k + 1] + p[k], q[k + 1] - q[k]);
        a[k] = -qt - pt;
        a[d - k - 1] = qt - pt;
    }
    // silk_LPC_fit
    let mut i = 0;
    while i < 10 {
        let (mut mx, mut im) = (0i32, 0);
        for (k, v) in a[..d].iter().enumerate() {
            if v.abs() > mx {
                mx = v.abs();
                im = k;
            }
        }
        mx = rround(mx, 5);
        if mx <= 32767 {
            break;
        }
        mx = mx.min(163838);
        let chirp = 65470 - ((mx - 32767) << 14) / ((mx * (im as i32 + 1)) >> 2);
        bwexpand32(&mut a[..d], chirp);
        i += 1;
    }
    for k in 0..d {
        if i == 10 {
            out[k] = sat16(rround(a[k], 5));
            a[k] = (out[k] as i32) << 5;
        } else {
            out[k] = rround(a[k], 5) as i16;
        }
    }
    for i in 0..16 {
        if inv_pred_gain(&out[..d]) {
            break;
        }
        bwexpand32(&mut a[..d], 65536 - (2 << i));
        for k in 0..d {
            out[k] = rround(a[k], 5) as i16;
        }
    }
}

pub struct Silk {
    ch: [Chan; 2],
    pred_prev: [i32; 2],
    s_mid: [i16; 2],
    s_side: [i16; 2],
    n_api: usize,
    n_int: usize,
    prev_mid_only: bool,
}

impl Silk {
    pub fn new() -> Silk {
        Silk { ch: [Chan::new(), Chan::new()], pred_prev: [0; 2], s_mid: [0; 2], s_side: [0; 2], n_api: 0, n_int: 0, prev_mid_only: false }
    }

    fn pred(rc: &mut Rc) -> [i32; 2] {
        let n = rc.icdf(&STEREO_JOINT, 8);
        let mut ix = [[0usize; 3]; 2];
        ix[0][2] = n / 5;
        ix[1][2] = n - 5 * ix[0][2];
        for v in &mut ix {
            v[0] = rc.icdf(&[171, 85, 0], 8);
            v[1] = rc.icdf(&[205, 154, 102, 51, 0], 8);
        }
        let mut p = [0i32; 2];
        for n in 0..2 {
            let i = ix[n][0] + 3 * ix[n][2];
            let lo = STEREO_PRED_Q13[i] as i32;
            let step = smulwb(STEREO_PRED_Q13[i + 1] as i32 - lo, 6554);
            p[n] = lo + step * (2 * ix[n][1] as i32 + 1);
        }
        p[0] -= p[1];
        p
    }

    /// silk_Decode per un frame SILK (10 o 20 ms) di un pacchetto da `ms` ms; aggiunge a `out`
    /// (interlacciato a `n_api` canali, 48 kHz) e dà i campioni per canale.
    pub fn decode(&mut self, rc: &mut Rc, n_api: usize, n_int: usize, fs: usize, ms: usize, first: bool, out: &mut [i16]) -> usize {
        if first {
            self.ch.iter_mut().for_each(|c| c.decoded = 0);
        }
        if n_int > self.n_int {
            self.ch[1] = Chan::new();
        }
        let to_mono = n_int == 1 && self.n_int == 2 && fs == self.ch[0].fs_khz;
        if self.ch[0].decoded == 0 {
            for c in &mut self.ch[..n_int] {
                (c.per_packet, c.nb_subfr) = match ms { 10 => (1, 2), 20 => (1, 4), 40 => (2, 4), _ => (3, 4) };
                c.set_fs(fs);
            }
        }
        if n_api == 2 && n_int == 2 && (self.n_api == 1 || self.n_int == 1) {
            self.pred_prev = [0; 2];
            self.s_side = [0; 2];
            self.ch[1].res = self.ch[0].res.clone();
        }
        self.n_api = n_api;
        self.n_int = n_int;
        if self.ch[0].decoded == 0 {
            for c in &mut self.ch[..n_int] {
                for i in 0..c.per_packet {
                    c.vad[i] = rc.bit_logp(1);
                }
                c.lbrr[0] = rc.bit_logp(1);
            }
            for c in &mut self.ch[..n_int] {
                let s = match (c.lbrr[0], c.per_packet) {
                    (false, _) => 0,
                    (true, 1) => 1,
                    (true, p) => rc.icdf(if p == 2 { &LBRR2 } else { &LBRR3 }, 8) + 1,
                };
                c.lbrr = core::array::from_fn(|i| (s >> i) & 1 != 0);
            }
            // frame LBRR (ridondanza per la FEC): letti e scartati
            for i in 0..self.ch[0].per_packet {
                for n in 0..n_int {
                    if !self.ch[n].lbrr[i] {
                        continue;
                    }
                    if n_int == 2 && n == 0 {
                        Self::pred(rc);
                        if !self.ch[1].lbrr[i] {
                            rc.icdf(&[64, 0], 8);
                        }
                    }
                    let c = &mut self.ch[n];
                    let cond = if i > 0 && c.lbrr[i - 1] { COND } else { INDEP };
                    c.indices(rc, i, true, cond);
                    let mut p = [0i16; 320];
                    Chan::pulses(rc, &mut p, c.ix.signal, c.ix.qoff, c.frame);
                }
            }
        }
        let fi = self.ch[0].decoded;
        let (mut pred, mut mid_only) = (self.pred_prev, false);
        if n_int == 2 {
            pred = Self::pred(rc);
            mid_only = !self.ch[1].vad[fi] && rc.icdf(&[64, 0], 8) == 1;
        }
        if n_int == 2 && !mid_only && self.prev_mid_only {
            let c = &mut self.ch[1];
            c.out_buf = [0; 480];
            c.slpc = [0; 16];
            c.lag_prev = 100;
            c.last_gain = 10;
            c.prev_signal = 0;
            c.first = true;
        }
        let fl = self.ch[0].frame;
        let mut tmp = [[0i16; 322]; 2];
        for n in 0..n_int {
            if n == 0 || !mid_only {
                let f = fi as isize - n as isize;
                let cond = if f <= 0 { INDEP } else if n > 0 && self.prev_mid_only { INDEP_NO_LTP } else { COND };
                self.ch[n].frame(rc, &mut tmp[n][2..], cond);
            }
            self.ch[n].decoded += 1;
        }
        let [t0, t1] = &mut tmp;
        if n_api == 2 && n_int == 2 {
            self.ms_to_lr(t0, t1, pred, fl);
        } else {
            t0[..2].copy_from_slice(&self.s_mid);
            self.s_mid.copy_from_slice(&t0[fl..fl + 2]);
        }
        let mut buf = [0i16; 960];
        let mut w = 0;
        for n in 0..n_api.min(n_int) {
            w = self.ch[n].res.run(&mut buf, &tmp[n][1..fl + 1]);
            for i in 0..w {
                out[n + n_api * i] = buf[i];
            }
        }
        if n_api == 2 && n_int == 1 {
            if to_mono {
                self.ch[1].res.run(&mut buf, &tmp[0][1..fl + 1]);
                for i in 0..w {
                    out[1 + 2 * i] = buf[i];
                }
            } else {
                for i in 0..w {
                    out[1 + 2 * i] = out[2 * i];
                }
            }
        }
        self.prev_mid_only = mid_only;
        w
    }

    fn ms_to_lr(&mut self, x1: &mut [i16], x2: &mut [i16], pred: [i32; 2], n: usize) {
        x1[..2].copy_from_slice(&self.s_mid);
        x2[..2].copy_from_slice(&self.s_side);
        self.s_mid.copy_from_slice(&x1[n..n + 2]);
        self.s_side.copy_from_slice(&x2[n..n + 2]);
        let il = 8 * self.ch[0].fs_khz;
        let denom = (1 << 16) / il as i32;
        let d0 = rround((pred[0] - self.pred_prev[0]) as i16 as i32 * denom as i16 as i32, 16);
        let d1 = rround((pred[1] - self.pred_prev[1]) as i16 as i32 * denom as i16 as i32, 16);
        let (mut p0, mut p1) = (self.pred_prev[0], self.pred_prev[1]);
        for k in 0..n {
            if k < il {
                p0 += d0;
                p1 += d1;
            } else {
                (p0, p1) = (pred[0], pred[1]);
            }
            let s = ((x1[k] as i32 + x1[k + 2] as i32) + ((x1[k + 1] as i32) << 1)) << 9;
            let s = smlawb((x2[k + 1] as i32) << 8, s, p0);
            let s = smlawb(s, (x1[k + 1] as i32) << 11, p1);
            x2[k + 1] = sat16(rround(s, 8));
        }
        self.pred_prev = pred;
        for k in 1..=n {
            let (a, b) = (x1[k] as i32, x2[k] as i32);
            x1[k] = sat16(a + b);
            x2[k] = sat16(a - b);
        }
    }
}
