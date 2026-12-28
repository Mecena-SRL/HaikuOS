//! Codificatore H.264 di HaikuOS: Constrained Baseline (CAVLC, fotogrammi I e P, predizione intra 16×16 e 4×4,
//! movimento a quarto di pixel). Scritto dalla norma (ITU-T H.264); tabelle e calcoli sono quelli del decodificatore.
//! Il riferimento dei fotogrammi P è ciò che il nostro decodificatore tira fuori dal flusso appena scritto: il filtro
//! anti-blocchi e la ricostruzione sono per forza quelli di chi leggerà il file.
use super::dsp::{self, Plane};
use super::mb::{blk_xy, zidx};
use super::tab::{CBP_INTER, CBP_INTRA, CHROMA_QP, COEFF_TOKEN, RUN_BEFORE, TOTAL_ZEROS, TOTAL_ZEROS_CDC};
use super::H264Decoder;
use crate::codec::VideoDecoder;
use crate::video::{Frame, Matrix};
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

/// Come si vuole il filmato.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub w: u32,
    pub h: u32,
    /// Fotogrammi al secondo = `fps.0 / fps.1`.
    pub fps: (u32, u32),
    /// Qualità: parametro di quantizzazione 10..=48 (più basso è meglio). Con `kbps` è il punto di partenza.
    pub qp: u8,
    /// Peso voluto in kbit/s; 0 = qualità costante.
    pub kbps: u32,
    /// Fotogrammi tra due fotogrammi chiave.
    pub gop: u32,
    /// Fette per fotogramma, codificate in parallelo. Il file dipende da questo numero, non dai processori.
    pub slices: u32,
}

impl Config {
    pub fn new(w: u32, h: u32, fps: (u32, u32)) -> Config {
        let gop = (2 * fps.0 / fps.1.max(1)).clamp(1, 300);
        Config { w, h, fps, qp: 23, kbps: 0, gop, slices: 4 }
    }
}

// ------------------------------------------------------------ bit

#[derive(Default)]
pub(crate) struct Bits {
    pub v: Vec<u8>,
    acc: u64,
    pub n: u32,
}

impl Bits {
    pub fn put(&mut self, len: u32, x: u32) {
        self.acc = self.acc << len | (x as u64 & ((1u64 << len) - 1));
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            self.v.push((self.acc >> self.n) as u8);
        }
    }
    fn ue(&mut self, x: u32) {
        let c = x + 1;
        let l = 32 - c.leading_zeros();
        self.put(l - 1, 0);
        self.put(l, c);
    }
    fn se(&mut self, x: i32) {
        self.ue(if x > 0 { 2 * x as u32 - 1 } else { (-2 * x) as u32 });
    }
    /// Chiude il NAL: bit di stop, poi i byte di protezione contro i finti codici d'inizio.
    fn nal(mut self, header: u8) -> Vec<u8> {
        self.put(1, 1);
        if self.n > 0 {
            self.put(8 - self.n, 0);
        }
        let mut o = vec![header];
        let mut zeros = 0;
        for b in self.v {
            if zeros >= 2 && b <= 3 {
                o.push(3);
                zeros = 0;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            o.push(b);
        }
        o
    }
}

fn ue_len(x: u32) -> u32 {
    2 * (32 - (x + 1).leading_zeros()) - 1
}

fn se_len(x: i32) -> u32 {
    ue_len(if x > 0 { 2 * x as u32 - 1 } else { (-2 * x) as u32 })
}

// ------------------------------------------------------------ trasformate e quantizzazione

const ZIGZAG4: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const MF: [[i32; 3]; 6] = [[13107, 5243, 8066], [11916, 4660, 7490], [10082, 4194, 6554], [9362, 3647, 5825], [8192, 3355, 5243], [7282, 2893, 4559]];
const V: [[i32; 3]; 6] = [[10, 16, 13], [11, 18, 14], [13, 20, 16], [14, 23, 18], [16, 25, 20], [18, 29, 23]];

fn class(i: usize) -> usize {
    match (i & 1, i >> 2 & 1) {
        (0, 0) => 0,
        (1, 1) => 1,
        _ => 2,
    }
}

fn hadamard4(a: [i32; 4]) -> [i32; 4] {
    let (s0, s1, d0, d1) = (a[0] + a[1], a[2] + a[3], a[0] - a[1], a[2] - a[3]);
    [s0 + s1, s0 - s1, d0 - d1, d0 + d1]
}

/// Trasformata 4×4 su righe e colonne con la stessa funzione.
fn square(b: &mut [i32; 16], f: impl Fn([i32; 4]) -> [i32; 4]) {
    for r in b.chunks_exact_mut(4) {
        let o = f([r[0], r[1], r[2], r[3]]);
        r.copy_from_slice(&o);
    }
    for i in 0..4 {
        let o = f([b[i], b[i + 4], b[i + 8], b[i + 12]]);
        (0..4).for_each(|k| b[i + 4 * k] = o[k]);
    }
}

fn diff(src: &[u8], ss: usize, pred: &[u8], ps: usize) -> [i32; 16] {
    core::array::from_fn(|i| src[i / 4 * ss + i % 4] as i32 - pred[i / 4 * ps + i % 4] as i32)
}

fn dct(src: &[u8], ss: usize, pred: &[u8], ps: usize) -> [i32; 16] {
    let mut b = diff(src, ss, pred, ps);
    square(&mut b, |a| {
        let (s0, s1, d0, d1) = (a[0] + a[3], a[1] + a[2], a[0] - a[3], a[1] - a[2]);
        [s0 + s1, 2 * d0 + d1, s0 - s1, d0 - 2 * d1]
    });
    b
}

/// Somma delle differenze trasformate (Hadamard), a blocchi 4×4: stima del costo di un residuo.
/// Le farfalle lavorano su righe intere di quattro, così diventano istruzioni a vettori.
fn satd(src: &[u8], ss: usize, pred: &[u8], ps: usize, w: usize, h: usize) -> u32 {
    type R = [i16; 4];
    let add = |a: R, b: R| -> R { core::array::from_fn(|i| a[i] + b[i]) };
    let sub = |a: R, b: R| -> R { core::array::from_fn(|i| a[i] - b[i]) };
    let had = |r: [R; 4]| -> [R; 4] {
        let (s0, s1, d0, d1) = (add(r[0], r[1]), add(r[2], r[3]), sub(r[0], r[1]), sub(r[2], r[3]));
        [add(s0, s1), sub(s0, s1), sub(d0, d1), add(d0, d1)]
    };
    let mut sum = 0;
    for y in (0..h).step_by(4) {
        for x in (0..w).step_by(4) {
            let d: [R; 4] = core::array::from_fn(|j| {
                let (a, b) = (&src[(y + j) * ss + x..][..4], &pred[(y + j) * ps + x..][..4]);
                core::array::from_fn(|i| a[i] as i16 - b[i] as i16)
            });
            let v = had(d);
            let t: [R; 4] = core::array::from_fn(|i| core::array::from_fn(|j| v[j][i]));
            sum += had(t).iter().flatten().map(|v| v.unsigned_abs() as u32).sum::<u32>() / 2;
        }
    }
    sum
}

