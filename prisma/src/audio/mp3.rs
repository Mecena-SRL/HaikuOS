//! MPEG audio (MP1, MP2, MP3): Layer I, II e III di MPEG-1, MPEG-2 (LSF) e MPEG-2.5;
//! mono, stereo, dual channel e joint stereo (M/S e intensity, anche LSF); formato
//! libero; serbatoio di bit; Xing/Info, VBRI e intestazione LAME (ritardo e
//! riempimento tolti come fa ffmpeg, quindi niente vuoti). Tag ID3v1 e ID3v2.2–2.4
//! (unsync, frame compressi) con copertina APIC/PIC. Virgola mobile f32, tabelle
//! calcolate all'avvio senza libm.
use super::{Meta, Tags};
use crate::image::ops::m;
use crate::{Error, Pcm, Result};
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::f32::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

mod enc;
pub use enc::{id3, Mp3Encoder};

// ---------------------------------------------------------------- intestazione

#[derive(Clone, Copy)]
struct Hdr {
    /// Versione: 0 MPEG-1, 1 MPEG-2, 2 MPEG-2.5.
    v: u8,
    layer: u8,
    crc: bool,
    /// 0 = formato libero.
    kbps: usize,
    /// Indice in `RATES` e nelle tabelle delle bande.
    sr: usize,
    pad: bool,
    /// 0 stereo, 1 joint stereo, 2 dual channel, 3 mono.
    mode: u8,
    ext: u8,
}

const RATES: [u32; 9] = [44100, 48000, 32000, 22050, 24000, 16000, 11025, 12000, 8000];
const BITRATE: [[u16; 15]; 5] = [
    [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
    [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

impl Hdr {
    fn parse(b: &[u8]) -> Option<Hdr> {
        let &[0xFF, b1, b2, b3, ..] = b else { return None };
        let v = [2, 9, 1, 0][(b1 >> 3 & 3) as usize];
        let layer = 4 - (b1 >> 1 & 3);
        let (bi, si) = ((b2 >> 4) as usize, (b2 >> 2 & 3) as usize);
        if b1 & 0xE0 != 0xE0 || v == 9 || layer == 4 || bi == 15 || si == 3 {
            return None;
        }
        let row = if v == 0 {
            layer as usize - 1
        } else if layer == 1 {
            3
        } else {
            4
        };
        Some(Hdr {
            v,
            layer,
            crc: b1 & 1 == 0,
            kbps: BITRATE[row][bi] as usize,
            sr: v as usize * 3 + si,
            pad: b2 & 2 != 0,
            mode: b3 >> 6,
            ext: b3 >> 4 & 3,
        })
    }
    fn lsf(&self) -> bool {
        self.v > 0
    }
    fn nch(&self) -> usize {
        if self.mode == 3 {
            1
        } else {
            2
        }
    }
    /// Campioni per canale.
    fn spf(&self) -> usize {
        match self.layer {
            1 => 384,
            3 if self.lsf() => 576,
            _ => 1152,
        }
    }
    /// Byte del fotogramma; `free`: lunghezza senza riempimento nel formato libero.
    fn len(&self, free: usize) -> usize {
        let slot = if self.layer == 1 { 4 } else { 1 };
        let n =
            if self.kbps == 0 { free } else { self.spf() * 125 * self.kbps / RATES[self.sr] as usize / slot * slot };
        n + self.pad as usize * slot
    }
}

/// Campi che restano uguali in tutto il flusso: versione, layer, frequenza, formato libero.
fn key(b: &[u8]) -> u32 {
    (b[1] as u32 & 0xFE) << 8 | b[2] as u32 & 0x0C | (b[2] >> 4 == 0) as u32
}

// ---------------------------------------------------------------- bit e Huffman

/// Lettore MSB-first; oltre la fine legge zeri (e `pos` continua a contare).
pub(crate) struct Bits<'a> {
    pub b: &'a [u8],
    pub pos: usize,
}

impl Bits<'_> {
    pub fn peek(&self) -> u32 {
        let i = self.pos >> 3;
        let w = match self.b.get(i..i + 8) {
            Some(b) => u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            None => (0..8).fold(0, |w, k| w << 8 | *self.b.get(i + k).unwrap_or(&0) as u64),
        };
        (w << (self.pos & 7) >> 32) as u32
    }
    pub fn get(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek() >> (32 - n);
        self.pos += n as usize;
        v
    }
}

const LEAF: u32 = 1 << 31;

/// Albero di Huffman: ogni nodo ha i figli per 0 e per 1; le foglie sono `LEAF | simbolo`.
pub(crate) struct Tree(Vec<[u32; 2]>);

impl Tree {
    /// Da (simbolo, codice MSB-first, lunghezza ≥ 1); `None` se due codici si sovrappongono.
    pub(crate) fn new(codes: impl IntoIterator<Item = (u32, u32, u32)>) -> Option<Tree> {
        let mut t = vec![[0u32; 2]];
        for (sym, code, len) in codes {
            let mut n = 0;
            for i in (1..len).rev() {
                let b = (code >> i & 1) as usize;
                if t[n][b] == 0 {
                    t.push([0; 2]);
                    t[n][b] = t.len() as u32 - 1;
                }
                if t[n][b] & LEAF != 0 {
                    return None;
                }
                n = t[n][b] as usize;
            }
            let b = (code & 1) as usize;
            if t[n][b] != 0 {
                return None;
            }
            t[n][b] = LEAF | sym;
        }
        Some(Tree(t))
    }
    /// Simbolo letto un bit alla volta da `bit`; `None` su un codice inesistente.
    pub(crate) fn decode(&self, mut bit: impl FnMut() -> u32) -> Option<u32> {
        let mut n = 0;
        loop {
            match self.0[n][bit() as usize & 1] {
                0 => return None,
                c if c & LEAF != 0 => return Some(c & !LEAF),
                c => n = c as usize,
            }
        }
    }
}

/// Codici assegnati in ordine crescente a lunghezze date nell'ordine dei codici.
pub(super) fn tree(lens: &[u8], syms: impl Iterator<Item = u32>) -> Tree {
    let mut code = 0u64;
    let codes = lens.iter().zip(syms).map(|(&l, s)| {
        let c = (code >> (32 - l)) as u32;
        code += 1 << (32 - l);
        (s, c, l as u32)
    });
    Tree::new(codes.collect::<Vec<_>>()).unwrap()
}

// ---------------------------------------------------------------- stato e tabelle

/// Tabelle e memoria del decodificatore (ciò che resta fra un fotogramma e l'altro).
struct State {
    /// |x|^(4/3).
    pow43: Vec<f32>,
    /// 0: quadruple (tabella A); 1..=15: coppie.
    huff: Vec<Tree>,
    /// IMDCT a 36 e a 12 punti, finestre (tipo 0..3; il 2 è la finestra corta).
    c36: [[f32; 18]; 36],
    c12: [[f32; 6]; 12],
    win: [[f32; 36]; 4],
    /// Riduzione dell'aliasing.
    cs: [f32; 8],
    ca: [f32; 8],
    /// Banco di sintesi: coseni della matrice e finestra D.
    dct: [[f32; 16]; 32],
    d: [f32; 512],
    v: [[f32; 1024]; 2],
    voff: usize,
    overlap: [[f32; 576]; 2],
    /// Serbatoio di bit e fattori di scala del granulo 0 (per scfsi).
    res: Vec<u8>,
    sf0: [[u8; 40]; 2],
}

impl State {
    fn new() -> Box<State> {
        let mut s = Box::new(State {
            pow43: (0..8207).map(|i| m::pow(i as f32, 4.0 / 3.0)).collect(),
            huff: Vec::new(),
            c36: [[0.0; 18]; 36],
            c12: [[0.0; 6]; 12],
            win: [[0.0; 36]; 4],
            cs: [0.0; 8],
            ca: [0.0; 8],
            dct: [[0.0; 16]; 32],
            d: [0.0; 512],
            v: [[0.0; 1024]; 2],
            voff: 0,
            overlap: [[0.0; 576]; 2],
            res: Vec::new(),
            sf0: [[0; 40]; 2],
        });
        s.huff.push(Tree::new(QUAD.iter().enumerate().map(|(i, &(c, l))| (i as u32, c as u32, l as u32))).unwrap());
        let (mut a, mut b) = (0, 0);
        for n in HSIZE {
            s.huff.push(tree(&HLEN[a..a + n], HSYM[b..b + n].iter().map(|&x| x as u32)));
            (a, b) = (a + n, b + n);
        }
        for i in 0..36 {
            for k in 0..18 {
                s.c36[i][k] = m::cos(PI / 72.0 * ((2 * i + 19) * (2 * k + 1)) as f32);
            }
            let l = m::sin(PI / 36.0 * (i as f32 + 0.5));
            let sh = |j: usize| m::sin(PI / 12.0 * (j as f32 + 0.5));
            s.win[0][i] = l;
            s.win[1][i] = match i {
                0..18 => l,
                18..24 => 1.0,
                24..30 => sh(i - 18),
                _ => 0.0,
            };
            s.win[3][i] = match i {
                0..6 => 0.0,
                6..12 => sh(i - 6),
                12..18 => 1.0,
                _ => l,
            };
            if i < 12 {
                s.win[2][i] = sh(i);
                for k in 0..6 {
                    s.c12[i][k] = m::cos(PI / 24.0 * ((2 * i + 7) * (2 * k + 1)) as f32);
                }
            }
        }
        for (i, c) in [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037].into_iter().enumerate() {
            let r = m::sqrt(1.0 + c * c);
            (s.cs[i], s.ca[i]) = (1.0 / r, c / r);
        }
        for j in 0..32 {
            for k in 0..16 {
                s.dct[j][k] = m::cos(PI / 64.0 * (j * (2 * k + 1)) as f32);
            }
        }
        for (i, &w) in ENWIN.iter().enumerate() {
            let w = w as f32 / 65536.0;
            s.d[i] = w;
            if i > 0 && i < 256 {
                s.d[512 - i] = if i % 64 == 0 { w } else { -w };
            }
        }
        s
    }

    /// Un passo del banco di sintesi polifase: 32 sottobande → 32 campioni.
    fn synth(&mut self, ch: usize, x: &[f32; 32], out: &mut [f32]) {
        // cos((2k+1)jπ/64) cambia segno con j dispari scambiando k e 31−k: metà prodotti
        let (mut sum, mut dif, mut a) = ([0f32; 16], [0f32; 16], [0f32; 33]);
        for k in 0..16 {
            (sum[k], dif[k]) = (x[k] + x[31 - k], x[k] - x[31 - k]);
        }
        for (j, r) in self.dct.iter().enumerate() {
            let v = if j & 1 == 0 { &sum } else { &dif };
            a[j] = r.iter().zip(v).map(|(c, x)| c * x).sum();
        }
        let o = (self.voff + 1024 - 64) & 1023;
        let v = &mut self.v[ch];
        for i in 0..64 {
            v[o + i] = match i {
                0..16 => a[16 + i],
                16..48 => -a[48 - i],
                _ => -a[i - 48],
            };
        }
        for (j, y) in out.iter_mut().enumerate().take(32) {
            let mut s = 0.0;
            for i in 0..8 {
                s += self.d[j + 64 * i] * v[(o + 128 * i + j) & 1023]
                    + self.d[j + 64 * i + 32] * v[(o + 128 * i + 96 + j) & 1023];
            }
            *y = s;
        }
    }
}

/// f32 in [-1, 1] → i16 arrotondato e saturato.
pub(crate) fn pcm16(x: f32) -> i16 {
    let v = x * 32768.0;
    (if v >= 0.0 { v + 0.5 } else { v - 0.5 }).clamp(-32768.0, 32767.0) as i16
}

/// Sintesi di `n` passi da `sb[passo][sottobanda]` di ogni canale, in `out` interlacciato.
fn synth_all(s: &mut State, sb: &[[[f32; 32]; 36]; 2], n: usize, nch: usize, out: &mut [f32]) {
    let mut y = [0f32; 32];
    for t in 0..n {
        for c in 0..nch {
            s.synth(c, &sb[c][t], &mut y);
            for j in 0..32 {
                out[(t * 32 + j) * nch + c] = y[j];
            }
        }
        s.voff = (s.voff + 1024 - 64) & 1023;
    }
}

// ---------------------------------------------------------------- Layer I e II

/// Classi di quantizzazione per riga di allocazione: 0 nessuna, n = n bit (2^n − 1 livelli),
/// 17/18/19 = 3/5/9 livelli a gruppi di tre campioni.
const CLASS: [u8; 92] = [
    0, 17, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 0, 17, 18, 3, 19, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 16, 0,
    17, 18, 3, 19, 4, 5, 16, 0, 17, 18, 16, 0, 17, 18, 19, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 17, 18, 3, 19,
    4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
];

/// Tabelle di allocazione: (riga in `CLASS`, bit dell'indice, sottobande).
const ALLOC_L1: [(usize, u32, usize); 1] = [(76, 4, 32)];
const ALLOC_HI: [(usize, u32, usize); 4] = [(0, 4, 3), (16, 4, 8), (32, 3, 12), (40, 2, 7)];
const ALLOC_LO: [(usize, u32, usize); 2] = [(44, 4, 2), (44, 3, 10)];
const ALLOC_LSF: [(usize, u32, usize); 3] = [(60, 4, 4), (44, 3, 7), (44, 2, 19)];

/// Layer I (12 passi) e II (36 passi): campioni delle sottobande in `sb`; restituisce i passi.
fn layer12(h: &Hdr, f: &[u8], sb: &mut [[[f32; 32]; 36]; 2]) -> usize {
    let nch = h.nch();
    let mut bs = Bits { b: f.get(4 + 2 * h.crc as usize..).unwrap_or(&[]), pos: 0 };
    let (limit, alloc): (usize, &[_]) = if h.layer == 1 {
        (32, &ALLOC_L1)
    } else if h.lsf() {
        (30, &ALLOC_LSF)
    } else {
        match if h.kbps == 0 { 192 } else { h.kbps / nch } {
            0..56 => (if h.sr == 2 { 12 } else { 8 }, &ALLOC_LO),
            96.. if h.sr != 1 => (30, &ALLOC_HI),
            _ => (27, &ALLOC_HI),
        }
    };
    let bound = if h.mode == 1 { 4 + 4 * h.ext as usize } else { 32 }.min(limit);
    let mut cls = [[0u8; 32]; 2];
    let mut s = 0;
    for &(row, bits, n) in alloc {
        for _ in 0..n.min(limit - s) {
            for c in 0..nch {
                cls[c][s] = if c == 0 || s < bound { CLASS[row + bs.get(bits) as usize] } else { cls[0][s] };
            }
            s += 1;
        }
    }
    // selezione dei fattori di scala (Layer II): quali dei tre si ripetono
    let mut sel = [[2usize; 32]; 2];
    for s in 0..limit {
        for c in 0..nch {
            if h.layer == 2 && cls[c][s] != 0 {
                sel[c][s] = bs.get(2) as usize;
            }
        }
    }
    let mut scf = [[[0f32; 3]; 32]; 2];
    for s in 0..limit {
        for c in 0..nch {
            if cls[c][s] != 0 {
                let map = [[0, 1, 2], [0, 0, 1], [0, 0, 0], [0, 1, 1]][sel[c][s]];
                let mut r = [0f32; 3];
                for x in r.iter_mut().take(map[2] + 1) {
                    // 2 · 2^(−i/3); l'indice 63 non è ammesso
                    let i = bs.get(6) as i32;
                    *x = if i < 63 { [2.0, 1.587_401, 1.259_921][i as usize % 3] * pow2(-(i / 3)) } else { 0.0 };
                }
                scf[c][s] = map.map(|k| r[k]);
            }
        }
    }
    let (steps, per) = if h.layer == 1 { (12, 1) } else { (36, 3) };
    for g in 0..steps / per {
        for s in 0..32 {
            let mut q = [0i32; 3];
            for c in 0..nch {
                let k = cls[c][s] as u32;
                if s >= limit || k == 0 {
                    (0..per).for_each(|j| sb[c][g * per + j][s] = 0.0);
                    continue;
                }
                let lv = if k >= 17 { [3, 5, 9][k as usize - 17] } else { (1 << k) - 1 };
                if c == 0 || s < bound {
                    if k >= 17 {
                        let mut code = bs.get([5, 7, 10][k as usize - 17]) as i32;
                        for x in &mut q {
                            *x = code % lv;
                            code /= lv;
                        }
                    } else {
                        (0..per).for_each(|j| q[j] = bs.get(k) as i32);
                    }
                }
                let f = scf[c][s][g * per / 12];
                for j in 0..per {
                    sb[c][g * per + j][s] = (2 * q[j] - (lv - 1)) as f32 / lv as f32 * f;
                }
            }
        }
    }
    steps
}

/// 2^e per esponenti interi (anche fuori dal campo di f32: satura a 0 o ∞).
fn pow2(e: i32) -> f32 {
    f32::from_bits(((e.clamp(-127, 128) + 127) as u32) << 23)
}

// ---------------------------------------------------------------- Layer III

/// Larghezze delle bande dei fattori di scala, lunghe e corte, per frequenza (indice `Hdr::sr`).
const BAND_L: [[u8; 22]; 9] = [
    [4, 4, 4, 4, 4, 4, 6, 6, 8, 8, 10, 12, 16, 20, 24, 28, 34, 42, 50, 54, 76, 158],
    [4, 4, 4, 4, 4, 4, 6, 6, 6, 8, 10, 12, 16, 18, 22, 28, 34, 40, 46, 54, 54, 192],
    [4, 4, 4, 4, 4, 4, 6, 6, 8, 10, 12, 16, 20, 24, 30, 38, 46, 56, 68, 84, 102, 26],
    [6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54],
    [6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 18, 22, 26, 32, 38, 46, 54, 62, 70, 76, 36],
    [6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54],
    [6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54],
    [6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54],
    [12, 12, 12, 12, 12, 12, 16, 20, 24, 28, 32, 40, 48, 56, 64, 76, 90, 2, 2, 2, 2, 2],
];
const BAND_S: [[u8; 13]; 9] = [
    [4, 4, 4, 4, 6, 8, 10, 12, 14, 18, 22, 30, 56],
    [4, 4, 4, 4, 6, 6, 10, 12, 14, 16, 20, 26, 66],
    [4, 4, 4, 4, 6, 8, 12, 16, 20, 26, 34, 42, 12],
    [4, 4, 4, 6, 6, 8, 10, 14, 18, 26, 32, 42, 18],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 32, 44, 12],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 30, 40, 18],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 30, 40, 18],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 30, 40, 18],
    [8, 8, 8, 12, 16, 20, 24, 28, 36, 2, 2, 2, 26],
];
const PRETAB: [u8; 22] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0];
/// MPEG-1: bit dei fattori di scala per `scalefac_compress`.
const SLEN: [[u32; 16]; 2] =
    [[0, 0, 0, 0, 3, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4], [0, 1, 2, 3, 0, 1, 2, 3, 1, 2, 3, 1, 2, 3, 2, 3]];
