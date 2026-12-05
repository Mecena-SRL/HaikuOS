//! HKV: il formato video di esportazione di HaikuOS, semplice e tutto nostro.
//!
//! # Codifica
//! YUV 4:2:0, macroblocchi 16×16 (quattro blocchi luma 8×8 e uno per U e V),
//! dimensioni arrotondate a 16 ripetendo i bordi. DCT 8×8 intera (coseni a 12
//! bit, identica in codifica e decodifica), quantizzazione con le tabelle JPEG
//! scalate dalla qualità 1..=100 (formula IJG). Fotogrammi chiave tutti intra
//! (campioni − 128, DC predetto dall'ultimo blocco intra dello stesso piano);
//! inter frame con, per macroblocco, `skip` (vettore predetto, nessun residuo),
//! intra, oppure vettore di moto a mezzo pixel più residuo. Il vettore predetto
//! è la mediana di sinistra, sopra e sopra-destra (sopra-sinistra sul bordo
//! destro; intra o fuori quadro valgono zero). Predizione bilineare: mezzo pixel
//! in luma, quarto di pixel in croma; fuori quadro si ripete il bordo.
//! L'encoder prova prima lo skip; poi cerca il moto a diamante (passi 8, 4, 2, 1
//! pixel attorno ai candidati zero, predetto, sinistra, sopra, entro ±32) e
//! rifinisce al mezzo pixel; sceglie intra se costa meno del miglior residuo.
//! Residui con zona morta più larga; un blocco residuo fatto solo di uno o due
//! ±1 viene azzerato. Qualità costante, nessun controllo del bitrate, nessun
//! filtro antiblocchi, nessun B-frame.
//!
//! # Entropia
//! Codificatore aritmetico binario adattivo (range coder alla LZMA: probabilità
//! a 11 bit, adattamento 1/32), contesti azzerati a ogni fotogramma, quindi ogni
//! pacchetto si decodifica conoscendo solo il riferimento. Per blocco, con
//! `t = 2·piano(luma 0, croma 1) + inter`: bit "pieno" [t]; posizione dell'ultimo
//! coefficiente non nullo (zigzag JPEG) come albero di 6 bit [t]; per ogni
//! posizione prima dell'ultima un bit "non nullo" [piano][banda][quanti dei due
//! precedenti sono non nulli]; per ogni non nullo |v| in unario adattivo fino a 15
//! [piano][banda][gradino], oltre con Exp-Golomb(0) a bit fissi; segno a bit fisso.
//! Bande per posizione zigzag: 0, 1-2, 3-9, 10-20, 21-35, 36-63. Vettori: per
//! componente (x poi y) il residuo rispetto al predetto: bit "zero", segno, |v|−1
//! in unario adattivo fino a 10 e poi Exp-Golomb(0). Modi: `skip` [skip vicini a
//! sinistra e sopra, 0..2], poi `intra`.
//!
//! # Pacchetto
//! `flag` (bit 0 inter, bit 1 BT.709, bit 2 gamma piena), `qualità`, larghezza e
//! altezza (u16 LE), poi i dati aritmetici; macroblocchi in ordine di riga.
//!
//! # File `.hkv`
//! `"HKV1"`, larghezza e altezza u16 LE, fps come numeratore e denominatore u32 LE,
//! numero di pacchetti u32 LE, poi per ciascuno lunghezza u32 LE e byte.

use super::{yuv::Matrix, Colors, Frame};
use crate::{image, Error, Result};
use alloc::{vec, vec::Vec};

pub const DEFAULT_QUALITY: u8 = 80;

// ---------------------------------------------------------------- range coder

struct Enc {
    low: u64,
    range: u32,
    cache: u8,
    pending: u64,
    out: Vec<u8>,
}

impl Enc {
    fn new(out: Vec<u8>) -> Enc {
        Enc { low: 0, range: u32::MAX, cache: 0, pending: 1, out }
    }

    fn shift(&mut self) {
        if (self.low as u32) < 0xFF00_0000 || self.low >> 32 != 0 {
            let carry = (self.low >> 32) as u8;
            let mut t = self.cache;
            while self.pending > 0 {
                self.out.push(t.wrapping_add(carry));
                t = 0xFF;
                self.pending -= 1;
            }
            self.cache = (self.low >> 24) as u8;
        }
        self.pending += 1;
        self.low = (self.low & 0xFF_FFFF) << 8;
    }