/// Quantizza un coefficiente; `dead` è il divisore dell'arrotondamento (3 intra, 6 inter).
fn q(c: i32, mf: i32, shift: u32, dead: i32) -> i32 {
    let l = ((c.unsigned_abs() as i64 * mf as i64 + (1i64 << shift) / dead as i64) >> shift).min(2000) as i32;
    if c < 0 { -l } else { l }
}

/// Un blocco 4×4 quantizzato: livelli a zigzag e coefficienti da ricostruire (posizioni normali).
#[derive(Clone, Copy, Default)]
struct Block {
    lv: [i32; 16],
    co: [i32; 16],
    n: u8,
}

/// `first` = 1 se il termine continuo viaggia a parte.
fn quant(w: &[i32; 16], qp: i32, dead: i32, first: usize) -> Block {
    let (qp6, qpm) = ((qp / 6) as u32, (qp % 6) as usize);
    let mut b = Block::default();
    for k in first..16 {
        let p = ZIGZAG4[k];
        let l = q(w[p], MF[qpm][class(p)], 15 + qp6, dead);
        b.lv[k] = l;
        b.co[p] = (l * V[qpm][class(p)]) << qp6;
        b.n += (l != 0) as u8;
    }
    b
}

/// Il peso di un blocco quasi vuoto: se è piccolo conviene non scriverlo affatto.
fn score(b: &Block) -> u32 {
    let mut run = 0usize;
    let mut s = 0;
    for &l in &b.lv {
        if l == 0 {
            run += 1;
            continue;
        }
        if l.abs() > 1 {
            return 9;
        }
        s += [3, 2, 2, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][run];
        run = 0;
    }
    s
}

/// Differenze assolute di una riga di 16.
#[inline(always)]
fn sad16(a: &[u8], b: &[u8]) -> u32 {
    let (a, b): (&[u8; 16], &[u8; 16]) = (a[..16].try_into().unwrap(), b[..16].try_into().unwrap());
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    // SAFETY: sedici byte letti da due vettori di sedici; SSE2 è richiesta dal cfg.
    unsafe {
        use core::arch::x86_64::*;
        let s = _mm_sad_epu8(_mm_loadu_si128(a.as_ptr().cast()), _mm_loadu_si128(b.as_ptr().cast()));
        (_mm_cvtsi128_si32(s) + _mm_extract_epi16::<4>(s)) as u32
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
    {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u16).sum::<u16>() as u32
    }
}

// ------------------------------------------------------------ CAVLC

/// Scrive un blocco di `lv` livelli (già in ordine di scansione); `nc` < 0 per il continuo della crominanza.
fn residual(o: &mut Bits, lv: &[i32], nc: i32) {
    let count = lv.len();
    let t = if nc < 0 { 4 } else if nc < 2 { 0 } else if nc < 4 { 1 } else if nc < 8 { 2 } else { 3 };
    let mut level = [0i32; 16];
    let mut run = [0usize; 16];
    let (mut tc, mut zeros, mut gap) = (0, 0, 0);
    // dal più alto in frequenza al più basso
    for &l in lv.iter().rev() {
        if l != 0 {
            level[tc] = l;
            if tc > 0 {
                run[tc - 1] = gap;
                zeros += gap;
            }
            tc += 1;
            gap = 0;
        } else {
            gap += 1;
        }
    }
    if tc > 0 {
        zeros += gap;
    }
    let t1 = level[..tc].iter().take(3).take_while(|l| l.abs() == 1).count();
    let [code, len] = COEFF_TOKEN[t][tc][t1];
    o.put(len as u32, code as u32);
    if tc == 0 {
        return;
    }
    let mut suffix = (tc > 10 && t1 < 3) as u32;
    for (i, &l) in level[..tc].iter().enumerate() {
        if i < t1 {
            o.put(1, (l < 0) as u32);
            continue;
        }
        let mut c = if l > 0 { 2 * l - 2 } else { -2 * l - 1 } as u32;
        if i == t1 && t1 < 3 {
            c -= 2;
        }
        let (prefix, size, rest) = if suffix == 0 && c < 14 {
            (c, 0, 0)
        } else if suffix == 0 && c < 30 {
            (14, 4, c - 14)
        } else if suffix > 0 && c < 15 << suffix {
            (c >> suffix, suffix, c)
        } else {
            (15, 12, (c - if suffix == 0 { 30 } else { 15 << suffix }).min(4095))
        };
        o.put(prefix + 1, 1);
        if size > 0 {
            o.put(size, rest);
        }
        suffix = suffix.max(1);
        if l.abs() > (3 << (suffix - 1)) && suffix < 6 {
            suffix += 1;
        }
    }
    if tc < count {
        let [code, len] = if nc < 0 { TOTAL_ZEROS_CDC[tc][zeros] } else { TOTAL_ZEROS[tc][zeros] };
        o.put(len as u32, code as u32);
    }
    let mut left = zeros;
    for &r in &run[..tc - 1] {
        if left == 0 {
            break;
        }
        let [code, len] = RUN_BEFORE[left.min(7)][r];
        o.put(len as u32, code as u32);
        left -= r;
    }
}

// ------------------------------------------------------------ fetta

/// Ciò che i vicini devono sapere di un macroblocco.
#[derive(Clone, Copy)]
struct Info {
    mv: Option<[i16; 2]>,
    /// Modi intra 4×4 per riga; 2 (DC) se il macroblocco non è 4×4.
    modes: [u8; 16],
    nz: [u8; 16],
    cnz: [[u8; 4]; 2],
}

const EMPTY: Info = Info { mv: None, modes: [2; 16], nz: [0; 16], cnz: [[0; 4]; 2] };

struct Slice<'a> {
    src: &'a Frame,
    refr: Option<&'a Frame>,
    mbw: usize,
    qp: i32,
    lambda: u32,
    /// Prima riga di macroblocchi e loro numero.
    top: usize,
    rows: usize,
    /// Ricostruzione della sola fetta.
    y: Vec<u8>,
    c: [Vec<u8>; 2],
    mb: Vec<Info>,
    out: Vec<u8>,
}

/// Il nC di un blocco dai conti dei vicini a sinistra e sopra.
fn nc(a: Option<u8>, b: Option<u8>) -> i32 {
    match (a, b) {
        (Some(a), Some(b)) => (a as i32 + b as i32 + 1) >> 1,
        (Some(a), None) | (None, Some(a)) => a as i32,
        _ => 0,
    }
}