/// LSF: quanti fattori per gruppo, per tabella e tipo di blocco (lungo, corto, misto).
const NSF: [[[usize; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];
/// Tabella delle coppie (indice in `State::huff`) per `table_select` < 16 e bit extra per le altre.
const HTAB: [usize; 16] = [0, 1, 2, 3, 0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 0, 13];
const LINBITS: [u32; 16] = [1, 2, 3, 4, 6, 8, 10, 13, 4, 5, 6, 7, 8, 9, 11, 13];

/// Informazioni laterali di un granulo di un canale.
#[derive(Clone, Copy, Default)]
struct Gr {
    part23: usize,
    big: usize,
    gain: i32,
    sfc: usize,
    bt: u8,
    mixed: bool,
    tbl: [usize; 3],
    sbg: [i32; 3],
    /// Inizio delle regioni 1 e 2 dei valori grandi (righe).
    r1: usize,
    r2: usize,
    pre: bool,
    sfs: u32,
    c1: bool,
    scfsi: u32,
}

/// Bande nell'ordine di trasmissione: (prima riga, larghezza); le prime `long` sono lunghe,
/// poi le corte, tre finestre per banda.
struct Bands {
    at: [(usize, usize); 39],
    n: usize,
    long: usize,
}

fn bands(h: &Hdr, g: &Gr) -> Bands {
    let (long, ss) = match (g.bt, g.mixed) {
        (2, false) => (0, 0),
        (2, true) => (if h.lsf() { 6 } else { 8 }, 3),
        _ => (22, 13),
    };
    let mut b = Bands { at: [(0, 0); 39], n: 0, long };
    let mut p = 0;
    let w = BAND_L[h.sr][..long].iter().copied().chain(BAND_S[h.sr][ss..].iter().flat_map(|&w| [w; 3]));
    for w in w {
        b.at[b.n] = (p, w as usize);
        p += w as usize;
        b.n += 1;
    }
    b
}

/// Fattori di scala in ordine di banda; `ill`: posizione intensity vietata (LSF) per banda.
fn scalefactors(
    bs: &mut Bits,
    h: &Hdr,
    g: &mut Gr,
    right: bool,
    sf: &mut [u8; 40],
    prev: &[u8; 40],
    ill: &mut [u8; 40],
) {
    let mut seg = [(0usize, 0u32); 4];
    if !h.lsf() {
        let (a, b) = (SLEN[0][g.sfc], SLEN[1][g.sfc]);
        seg = match (g.bt, g.mixed) {
            (2, false) => [(18, a), (18, b), (0, 0), (0, 0)],
            (2, true) => [(17, a), (18, b), (0, 0), (0, 0)],
            _ => [(6, a), (5, a), (5, b), (5, b)],
        };
    } else {
        let is = right && h.mode == 1 && h.ext & 1 != 0;
        let (mut v, md, t) = match (is, g.sfc) {
            (false, 0..400) => (g.sfc, [5, 4, 4], 0),
            (false, 400..500) => (g.sfc - 400, [5, 4, 0], 1),
            (false, _) => (g.sfc - 500, [3, 0, 0], 2),
            (true, s) if s >> 1 < 180 => (s >> 1, [6, 6, 0], 3),
            (true, s) if s >> 1 < 244 => ((s >> 1) - 180, [4, 4, 0], 4),
            (true, s) => ((s >> 1) - 244, [3, 0, 0], 5),
        };
        let mut sl = [0u32; 4];
        for i in (1..4).rev() {
            if md[i - 1] > 0 {
                sl[i] = (v % md[i - 1]) as u32;
                v /= md[i - 1];
            }
        }
        sl[0] = v as u32;
        let k = if g.bt != 2 {
            0
        } else if g.mixed {
            2
        } else {
            1
        };
        for i in 0..4 {
            seg[i] = (NSF[t][k][i], sl[i]);
        }
        g.pre = t == 2;
    }
    let mut i = 0;
    for (k, &(n, bits)) in seg.iter().enumerate() {
        for _ in 0..n {
            sf[i] = if g.scfsi >> (3 - k) & 1 != 0 && g.bt != 2 { prev[i] } else { bs.get(bits) as u8 };
            ill[i] = if bits == 0 { 255 } else { ((1u32 << bits) - 1) as u8 };
            i += 1;
        }
    }
    sf[i..].fill(0);
    ill[i..].fill(255);
}

impl State {
    /// Valori quantizzati (codici di Huffman) fino al bit `end`.
    fn huffman(&self, bs: &mut Bits, g: &Gr, end: usize, q: &mut [i32; 576]) {
        *q = [0; 576];
        let big = (g.big * 2).min(576);
        let mut i = 0;
        for (r, lim) in [g.r1, g.r2, 576].into_iter().enumerate() {
            let t = g.tbl[r];
            let (tab, lb) = if t < 16 { (HTAB[t], 0) } else { (14 + (t >= 24) as usize, LINBITS[t - 16]) };
            while i < lim.min(big) {
                let s = if tab == 0 { 0 } else { self.huff[tab].decode(|| bs.get(1)).unwrap_or(0) as i32 };
                for (j, mut v) in [s >> 4, s & 15].into_iter().enumerate() {
                    if v == 15 {
                        v += bs.get(lb) as i32;
                    }
                    if v != 0 && bs.get(1) == 1 {
                        v = -v;
                    }
                    q[i + j] = v;
                }
                i += 2;
            }
        }
        // quadruple di valori in {-1, 0, 1} finché restano bit
        while i + 4 <= 576 && bs.pos < end {
            let s = if g.c1 { 15 - bs.get(4) } else { self.huff[0].decode(|| bs.get(1)).unwrap_or(0) };
            let mut v = [s >> 3 & 1, s >> 2 & 1, s >> 1 & 1, s & 1].map(|x| x as i32);
            for x in &mut v {
                if *x != 0 && bs.get(1) == 1 {
                    *x = -1;
                }
            }
            if bs.pos > end {
                break;
            }
            q[i..i + 4].copy_from_slice(&v);
            i += 4;
        }
    }

    /// Un fotogramma Layer III: passi delle sottobande in `sb`, due granuli (MPEG-1) o uno.
    fn layer3(&mut self, h: &Hdr, f: &[u8], sb: &mut [[[f32; 32]; 36]; 2], out: &mut [f32]) -> bool {
        let (nch, mpeg1) = (h.nch(), !h.lsf());
        let side = [[17, 32], [9, 17]][h.lsf() as usize][nch - 1];
        let off = 4 + 2 * h.crc as usize;
        let Some(si) = f.get(off..off + side) else { return false };
        let mut bs = Bits { b: si, pos: 0 };
        let mdb = bs.get(if mpeg1 { 9 } else { 8 }) as usize;
        bs.get([[5, 3], [1, 2]][h.lsf() as usize][nch - 1]);
        let mut scfsi = [0; 2];
        if mpeg1 {
            scfsi.iter_mut().take(nch).for_each(|s| *s = bs.get(4));
        }
        let ngr = if mpeg1 { 2 } else { 1 };
        let mut gr = [[Gr::default(); 2]; 2];
        for (k, row) in gr.iter_mut().enumerate().take(ngr) {
            for (c, g) in row.iter_mut().enumerate().take(nch) {
                g.part23 = bs.get(12) as usize;
                g.big = bs.get(9) as usize;
                g.gain = bs.get(8) as i32;
                g.sfc = bs.get(if mpeg1 { 4 } else { 9 }) as usize;
                let lstart = |n: usize| BAND_L[h.sr][..n.min(22)].iter().map(|&w| w as usize).sum::<usize>();
                if bs.get(1) == 1 {
                    g.bt = bs.get(2) as u8;
                    g.mixed = bs.get(1) == 1;
                    g.tbl = [bs.get(5) as usize, bs.get(5) as usize, 0];
                    g.sbg = [0; 3].map(|_| bs.get(3) as i32);
                    if g.bt == 0 {
                        return false;
                    }
                    g.r1 = if g.bt == 2 { BAND_S[h.sr][..3].iter().map(|&w| 3 * w as usize).sum() } else { lstart(8) };
                    g.r2 = 576;
                } else {
                    g.tbl = [0; 3].map(|_| bs.get(5) as usize);
                    let (a, b) = (bs.get(4) as usize, bs.get(3) as usize);
                    (g.r1, g.r2) = (lstart(a + 1), lstart(a + b + 2));
                }
                g.pre = mpeg1 && bs.get(1) == 1;
                g.sfs = bs.get(1);
                g.c1 = bs.get(1) == 1;
                g.scfsi = if k == 1 { scfsi[c] } else { 0 };
            }
        }
        // dati principali: in parte nei fotogrammi precedenti (serbatoio)
        let main = &f[(off + side).min(f.len())..];
        let have = self.res.len();
        self.res.extend_from_slice(main);
        let md = core::mem::take(&mut self.res);
        let ok = mdb <= have;
        if ok {
            self.granules(h, &mut gr, &md[have - mdb..], sb, out);
        }
        self.res = md;
        let n = self.res.len();
        self.res.drain(..n.saturating_sub(2048));
        ok
    }

    fn granules(&mut self, h: &Hdr, gr: &mut [[Gr; 2]; 2], md: &[u8], sb: &mut [[[f32; 32]; 36]; 2], out: &mut [f32]) {
        let nch = h.nch();
        let mut bs = Bits { b: md, pos: 0 };
        let mut sf = [[0u8; 40]; 2];
        let mut ill = [0u8; 40];
        for k in 0..if h.lsf() { 1 } else { 2 } {
            let mut xr = [[0f32; 576]; 2];
            for c in 0..nch {
                let g = &mut gr[k][c];
                let end = bs.pos + g.part23;
                let b = bands(h, g);
                let prev = self.sf0[c];
                scalefactors(&mut bs, h, g, c == 1, &mut sf[c], &prev, &mut ill);
                if k == 0 {
                    self.sf0[c] = sf[c];
                }
                let mut q = [0; 576];
                self.huffman(&mut bs, g, end, &mut q);
                bs.pos = end;
                // requantizzazione: |q|^(4/3) · 2^(esponente/4)
                for (i, &(p, w)) in b.at[..b.n].iter().enumerate() {
                    let mut e = g.gain - 210;
                    let s = sf[c][i] as i32;
                    if i < b.long {
                        e -= (s + if g.pre { PRETAB[i] as i32 } else { 0 }) << (1 + g.sfs);
                    } else {
                        e -= 8 * g.sbg[(i - b.long) % 3] + (s << (1 + g.sfs));
                    }
                    let a = [1.0, 1.189_207_1, SQRT_2, 1.681_792_8][(e & 3) as usize] * pow2(e >> 2);
                    for j in p..p + w {
                        let v = self.pow43[(q[j].unsigned_abs() as usize).min(8206)] * a;
                        xr[c][j] = if q[j] < 0 { -v } else { v };
                    }
                }
            }
            if nch == 2 && h.mode == 1 {
                stereo(h, &gr[k][1], &sf[1], &ill, &mut xr);
            }
            for c in 0..nch {
                self.hybrid(h, &gr[k][c], c, &mut xr[c], &mut sb[c]);
            }
            synth_all(self, sb, 18, nch, &mut out[k * 576 * nch..]);
        }
    }

    /// Riordino dei blocchi corti, antialias, IMDCT con sovrapposizione e inversione di frequenza.
    fn hybrid(&mut self, h: &Hdr, g: &Gr, ch: usize, xr: &mut [f32; 576], sb: &mut [[f32; 32]; 36]) {
        if g.bt == 2 {
            // ordine banda/finestra/riga → sottobanda/finestra/riga
            let b = bands(h, g);
            let mut t = *xr;
            let mut f = b.at[b.long].0 / 3;
            for &(p, w) in b.at[b.long..b.n].iter().step_by(3) {
                for win in 0..3 {
                    for j in 0..w {
                        t[(f + j) / 6 * 18 + win * 6 + (f + j) % 6] = xr[p + win * w + j];
                    }
                }
                f += w;
            }
            *xr = t;
        }
        let long = if g.bt != 2 {
            32
        } else if g.mixed {
            2
        } else {
            0
        };
        for s in 1..long {
            for i in 0..8 {
                let (a, b) = (xr[18 * s - 1 - i], xr[18 * s + i]);
                xr[18 * s - 1 - i] = a * self.cs[i] - b * self.ca[i];
                xr[18 * s + i] = b * self.cs[i] + a * self.ca[i];
            }
        }
        for s in 0..32 {
            let x = &xr[s * 18..s * 18 + 18];
            let mut y = [0f32; 36];
            if x.iter().all(|&v| v == 0.0) {
                // sottobanda muta: resta solo la sovrapposizione
            } else if s < long {
                // y[17−i] = −y[i] e y[53−i] = y[i]: bastano metà delle uscite
                let bt = if g.bt == 2 { 0 } else { g.bt as usize };
                for i in (0..9).chain(18..27) {
                    y[i] = self.c36[i].iter().zip(x).map(|(c, x)| c * x).sum();
                }
                for i in 9..18 {
                    (y[i], y[i + 18]) = (-y[17 - i], y[35 - i]);
                }
                for (y, w) in y.iter_mut().zip(&self.win[bt]) {
                    *y *= w;
                }
            } else {
                for w in 0..3 {
                    for i in 0..12 {
                        y[6 + 6 * w + i] +=
                            self.c12[i].iter().zip(&x[w * 6..]).map(|(c, x)| c * x).sum::<f32>() * self.win[2][i];
                    }
                }
            }
            let ov = &mut self.overlap[ch][s * 18..s * 18 + 18];
            for i in 0..18 {
                let v = y[i] + ov[i];
                ov[i] = y[18 + i];
                sb[i][s] = if s & i & 1 == 1 { -v } else { v };
            }
        }
    }
}

/// Stereo congiunto: intensity sopra l'ultima banda non nulla del canale destro (per
/// finestra nei blocchi corti), M/S altrove. `g`, `sf`, `ill`: granulo del canale destro.
fn stereo(h: &Hdr, g: &Gr, sf: &[u8; 40], ill: &[u8; 40], xr: &mut [[f32; 576]; 2]) {
    let b = bands(h, g);
    let mut ib = [false; 39];
    if h.ext & 1 != 0 {
        let nz = |i: usize| xr[1][b.at[i].0..b.at[i].0 + b.at[i].1].iter().any(|&x| x != 0.0);
        let mut found = [false; 3];
        for i in (b.long..b.n).rev() {
            let w = (i - b.long) % 3;
            found[w] |= nz(i);
            ib[i] = !found[w];
        }
        let mut f = found.contains(&true);
        for i in (0..b.long).rev() {
            f |= nz(i);
            ib[i] = !f;
        }
    }
    for (i, &(p, w)) in b.at[..b.n].iter().enumerate() {
        // l'ultima banda (21 lunga, 12 corta) non ha fattore: vale quello della precedente
        let k = if i == 21 {
            20
        } else if i >= b.long && i + 3 >= b.n {
            i - 3
        } else {
            i
        };
        let pos = sf[k] as i32;
        let gains = if !ib[i] {
            None
        } else if !h.lsf() {
            let (s, c) = (m::sin(pos as f32 * PI / 12.0), m::cos(pos as f32 * PI / 12.0));
            (pos < 7).then(|| (s / (s + c), c / (s + c)))
        } else if pos == ill[k] as i32 {
            None
        } else {
            let r = m::pow(if g.sfc & 1 == 1 { FRAC_1_SQRT_2 } else { 0.840_896_4 }, ((pos + 1) / 2) as f32);
            Some(if pos & 1 == 1 { (r, 1.0) } else { (1.0, r) })
        };
        let [x0, x1] = &mut *xr;
        for (l, r) in x0[p..p + w].iter_mut().zip(&mut x1[p..p + w]) {
            match gains {
                Some((a, b)) => (*l, *r) = (*l * a, *l * b),
                None if h.ext & 2 != 0 => (*l, *r) = ((*l + *r) * FRAC_1_SQRT_2, (*l - *r) * FRAC_1_SQRT_2),
                None => {}
            }
        }
    }
}

// ---------------------------------------------------------------- flusso

/// MPEG audio dentro un filmato: i pacchetti hanno uno o più fotogrammi interi.
pub(crate) struct Mp3Packets {
    rate: u32,
    channels: u16,
    st: Box<State>,
}

impl Mp3Packets {
    /// Frequenza e canali stanno nel primo pacchetto.
    pub(crate) fn new(first: &[u8]) -> Result<Mp3Packets> {
        let h = Hdr::parse(first).ok_or(Error::Format)?;
        Ok(Mp3Packets { rate: RATES[h.sr], channels: h.nch() as u16, st: State::new() })
    }

    fn each(p: &[u8], mut f: impl FnMut(&Hdr, &[u8])) {
        let mut at = 0;
        while let Some(h) = p.get(at..).and_then(Hdr::parse) {
            let n = h.len(p.len() - at);
            let Some(d) = p.get(at..at + n).filter(|_| n >= 24) else { break };
            f(&h, d);
            at += n;
        }
    }
}

impl crate::codec::AudioDecoder for Mp3Packets {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn samples(&self, p: &[u8]) -> usize {
        let mut n = 0;
        Mp3Packets::each(p, |h, _| n += h.spf());
        n
    }
    /// La riserva di bit arriva a mezzo kilobyte indietro, più la coda della sintesi.
    fn warm(&self) -> (usize, usize) {
        (0, 3)
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let ch = self.channels as usize;
        Mp3Packets::each(p, |h, f| {
            let (nch, spf) = (h.nch(), h.spf());
            let mut pcm = vec![0f32; spf * nch];
            let mut sb = [[[0f32; 32]; 36]; 2];
            if h.layer == 3 {
                self.st.layer3(h, f, &mut sb, &mut pcm);
            } else {
                let n = layer12(h, f, &mut sb);
                synth_all(&mut self.st, &sb, n, nch, &mut pcm);
            }
            out.extend(pcm.chunks_exact(nch).flat_map(|s| (0..ch).map(move |c| (pcm16(s[c.min(nch - 1)]) as i32) << 16)));
        });
        Ok(())
    }
    fn reset(&mut self) {
        self.st = State::new();
    }
}

/// Decodificatore a fotogrammi: `next_frame` dà i campioni i16 interlacciati del
/// fotogramma successivo, già senza il ritardo e il riempimento dell'encoder.
/// `B` è chi tiene i byte: `&[u8]` in prestito o `Vec<u8>` per un flusso che vive da solo.
pub struct Mp3Decoder<B: AsRef<[u8]>> {
    b: B,
    pos: usize,
    /// Dove ci si aspetta il prossimo fotogramma (sincronia agganciata).
    next: usize,
    pub rate: u32,
    pub channels: u16,
    key: u32,
    free: usize,
    /// Volte che si può ancora cercare la lunghezza di un formato libero: ognuna legge 4 KB.
    tries: u32,
    /// Campioni per canale da scartare all'inizio e ancora da emettere.
    skip: usize,
    left: u64,
    /// Stato subito dopo `new`, da cui riparte `seek`: (pos, next, skip, left).
    start: (usize, usize, usize, u64),
    st: Option<Box<State>>,
    out: Vec<i16>,
}

impl<B: AsRef<[u8]>> Mp3Decoder<B> {
    pub fn new(data: B) -> Result<Mp3Decoder<B>> {
        let pos = id3v2_end(data.as_ref());
        let mut d = Mp3Decoder {
            b: data,
            pos,
            next: usize::MAX,
            rate: 0,
            channels: 0,
            key: 0,
            free: 0,
            tries: 1000,
            skip: 0,
            left: u64::MAX,
            start: (0, 0, 0, 0),
            st: None,
            out: Vec::new(),
        };
        let (h, p, len) = d.frame().ok_or(Error::Format)?;
        (d.rate, d.channels) = (RATES[h.sr], h.nch() as u16);
        match xing(&h, &d.b.as_ref()[p..p + len]) {
            // il fotogramma Xing/Info non contiene audio
            Some((frames, Some((start, end)))) => {
                d.skip = start + 529;
                if frames > 0 {
                    d.left = (frames * h.spf() as u64).saturating_sub((start + end) as u64);
                }
            }
            Some(_) => {}
            None => (d.pos, d.next) = (p, p),
        }
        d.start = (d.pos, d.next, d.skip, d.left);
        Ok(d)
    }

    /// Riparte dal campione `t` (per canale): i fotogrammi prima si saltano leggendo solo
    /// le intestazioni; gli ultimi, che riempiono riserva di bit e sintesi, si decodificano
    /// e si scartano.
    pub fn seek(&mut self, mut t: u64) {
        (self.pos, self.next, self.skip, self.left) = self.start;
        self.st = None;
        while t >= 3 * 1152 {
            let Some((h, ..)) = self.frame() else { break };
            t -= self.trim(h.spf()).1 as u64;
        }
        self.skip += t as usize;
    }

    /// Prossimo fotogramma valido (intestazione, inizio, lunghezza); la posizione avanza oltre.
    /// Fuori sincronia un'intestazione vale solo se ne segue un'altra dello stesso flusso.
    fn frame(&mut self) -> Option<(Hdr, usize, usize)> {
        let b = self.b.as_ref();
        let mut p = self.pos;
        while p + 4 <= b.len() {
            if let Some(h) = Hdr::parse(&b[p..]).filter(|_| self.key == 0 || key(&b[p..]) == self.key) {
                if h.kbps == 0 && self.free == 0 && self.tries > 0 {
                    self.tries -= 1;
                    self.free = free_len(b, p, &h);
                }
                let (len, q) = (h.len(self.free), p + h.len(self.free));
                let ok = len >= 24
                    && q <= b.len()
                    && (p == self.next
                        || q == b.len()
                        || Hdr::parse(&b[q..]).is_some() && key(&b[q..]) == key(&b[p..])
                        || [&b"TAG"[..], b"APETAGEX", b"ID3", b"LYRICS"].iter().any(|t| b[q..].starts_with(t)));
                if ok {
                    (self.key, self.pos, self.next) = (key(&b[p..]), q, q);
                    return Some((h, p, len));
                }
            }
            p += 1;
        }
        self.pos = b.len();
        None
    }

    /// Campioni per canale da tenere di un fotogramma di `n`: (da saltare, da emettere).
    fn trim(&mut self, n: usize) -> (usize, usize) {
        let s = self.skip.min(n);
        self.skip -= s;
        let k = ((n - s) as u64).min(self.left) as usize;
        self.left -= k as u64;
        (s, k)
    }

    /// Campioni interlacciati del prossimo fotogramma; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        loop {
            if self.left == 0 {
                return None;
            }
            let (h, p, len) = self.frame()?;
            let (nch, spf) = (h.nch(), h.spf());
            let st = self.st.get_or_insert_with(State::new);
            let mut pcm = vec![0f32; spf * nch];
            let mut sb = [[[0f32; 32]; 36]; 2];
            let f = &self.b.as_ref()[p..p + len];
            if h.layer == 3 {
                st.layer3(&h, f, &mut sb, &mut pcm);
            } else {
                let n = layer12(&h, f, &mut sb);
                synth_all(st, &sb, n, nch, &mut pcm);
            }
            let (s, k) = self.trim(spf);
            let ch = self.channels as usize;
            self.out.clear();
            self.out.extend(
                (s..s + k)
                    .flat_map(|t| (0..ch).map(move |c| (t, c)))
                    .map(|(t, c)| pcm16(pcm[t * nch + c.min(nch - 1)])),
            );
            if k > 0 {
                break;
            }
        }
        Some(&self.out)
    }
}