    fn norm(&mut self) {
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
    }

    fn bit(&mut self, p: &mut u16, b: bool) {
        let bound = (self.range >> 11) * *p as u32;
        if b {
            self.low += bound as u64;
            self.range -= bound;
            *p -= *p >> 5;
        } else {
            self.range = bound;
            *p += (2048 - *p) >> 5;
        }
        self.norm();
    }

    fn raw(&mut self, b: bool) {
        self.range >>= 1;
        if b {
            self.low += self.range as u64;
        }
        self.norm();
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift();
        }
        self.out
    }
}

struct Dec<'a> {
    d: &'a [u8],
    code: u32,
    range: u32,
    /// Byte chiesti oltre la fine: un pacchetto tronco o ostile si ferma presto.
    over: usize,
}

impl<'a> Dec<'a> {
    fn new(d: &'a [u8]) -> Dec<'a> {
        let mut x = Dec { d, code: 0, range: u32::MAX, over: 0 };
        for _ in 0..5 {
            x.code = x.code << 8 | x.byte();
        }
        x
    }

    fn byte(&mut self) -> u32 {
        let Some((&b, r)) = self.d.split_first() else {
            self.over += 1;
            return 0;
        };
        self.d = r;
        b as u32
    }

    fn norm(&mut self) {
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | self.byte();
        }
    }

    fn bit(&mut self, p: &mut u16) -> bool {
        let bound = (self.range >> 11) * *p as u32;
        let b = self.code >= bound;
        if b {
            self.code -= bound;
            self.range -= bound;
            *p -= *p >> 5;
        } else {
            self.range = bound;
            *p += (2048 - *p) >> 5;
        }
        self.norm();
        b
    }

    fn raw(&mut self) -> bool {
        self.range >>= 1;
        let b = self.code >= self.range;
        if b {
            self.code -= self.range;
        }
        self.norm();
        b
    }
}

/// Codifica e decodifica condividono la stessa sintassi: un `Coder` è l'uno o l'altro.
trait Coder {
    /// Bit adattivo: in codifica scrive `b`, in decodifica lo restituisce.
    fn bit(&mut self, p: &mut u16, b: bool) -> bool;
    fn raw(&mut self, b: bool) -> bool;

    /// Exp-Golomb di ordine 0 a bit fissi; `None` se fuori misura (dati rotti).
    fn golomb(&mut self, v: u32) -> Option<u32> {
        let n = 31 - (v + 1).leading_zeros();
        let mut k = 0;
        while self.raw(k < n) {
            k += 1;
            if k > 20 {
                return None;
            }
        }
        let mut x = 1u32;
        for i in (0..k).rev() {
            x = x << 1 | self.raw((v + 1) >> i & 1 == 1) as u32;
        }
        Some(x - 1)
    }

    /// Unario adattivo su `p.len()` gradini, poi Exp-Golomb.
    fn unary(&mut self, p: &mut [u16], v: u32) -> Option<u32> {
        for (i, q) in p.iter_mut().enumerate() {
            if !self.bit(q, v > i as u32) {
                return Some(i as u32);
            }
        }
        Some(p.len() as u32 + self.golomb(v.saturating_sub(p.len() as u32))?)
    }
}

impl Coder for Enc {
    fn bit(&mut self, p: &mut u16, b: bool) -> bool {
        Enc::bit(self, p, b);
        b
    }
    fn raw(&mut self, b: bool) -> bool {
        Enc::raw(self, b);
        b
    }
}

impl Coder for Dec<'_> {
    fn bit(&mut self, p: &mut u16, _: bool) -> bool {
        Dec::bit(self, p)
    }
    fn raw(&mut self, _: bool) -> bool {
        Dec::raw(self)
    }
}

// ---------------------------------------------------------------- contesti e sintassi

const HALF: u16 = 1024;

struct Model {
    full: [u16; 4],
    last: [[u16; 64]; 4],
    nz: [[[u16; 3]; 6]; 2],
    mag: [[[u16; 14]; 6]; 2],
    skip: [u16; 3],
    intra: u16,
    mvz: [u16; 2],
    mvu: [[u16; 10]; 2],
}