fn copy(d: &mut [u8], ds: usize, s: &[u8], ss: usize, w: usize, h: usize) {
    for j in 0..h {
        d[j * ds..][..w].copy_from_slice(&s[j * ss..][..w]);
    }
}

/// Il residuo di una crominanza.
#[derive(Default)]
struct Chroma {
    dc: [i32; 4],
    ac: [Block; 4],
}

impl Slice<'_> {
    fn neighbours(&self, x: usize, y: usize) -> (Option<Info>, Option<Info>) {
        let i = y * self.mbw + x;
        ((x > 0).then(|| self.mb[i - 1]), (y > 0).then(|| self.mb[i - self.mbw]))
    }

    /// Predizione del vettore di movimento (8.4.1.3) e vettore di un macroblocco saltato.
    fn predict(&self, x: usize, y: usize) -> ([i32; 2], [i32; 2]) {
        let at = |dx: isize, up: bool| -> Option<Info> {
            let nx = x as isize + dx;
            let ny = y as isize - up as isize;
            (nx >= 0 && nx < self.mbw as isize && ny >= 0).then(|| self.mb[ny as usize * self.mbw + nx as usize])
        };
        let (a, b) = (at(-1, false), at(0, true));
        let c = at(1, true).or_else(|| at(-1, true));
        let mv = |n: Option<Info>| n.and_then(|n| n.mv);
        let v = |n: Option<[i16; 2]>| n.map_or([0; 2], |v| v.map(i32::from));
        let (ma, mb, mc) = (mv(a), mv(b), mv(c));
        let p = if b.is_none() && c.is_none() && a.is_some() {
            v(ma)
        } else {
            match (ma, mb, mc) {
                (Some(_), None, None) => v(ma),
                (None, Some(_), None) => v(mb),
                (None, None, Some(_)) => v(mc),
                _ => core::array::from_fn(|k| {
                    let (a, b, c) = (v(ma)[k], v(mb)[k], v(mc)[k]);
                    a.max(b).min(a.min(b).max(c))
                }),
            }
        };
        let still = |n: Option<Info>| n.is_none_or(|n| n.mv == Some([0, 0]));
        (p, if still(a) || still(b) { [0, 0] } else { p })
    }

    /// Predizione di luma e crominanza dal riferimento, per il macroblocco (`x`, `y`) dell'immagine.
    fn motion(&self, x: usize, y: usize, mv: [i32; 2], luma: &mut [u8; 256], c: &mut [[u8; 64]; 2]) {
        let r = self.refr.unwrap();
        let (w, h) = (r.w as i32, r.h as i32);
        let pl = Plane { d: &r.y, stride: w as usize, w, h };
        dsp::mc_luma(&pl, x as i32 * 16 + (mv[0] >> 2), y as i32 * 16 + (mv[1] >> 2), (mv[0] & 3) as usize, (mv[1] & 3) as usize, 16, 16, luma, 16);
        for (p, o) in [&r.u, &r.v].into_iter().zip(c) {
            let pl = Plane { d: p, stride: w as usize / 2, w: w / 2, h: h / 2 };
            dsp::mc_chroma(&pl, x as i32 * 8 + (mv[0] >> 3), y as i32 * 8 + (mv[1] >> 3), (mv[0] & 7) as u16, (mv[1] & 7) as u16, 8, 8, o, 8);
        }
    }

    /// Cerca il movimento: candidati, discesa a passo intero, poi mezzo e quarto di pixel.
    fn search(&self, x: usize, y: usize, mvp: [i32; 2], cands: &[[i32; 2]]) -> ([i32; 2], u32) {
        let r = self.refr.unwrap();
        let (w, h) = (r.w as usize, r.h as usize);
        let src = &self.src.y[y * 16 * w + x * 16..];
        let (px, py) = (x as i32 * 16, y as i32 * 16);
        let lo = [-px - 16, -py - 16];
        let hi = [w as i32 - px, h as i32 - py];
        let lambda = self.lambda;
        let rate = |m: [i32; 2]| lambda * (se_len(m[0] - mvp[0]) + se_len(m[1] - mvp[1]));
        // somma delle differenze a passo intero; fuori dall'immagine valgono i pixel del bordo
        let sad = |v: [i32; 2]| -> u32 {
            let (ox, oy) = (px + v[0], py + v[1]);
            let inside = ox >= 0 && oy >= 0 && ox + 16 <= w as i32 && oy + 16 <= h as i32;
            let mut s = 0u32;
            for j in 0..16 {
                let a = &src[j * w..][..16];
                if inside {
                    let b = &r.y[(oy as usize + j) * w + ox as usize..][..16];
                    s += sad16(a, b);
                } else {
                    let row = &r.y[(oy + j as i32).clamp(0, h as i32 - 1) as usize * w..][..w];
                    s += (0..16).map(|i| a[i].abs_diff(row[(ox + i as i32).clamp(0, w as i32 - 1) as usize]) as u32).sum::<u32>();
                }
            }
            s + rate([v[0] * 4, v[1] * 4])
        };
        let full = |m: [i32; 2]| -> [i32; 2] { core::array::from_fn(|k| ((m[k] + 2) >> 2).clamp(lo[k], hi[k])) };
        let mut best = full(mvp);
        let mut cost = sad(best);
        for &c in cands {
            let c = full(c);
            if c != best {
                let s = sad(c);
                if s < cost {
                    (best, cost) = (c, s);
                }
            }
        }
        for step in [8, 2, 1] {
            for _ in 0..24 {
                let from = best;
                for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                    let v: [i32; 2] = core::array::from_fn(|k| (from[k] + d[k] * step).clamp(lo[k], hi[k]));
                    let s = sad(v);
                    if s < cost {
                        (best, cost) = (v, s);
                    }
                }
                if best == from {
                    break;
                }
            }
        }
        let pl = Plane { d: &r.y, stride: w, w: w as i32, h: h as i32 };
        let fine = |m: [i32; 2]| -> u32 {
            let mut p = [0u8; 256];
            dsp::mc_luma(&pl, px + (m[0] >> 2), py + (m[1] >> 2), (m[0] & 3) as usize, (m[1] & 3) as usize, 16, 16, &mut p, 16);
            satd(src, w, &p, 16, 16, 16) + rate(m)
        };
        let mut best = best.map(|v| v * 4);
        let mut cost = fine(best);
        for step in [2, 1] {
            let from = best;
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [-1, -1], [1, -1], [-1, 1]] {
                let v = [from[0] + d[0] * step, from[1] + d[1] * step];
                let s = fine(v);
                if s < cost {
                    (best, cost) = (v, s);
                }
            }
        }
        (best, cost)
    }

    /// Residuo delle due crominanze contro la predizione: ricostruisce e dice cosa va scritto (0, 1 o 2).
    fn chroma(&mut self, x: usize, y: usize, pred: &[[u8; 64]; 2], intra: bool) -> ([Chroma; 2], u32) {
        let qp = CHROMA_QP[self.qp.clamp(0, 51) as usize] as i32;
        let (qp6, qpm, dead) = ((qp / 6) as u32, (qp % 6) as usize, if intra { 3 } else { 6 });
        let cw = self.mbw * 8;
        let at = (self.top + y) * 8 * cw + x * 8;
        let mut out = [Chroma::default(), Chroma::default()];
        let mut cbp = 0;
        for p in 0..2 {
            let src = &if p == 0 { &self.src.u } else { &self.src.v }[at..];
            let mut dc = [0i32; 4];
            for k in 0..4 {
                let (bx, by) = (k & 1, k >> 1);
                let w = dct(&src[by * 4 * cw + bx * 4..], cw, &pred[p][by * 32 + bx * 4..], 8);
                dc[k] = w[0];
                out[p].ac[k] = quant(&w, qp, dead, 1);
            }
            let had = |d: [i32; 4]| [d[0] + d[1] + d[2] + d[3], d[0] - d[1] + d[2] - d[3], d[0] + d[1] - d[2] - d[3], d[0] - d[1] - d[2] + d[3]];
            out[p].dc = had(dc).map(|v| q(v, MF[qpm][0], 16 + qp6, dead));
            if !intra && out[p].ac.iter().map(score).sum::<u32>() < 7 {
                out[p].ac = [Block::default(); 4];
            }
            if out[p].ac.iter().any(|b| b.n > 0) {
                cbp = 2;
            } else if out[p].dc != [0; 4] {
                cbp = cbp.max(1);
            }
        }
        for p in 0..2 {
            let d = out[p].dc;
            let had = [d[0] + d[1] + d[2] + d[3], d[0] - d[1] + d[2] - d[3], d[0] + d[1] - d[2] - d[3], d[0] - d[1] - d[2] + d[3]];
            let o = &mut self.c[p][y * 8 * cw + x * 8..];
            copy(o, cw, &pred[p], 8, 8, 8);
            for k in 0..4 {
                let mut co = out[p].ac[k].co;
                co[0] = ((had[k] * 16 * V[qpm][0]) << qp6) >> 5;
                dsp::add4(&mut o[(k >> 1) * 4 * cw + (k & 1) * 4..], cw, &co);
            }
        }
        (out, cbp)
    }

    fn write_chroma(&self, o: &mut Bits, x: usize, y: usize, info: &mut Info, ch: &[Chroma; 2], cbp: u32) {
        if cbp == 0 {
            return;
        }
        ch.iter().for_each(|c| residual(o, &c.dc, -1));
        if cbp < 2 {
            return;
        }
        let (a, b) = self.neighbours(x, y);
        for p in 0..2 {
            for k in 0..4 {
                let (i, j) = (k & 1, k >> 1);
                let left = if i > 0 { Some(info.cnz[p][k - 1]) } else { a.map(|n| n.cnz[p][k + 1]) };
                let up = if j > 0 { Some(info.cnz[p][k - 2]) } else { b.map(|n| n.cnz[p][k + 2]) };
                residual(o, &ch[p].ac[k].lv[1..], nc(left, up));
                info.cnz[p][k] = ch[p].ac[k].n;
            }
        }
    }

    /// Scrive i blocchi di luma degli 8×8 presenti in `cbp`; `first` = 1 per i soli AC dell'intra 16×16.
    fn write_luma(&self, o: &mut Bits, x: usize, y: usize, info: &mut Info, blocks: &[Block; 16], cbp: u32, first: usize) {
        let (a, b) = self.neighbours(x, y);
        for k in 0..16 {
            if cbp >> (k / 4) & 1 == 0 {
                continue;
            }
            let (i, j) = blk_xy(k);
            let r = j * 4 + i;
            let left = if i > 0 { Some(info.nz[r - 1]) } else { a.map(|n| n.nz[r + 3]) };
            let up = if j > 0 { Some(info.nz[r - 4]) } else { b.map(|n| n.nz[r + 12]) };
            residual(o, &blocks[r].lv[first..], nc(left, up));
            info.nz[r] = blocks[r].n;
        }
    }

    /// Campioni ricostruiti attorno a un blocco di luma: riga sopra (con l'angolo davanti) e colonna a sinistra.
    fn edges<const T: usize, const L: usize>(rec: &[u8], stride: usize, x: usize, y: usize, right: usize) -> ([i32; T], [i32; L]) {
        let mut top = [128; T];
        let mut left = [128; L];
        if y > 0 {
            let row = &rec[(y - 1) * stride..];
            (0..T - 1).for_each(|i| top[i + 1] = row[x + i.min(right - 1)] as i32);
            if x > 0 {
                top[0] = row[x - 1] as i32;
            }
        }
        if x > 0 {
            (0..L).for_each(|j| left[j] = rec[(y + j) * stride + x - 1] as i32);
        }
        (top, left)
    }

    /// Il miglior 16×16 intra: modo, predizione, costo.
    fn intra16(&self, x: usize, y: usize) -> (u8, [u8; 256], u32) {
        let w = self.mbw * 16;
        let src = &self.src.y[(self.top + y) * 16 * w + x * 16..];
        let (top, left) = Self::edges::<17, 16>(&self.y, w, x * 16, y * 16, 16);
        let mut best = (2, [0u8; 256], u32::MAX);
        for mode in 0..4 {
            if mode == 0 && y == 0 || mode == 1 && x == 0 || mode == 3 && (x == 0 || y == 0) {
                continue;
            }
            let mut p = [0u8; 256];
            dsp::pred16(mode, &top, &left, y > 0, x > 0, &mut p);
            let cost = satd(src, w, &p, 16, 16, 16) + self.lambda * 2;
            if cost < best.2 {
                best = (mode, p, cost);
            }
        }
        best
    }

    /// Intra 4×4: sceglie i modi e ricostruisce via via. Torna blocchi, scelte da scrivere (-1 = come previsto), costo.
    fn intra4(&mut self, x: usize, y: usize, info: &mut Info) -> ([Block; 16], [i8; 16], u32) {
        let w = self.mbw * 16;
        let at = (self.top + y) * 16 * w + x * 16;
        let (a, b) = self.neighbours(x, y);
        let mut blocks = [Block::default(); 16];
        let mut syms = [-1i8; 16];
        let mut cost = self.lambda * 24;
        for k in 0..16 {
            let (i, j) = blk_xy(k);
            let r = j * 4 + i;
            let (bx, by) = (x * 16 + i * 4, y * 16 + j * 4);
            let (have_top, have_left) = (by > 0, bx > 0);
            // i quattro pixel in alto a destra, se già ricostruiti
            let tr = if j == 0 { have_top && (i < 3 || x + 1 < self.mbw) } else { i < 3 && zidx(i + 1, j - 1) < k };
            let (top, left) = Self::edges::<9, 4>(&self.y, w, bx, by, if tr { 8 } else { 4 });
            let l = if i > 0 { Some(info.modes[r - 1]) } else { a.map(|n| n.modes[r + 3]) };
            let u = if j > 0 { Some(info.modes[r - 4]) } else { b.map(|n| n.modes[r + 12]) };
            let want = match (l, u) {
                (Some(l), Some(u)) => l.min(u),
                _ => 2,
            };
            let src = &self.src.y[at + j * 4 * w + i * 4..];
            let mut best = (2u8, [0u8; 16], u32::MAX);
            for mode in 0..9u8 {
                let ok = match mode {
                    0 | 3 | 7 => have_top,
                    1 | 8 => have_left,
                    2 => true,
                    _ => have_top && have_left,
                };
                if !ok {
                    continue;
                }
                let mut p = [0u8; 16];
                dsp::pred_nxn(4, mode, &top, &left, have_top, have_left, &mut p);
                let c = satd(src, w, &p, 4, 4, 4) + self.lambda * if mode == want { 1 } else { 4 };
                if c < best.2 {
                    best = (mode, p, c);
                }
            }
            let (mode, pred, c) = best;
            cost += c;
            info.modes[r] = mode;
            if mode != want {
                syms[k] = (mode - (mode > want) as u8) as i8;
            }
            blocks[r] = quant(&dct(src, w, &pred, 4), self.qp, 3, 0);
            let o = &mut self.y[by * w + bx..];
            copy(o, w, &pred, 4, 4, 4);
            dsp::add4(o, w, &blocks[r].co);
        }
        (blocks, syms, cost)
    }

    /// Scrive un macroblocco intra (16×16 o 4×4, il più conveniente). `base` è il primo `mb_type` intra della fetta.
    fn intra(&mut self, o: &mut Bits, skips: &mut u32, x: usize, y: usize, best16: (u8, [u8; 256], u32)) -> Info {
        let w = self.mbw * 16;
        let cw = w / 2;
        let p = self.refr.is_some();
        let mut info = EMPTY;
        let (blocks4, syms, cost4) = self.intra4(x, y, &mut info);
        // crominanza: un modo per le due componenti
        let mut best = (0u8, [[0u8; 64]; 2], u32::MAX);
        for mode in 0..4u8 {
            if mode == 1 && x == 0 || mode == 2 && y == 0 || mode == 3 && (x == 0 || y == 0) {
                continue;
            }
            let mut pr = [[0u8; 64]; 2];
            let mut cost = 0;
            for c in 0..2 {
                let (top, left) = Self::edges::<9, 8>(&self.c[c], cw, x * 8, y * 8, 8);
                dsp::pred_chroma(mode, &top, &left, y > 0, x > 0, &mut pr[c]);
                let src = if c == 0 { &self.src.u } else { &self.src.v };
                cost += satd(&src[(self.top + y) * 8 * cw + x * 8..], cw, &pr[c], 8, 8, 8);
            }
            if cost < best.2 {
                best = (mode, pr, cost);
            }
        }
        let (cmode, cpred) = (best.0, best.1);
        if p {
            o.ue(*skips);
            *skips = 0;
        }
        let base = if p { 5 } else { 0 };
        if cost4 < best16.2 {
            let cbp: u32 = (0..4).map(|b8| ((0..4).any(|k| blocks4[blk_r(b8 * 4 + k)].n > 0) as u32) << b8).sum();
            let (ch, ccbp) = self.chroma(x, y, &cpred, true);
            o.ue(base);
            for s in syms {
                if s < 0 {
                    o.put(1, 1);
                } else {
                    o.put(4, s as u32);
                }
            }
            o.ue(cmode as u32);
            let all = cbp | ccbp << 4;
            o.ue(CBP_INTRA.iter().position(|&c| c as u32 == all).unwrap() as u32);
            if all > 0 {
                o.se(0);
            }
            self.write_luma(o, x, y, &mut info, &blocks4, cbp, 0);
            self.write_chroma(o, x, y, &mut info, &ch, ccbp);
        } else {
            let (mode, pred, _) = best16;
            info.modes = [2; 16];
            let qp = self.qp;
            let (qp6, qpm) = ((qp / 6) as u32, (qp % 6) as usize);
            let src = &self.src.y[(self.top + y) * 16 * w + x * 16..];
            let mut blocks = [Block::default(); 16];
            let mut dc = [0i32; 16];
            for r in 0..16 {
                let (i, j) = (r % 4, r / 4);
                let c = dct(&src[j * 4 * w + i * 4..], w, &pred[j * 64 + i * 4..], 16);
                dc[r] = c[0];
                blocks[r] = quant(&c, qp, 3, 1);
            }
            square(&mut dc, hadamard4);
            let lv = dc.map(|v| q(v / 2, MF[qpm][0], 16 + qp6, 3));
            let mut back = lv;
            square(&mut back, hadamard4);
            let ls = 16 * V[qpm][0];
            let rec = &mut self.y[y * 16 * w + x * 16..];
            copy(rec, w, &pred, 16, 16, 16);
            for r in 0..16 {
                let mut co = blocks[r].co;
                co[0] = if qp >= 36 { (back[r] * ls) << (qp6 - 6) } else { (back[r] * ls + (1 << (5 - qp6))) >> (6 - qp6) };
                dsp::add4(&mut rec[r / 4 * 4 * w + r % 4 * 4..], w, &co);
            }
            let cbp = if blocks.iter().any(|b| b.n > 0) { 15 } else { 0 };
            let (ch, ccbp) = self.chroma(x, y, &cpred, true);
            o.ue(base + 1 + mode as u32 + 4 * ccbp + if cbp > 0 { 12 } else { 0 });
            o.ue(cmode as u32);
            o.se(0);
            let (a, b) = self.neighbours(x, y);
            let zz: [i32; 16] = core::array::from_fn(|k| lv[ZIGZAG4[k]]);
            residual(o, &zz, nc(a.map(|n| n.nz[3]), b.map(|n| n.nz[12])));
            self.write_luma(o, x, y, &mut info, &blocks, cbp, 1);
            self.write_chroma(o, x, y, &mut info, &ch, ccbp);
        }
        info
    }

    fn encode(&mut self, header: Bits, nal: u8) {
        let mut o = header;
        let mut skips = 0u32;
        let w = self.mbw * 16;
        for y in 0..self.rows {
            for x in 0..self.mbw {
                let i = y * self.mbw + x;
                let ay = self.top + y;
                if self.refr.is_none() {
                    let i16 = self.intra16(x, y);
                    self.mb[i] = self.intra(&mut o, &mut skips, x, y, i16);
                    continue;
                }
                let (mvp, skip) = self.predict(x, y);
                let mut pred = [0u8; 256];
                let mut cpred = [[0u8; 64]; 2];
                // prima il caso più comune: saltato, cioè nessun residuo col vettore previsto
                self.motion(x, ay, skip, &mut pred, &mut cpred);
                if self.still(x, y, &pred, &cpred) {
                    copy(&mut self.y[y * 16 * w + x * 16..], w, &pred, 16, 16, 16);
                    for c in 0..2 {
                        copy(&mut self.c[c][y * 8 * w / 2 + x * 8..], w / 2, &cpred[c], 8, 8, 8);
                    }
                    self.mb[i] = Info { mv: Some(skip.map(|v| v as i16)), ..EMPTY };
                    skips += 1;
                    continue;
                }
                let (a, b) = self.neighbours(x, y);
                let mut cands = [[0, 0]; 3];
                for (c, n) in cands[1..].iter_mut().zip([a, b]) {
                    *c = n.and_then(|n| n.mv).map_or([0, 0], |v| v.map(i32::from));
                }
                let (mv, inter) = self.search(x, ay, mvp, &cands);
                let i16 = self.intra16(x, y);
                // l'intra si prova solo quando il movimento non spiega il blocco
                if i16.2 < inter + self.lambda * 4 {
                    self.mb[i] = self.intra(&mut o, &mut skips, x, y, i16);
                    continue;
                }
                self.motion(x, ay, mv, &mut pred, &mut cpred);
                let src = &self.src.y[ay * 16 * w + x * 16..];
                let mut blocks: [Block; 16] = core::array::from_fn(|r| {
                    let at = (r / 4 * 4, r % 4 * 4);
                    quant(&dct(&src[at.0 * w + at.1..], w, &pred[at.0 * 16 + at.1..], 16), self.qp, 6, 0)
                });
                let mut cbp = 0u32;
                let mut weight = [0u32; 4];
                for b8 in 0..4 {
                    weight[b8] = (0..4).map(|k| score(&blocks[blk_r(b8 * 4 + k)])).sum();
                }
                let total: u32 = weight.iter().sum();
                for b8 in 0..4 {
                    let keep = weight[b8] >= 4 && total >= 6;
                    for k in 0..4 {
                        let r = blk_r(b8 * 4 + k);
                        if !keep {
                            blocks[r] = Block::default();
                        } else if blocks[r].n > 0 {
                            cbp |= 1 << b8;
                        }
                    }
                }
                let rec = &mut self.y[y * 16 * w + x * 16..];
                copy(rec, w, &pred, 16, 16, 16);
                for r in 0..16 {
                    dsp::add4(&mut rec[r / 4 * 4 * w + r % 4 * 4..], w, &blocks[r].co);
                }
                let (ch, ccbp) = self.chroma(x, y, &cpred, false);
                let all = cbp | ccbp << 4;
                let mut info = Info { mv: Some(mv.map(|v| v as i16)), ..EMPTY };
                if all == 0 && mv == skip {
                    skips += 1;
                } else {
                    o.ue(skips);
                    skips = 0;
                    o.ue(0); // P_L0_16x16
                    o.se(mv[0] - mvp[0]);
                    o.se(mv[1] - mvp[1]);
                    o.ue(CBP_INTER.iter().position(|&c| c as u32 == all).unwrap() as u32);
                    if all > 0 {
                        o.se(0);
                    }
                    self.write_luma(&mut o, x, y, &mut info, &blocks, cbp, 0);
                    self.write_chroma(&mut o, x, y, &mut info, &ch, ccbp);
                }
                self.mb[i] = info;
            }
        }
        if skips > 0 {
            o.ue(skips);
        }
        self.out = o.nal(nal);
    }

    /// Vero se la predizione basta: tutto il residuo si quantizza (quasi) a zero.
    fn still(&self, x: usize, y: usize, pred: &[u8; 256], cpred: &[[u8; 64]; 2]) -> bool {
        let w = self.mbw * 16;
        let ay = self.top + y;
        let src = &self.src.y[ay * 16 * w + x * 16..];
        let mut total = 0;
        for r in 0..16 {
            let at = (r / 4 * 4, r % 4 * 4);
            total += score(&quant(&dct(&src[at.0 * w + at.1..], w, &pred[at.0 * 16 + at.1..], 16), self.qp, 6, 0));
            if total >= 6 {
                return false;
            }
        }
        let qp = CHROMA_QP[self.qp.clamp(0, 51) as usize] as i32;
        for (p, src) in [&self.src.u, &self.src.v].into_iter().enumerate() {
            let src = &src[ay * 8 * w / 2 + x * 8..];
            let mut dc = [0i32; 4];
            let mut ac = 0;
            for k in 0..4 {
                let c = dct(&src[(k >> 1) * 4 * w / 2 + (k & 1) * 4..], w / 2, &cpred[p][(k >> 1) * 32 + (k & 1) * 4..], 8);
                dc[k] = c[0];
                ac += score(&quant(&c, qp, 6, 1));
            }
            let had = [dc[0] + dc[1] + dc[2] + dc[3], dc[0] - dc[1] + dc[2] - dc[3], dc[0] + dc[1] - dc[2] - dc[3], dc[0] - dc[1] - dc[2] + dc[3]];
            if ac >= 7 || had.iter().any(|&v| q(v, MF[(qp % 6) as usize][0], 16 + (qp / 6) as u32, 6) != 0) {
                return false;
            }
        }
        true
    }
}