/// Lunghezza (senza riempimento) dei fotogrammi in formato libero: fino alla sincronia
/// seguente dello stesso flusso; 0 se non si trova.
fn free_len(b: &[u8], p: usize, h: &Hdr) -> usize {
    (p + 24..b.len().min(p + 4096).saturating_sub(3))
        .find(|&q| Hdr::parse(&b[q..]).is_some_and(|x| x.kbps == 0) && key(&b[q..]) == key(&b[p..]))
        .map_or(0, |q| q - p - h.pad as usize * if h.layer == 1 { 4 } else { 1 })
}

/// Fotogramma Xing/Info/VBRI: (fotogrammi dichiarati, ritardo e riempimento LAME).
fn xing(h: &Hdr, f: &[u8]) -> Option<(u64, Option<(usize, usize)>)> {
    let o = 4 + [[17, 32], [9, 17]][h.lsf() as usize][h.nch() - 1];
    let be = |i: usize| f.get(i..i + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    if matches!(f.get(o..o + 4), Some(b"Xing" | b"Info")) {
        let fl = be(o + 4);
        let frames = if fl & 1 != 0 { be(o + 8) } else { 0 };
        let p = o
            + 8
            + 4 * (fl & 1) as usize
            + 4 * (fl >> 1 & 1) as usize
            + 100 * (fl >> 2 & 1) as usize
            + 4 * (fl >> 3 & 1) as usize;
        let lame = matches!(f.get(p..p + 4), Some(b"LAME" | b"Lavf" | b"Lavc"));
        let v = be(p + 20) & 0xFF_FFFF;
        return Some((frames as u64, lame.then_some(((v >> 12) as usize, (v & 0xFFF) as usize))));
    }
    (f.get(36..40) == Some(b"VBRI")).then(|| (be(50) as u64, None))
}

/// Tetto della decodifica in un colpo solo, come per FLAC: 1<<27 campioni (256 MB).
pub(crate) const MAX_SAMPLES: usize = 1 << 27;

/// Spazio per `n` campioni senza raddoppi, ma non oltre ciò che `bytes` byte possono dare.
pub(crate) fn reserve(n: u64, bytes: usize) -> Vec<i16> {
    Vec::with_capacity((n as usize).min(bytes.saturating_mul(64)).min(MAX_SAMPLES))
}

pub fn decode(b: &[u8]) -> Result<Pcm> {
    let m = meta(b)?;
    let mut d = Mp3Decoder::new(b)?;
    let mut data = reserve(m.frames * m.channels as u64, b.len());
    while let Some(f) = d.next_frame() {
        if data.len() + f.len() > MAX_SAMPLES {
            break;
        }
        data.extend_from_slice(f);
    }
    Ok(Pcm { rate: d.rate, channels: d.channels, data })
}

/// Durata contando i fotogrammi, senza decodificarli.
pub fn meta(b: &[u8]) -> Result<Meta> {
    let mut d = Mp3Decoder::new(b)?;
    let mut frames = 0;
    while d.left > 0 {
        let Some((h, ..)) = d.frame() else { break };
        frames += d.trim(h.spf()).1 as u64;
    }
    Ok(Meta { rate: d.rate, channels: d.channels, bits: 16, frames })
}

/// Quanto il file dice di durare, in campioni, e dove comincia il suono.
pub(super) fn dichiara(b: &[u8]) -> (Option<u64>, u64) {
    (Mp3Decoder::new(b).ok().map(|d| d.left).filter(|&n| n < u64::MAX), id3v2_end(b) as u64)
}

// ---------------------------------------------------------------- tag ID3

/// Generi ID3v1 (con le estensioni di Winamp).
const GENRES: &str = "Blues|Classic Rock|Country|Dance|Disco|Funk|Grunge|Hip-Hop|Jazz|Metal|New Age|Oldies|Other|Pop|R&B|\
Rap|Reggae|Rock|Techno|Industrial|Alternative|Ska|Death Metal|Pranks|Soundtrack|Euro-Techno|Ambient|Trip-Hop|Vocal|\
Jazz+Funk|Fusion|Trance|Classical|Instrumental|Acid|House|Game|Sound Clip|Gospel|Noise|Alternative Rock|Bass|Soul|Punk|\
Space|Meditative|Instrumental Pop|Instrumental Rock|Ethnic|Gothic|Darkwave|Techno-Industrial|Electronic|Pop-Folk|\
Eurodance|Dream|Southern Rock|Comedy|Cult|Gangsta|Top 40|Christian Rap|Pop/Funk|Jungle|Native American|Cabaret|New Wave|\
Psychedelic|Rave|Showtunes|Trailer|Lo-Fi|Tribal|Acid Punk|Acid Jazz|Polka|Retro|Musical|Rock & Roll|Hard Rock|Folk|\
Folk-Rock|National Folk|Swing|Fast Fusion|Bebop|Latin|Revival|Celtic|Bluegrass|Avantgarde|Gothic Rock|Progressive Rock|\
Psychedelic Rock|Symphonic Rock|Slow Rock|Big Band|Chorus|Easy Listening|Acoustic|Humour|Speech|Chanson|Opera|\
Chamber Music|Sonata|Symphony|Booty Bass|Primus|Porn Groove|Satire|Slow Jam|Club|Tango|Samba|Folklore|Ballad|\
Power Ballad|Rhythmic Soul|Freestyle|Duet|Punk Rock|Drum Solo|A Cappella|Euro-House|Dance Hall|Goa|Drum & Bass|\
Club-House|Hardcore|Terror|Indie|BritPop|Afro-Punk|Polsk Punk|Beat|Christian Gangsta Rap|Heavy Metal|Black Metal|\
Crossover|Contemporary Christian|Christian Rock|Merengue|Salsa|Thrash Metal|Anime|JPop|Synthpop";

/// Fine dei tag ID3v2 in testa (anche più d'uno di seguito).
fn id3v2_end(b: &[u8]) -> usize {
    let mut p = 0;
    while let Some(h) = b.get(p..p + 10).filter(|h| h.starts_with(b"ID3") && h[6..].iter().all(|&x| x < 0x80)) {
        p += 10 + syncsafe(&h[6..]) + if h[5] & 0x10 != 0 { 10 } else { 0 };
    }
    p.min(b.len())
}

fn syncsafe(b: &[u8]) -> usize {
    b[..4].iter().fold(0, |a, &x| a << 7 | (x & 0x7F) as usize)
}

/// Toglie la "unsynchronisation" (FF 00 → FF).
fn unsync(d: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(d.len());
    for (i, &x) in d.iter().enumerate() {
        if !(x == 0 && i > 0 && d[i - 1] == 0xFF) {
            o.push(x);
        }
    }
    o
}

/// Testo ID3 nella codifica `enc` fino al terminatore: (testo, byte consumati).
fn text(enc: u8, d: &[u8]) -> (String, usize) {
    if enc == 1 || enc == 2 {
        let (mut be, mut i) = (enc == 2, 0);
        if d.len() >= 2 && (d[0] == 0xFE || d[0] == 0xFF) && d[0] ^ d[1] == 1 {
            (be, i) = (d[0] == 0xFE, 2);
        }
        let mut u = Vec::new();
        while i + 1 < d.len() {
            let c = if be { u16::from_be_bytes([d[i], d[i + 1]]) } else { u16::from_le_bytes([d[i], d[i + 1]]) };
            i += 2;
            if c == 0 {
                break;
            }
            u.push(c);
        }
        return (char::decode_utf16(u).map(|c| c.unwrap_or('\u{FFFD}')).collect(), i);
    }
    let n = d.iter().position(|&c| c == 0).unwrap_or(d.len());
    let s = if enc == 3 {
        String::from_utf8_lossy(&d[..n]).into_owned()
    } else {
        d[..n].iter().map(|&c| c as char).collect()
    };
    (s, (n + 1).min(d.len()))
}

/// Cifre iniziali come numero (0 se non ce ne sono).
pub(crate) fn num(s: &str) -> u32 {
    s.trim()
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0u32, |a, c| a.saturating_mul(10).saturating_add((c - b'0') as u32))
}