impl Model {
    fn new() -> Model {
        Model {
            full: [HALF; 4],
            last: [[HALF; 64]; 4],
            nz: [[[HALF; 3]; 6]; 2],
            mag: [[[HALF; 14]; 6]; 2],
            skip: [HALF; 3],
            intra: HALF,
            mvz: [HALF; 2],
            mvu: [[HALF; 10]; 2],
        }
    }

    /// Un blocco in ordine zigzag (in codifica `z` è letto, in decodifica scritto).
    fn block(&mut self, c: &mut impl Coder, z: &mut [i32; 64], t: usize) -> Option<()> {
        let last = z.iter().rposition(|&v| v != 0);
        if !c.bit(&mut self.full[t], last.is_some()) {
            *z = [0; 64];
            return Some(());
        }
        let want = last.unwrap_or(0);
        let mut node = 1;
        for i in (0..6).rev() {
            node = node * 2 + c.bit(&mut self.last[t][node], want >> i & 1 == 1) as usize;
        }
        let last = node - 64;
        let pt = t >> 1;
        for k in 0..64 {
            if k > last {
                z[k] = 0;
                continue;
            }
            let band = BAND[k];
            let ctx = (k > 0 && z[k - 1] != 0) as usize + (k > 1 && z[k - 2] != 0) as usize;
            let v = z[k];
            if k < last && !c.bit(&mut self.nz[pt][band][ctx], v != 0) {
                z[k] = 0;
                continue;
            }
            let a = c.unary(&mut self.mag[pt][band], v.unsigned_abs().max(1) - 1)? + 1;
            if a > 4095 {
                return None;
            }
            z[k] = if c.raw(v < 0) { -(a as i32) } else { a as i32 };
        }
        Some(())
    }

    /// Residuo di una componente del vettore.
    fn mv(&mut self, c: &mut impl Coder, v: i32, k: usize) -> Option<i32> {
        if !c.bit(&mut self.mvz[k], v != 0) {
            return Some(0);
        }
        let neg = c.raw(v < 0);
        let a = c.unary(&mut self.mvu[k], v.unsigned_abs().max(1) - 1)? as i32 + 1;
        if a > 4096 {
            return None;
        }
        Some(if neg { -a } else { a })
    }
}

const BAND: [usize; 64] = {
    let mut b = [5; 64];
    let mut k = 0;
    while k < 36 {
        b[k] = match k {
            0 => 0,
            1..=2 => 1,
            3..=9 => 2,
            10..=20 => 3,
            _ => 4,
        };
        k += 1;
    }
    b
};