/// Posizione per righe del blocco di indice `k` (ordine a Z).
fn blk_r(k: usize) -> usize {
    let (i, j) = blk_xy(k);
    j * 4 + i
}

// ------------------------------------------------------------ flusso

pub struct H264Encoder {
    cfg: Config,
    colors: Option<crate::video::Colors>,
    mbw: usize,
    mbh: usize,
    /// Il nostro decodificatore, senza ritaglio: tiene il riferimento intero.
    dec: Option<H264Decoder>,
    refr: Option<Frame>,
    count: u64,
    frame_num: u32,
    idr: u32,
    qp: i32,
    /// Bit spesi oltre (o sotto) il peso voluto.
    debt: i64,
}

impl H264Encoder {
    pub fn new(cfg: Config) -> Result<H264Encoder> {
        // 4:2:0: i lati sono pari
        if cfg.w < 2 || cfg.h < 2 || cfg.w > 8192 || cfg.h > 8192 || cfg.w % 2 != 0 || cfg.h % 2 != 0 || cfg.fps.0 == 0 || cfg.fps.1 == 0 {
            return Err(Error::Unsupported);
        }
        let (mbw, mbh) = (cfg.w.div_ceil(16) as usize, cfg.h.div_ceil(16) as usize);
        if mbw > 512 || mbh > 512 || mbw * mbh > 139264 {
            return Err(Error::Unsupported);
        }
        Ok(H264Encoder { cfg, colors: None, mbw, mbh, dec: None, refr: None, count: 0, frame_num: 0, idr: 0, qp: (cfg.qp as i32).clamp(10, 48), debt: 0 })
    }