/// Genere: "(17)", "17", "(17)Rock" o testo libero.
fn genre(s: &str) -> String {
    let s = s.trim();
    let (n, rest) = match s.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((n, rest)) => (n, rest),
        None => (s, ""),
    };
    if !rest.is_empty() {
        return rest.into();
    }
    match (n.bytes().all(|c| c.is_ascii_digit()) && !n.is_empty(), n) {
        (true, _) => GENRES.split('|').nth(num(n) as usize).unwrap_or("").into(),
        (_, "RX") => "Remix".into(),
        (_, "CR") => "Cover".into(),
        _ => s.into(),
    }
}

/// Tag ID3v2 (dal primo in testa) e ID3v1 (in coda) per i campi mancanti.
pub fn tags(b: &[u8]) -> Tags {
    let mut t = Tags::default();
    let mut cover_type = None;
    let mut p = 0;
    while p < id3v2_end(b) {
        let h = &b[p..p + 10];
        let end = (p + 10 + syncsafe(&h[6..])).min(b.len());
        id3v2(h[3], h[5], &b[p + 10..end], &mut t, &mut cover_type);
        p = end + if h[5] & 0x10 != 0 { 10 } else { 0 };
    }
    if let Some(v1) = b.len().checked_sub(128).map(|i| &b[i..]).filter(|v| v.starts_with(b"TAG")) {
        let s = |r: core::ops::Range<usize>| text(0, &v1[r]).0.trim_end().into();
        let fill = |x: &mut String, v: String| {
            if x.is_empty() {
                *x = v;
            }
        };
        fill(&mut t.title, s(3..33));
        fill(&mut t.artist, s(33..63));
        fill(&mut t.album, s(63..93));
        if t.year == 0 {
            t.year = num(&s(93..97));
        }
        if t.track == 0 && v1[125] == 0 {
            t.track = v1[126] as u32;
        }
        fill(&mut t.genre, GENRES.split('|').nth(v1[127] as usize).unwrap_or("").into());
    }
    t
}