/// Posizione naturale (riga·8+colonna) dell'indice zigzag k.
const ZZ: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Tabelle di quantizzazione JPEG (Annex K.1), luma e croma, ordine naturale.
const QBASE: [[u16; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109,
        103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

fn qtables(q: u8) -> [[i32; 64]; 2] {
    let q = q.clamp(1, 100) as i32;
    let s = if q < 50 { 5000 / q } else { 200 - 2 * q };
    QBASE.map(|t| t.map(|b| ((b as i32 * s + 50) / 100).clamp(1, 255)))
}

// ---------------------------------------------------------------- DCT intera

/// Coseni DCT-II ortonormali × 4096: C[k][n].
const C: [[i32; 8]; 8] = [
    [1448, 1448, 1448, 1448, 1448, 1448, 1448, 1448],
    [2009, 1703, 1138, 400, -400, -1138, -1703, -2009],
    [1892, 784, -784, -1892, -1892, -784, 784, 1892],
    [1703, -400, -2009, -1138, 1138, 2009, 400, -1703],
    [1448, -1448, -1448, 1448, 1448, -1448, -1448, 1448],
    [1138, -2009, 400, 1703, -1703, -400, 2009, -1138],
    [784, -1892, 1892, -784, -784, 1892, -1892, 784],
    [400, -1138, 1703, -2009, 2009, -1703, 1138, -400],
];

fn fdct(x: &[i32; 64]) -> [i32; 64] {
    let mut t = [0i32; 64];
    for r in 0..8 {
        for k in 0..8 {
            let s: i32 = (0..8).map(|n| x[r * 8 + n] * C[k][n]).sum();
            t[r * 8 + k] = (s + 512) >> 10;
        }
    }
    let mut o = [0i32; 64];
    for c in 0..8 {
        for k in 0..8 {
            let s: i32 = (0..8).map(|r| t[r * 8 + c] * C[k][r]).sum();
            o[k * 8 + c] = (s + 8192) >> 14;
        }
    }
    o
}

/// DCT inversa; ingresso limitato a ±4095 (niente overflow con dati ostili).
fn idct(x: &[i32; 64]) -> [i32; 64] {
    if x[1..].iter().all(|&v| v == 0) {
        // solo DC: stesso risultato del calcolo completo, molto più in fretta
        let t = (x[0].clamp(-4095, 4095) * C[0][0] + 512) >> 10;
        return [(t * C[0][0] + 8192) >> 14; 64];
    }
    let mut t = [0i32; 64];
    for c in 0..8 {
        for n in 0..8 {
            let s: i32 = (0..8).map(|k| x[k * 8 + c].clamp(-4095, 4095) * C[k][n]).sum();
            t[n * 8 + c] = (s + 512) >> 10;
        }
    }
    let mut o = [0i32; 64];
    for r in 0..8 {
        for n in 0..8 {
            let s: i32 = (0..8).map(|k| t[r * 8 + k] * C[k][n]).sum();
            o[r * 8 + n] = (s + 8192) >> 14;
        }
    }
    o
}

// ---------------------------------------------------------------- piani

#[derive(Clone)]
struct Pl {
    w: usize,
    h: usize,
    d: Vec<u8>,
}

impl Pl {
    /// Piano `w`×`h` da un piano sorgente `sw`×`sh`, bordi ripetuti.
    fn padded(src: &[u8], sw: usize, sh: usize, w: usize, h: usize) -> Pl {
        let mut d = Vec::with_capacity(w * h);
        for y in 0..h {
            let r = &src[y.min(sh - 1) * sw..][..sw];
            d.extend((0..w).map(|x| r[x.min(sw - 1)]));
        }
        Pl { w, h, d }
    }

    /// Blocco n×n bilineare da (xq, yq) in quarti di pixel, bordi ripetuti.
    fn pred(&self, xq: i32, yq: i32, n: usize, out: &mut [u8]) {
        let (ix, iy) = (xq >> 2, yq >> 2);
        let (fx, fy) = ((xq & 3) as u32, (yq & 3) as u32);
        let inside = ix >= 0 && iy >= 0 && ix + (n as i32) < self.w as i32 && iy + (n as i32) < self.h as i32;
        let at = |x: i32, y: i32| -> u32 {
            if inside {
                self.d[y as usize * self.w + x as usize] as u32
            } else {
                self.d[y.clamp(0, self.h as i32 - 1) as usize * self.w + x.clamp(0, self.w as i32 - 1) as usize] as u32
            }
        };
        let w = [(4 - fx) * (4 - fy), fx * (4 - fy), (4 - fx) * fy, fx * fy];
        for r in 0..n {
            for c in 0..n {
                let (x, y) = (ix + c as i32, iy + r as i32);
                let v = w[0] * at(x, y) + w[1] * at(x + 1, y) + w[2] * at(x, y + 1) + w[3] * at(x + 1, y + 1);
                out[r * n + c] = ((v + 8) >> 4) as u8;
            }
        }
    }

    fn block(&self, x: usize, y: usize, n: usize, out: &mut [u8]) {
        for r in 0..n {
            out[r * n..r * n + n].copy_from_slice(&self.d[(y + r) * self.w + x..][..n]);
        }
    }
}

type Pic = [Pl; 3];

/// Stato condiviso fra encoder e decoder: un fotogramma si ricostruisce allo
/// stesso modo da entrambe le parti.
struct Frm {
    q: [[i32; 64]; 2],
    mbw: usize,
    /// Vettori (mezzi pixel) e skip dei macroblocchi già fatti.
    mvs: Vec<(i32, i32)>,
    skips: Vec<bool>,
    dc: [i32; 3],
    m: Model,
}

impl Frm {
    fn new(q: u8, mbw: usize, mbh: usize) -> Frm {
        Frm { q: qtables(q), mbw, mvs: vec![(0, 0); mbw * mbh], skips: vec![false; mbw * mbh], dc: [0; 3], m: Model::new() }
    }

    /// Mediana di sinistra, sopra e sopra-destra (o sopra-sinistra).
    fn pmv(&self, x: usize, y: usize) -> (i32, i32) {
        let g = |dx: isize, dy: isize| {
            let (a, b) = (x as isize + dx, y as isize + dy);
            if a < 0 || b < 0 || a >= self.mbw as isize { (0, 0) } else { self.mvs[b as usize * self.mbw + a as usize] }
        };
        let (l, a) = (g(-1, 0), g(0, -1));
        let c = if x + 1 < self.mbw { g(1, -1) } else { g(-1, -1) };
        let med = |p: i32, q: i32, r: i32| p.max(q).min(p.min(q).max(r));
        (med(l.0, a.0, c.0), med(l.1, a.1, c.1))
    }

    fn skip_ctx(&self, x: usize, y: usize) -> usize {
        (x > 0 && self.skips[y * self.mbw + x - 1]) as usize + (y > 0 && self.skips[(y - 1) * self.mbw + x]) as usize
    }

    /// Codifica o decodifica i sei blocchi di un macroblocco e li ricostruisce
    /// in `rec` sopra la predizione `pred` (None: intra).
    fn blocks(&mut self, c: &mut impl Coder, z: &mut [[i32; 64]; 6], rec: &mut Pic, x: usize, y: usize, pred: Option<&[[u8; 64]; 6]>) -> Option<()> {
        let inter = pred.is_some() as usize;
        for (b, zb) in z.iter_mut().enumerate() {
            let p = (b >= 4) as usize;
            let pl = if b < 4 { 0 } else { b - 3 };
            if inter == 0 {
                zb[0] -= self.dc[pl];
            }
            self.m.block(c, zb, p * 2 + inter)?;
            if inter == 0 {
                zb[0] += self.dc[pl];
                self.dc[pl] = zb[0];
            }
            let mut f = [0i32; 64];
            for k in 0..64 {
                f[ZZ[k]] = zb[k] * self.q[p][ZZ[k]];
            }
            let r = idct(&f);
            let (bx, by) = if b < 4 { (x * 16 + (b & 1) * 8, y * 16 + (b >> 1) * 8) } else { (x * 8, y * 8) };
            let dst = &mut rec[pl];
            for i in 0..64 {
                let base = pred.map_or(128, |p| p[b][i] as i32);
                dst.d[(by + i / 8) * dst.w + bx + i % 8] = (base + r[i]).clamp(0, 255) as u8;
            }
        }
        Some(())
    }
}

/// Predizione dei sei blocchi di un macroblocco con il vettore (mezzi pixel luma).
fn predict(r: &Pic, x: usize, y: usize, mv: (i32, i32)) -> [[u8; 64]; 6] {
    let mut l = [0u8; 256];
    r[0].pred((x * 16) as i32 * 4 + mv.0 * 2, (y * 16) as i32 * 4 + mv.1 * 2, 16, &mut l);
    let mut o = [[0u8; 64]; 6];
    for b in 0..4 {
        for i in 0..64 {
            o[b][i] = l[((b >> 1) * 8 + i / 8) * 16 + (b & 1) * 8 + i % 8];
        }
    }
    r[1].pred((x * 8) as i32 * 4 + mv.0, (y * 8) as i32 * 4 + mv.1, 8, &mut o[4]);
    r[2].pred((x * 8) as i32 * 4 + mv.0, (y * 8) as i32 * 4 + mv.1, 8, &mut o[5]);
    o
}

fn colors_flag(c: Colors) -> u8 {
    ((c.matrix == Matrix::Bt709) as u8 * 2) | (c.full as u8 * 4)
}

// ---------------------------------------------------------------- encoder

/// Encoder HKV a qualità costante; un fotogramma chiave ogni `keyint`.
pub struct HkvEncoder {
    pub quality: u8,
    pub keyint: u32,
    n: u32,
    dims: (u32, u32),
    rec: Option<Pic>,
}

impl HkvEncoder {
    pub fn new(quality: u8) -> HkvEncoder {
        HkvEncoder { quality: quality.clamp(1, 100), keyint: 60, n: 0, dims: (0, 0), rec: None }
    }

    /// Codifica un fotogramma in un pacchetto.
    pub fn encode(&mut self, f: &Frame) -> Result<Vec<u8>> {
        let (w, h) = (f.w as usize, f.h as usize);
        let (cw, ch) = f.chroma();
        image::check_dims(f.w, f.h)?;
        if w > 0xFFFF || h > 0xFFFF {
            return Err(Error::Unsupported);
        }
        if f.y.len() < w * h || f.u.len() < cw * ch || f.v.len() < cw * ch {
            return Err(Error::Corrupt);
        }
        let (mbw, mbh) = (w.div_ceil(16), h.div_ceil(16));
        let src = [
            Pl::padded(&f.y, w, h, mbw * 16, mbh * 16),
            Pl::padded(&f.u, cw, ch, mbw * 8, mbh * 8),
            Pl::padded(&f.v, cw, ch, mbw * 8, mbh * 8),
        ];
        let key = self.rec.is_none() || self.dims != (f.w, f.h) || self.n.is_multiple_of(self.keyint.max(1));
        self.n = if key { 1 } else { self.n + 1 };
        self.dims = (f.w, f.h);
        let mut out = vec![key as u8 ^ 1 | colors_flag(f.colors), self.quality];
        out.extend_from_slice(&(w as u16).to_le_bytes());
        out.extend_from_slice(&(h as u16).to_le_bytes());
        let mut e = Enc::new(out);
        let mut fr = Frm::new(self.quality, mbw, mbh);
        let refp = if key { None } else { self.rec.take() };
        let mut rec = src.clone();
        let lambda = fr.q[0][1] / 2 + 1;
        for y in 0..mbh {
            for x in 0..mbw {
                let mut cur = [[0u8; 64]; 6];
                for (b, c) in cur[..4].iter_mut().enumerate() {
                    src[0].block(x * 16 + (b & 1) * 8, y * 16 + (b >> 1) * 8, 8, c);
                }
                src[1].block(x * 8, y * 8, 8, &mut cur[4]);
                src[2].block(x * 8, y * 8, 8, &mut cur[5]);
                let i = y * mbw + x;
                let Some(r) = &refp else {
                    let mut z = quantize(&cur, None, &fr.q);
                    fr.blocks(&mut e, &mut z, &mut rec, x, y, None);
                    continue;
                };
                let pmv = fr.pmv(x, y);
                let sctx = fr.skip_ctx(x, y);
                // prima di tutto lo skip: vettore predetto e nessun residuo
                let pred = predict(r, x, y, pmv);
                let mut z = quantize(&cur, Some(&pred), &fr.q);
                fr.mvs[i] = pmv;
                if z.iter().all(|b| b.iter().all(|&v| v == 0)) {
                    fr.skips[i] = true;
                    e.bit(&mut fr.m.skip[sctx], true);
                    fr.blocks(&mut Skip, &mut z, &mut rec, x, y, Some(&pred));
                    continue;
                }
                e.bit(&mut fr.m.skip[sctx], false);
                let (mv, cost) = search(&src[0], &r[0], x, y, pmv, &fr, lambda);
                let act: i32 = cur[..4]
                    .iter()
                    .map(|b| {
                        let m = b.iter().map(|&v| v as i32).sum::<i32>() / 64;
                        b.iter().map(|&v| (v as i32 - m).abs()).sum::<i32>()
                    })
                    .sum();
                if act + 16 * lambda < cost {
                    e.bit(&mut fr.m.intra, true);
                    let mut z = quantize(&cur, None, &fr.q);
                    fr.blocks(&mut e, &mut z, &mut rec, x, y, None);
                    fr.mvs[i] = (0, 0);
                    continue;
                }
                fr.mvs[i] = mv;
                let pred = predict(r, x, y, mv);
                let mut z = quantize(&cur, Some(&pred), &fr.q);
                e.bit(&mut fr.m.intra, false);
                fr.m.mv(&mut e, mv.0 - pmv.0, 0);
                fr.m.mv(&mut e, mv.1 - pmv.1, 1);
                fr.blocks(&mut e, &mut z, &mut rec, x, y, Some(&pred));
            }
        }
        self.rec = Some(rec);
        Ok(e.finish())
    }
}

/// Coefficienti quantizzati (zigzag) dei sei blocchi, intra o residuo inter.
fn quantize(cur: &[[u8; 64]; 6], pred: Option<&[[u8; 64]; 6]>, q: &[[i32; 64]; 2]) -> [[i32; 64]; 6] {
    let mut z = [[0i32; 64]; 6];
    for b in 0..6 {
        let x: [i32; 64] = core::array::from_fn(|i| cur[b][i] as i32 - pred.map_or(128, |p| p[b][i] as i32));
        let f = fdct(&x);
        let qt = &q[(b >= 4) as usize];
        for k in 0..64 {
            let (v, s) = (f[ZZ[k]], qt[ZZ[k]]);
            // zona morta più larga per i residui: costano bit e rendono poco
            let a = (v.abs() + if pred.is_some() { s / 4 } else { s / 2 }) / s;
            z[b][k] = if v < 0 { -a } else { a };
        }
        // residuo fatto solo di uno o due ±1: costa più di quel che rende
        if pred.is_some() && z[b].iter().all(|v| v.abs() <= 1) && z[b].iter().filter(|&&v| v != 0).count() <= 2 {
            z[b] = [0; 64];
        }
    }
    z
}

fn sad(src: &Pl, x: usize, y: usize, p: &[u8; 256]) -> i32 {
    let mut s = 0;
    for r in 0..16 {
        let row = &src.d[(y * 16 + r) * src.w + x * 16..][..16];
        s += row.iter().zip(&p[r * 16..r * 16 + 16]).map(|(&a, &b)| (a as i32 - b as i32).abs()).sum::<i32>();
    }
    s
}

/// Ricerca del moto su luma: candidati, diamante intero, rifinitura a mezzo pixel.
/// Costo: SAD + λ·|residuo del vettore|.
fn search(src: &Pl, r: &Pl, x: usize, y: usize, pmv: (i32, i32), fr: &Frm, lambda: i32) -> ((i32, i32), i32) {
    let mut p = [0u8; 256];
    let mut cost = |mv: (i32, i32)| {
        r.pred((x * 16) as i32 * 4 + mv.0 * 2, (y * 16) as i32 * 4 + mv.1 * 2, 16, &mut p);
        sad(src, x, y, &p) + lambda * ((mv.0 - pmv.0).abs() + (mv.1 - pmv.1).abs()) / 2
    };
    let i = y * fr.mbw + x;
    let left = if x > 0 { fr.mvs[i - 1] } else { (0, 0) };
    let up = if y > 0 { fr.mvs[i - fr.mbw] } else { (0, 0) };
    let mut best = ((0, 0), i32::MAX);
    for c in [(0, 0), pmv, left, up] {
        let c = (c.0 & !1, c.1 & !1);
        let k = cost(c);
        if k < best.1 {
            best = (c, k);
        }
    }
    const LIMIT: i32 = 64; // ±32 pixel
    for step in [16, 8, 4, 2] {
        loop {
            let mut moved = false;
            let (b0, _) = best;
            for d in [(step, 0), (-step, 0), (0, step), (0, -step)] {
                let c = (b0.0 + d.0, b0.1 + d.1);
                if c.0.abs() > LIMIT || c.1.abs() > LIMIT {
                    continue;
                }
                let k = cost(c);
                if k < best.1 {
                    best = (c, k);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
    }
    let (b0, _) = best;
    for d in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
        let c = (b0.0 + d.0, b0.1 + d.1);
        let k = cost(c);
        if k < best.1 {
            best = (c, k);
        }
    }
    best
}

// ---------------------------------------------------------------- decoder

/// Decoder HKV: un pacchetto per chiamata.
#[derive(Default)]
pub struct HkvDecoder {
    rec: Option<Pic>,
    out: Frame,
}

impl HkvDecoder {
    pub fn new() -> HkvDecoder {
        HkvDecoder::default()
    }

    pub fn decode(&mut self, p: &[u8]) -> Result<&Frame> {
        let [flag, q, ..] = *p else { return Err(Error::Eof) };
        let w = image::u16le(p, 2)? as usize;
        let h = image::u16le(p, 4)? as usize;
        image::check_dims(w as u32, h as u32)?;
        let inter = flag & 1 == 1;
        let (mbw, mbh) = (w.div_ceil(16), h.div_ceil(16));
        let refp = if inter {
            let r = self.rec.take().ok_or(Error::Corrupt)?;
            if (r[0].w, r[0].h) != (mbw * 16, mbh * 16) {
                return Err(Error::Corrupt);
            }
            Some(r)
        } else {
            None
        };
        let blank = |w: usize, h: usize| Pl { w, h, d: vec![0; w * h] };
        let mut rec = [blank(mbw * 16, mbh * 16), blank(mbw * 8, mbh * 8), blank(mbw * 8, mbh * 8)];
        let mut d = Dec::new(&p[6..]);
        let mut fr = Frm::new(q, mbw, mbh);
        let mut z = [[0i32; 64]; 6];
        let bad = Error::Corrupt;
        for y in 0..mbh {
            if d.over > 8 {
                return Err(Error::Eof);
            }
            for x in 0..mbw {
                let i = y * mbw + x;
                let Some(r) = &refp else {
                    fr.blocks(&mut d, &mut z, &mut rec, x, y, None).ok_or(bad)?;
                    continue;
                };
                let pmv = fr.pmv(x, y);
                let skip = d.bit(&mut fr.m.skip[fr.skip_ctx(x, y)]);
                fr.skips[i] = skip;
                if !skip && d.bit(&mut fr.m.intra) {
                    fr.blocks(&mut d, &mut z, &mut rec, x, y, None).ok_or(bad)?;
                    continue;
                }
                let mut mv = pmv;
                if !skip {
                    // limitati: in un flusso rotto i vettori non devono crescere senza fine
                    mv.0 = (mv.0 + fr.m.mv(&mut d, 0, 0).ok_or(bad)?).clamp(-4096, 4096);
                    mv.1 = (mv.1 + fr.m.mv(&mut d, 0, 1).ok_or(bad)?).clamp(-4096, 4096);
                }
                fr.mvs[i] = mv;
                let pred = predict(r, x, y, mv);
                if skip {
                    fr.blocks(&mut Skip, &mut z, &mut rec, x, y, Some(&pred));
                } else {
                    fr.blocks(&mut d, &mut z, &mut rec, x, y, Some(&pred)).ok_or(bad)?;
                }
            }
        }
        let o = &mut self.out;
        (o.w, o.h, o.key, o.shown) = (w as u32, h as u32, !inter, true);
        o.colors = Colors { matrix: if flag & 2 != 0 { Matrix::Bt709 } else { Matrix::Bt601 }, full: flag & 4 != 0 };
        let (cw, ch) = o.chroma();
        for (dst, pl, pw, ph) in [(&mut o.y, &rec[0], w, h), (&mut o.u, &rec[1], cw, ch), (&mut o.v, &rec[2], cw, ch)] {
            dst.clear();
            for r in 0..ph {
                dst.extend_from_slice(&pl.d[r * pl.w..r * pl.w + pw]);
            }
        }
        self.rec = Some(rec);
        Ok(&self.out)
    }
}

/// Coder muto: ogni blocco risulta vuoto (macroblocchi `skip`).
struct Skip;

impl Coder for Skip {
    fn bit(&mut self, _: &mut u16, _: bool) -> bool {
        false
    }
    fn raw(&mut self, _: bool) -> bool {
        false
    }
}

// ---------------------------------------------------------------- file .hkv

/// Contenuto di un file `.hkv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hkv<'a> {
    pub w: u16,
    pub h: u16,
    /// Fotogrammi al secondo come frazione (numeratore, denominatore).
    pub fps: (u32, u32),
    pub packets: Vec<&'a [u8]>,
}

/// Scrive un file `.hkv` con i pacchetti dati.
pub fn mux(w: u16, h: u16, fps: (u32, u32), packets: &[Vec<u8>]) -> Vec<u8> {
    let mut o = b"HKV1".to_vec();
    o.extend_from_slice(&w.to_le_bytes());
    o.extend_from_slice(&h.to_le_bytes());
    o.extend_from_slice(&fps.0.to_le_bytes());
    o.extend_from_slice(&fps.1.to_le_bytes());
    o.extend_from_slice(&(packets.len() as u32).to_le_bytes());
    for p in packets {
        o.extend_from_slice(&(p.len() as u32).to_le_bytes());
        o.extend_from_slice(p);
    }
    o
}

/// Legge un file `.hkv`.
pub fn demux(b: &[u8]) -> Result<Hkv<'_>> {
    if b.get(..4) != Some(b"HKV1") {
        return Err(Error::Format);
    }
    let n = image::u32le(b, 16)? as usize;
    let mut packets = Vec::with_capacity(n.min(b.len() / 4));
    let mut i = 20;
    for _ in 0..n {
        let len = image::u32le(b, i)? as usize;
        let p = b.get(i + 4..).and_then(|r| r.get(..len)).ok_or(Error::Eof)?;
        packets.push(p);
        i += 4 + len;
    }
    Ok(Hkv { w: image::u16le(b, 4)?, h: image::u16le(b, 6)?, fps: (image::u32le(b, 8)?, image::u32le(b, 12)?), packets })
}