    /// Il più piccolo livello della norma che contiene misura e velocità.
    fn level(&self) -> u32 {
        let fs = (self.mbw * self.mbh) as u64;
        let mbps = fs * self.cfg.fps.0 as u64 / self.cfg.fps.1 as u64;
        [(30, 1620, 40500), (31, 3600, 108000), (32, 5120, 216000), (40, 8192, 245760), (42, 8704, 522240), (50, 22080, 589824), (51, 36864, 983040), (52, 36864, 2073600), (60, 139264, 4177920)]
            .into_iter()
            .find(|l| fs <= l.1 && mbps <= l.2)
            .map_or(62, |l| l.0)
    }

    fn sps(&self, crop: bool) -> Vec<u8> {
        let mut o = Bits::default();
        o.put(8, 66);
        o.put(8, 0xC0); // Constrained Baseline
        o.put(8, self.level());
        o.ue(0); // sps id
        o.ue(4); // frame_num a 8 bit
        o.ue(2); // ordine d'uscita = ordine di decodifica
        o.ue(1); // un riferimento
        o.put(1, 0);
        o.ue(self.mbw as u32 - 1);
        o.ue(self.mbh as u32 - 1);
        o.put(2, 0b11); // solo fotogrammi, direct 8×8
        let (cx, cy) = ((self.mbw as u32 * 16 - self.cfg.w) / 2, (self.mbh as u32 * 16 - self.cfg.h) / 2);
        if crop && (cx > 0 || cy > 0) {
            o.put(1, 1);
            [0, cx, 0, cy].into_iter().for_each(|v| o.ue(v));
        } else {
            o.put(1, 0);
        }
        let colors = self.colors.unwrap_or_default();
        o.put(1, 1); // VUI
        o.put(2, 0); // niente proporzioni né overscan
        o.put(1, 1); // video_signal_type
        o.put(3, 5);
        o.put(1, colors.full as u32);
        o.put(1, 1);
        let m = if colors.matrix == Matrix::Bt709 { 1 } else { 6 };
        o.put(8, m);
        o.put(8, m);
        o.put(8, m);
        o.put(1, 0); // posizione della crominanza
        o.put(1, 1); // tempi
        o.put(32, self.cfg.fps.1);
        o.put(32, self.cfg.fps.0.saturating_mul(2));
        o.put(1, 1);
        o.put(3, 0); // niente HRD né pic_struct
        o.put(1, 1); // restrizioni: nessuna attesa
        o.put(1, 1);
        [0, 0, 16, 16, 0, 1].into_iter().for_each(|v| o.ue(v));
        o.nal(0x67)
    }