fn id3v2(ver: u8, flags: u8, body: &[u8], t: &mut Tags, cover_type: &mut Option<u8>) {
    let body = if flags & 0x80 != 0 && ver < 4 { unsync(body) } else { body.to_vec() };
    let mut p = match (flags & 0x40 != 0, ver) {
        (true, 3) => 4 + body.get(..4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize),
        (true, 4) if body.len() >= 4 => syncsafe(&body),
        _ => 0,
    };
    let hl = if ver == 2 { 6 } else { 10 };
    while p + hl <= body.len() && body[p] != 0 {
        let h = &body[p..p + hl];
        let (id, size, ff) = match ver {
            2 => (&h[..3], u32::from_be_bytes([0, h[3], h[4], h[5]]) as usize, 0),
            3 => (&h[..4], u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize, u16::from_be_bytes([h[8], h[9]])),
            _ => (&h[..4], syncsafe(&h[4..]), u16::from_be_bytes([h[8], h[9]])),
        };
        let Some(raw) = body.get(p + hl..p + hl + size) else { break };
        p += hl + size;
        // flag del frame: gruppo, cifratura, lunghezza, unsync, compressione
        let (grp, enc, dli, uns, zip) = match ver {
            3 => (ff & 0x20 != 0, ff & 0x40 != 0, ff & 0x80 != 0, false, ff & 0x80 != 0),
            4 => (ff & 0x40 != 0, ff & 0x04 != 0, ff & 0x01 != 0, ff & 0x02 != 0 || flags & 0x80 != 0, ff & 0x08 != 0),
            _ => (false, false, false, false, false),
        };
        if enc {
            continue;
        }
        let mut d = if uns { unsync(raw) } else { raw.to_vec() };
        let skip = (grp as usize + 4 * dli as usize).min(d.len());
        d.drain(..skip);
        if zip {
            match crate::image::zlib::decompress(&d, 16 << 20) {
                Ok(x) => d = x,
                Err(_) => continue,
            }
        }
        let Some((&e, rest)) = d.split_first() else { continue };
        let txt = || text(e, rest).0;
        match id {
            b"TIT2" | b"TT2" => t.title = txt(),
            b"TPE1" | b"TP1" => t.artist = txt(),
            b"TALB" | b"TAL" => t.album = txt(),
            b"TYER" | b"TYE" | b"TDRC" => t.year = num(&txt()),
            b"TRCK" | b"TRK" => t.track = num(&txt()),
            b"TPOS" | b"TPA" => t.disc = num(&txt()),
            b"TCON" | b"TCO" => t.genre = genre(&txt()),
            b"APIC" | b"PIC" => {
                // codifica, MIME (o formato di 3 lettere), tipo, descrizione, immagine
                let m = if ver == 2 { 3.min(rest.len()) } else { text(0, rest).1 };
                let Some(&kind) = rest.get(m) else { continue };
                let img = &rest[m + 1..][text(e, &rest[m + 1..]).1..];
                // si preferisce la copertina anteriore (tipo 3)
                if !img.is_empty() && (cover_type.is_none() || kind == 3 && *cover_type != Some(3)) {
                    (t.cover, *cover_type) = (Some(img.to_vec()), Some(kind));
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- tabelle

/// Quadruple, tabella A: (codice, lunghezza) per il simbolo vwxy.
const QUAD: [(u8, u8); 16] = [
    (1, 1),
    (5, 4),
    (4, 4),
    (5, 5),
    (6, 4),
    (5, 6),
    (4, 5),
    (4, 6),
    (7, 4),
    (3, 5),
    (6, 5),
    (0, 6),
    (7, 5),
    (2, 6),
    (3, 6),
    (1, 6),
];
/// Coppie: voci delle tabelle 1, 2, 3, 5..13, 15, 16 e 24; lunghezze e simboli (x << 4 | y)
/// nell'ordine dei codici, che si assegnano crescenti.
const HSIZE: [usize; 15] = [4, 9, 9, 16, 16, 36, 36, 36, 64, 64, 64, 256, 256, 256, 256];
const HLEN: [u8; 1378] = [
    3, 3, 2, 1, 6, 6, 5, 5, 5, 3, 3, 3, 1, 6, 6, 5, 5, 5, 3, 2, 2, 2, 8, 8, 7, 6, 7, 7, 7, 7, 6, 6, 6, 6, 3, 3, 3, 1,
    7, 7, 6, 6, 6, 5, 5, 5, 5, 4, 4, 4, 3, 2, 3, 3, 10, 10, 10, 10, 9, 9, 9, 9, 8, 8, 9, 9, 8, 9, 9, 8, 8, 7, 7, 7, 8,
    8, 8, 8, 7, 7, 7, 7, 6, 5, 6, 6, 4, 3, 3, 1, 11, 11, 10, 9, 10, 10, 9, 9, 9, 8, 8, 9, 9, 9, 9, 8, 8, 8, 7, 8, 8, 8,
    8, 8, 8, 8, 8, 6, 6, 6, 4, 4, 2, 3, 3, 2, 9, 9, 8, 8, 9, 9, 8, 8, 8, 8, 7, 7, 7, 8, 8, 7, 7, 7, 7, 6, 6, 6, 6, 5,
    5, 6, 6, 5, 5, 4, 4, 4, 3, 3, 3, 3, 11, 11, 11, 11, 11, 11, 10, 10, 10, 10, 10, 10, 10, 11, 11, 10, 9, 9, 10, 10,
    9, 9, 10, 10, 9, 10, 10, 8, 8, 9, 9, 10, 10, 9, 9, 10, 10, 8, 8, 8, 9, 9, 9, 9, 9, 9, 8, 8, 8, 8, 8, 8, 7, 7, 7, 7,
    6, 6, 6, 6, 4, 3, 3, 1, 10, 10, 10, 10, 10, 10, 10, 11, 11, 10, 10, 9, 9, 9, 10, 10, 10, 10, 8, 8, 9, 9, 7, 8, 8,
    8, 8, 8, 9, 9, 9, 9, 8, 7, 8, 8, 7, 7, 8, 8, 8, 9, 9, 8, 8, 8, 8, 8, 8, 7, 7, 6, 6, 7, 7, 6, 5, 4, 5, 5, 3, 3, 3,
    2, 10, 10, 9, 9, 9, 9, 9, 9, 9, 8, 8, 9, 9, 8, 8, 8, 8, 8, 8, 9, 9, 8, 8, 8, 8, 8, 9, 9, 7, 7, 7, 8, 8, 8, 8, 8, 8,
    7, 7, 7, 7, 8, 8, 7, 7, 7, 6, 6, 6, 6, 7, 7, 6, 5, 5, 5, 4, 4, 5, 5, 4, 3, 3, 3, 19, 19, 18, 17, 16, 16, 16, 16,
    16, 16, 16, 16, 16, 16, 17, 17, 15, 15, 16, 16, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 16, 16, 15, 16, 16, 14, 14,
    15, 15, 15, 15, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 15, 15, 14, 13, 14, 14, 13, 13, 14, 14, 13, 14, 14, 13,
    14, 14, 13, 14, 14, 13, 13, 14, 14, 12, 12, 12, 13, 13, 13, 13, 13, 13, 12, 13, 13, 12, 12, 13, 13, 13, 13, 13, 13,
    13, 13, 13, 13, 13, 13, 12, 12, 13, 13, 12, 12, 12, 12, 13, 13, 13, 13, 12, 13, 13, 12, 11, 12, 12, 12, 12, 12, 12,
    12, 12, 11, 11, 11, 11, 12, 12, 11, 11, 12, 12, 11, 12, 12, 12, 12, 11, 11, 12, 12, 11, 12, 12, 11, 12, 12, 11, 12,
    12, 10, 10, 10, 11, 11, 11, 11, 11, 11, 11, 11, 10, 10, 10, 10, 11, 11, 10, 11, 11, 10, 11, 11, 11, 11, 10, 10, 11,
    11, 10, 10, 11, 11, 11, 11, 11, 11, 9, 9, 10, 10, 10, 10, 10, 11, 11, 9, 9, 9, 10, 10, 9, 9, 10, 10, 10, 10, 10,
    10, 10, 10, 10, 10, 8, 9, 9, 9, 9, 9, 9, 10, 10, 9, 9, 9, 8, 8, 9, 9, 9, 9, 9, 9, 8, 7, 8, 8, 8, 8, 7, 7, 7, 7, 7,
    6, 6, 6, 6, 4, 4, 3, 1, 13, 13, 13, 13, 12, 13, 13, 13, 13, 13, 13, 12, 13, 13, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 13, 13, 11, 11, 12, 12, 12, 12, 11, 11, 11, 11, 11, 11, 12,
    12, 11, 11, 11, 11, 11, 11, 11, 11, 12, 12, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
    11, 11, 11, 11, 11, 11, 11, 12, 12, 11, 11, 11, 11, 11, 11, 10, 11, 11, 11, 11, 11, 11, 10, 10, 11, 11, 10, 10, 10,
    10, 11, 11, 10, 10, 10, 10, 10, 10, 10, 11, 11, 10, 10, 10, 10, 10, 11, 11, 9, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    10, 10, 10, 9, 10, 10, 10, 10, 9, 10, 10, 9, 10, 10, 10, 10, 10, 10, 10, 10, 9, 9, 9, 9, 9, 9, 9, 10, 10, 9, 9, 9,
    9, 9, 9, 10, 10, 9, 9, 9, 9, 9, 9, 8, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 8, 8, 8, 8, 9, 9, 9, 9, 9, 9, 9, 9, 8, 8, 8, 8,
    8, 8, 9, 9, 8, 8, 8, 8, 8, 8, 8, 9, 9, 8, 7, 8, 8, 7, 7, 7, 7, 8, 8, 7, 7, 7, 7, 7, 6, 7, 7, 6, 6, 7, 7, 6, 6, 6,
    5, 5, 5, 5, 5, 3, 4, 4, 3, 11, 11, 11, 11, 11, 11, 11, 11, 10, 11, 11, 11, 11, 10, 10, 10, 10, 10, 8, 10, 10, 9, 9,
    9, 9, 10, 16, 17, 17, 15, 15, 16, 16, 14, 15, 15, 14, 14, 15, 15, 14, 14, 15, 15, 15, 15, 14, 15, 15, 14, 13, 8, 9,
    9, 8, 8, 13, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 13, 13, 14, 14, 14, 14, 13, 14, 14, 13, 13, 13, 14, 14, 14,
    14, 13, 13, 14, 14, 13, 14, 14, 12, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 12, 13, 13, 13, 13, 13,
    13, 12, 13, 13, 12, 12, 13, 13, 11, 12, 12, 12, 12, 12, 12, 12, 13, 13, 11, 12, 12, 12, 12, 11, 12, 12, 12, 12, 12,
    12, 12, 12, 11, 12, 12, 11, 11, 11, 11, 12, 12, 12, 12, 12, 12, 12, 12, 11, 12, 12, 11, 12, 12, 11, 12, 12, 11, 12,
    12, 11, 10, 10, 11, 11, 11, 11, 11, 11, 10, 10, 11, 11, 10, 10, 11, 11, 11, 11, 11, 11, 11, 11, 10, 11, 11, 10, 10,
    10, 11, 11, 10, 10, 11, 11, 10, 10, 11, 11, 10, 9, 9, 10, 10, 10, 10, 10, 10, 9, 9, 9, 10, 10, 9, 10, 10, 9, 9, 8,
    9, 9, 9, 9, 9, 9, 9, 9, 8, 8, 9, 9, 8, 8, 7, 7, 8, 8, 7, 6, 6, 6, 6, 4, 4, 3, 1, 8, 8, 8, 8, 8, 8, 8, 8, 7, 8, 8,
    7, 7, 8, 8, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 9, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
    11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 4, 11, 11, 11, 11, 12, 12, 11, 10, 11, 11, 10, 10, 10, 10,
    11, 11, 10, 10, 10, 10, 11, 11, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 11, 11, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    10, 10, 10, 10, 11, 11, 10, 11, 11, 10, 9, 10, 10, 10, 10, 11, 11, 10, 9, 9, 10, 10, 9, 10, 10, 10, 10, 9, 9, 10,
    10, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 10,
    10, 9, 9, 9, 10, 10, 8, 9, 9, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 9, 9, 8, 8, 8, 8, 8, 8, 9, 9, 7, 8, 8, 7, 7,
    7, 7, 7, 8, 8, 7, 7, 6, 6, 7, 7, 6, 5, 5, 6, 6, 4, 4, 4, 4,
];
const HSYM: [u8; 1378] = [
    0x11, 0x01, 0x10, 0x00, 0x22, 0x02, 0x12, 0x21, 0x20, 0x11, 0x01, 0x10, 0x00, 0x22, 0x02, 0x12, 0x21, 0x20, 0x10,
    0x11, 0x01, 0x00, 0x33, 0x23, 0x32, 0x31, 0x13, 0x03, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10, 0x00,
    0x33, 0x03, 0x23, 0x32, 0x30, 0x13, 0x31, 0x22, 0x02, 0x12, 0x21, 0x20, 0x01, 0x11, 0x10, 0x00, 0x55, 0x45, 0x54,
    0x53, 0x35, 0x44, 0x25, 0x52, 0x15, 0x51, 0x05, 0x34, 0x50, 0x43, 0x33, 0x24, 0x42, 0x14, 0x41, 0x40, 0x04, 0x23,
    0x32, 0x03, 0x13, 0x31, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10, 0x00, 0x55, 0x54, 0x45, 0x53, 0x35,
    0x44, 0x25, 0x52, 0x05, 0x15, 0x51, 0x34, 0x43, 0x50, 0x33, 0x24, 0x42, 0x14, 0x41, 0x04, 0x40, 0x23, 0x32, 0x13,
    0x31, 0x03, 0x30, 0x22, 0x02, 0x20, 0x12, 0x21, 0x11, 0x01, 0x10, 0x00, 0x55, 0x45, 0x35, 0x53, 0x54, 0x05, 0x44,
    0x25, 0x52, 0x15, 0x51, 0x34, 0x43, 0x50, 0x04, 0x24, 0x42, 0x33, 0x40, 0x14, 0x41, 0x23, 0x32, 0x13, 0x31, 0x03,
    0x30, 0x22, 0x02, 0x12, 0x21, 0x20, 0x11, 0x01, 0x10, 0x00, 0x77, 0x67, 0x76, 0x57, 0x75, 0x66, 0x47, 0x74, 0x56,
    0x65, 0x37, 0x73, 0x46, 0x55, 0x54, 0x63, 0x27, 0x72, 0x64, 0x07, 0x70, 0x62, 0x45, 0x35, 0x06, 0x53, 0x44, 0x17,
    0x71, 0x36, 0x26, 0x25, 0x52, 0x15, 0x51, 0x34, 0x43, 0x16, 0x61, 0x60, 0x05, 0x50, 0x24, 0x42, 0x33, 0x04, 0x14,
    0x41, 0x40, 0x23, 0x32, 0x03, 0x13, 0x31, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10, 0x00, 0x77, 0x67,
    0x76, 0x75, 0x66, 0x47, 0x74, 0x57, 0x55, 0x56, 0x65, 0x37, 0x73, 0x46, 0x45, 0x54, 0x35, 0x53, 0x27, 0x72, 0x64,
    0x07, 0x71, 0x17, 0x70, 0x36, 0x63, 0x60, 0x44, 0x25, 0x52, 0x05, 0x15, 0x62, 0x26, 0x06, 0x16, 0x61, 0x51, 0x34,
    0x50, 0x43, 0x33, 0x24, 0x42, 0x14, 0x41, 0x04, 0x40, 0x23, 0x32, 0x13, 0x31, 0x03, 0x30, 0x22, 0x21, 0x12, 0x02,
    0x20, 0x11, 0x01, 0x10, 0x00, 0x77, 0x67, 0x76, 0x57, 0x75, 0x66, 0x47, 0x74, 0x65, 0x56, 0x37, 0x73, 0x55, 0x27,
    0x72, 0x46, 0x64, 0x17, 0x71, 0x07, 0x70, 0x36, 0x63, 0x45, 0x54, 0x44, 0x06, 0x05, 0x26, 0x62, 0x61, 0x16, 0x60,
    0x35, 0x53, 0x25, 0x52, 0x15, 0x51, 0x34, 0x43, 0x50, 0x04, 0x24, 0x42, 0x14, 0x33, 0x41, 0x23, 0x32, 0x40, 0x03,
    0x30, 0x13, 0x31, 0x22, 0x12, 0x21, 0x02, 0x20, 0x00, 0x11, 0x01, 0x10, 0xFE, 0xFC, 0xFD, 0xED, 0xFF, 0xEF, 0xDF,
    0xEE, 0xCF, 0xDE, 0xBF, 0xFB, 0xCE, 0xDC, 0xAF, 0xE9, 0xEC, 0xDD, 0xFA, 0xCD, 0xBE, 0xEB, 0x9F, 0xF9, 0xEA, 0xBD,
    0xDB, 0x8F, 0xF8, 0xCC, 0xAE, 0x9E, 0x8E, 0x7F, 0x7E, 0xF7, 0xDA, 0xAD, 0xBC, 0xCB, 0xF6, 0x6F, 0xE8, 0x5F, 0x9D,
    0xD9, 0xF5, 0xE7, 0xAC, 0xBB, 0x4F, 0xF4, 0xCA, 0xE6, 0xF3, 0x3F, 0x8D, 0xD8, 0x2F, 0xF2, 0x6E, 0x9C, 0x0F, 0xC9,
    0x5E, 0xAB, 0x7D, 0xD7, 0x4E, 0xC8, 0xD6, 0x3E, 0xB9, 0x9B, 0xAA, 0x1F, 0xF1, 0xF0, 0xBA, 0xE5, 0xE4, 0x8C, 0x6D,
    0xE3, 0xE2, 0x2E, 0x0E, 0x1E, 0xE1, 0xE0, 0x5D, 0xD5, 0x7C, 0xC7, 0x4D, 0x8B, 0xB8, 0xD4, 0x9A, 0xA9, 0x6C, 0xC6,
    0x3D, 0xD3, 0x7B, 0x2D, 0xD2, 0x1D, 0xB7, 0x5C, 0xC5, 0x99, 0x7A, 0xC3, 0xA7, 0x97, 0x4B, 0xD1, 0x0D, 0xD0, 0x8A,
    0xA8, 0x4C, 0xC4, 0x6B, 0xB6, 0x3C, 0x2C, 0xC2, 0x5B, 0xB5, 0x89, 0x1C, 0xC1, 0x98, 0x0C, 0xC0, 0xB4, 0x6A, 0xA6,
    0x79, 0x3B, 0xB3, 0x88, 0x5A, 0x2B, 0xA5, 0x69, 0xA4, 0x78, 0x87, 0x94, 0x77, 0x76, 0xB2, 0x1B, 0xB1, 0x0B, 0xB0,
    0x96, 0x4A, 0x3A, 0xA3, 0x59, 0x95, 0x2A, 0xA2, 0x1A, 0xA1, 0x0A, 0x68, 0xA0, 0x86, 0x49, 0x93, 0x39, 0x58, 0x85,
    0x67, 0x29, 0x92, 0x57, 0x75, 0x38, 0x83, 0x66, 0x47, 0x74, 0x56, 0x65, 0x73, 0x19, 0x91, 0x09, 0x90, 0x48, 0x84,
    0x72, 0x46, 0x64, 0x28, 0x82, 0x18, 0x37, 0x27, 0x17, 0x71, 0x55, 0x07, 0x70, 0x36, 0x63, 0x45, 0x54, 0x26, 0x62,
    0x35, 0x81, 0x08, 0x80, 0x16, 0x61, 0x06, 0x60, 0x53, 0x44, 0x25, 0x52, 0x05, 0x15, 0x51, 0x34, 0x43, 0x50, 0x24,
    0x42, 0x33, 0x14, 0x41, 0x04, 0x40, 0x23, 0x32, 0x13, 0x31, 0x03, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01,
    0x10, 0x00, 0xFF, 0xEF, 0xFE, 0xDF, 0xEE, 0xFD, 0xCF, 0xFC, 0xDE, 0xED, 0xBF, 0xFB, 0xCE, 0xEC, 0xDD, 0xAF, 0xFA,
    0xBE, 0xEB, 0xCD, 0xDC, 0x9F, 0xF9, 0xEA, 0xBD, 0xDB, 0x8F, 0xF8, 0xCC, 0x9E, 0xE9, 0x7F, 0xF7, 0xAD, 0xDA, 0xBC,
    0x6F, 0xAE, 0x0F, 0xCB, 0xF6, 0x8E, 0xE8, 0x5F, 0x9D, 0xF5, 0x7E, 0xE7, 0xAC, 0xCA, 0xBB, 0xD9, 0x8D, 0x4F, 0xF4,
    0x3F, 0xF3, 0xD8, 0xE6, 0x2F, 0xF2, 0x6E, 0xF0, 0x1F, 0xF1, 0x9C, 0xC9, 0x5E, 0xAB, 0xBA, 0xE5, 0x7D, 0xD7, 0x4E,
    0xE4, 0x8C, 0xC8, 0x3E, 0x6D, 0xD6, 0xE3, 0x9B, 0xB9, 0x2E, 0xAA, 0xE2, 0x1E, 0xE1, 0x0E, 0xE0, 0x5D, 0xD5, 0x7C,
    0xC7, 0x4D, 0x8B, 0xD4, 0xB8, 0x9A, 0xA9, 0x6C, 0xC6, 0x3D, 0xD3, 0xD2, 0x2D, 0x0D, 0x1D, 0x7B, 0xB7, 0xD1, 0x5C,
    0xD0, 0xC5, 0x8A, 0xA8, 0x4C, 0xC4, 0x6B, 0xB6, 0x99, 0x0C, 0x3C, 0xC3, 0x7A, 0xA7, 0xA6, 0xC0, 0x0B, 0xC2, 0x2C,
    0x5B, 0xB5, 0x1C, 0x89, 0x98, 0xC1, 0x4B, 0xB4, 0x6A, 0x3B, 0x79, 0xB3, 0x97, 0x88, 0x2B, 0x5A, 0xB2, 0xA5, 0x1B,
    0xB1, 0xB0, 0x69, 0x96, 0x4A, 0xA4, 0x78, 0x87, 0x3A, 0xA3, 0x59, 0x95, 0x2A, 0xA2, 0x1A, 0xA1, 0x0A, 0xA0, 0x68,
    0x86, 0x49, 0x94, 0x39, 0x93, 0x77, 0x09, 0x58, 0x85, 0x29, 0x67, 0x76, 0x92, 0x91, 0x19, 0x90, 0x48, 0x84, 0x57,
    0x75, 0x38, 0x83, 0x66, 0x47, 0x28, 0x82, 0x18, 0x81, 0x74, 0x08, 0x80, 0x56, 0x65, 0x37, 0x73, 0x46, 0x27, 0x72,
    0x64, 0x17, 0x55, 0x71, 0x07, 0x70, 0x36, 0x63, 0x45, 0x54, 0x26, 0x62, 0x16, 0x06, 0x60, 0x35, 0x61, 0x53, 0x44,
    0x25, 0x52, 0x15, 0x51, 0x05, 0x50, 0x34, 0x43, 0x24, 0x42, 0x33, 0x41, 0x14, 0x04, 0x23, 0x32, 0x40, 0x03, 0x13,
    0x31, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10, 0x00, 0xEF, 0xFE, 0xDF, 0xFD, 0xCF, 0xFC, 0xBF, 0xFB,
    0xAF, 0xFA, 0x9F, 0xF9, 0xF8, 0x8F, 0x7F, 0xF7, 0x6F, 0xF6, 0xFF, 0x5F, 0xF5, 0x4F, 0xF4, 0xF3, 0xF0, 0x3F, 0xCE,
    0xEC, 0xDD, 0xDE, 0xE9, 0xEA, 0xD9, 0xEE, 0xED, 0xEB, 0xBE, 0xCD, 0xDC, 0xDB, 0xAE, 0xCC, 0xAD, 0xDA, 0x7E, 0xAC,
    0xCA, 0xC9, 0x7D, 0x5E, 0xBD, 0xF2, 0x2F, 0x0F, 0x1F, 0xF1, 0x9E, 0xBC, 0xCB, 0x8E, 0xE8, 0x9D, 0xE7, 0xBB, 0x8D,
    0xD8, 0x6E, 0xE6, 0x9C, 0xAB, 0xBA, 0xE5, 0xD7, 0x4E, 0xE4, 0x8C, 0xC8, 0x3E, 0x6D, 0xD6, 0x9B, 0xB9, 0xAA, 0xE1,
    0xD4, 0xB8, 0xA9, 0x7B, 0xB7, 0xD0, 0xE3, 0x0E, 0xE0, 0x5D, 0xD5, 0x7C, 0xC7, 0x4D, 0x8B, 0x9A, 0x6C, 0xC6, 0x3D,
    0x5C, 0xC5, 0x0D, 0x8A, 0xA8, 0x99, 0x4C, 0xB6, 0x7A, 0x3C, 0x5B, 0x89, 0x1C, 0xC0, 0x98, 0x79, 0xE2, 0x2E, 0x1E,
    0xD3, 0x2D, 0xD2, 0xD1, 0x3B, 0x97, 0x88, 0x1D, 0xC4, 0x6B, 0xC3, 0xA7, 0x2C, 0xC2, 0xB5, 0xC1, 0x0C, 0x4B, 0xB4,
    0x6A, 0xA6, 0xB3, 0x5A, 0xA5, 0x2B, 0xB2, 0x1B, 0xB1, 0x0B, 0xB0, 0x69, 0x96, 0x4A, 0xA4, 0x78, 0x87, 0xA3, 0x3A,
    0x59, 0x2A, 0x95, 0x68, 0xA1, 0x86, 0x77, 0x94, 0x49, 0x57, 0x67, 0xA2, 0x1A, 0x0A, 0xA0, 0x39, 0x93, 0x58, 0x85,
    0x29, 0x92, 0x76, 0x09, 0x19, 0x91, 0x90, 0x48, 0x84, 0x75, 0x38, 0x83, 0x66, 0x28, 0x82, 0x47, 0x74, 0x18, 0x81,
    0x80, 0x08, 0x56, 0x37, 0x73, 0x65, 0x46, 0x27, 0x72, 0x64, 0x55, 0x07, 0x17, 0x71, 0x70, 0x36, 0x63, 0x45, 0x54,
    0x26, 0x62, 0x16, 0x61, 0x06, 0x60, 0x53, 0x35, 0x44, 0x25, 0x52, 0x51, 0x15, 0x05, 0x34, 0x43, 0x50, 0x24, 0x42,
    0x33, 0x14, 0x41, 0x04, 0x40, 0x23, 0x32, 0x13, 0x31, 0x03, 0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10,
    0x00, 0xEF, 0xFE, 0xDF, 0xFD, 0xCF, 0xFC, 0xBF, 0xFB, 0xFA, 0xAF, 0x9F, 0xF9, 0xF8, 0x8F, 0x7F, 0xF7, 0x6F, 0xF6,
    0x5F, 0xF5, 0x4F, 0xF4, 0x3F, 0xF3, 0x2F, 0xF2, 0xF1, 0x1F, 0xF0, 0x0F, 0xEE, 0xDE, 0xED, 0xCE, 0xEC, 0xDD, 0xBE,
    0xEB, 0xCD, 0xDC, 0xAE, 0xEA, 0xBD, 0xDB, 0xCC, 0x9E, 0xE9, 0xAD, 0xDA, 0xBC, 0xCB, 0x8E, 0xE8, 0x9D, 0xD9, 0x7E,
    0xE7, 0xAC, 0xFF, 0xCA, 0xBB, 0x8D, 0xD8, 0x0E, 0xE0, 0x0D, 0xE6, 0x6E, 0x9C, 0xC9, 0x5E, 0xBA, 0xE5, 0xAB, 0x7D,
    0xD7, 0xE4, 0x8C, 0xC8, 0x4E, 0x2E, 0x3E, 0x6D, 0xD6, 0xE3, 0x9B, 0xB9, 0xAA, 0xE2, 0x1E, 0xE1, 0x5D, 0xD5, 0x7C,
    0xC7, 0x4D, 0x8B, 0xB8, 0xD4, 0x9A, 0xA9, 0x6C, 0xC6, 0x3D, 0xD3, 0x2D, 0xD2, 0x1D, 0x7B, 0xB7, 0xD1, 0x5C, 0xC5,
    0x8A, 0xA8, 0x99, 0x4C, 0xC4, 0x6B, 0xB6, 0xD0, 0x0C, 0x3C, 0xC3, 0x7A, 0xA7, 0x2C, 0xC2, 0x5B, 0xB5, 0x1C, 0x89,
    0x98, 0xC1, 0x4B, 0xC0, 0x0B, 0x3B, 0xB0, 0x0A, 0x1A, 0xB4, 0x6A, 0xA6, 0x79, 0x97, 0xA0, 0x09, 0x90, 0xB3, 0x88,
    0x2B, 0x5A, 0xB2, 0xA5, 0x1B, 0xB1, 0x69, 0x96, 0xA4, 0x4A, 0x78, 0x87, 0x3A, 0xA3, 0x59, 0x95, 0x2A, 0xA2, 0xA1,
    0x68, 0x86, 0x77, 0x49, 0x94, 0x39, 0x93, 0x58, 0x85, 0x29, 0x67, 0x76, 0x92, 0x19, 0x91, 0x48, 0x84, 0x57, 0x75,
    0x38, 0x83, 0x66, 0x28, 0x82, 0x18, 0x47, 0x74, 0x81, 0x08, 0x80, 0x56, 0x65, 0x17, 0x07, 0x70, 0x73, 0x37, 0x27,
    0x72, 0x46, 0x64, 0x55, 0x71, 0x36, 0x63, 0x45, 0x54, 0x26, 0x62, 0x16, 0x61, 0x06, 0x60, 0x35, 0x53, 0x44, 0x25,
    0x52, 0x15, 0x05, 0x50, 0x51, 0x34, 0x43, 0x24, 0x42, 0x33, 0x14, 0x41, 0x04, 0x40, 0x23, 0x32, 0x13, 0x31, 0x03,
    0x30, 0x22, 0x12, 0x21, 0x02, 0x20, 0x11, 0x01, 0x10, 0x00,
];
/// Metà della finestra di sintesi D (ISO 11172-3), × 65536.
const ENWIN: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5, -5, -6, -7, -7, -8, -9, -10, -11, -13, -14, -16,
    -17, -19, -21, -24, -26, -29, -31, -35, -38, -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97, -104,
    -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183, -190, -196, -202, -208, 213, 218, 222, 225, 227,
    228, 228, 227, 224, 221, 215, 208, 200, 189, 177, 163, 146, 127, 106, 83, 57, 29, -2, -36, -72, -111, -153, -197,
    -244, -294, -347, -401, -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210, -1283, -1356,
    -1428, -1498, -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962, -2001, -2032, -2057, -2075, -2085, -2087,
    -2080, -2063, 2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402, 185, -45, -288,
    -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351, -3705, -4063, -4425, -4788, -5153, -5517,
    -5879, -6237, -6589, -6935, -7271, -7597, -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585, -9727, -9838,
    -9916, -9959, -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134, 6574, 5959, 5288,
    4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300, -4533, -5818, -7154, -8540, -9975, -11455, -12980, -14548,
    -16155, -17799, -19478, -21189, -22929, -24694, -26482, -28289, -30112, -31947, -33791, -35640, -37489, -39336,
    -41176, -43006, -44821, -46617, -48390, -50137, -51853, -53534, -55178, -56778, -58333, -59838, -61289, -62684,
    -64019, -65290, -66494, -67629, -68692, -69679, -70590, -71420, -72169, -72835, -73415, -73908, -74313, -74630,
    -74856, -74992, 75038,
];

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::audio::flac;

    /// Confronto con il riferimento di ffmpeg (FLAC a 12 bit significativi): rapporto
    /// segnale/rumore oltre `min_db` sulla parte comune; `same_len`: anche la stessa lunghezza.
    pub(crate) fn check(name: &str, got: &Pcm, reference: &[u8], min_db: f64, same_len: bool) {
        let want = flac::decode(reference).unwrap();
        assert_eq!((got.rate, got.channels), (want.rate, want.channels), "{name}");
        assert!(!same_len || got.data.len() == want.data.len(), "{name}");
        let (mut s, mut n) = (0f64, 0f64);
        for (&a, &b) in got.data.iter().zip(&want.data) {
            s += b as f64 * b as f64;
            n += (a as f64 - b as f64).powi(2);
        }
        let db = 10.0 * (s / n.max(1e-9)).log10();
        std::eprintln!("{name}: {db:.1} dB");
        assert!(db > min_db, "{name}: {db:.1} dB");
    }

    macro_rules! fx {
        ($n:literal) => {
            (
                $n,
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $n)) as &[u8],
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $n, ".flac")) as &[u8],
            )
        };
    }

    const FILES: [(&str, &[u8], &[u8]); 11] = [
        fx!("m3_cbr44.mp3"),
        fx!("m3_vbr48.mp3"),
        fx!("m3_noxing32.mp3"),
        fx!("m3_lsf22m.mp3"),
        fx!("m3_lsf24.mp3"),
        fx!("m3_25_8m.mp3"),
        fx!("m3_25_11.mp3"),
        fx!("m2_48.mp2"),
        fx!("m2_joint44.mp2"),
        fx!("m2_low32.mp2"),
        fx!("m2_lsf24.mp2"),
    ];

    #[test]
    fn ffmpeg_fixtures() {
        for (n, f, r) in FILES {
            check(n, &crate::audio::decode(f).unwrap(), r, 40.0, true);
            // a fotogrammi come in un colpo solo; la durata senza decodificare torna
            let mut d = Mp3Decoder::new(f).unwrap();
            let mut all = Vec::new();
            while let Some(x) = d.next_frame() {
                all.extend_from_slice(x);
            }
            let m = meta(f).unwrap();
            assert_eq!(all, decode(f).unwrap().data, "{n}");
            assert_eq!(m.frames as usize * m.channels as usize, all.len(), "{n}");
        }
    }

    #[test]
    fn id3_from_ffmpeg() {
        let t = tags(FILES[0].1);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Prova – Città", "Trio_Aurora", "Album"));
        assert_eq!((t.year, t.track, t.genre.as_str()), (2024, 3, "Jazz"));
        assert!(t.cover.as_deref().is_some_and(|c| c.starts_with(&[0xFF, 0xD8]) && c.len() == 685));
        let t = crate::audio::tags(FILES[1].1);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.cover), ("Città è", "Ünïcode", None));
    }

    /// ID3v2.2 con PIC, v2.3 con unsync e frame compresso, v2.4 con lunghezza dichiarata, ID3v1.1.
    #[test]
    fn id3_variants() {
        let frame = |id: &[u8], body: &[u8], ver: u8, flags: u16| {
            let mut o = id.to_vec();
            let n = body.len() as u32;
            match ver {
                2 => o.extend(&n.to_be_bytes()[1..]),
                3 => o.extend(n.to_be_bytes()),
                _ => o.extend([n >> 21, n >> 14, n >> 7, n].map(|x| x as u8 & 0x7F)),
            }
            if ver > 2 {
                o.extend(flags.to_be_bytes());
            }
            o.extend(body);
            o
        };
        let tag = |ver: u8, flags: u8, frames: Vec<u8>| {
            let n = frames.len() as u32;
            let mut o = vec![b'I', b'D', b'3', ver, 0, flags];
            o.extend([n >> 21, n >> 14, n >> 7, n].map(|x| x as u8 & 0x7F));
            o.extend(frames);
            o
        };
        let img = [0xFF, 0xD8, 0xFF, 0x00, 0x12];
        let mut f = frame(b"TT2", b"\x00Titolo", 2, 0);
        f.extend(frame(b"TCO", b"\x00(17)", 2, 0));
        f.extend(frame(b"PIC", &[&b"\x00JPG\x03desc\x00"[..], &img].concat(), 2, 0));
        let t = tags(&tag(2, 0, f));
        assert_eq!((t.title.as_str(), t.genre.as_str(), t.cover.as_deref()), ("Titolo", "Rock", Some(&img[..])));

        // v2.3: tutto il tag in unsync (FF 00 nei dati), album compresso con zlib
        let z = crate::image::zlib::compress(b"\x00Disco", 6, false);
        let mut f = frame(b"TALB", &[&6u32.to_be_bytes()[..], &z].concat(), 3, 0x0080);
        f.extend(frame(b"APIC", &[&b"\x00image/jpeg\x00\x03\x00"[..], &img].concat(), 3, 0));
        f.extend(frame(b"TRCK", b"\x0007/10", 3, 0));
        let mut u = Vec::new();
        for (i, &x) in f.iter().enumerate() {
            u.push(x);
            if x == 0xFF && f.get(i + 1).is_none_or(|&y| y == 0 || y >= 0xE0) {
                u.push(0);
            }
        }
        let t = tags(&tag(3, 0x80, u));
        assert_eq!((t.album.as_str(), t.track, t.cover.as_deref()), ("Disco", 7, Some(&img[..])));

        // v2.4: data length indicator, UTF-16BE; poi ID3v1.1 in coda per i campi mancanti
        let mut b = tag(4, 0, frame(b"TPE1", &[0, 0, 0, 3, 2, 0, b'A', 0, b'B'], 4, 0x0001));
        b.extend([0xFF, 0xFB, 0x90, 0x64]);
        let mut v1 = vec![0u8; 128];
        v1[..3].copy_from_slice(b"TAG");
        v1[3..8].copy_from_slice(b"Nome ");
        v1[93..97].copy_from_slice(b"1999");
        (v1[126], v1[127]) = (5, 8);
        b.extend(v1);
        let t = tags(&b);
        assert_eq!(
            (t.artist.as_str(), t.title.as_str(), t.year, t.track, t.genre.as_str()),
            ("AB", "Nome", 1999, 5, "Jazz")
        );
    }

    /// Bit MSB-first per costruire fotogrammi a mano.
    fn put(o: &mut Vec<u8>, n: &mut usize, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            if n.is_multiple_of(8) {
                o.push(0);
            }
            *o.last_mut().unwrap() |= ((v >> i & 1) as u8) << (7 - *n % 8);
            *n += 1;
        }
    }

    /// Layer I: tre fotogrammi danno esattamente ciò che dà un fotogramma Layer II con gli
    /// stessi campioni (sottobanda 2, 15 livelli) e lo stesso fattore di scala; e così anche
    /// con il CRC e in formato libero.
    #[test]
    fn layer1_matches_layer2() {
        let code = |t: u32| (t * 7 + 3) % 15;
        let layer1 = |crc: bool, free: bool| {
            let mut l1 = Vec::new();
            for f in 0..3 {
                let (mut o, mut n) = (vec![0xFF, 0xFF - crc as u8, if free { 0x04 } else { 0x14 }, 0xC0], 32);
                if crc {
                    put(&mut o, &mut n, 0xBEEF, 16);
                }
                for sb in 0..32 {
                    put(&mut o, &mut n, if sb == 2 { 3 } else { 0 }, 4);
                }
                put(&mut o, &mut n, 6, 6);
                (0..12).for_each(|t| put(&mut o, &mut n, code(12 * f + t), 4));
                o.resize(32, 0);
                l1.extend(o);
            }
            decode(&l1).unwrap()
        };
        let (mut o, mut n) = (vec![0xFF, 0xFD, 0x44, 0xC0], 32);
        for (sb, bits) in [4, 4, 4].into_iter().chain([4; 8]).chain([3; 12]).chain([2; 4]).enumerate() {
            put(&mut o, &mut n, if sb == 2 { 3 } else { 0 }, bits);
        }
        put(&mut o, &mut n, 2, 2);
        put(&mut o, &mut n, 6, 6);
        (0..36).for_each(|t| put(&mut o, &mut n, code(t), 4));
        o.resize(192, 0);
        let a = decode(&o).unwrap();
        assert_eq!((a.rate, a.channels, a.data.len()), (48000, 1, 1152));
        assert!(a.data.iter().map(|&x| x.unsigned_abs() as u32).max().unwrap() > 3000);
        for (crc, free) in [(false, false), (true, false), (false, true)] {
            assert_eq!(layer1(crc, free), a, "crc {crc} libero {free}");
        }
    }

    #[test]
    fn bad_input() {
        for (_, f, _) in FILES {
            let mut s = 1u32;
            for k in 0..40 {
                let mut x = f.to_vec();
                if k % 3 == 0 {
                    x.truncate(k * 37 % f.len());
                } else {
                    for _ in 0..8 {
                        s = s.wrapping_mul(1103515245).wrapping_add(12345);
                        let i = (s >> 8) as usize % x.len();
                        x[i] ^= (s >> 3) as u8;
                    }
                }
                let _ = decode(&x);
                let _ = meta(&x);
                let _ = tags(&x);
            }
        }
    }
}