    fn pps() -> Vec<u8> {
        let mut o = Bits::default();
        o.ue(0);
        o.ue(0);
        o.put(2, 0); // CAVLC
        o.ue(0);
        o.ue(0);
        o.ue(0);
        o.put(3, 0);
        o.se(0); // qp 26
        o.se(0);
        o.se(0);
        o.put(3, 0b100); // il filtro si regola nella fetta
        o.nal(0x68)
    }

    fn config(&self, crop: bool) -> Vec<u8> {
        let (sps, pps) = (self.sps(crop), Self::pps());
        let mut o = vec![1, sps[1], sps[2], sps[3], 0xFF, 0xE1];
        o.extend((sps.len() as u16).to_be_bytes());
        o.extend(sps);
        o.push(1);
        o.extend((pps.len() as u16).to_be_bytes());
        o.extend(pps);
        o
    }

    /// L'`avcC` per il contenitore (`Track::codec_private`). I colori sono quelli del primo fotogramma.
    pub fn avcc(&self) -> Vec<u8> {
        self.config(true)
    }

    /// Codifica un fotogramma: NAL con la lunghezza a 4 byte davanti, e vero se è un fotogramma chiave.
    pub fn encode(&mut self, f: &Frame) -> Result<(Vec<u8>, bool)> {
        let (w, h) = (self.cfg.w as usize, self.cfg.h as usize);
        let (cw, ch) = (w / 2, h / 2);
        if (f.w, f.h) != (self.cfg.w, self.cfg.h) || f.y.len() < w * h || f.u.len() < cw * ch || f.v.len() < cw * ch {
            return Err(Error::Corrupt);
        }
        self.colors.get_or_insert(f.colors);
        // portato a macroblocchi interi ripetendo i bordi
        let (pw, ph) = (self.mbw * 16, self.mbh * 16);
        let grow = |p: &[u8], w: usize, h: usize, nw: usize, nh: usize| -> Vec<u8> {
            let mut o = vec![0; nw * nh];
            for (j, o) in o.chunks_exact_mut(nw).enumerate() {
                let r = &p[j.min(h - 1) * w..][..w];
                o[..w].copy_from_slice(r);
                o[w..].fill(r[w - 1]);
            }
            o
        };
        let src = Frame { w: pw as u32, h: ph as u32, y: grow(&f.y, w, h, pw, ph), u: grow(&f.u, cw, ch, pw / 2, ph / 2), v: grow(&f.v, cw, ch, pw / 2, ph / 2), colors: f.colors, key: false };
        let key = self.count % self.cfg.gop.max(1) as u64 == 0;
        if key {
            self.frame_num = 0;
            self.idr ^= 1;
            self.refr = None;
        }
        if self.dec.is_none() {
            self.dec = Some(H264Decoder::new(&self.config(false))?);
        }
        let qp = (self.qp - key as i32 * 2).clamp(10, 48);
        let n = (self.cfg.slices.max(1) as usize).min(self.mbh);
        let mut slices: Vec<(Slice, Bits)> = (0..n)
            .map(|k| {
                let (top, end) = (k * self.mbh / n, (k + 1) * self.mbh / n);
                let rows = end - top;
                let mut o = Bits::default();
                o.ue((top * self.mbw) as u32);
                o.ue(if key { 7 } else { 5 });
                o.ue(0);
                o.put(8, self.frame_num);
                if key {
                    o.ue(self.idr);
                    o.put(2, 0);
                } else {
                    o.put(3, 0);
                }
                o.se(qp - 26);
                o.ue(0);
                o.se(0);
                o.se(0);
                let s = Slice {
                    src: &src,
                    refr: self.refr.as_ref(),
                    mbw: self.mbw,
                    qp,
                    lambda: LAMBDA[qp as usize] as u32,
                    top,
                    rows,
                    y: vec![0; pw * rows * 16],
                    c: [vec![0; pw / 2 * rows * 8], vec![0; pw / 2 * rows * 8]],
                    mb: vec![EMPTY; self.mbw * rows],
                    out: Vec::new(),
                };
                (s, o)
            })
            .collect();
        let nal = if key { 0x65 } else { 0x41 };
        hvideo::share(&mut slices, |(s, header)| s.encode(core::mem::take(header), nal));
        let mut out = Vec::new();
        for (s, _) in &slices {
            out.extend((s.out.len() as u32).to_be_bytes());
            out.extend(&s.out);
        }
        drop(slices);
        self.refr = self.dec.as_mut().unwrap().decode(&out)?;
        if self.refr.is_none() {
            return Err(Error::Corrupt);
        }
        self.frame_num = (self.frame_num + 1) & 255;
        self.count += 1;
        if self.cfg.kbps > 0 {
            let want = self.cfg.kbps as i64 * 1000 * self.cfg.fps.1 as i64 / self.cfg.fps.0 as i64;
            // un fotogramma chiave si paga lungo il gruppo, non tutto insieme
            let spent = out.len() as i64 * 8;
            self.debt += spent - want;
            let step = if self.debt > want * 4 || (!key && spent > want * 2) { 1 } else if self.debt < -want * 4 || (!key && spent < want / 2) { -1 } else { 0 };
            self.qp = (self.qp + step).clamp(10, 48);
            self.debt = self.debt.clamp(-want * 60, want * 60);
        }
        Ok((out, key))
    }
}

/// Peso di un bit nelle scelte, per qp: circa 2^((qp-12)/6).
const LAMBDA: [u8; 52] = [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 23, 25, 29, 32, 36, 40, 45, 51, 57, 64, 72, 81, 91];

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::process::Command;

    /// Un quadro che scorre, con bordi netti e rumore: `n` è il tempo, `noise` la sua forza.
    fn frame(w: u32, h: u32, n: u32, noise: u32) -> Frame {
        let mut f = Frame::new(w, h);
        let mut r = n.wrapping_mul(2654435761) | 1;
        let mut rnd = move || {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            r % noise.max(1)
        };
        for (i, p) in f.y.iter_mut().enumerate() {
            let (x, y) = (i as u32 % w + 3 * n, i as u32 / w + n);
            *p = (40 + (x * 3 + y) % 120 + if (x / 24 + y / 24) % 2 == 0 { 50 } else { 0 } + rnd()).min(255) as u8;
        }
        let cw = w / 2;
        for (i, (u, v)) in f.u.iter_mut().zip(&mut f.v).enumerate() {
            *u = (100 + (i as u32 % cw + n) % 60 + rnd() / 4).min(255) as u8;
            *v = (160 - (i as u32 / cw + n) % 60).min(255) as u8;
        }
        f
    }

    fn psnr(a: &[u8], b: &[u8]) -> f64 {
        let se: f64 = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum();
        10.0 * (255.0f64 * 255.0 * a.len() as f64 / se.max(1.0)).log10()
    }

    /// Codifica, rilegge col nostro decodificatore e, se c'è, con ffmpeg: stessi pixel. Torna byte e PSNR peggiore.
    fn round(cfg: Config, n: u32, noise: u32) -> (usize, f64) {
        let mut e = H264Encoder::new(cfg).unwrap();
        let mut packets = Vec::new();
        for i in 0..n {
            packets.push(e.encode(&frame(cfg.w, cfg.h, i, noise)).unwrap());
        }
        let mut d = H264Decoder::new(&e.avcc()).unwrap();
        let (mut ours, mut worst) = (Vec::new(), 99.0f64);
        for (i, (p, _)) in packets.iter().enumerate() {
            let f = d.decode(p).unwrap().unwrap();
            assert_eq!((f.w, f.h), (cfg.w, cfg.h));
            worst = worst.min(psnr(&f.y, &frame(cfg.w, cfg.h, i as u32, noise).y));
            [&f.y, &f.u, &f.v].iter().for_each(|p| ours.extend_from_slice(p));
        }
        let size = packets.iter().map(|p| p.0.len()).sum();
        if Command::new("ffmpeg").arg("-version").output().is_ok() {
            use crate::container::{mp4, Codec, Packet, Track};
            let t = Track { id: 1, codec: Codec::H264, video: true, w: cfg.w, h: cfg.h, timescale: cfg.fps.0, codec_private: e.avcc(), ..Default::default() };
            let packets: Vec<Packet> = packets.into_iter().enumerate().map(|(i, (data, key))| Packet { track: 1, pts: i as i64, dts: i as i64, key, data }).collect();
            let dir = std::env::temp_dir();
            let name = std::format!("prisma-{}-{}x{}-{}", std::process::id(), cfg.w, cfg.h, cfg.qp);
            let (mp4_path, raw) = (dir.join(name.clone() + ".mp4"), dir.join(name + ".yuv"));
            std::fs::write(&mp4_path, mp4::mux(&[t], &packets, &Default::default()).unwrap()).unwrap();
            let o = Command::new("ffmpeg").args(["-v", "error", "-y", "-xerror", "-i"]).arg(&mp4_path).args(["-f", "rawvideo"]).arg(&raw).output().unwrap();
            assert!(o.status.success() && o.stderr.is_empty(), "{}", std::string::String::from_utf8_lossy(&o.stderr));
            assert!(std::fs::read(&raw).unwrap() == ours, "ffmpeg e il nostro decodificatore vedono pixel diversi");
            let _ = (std::fs::remove_file(mp4_path), std::fs::remove_file(raw));
        }
        (size, worst)
    }

    #[test]
    fn readable_by_us_and_ffmpeg() {
        // misure che non sono multiple di 16, gruppi corti, più fette
        let mut c = Config::new(178, 98, (25, 1));
        c.gop = 7;
        let (size, q) = round(c, 16, 6);
        assert!(q > 37.0 && size < 16 * 178 * 98 / 3, "{q} {size}");
        // il peggio per la CAVLC: rumore pieno a qualità massima e minima
        for qp in [10, 48] {
            let mut c = Config::new(64, 48, (30, 1));
            c.qp = qp;
            let (_, q) = round(c, 4, 200);
            assert!(qp > 10 || q > 45.0, "{q}");
        }
        round(Config::new(2, 2, (30000, 1001)), 3, 1);
    }

    #[test]
    fn bitrate_is_followed() {
        let mut c = Config::new(320, 240, (25, 1));
        c.kbps = 600;
        let (size, _) = round(c, 100, 30);
        let kbps = size * 8 / 4 / 1000;
        assert!((420..=800).contains(&kbps), "{kbps}");
    }
}
