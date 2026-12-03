//! VP8 (RFC 6386): decoder completo, keyframe e inter frame, con uscita identica
//! bit per bit a libvpx. Decoder booleano, modi intra 16×16/4×4/croma, vettori di
//! moto (near/nearest, NEWMV, SPLITMV a 2/4/16 parti), interpolazione a sei
//! prese o bilineare (versioni 1-3, anche full-pixel), filtro di anello normale
//! e semplice con delta per riferimento e modo, segmentazione (mappa persistente,
//! valori assoluti o delta), golden/altref con copie e sign bias, aggiornamento e
//! salvataggio delle probabilità, partizioni multiple dei coefficienti.
//!
//! Le predizioni intra leggono pixel non filtrati: il filtro passa a fotogramma
//! intero ricostruito. I riferimenti si estendono all'infinito ripetendo i bordi
//! (equivalente al bordo di libvpx con i suoi vettori limitati).
//! Non gestiti: scala orizzontale/verticale dell'intestazione (solo riportata),
//! spazio colore "riservato" (trattato come BT.601).

use super::{vp8tab::*, Frame};
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

// ---------------------------------------------------------------- decoder booleano

struct Bool<'a> {
    d: &'a [u8],
    val: u64,
    cnt: i32,
    rng: u32,
}

impl<'a> Bool<'a> {
    fn new(d: &'a [u8]) -> Self {
        let mut b = Bool { d, val: 0, cnt: -8, rng: 255 };
        b.fill();
        b
    }

    /// Carica byte nella finestra; finiti i dati entrano zeri (come libvpx).
    fn fill(&mut self) {
        let mut sh = 48 - self.cnt;
        while sh >= 0 {
            let Some((&x, r)) = self.d.split_first() else {
                self.cnt += 0x4000;
                return;
            };
            self.d = r;
            self.val |= (x as u64) << sh;
            self.cnt += 8;
            sh -= 8;
        }
    }

    #[inline]
    fn read(&mut self, p: u8) -> bool {
        let split = 1 + (((self.rng - 1) * p as u32) >> 8);
        if self.cnt < 0 {
            self.fill();
        }
        let big = (split as u64) << 56;
        let bit = self.val >= big;
        if bit {
            self.rng -= split;
            self.val -= big;
        } else {
            self.rng = split;
        }
        let sh = self.rng.leading_zeros() - 24;
        self.rng <<= sh;
        self.val <<= sh;
        self.cnt -= sh as i32;
        bit
    }

    fn bit(&mut self) -> bool {
        self.read(128)
    }

    fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit() as u32)
    }

    /// Valore con segno a `n` bit, presente solo se il flag che lo precede è 1.
    fn opt(&mut self, n: u32) -> i32 {
        if !self.bit() {
            return 0;
        }
        let v = self.lit(n) as i32;
        if self.bit() { -v } else { v }
    }

    /// Lettura da albero: indici positivi sono nodi, foglie come -valore.
    fn tree(&mut self, t: &[i8], p: &[u8]) -> u8 {
        let mut i = 0usize;
        loop {
            let n = t[i + self.read(p[i >> 1]) as usize];
            if n <= 0 {
                return (-n) as u8;
            }
            i = n as usize;
        }
    }
}

// ---------------------------------------------------------------- modi e alberi

const DC: u8 = 0;
const V: u8 = 1;
const H: u8 = 2;
const BPRED: u8 = 4;
const NEAREST: u8 = 5;
const NEAR: u8 = 6;
const ZERO: u8 = 7;
const NEW: u8 = 8;
const SPLIT: u8 = 9;

// modi 4×4: B_DC, B_TM, B_VE, B_HE, B_LD, B_RD, B_VR, B_VL, B_HD, B_HU
const KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, -0, -1, -2, -3];
const YMODE_TREE: [i8; 8] = [-0, 2, 4, 6, -1, -2, -3, -4];
const UV_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
const BMODE_TREE: [i8; 18] = [-0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -5, -6, -4, 14, -7, 16, -8, -9];
const MV_REF_TREE: [i8; 8] = [-7, 2, -5, 4, -6, 6, -8, -9];
const SUBMV_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
const SPLIT_TREE: [i8; 6] = [-3, 2, -2, 4, -0, -1];
const SMALL_MV_TREE: [i8; 14] = [2, 8, 4, 6, -0, -1, -2, -3, 10, 12, -4, -5, -6, -7];

const KF_YMODE_PROBS: [u8; 4] = [145, 156, 163, 128];
const KF_UV_PROBS: [u8; 3] = [142, 114, 183];
const YMODE_PROBS: [u8; 4] = [112, 86, 140, 37];
const UV_PROBS: [u8; 3] = [162, 101, 204];
const BMODE_PROBS: [u8; 9] = [120, 90, 79, 133, 87, 85, 80, 111, 151];
const SPLIT_PROBS: [u8; 3] = [110, 111, 150];
const SUBMV_PROBS: [[u8; 3]; 5] = [[147, 136, 18], [106, 145, 1], [179, 121, 1], [223, 1, 34], [208, 1, 1]];
const MODE_CONTEXTS: [[u8; 4]; 6] =
    [[7, 1, 1, 143], [14, 18, 14, 107], [135, 64, 57, 68], [60, 56, 128, 65], [159, 134, 128, 34], [234, 188, 128, 28]];
/// Parte di ciascun blocco 4×4 per le quattro partizioni di SPLITMV.
const PARTS: [[u8; 16]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1],
    [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 3, 3, 2, 2, 3, 3],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
];

const ZZ: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CAT3: [u8; 3] = [173, 148, 140];
const CAT4: [u8; 4] = [176, 155, 140, 135];
const CAT5: [u8; 5] = [180, 157, 141, 134, 130];
const CAT6: [u8; 11] = [254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129];

const SIXTAP: [[i32; 6]; 8] = [
    [0, 0, 128, 0, 0, 0],
    [0, -6, 123, 12, -1, 0],
    [2, -11, 108, 36, -8, 1],
    [0, -9, 93, 50, -6, 0],
    [3, -16, 77, 77, -16, 3],
    [0, -6, 50, 93, -9, 0],
    [1, -8, 36, 108, -11, 2],
    [0, -1, 12, 123, -6, 0],
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Mv {
    x: i16,
    y: i16,
}

impl Mv {
    fn add(self, o: Mv) -> Mv {
        Mv { x: self.x.wrapping_add(o.x), y: self.y.wrapping_add(o.y) }
    }
}

/// Quel che resta di ogni macroblocco: serve ai vicini, al filtro e (segmento)
/// ai fotogrammi successivi.
#[derive(Clone, Copy, Default)]
struct Mb {
    ymode: u8,
    uvmode: u8,
    /// 0 intra, 1 last, 2 golden, 3 altref.
    rf: u8,
    seg: u8,
    skip: bool,
    /// Almeno un blocco con token (decide i bordi interni del filtro).
    coded: bool,
    mv: Mv,
    bmodes: [u8; 16],
    mvs: [Mv; 16],
}

// ---------------------------------------------------------------- piani con bordo

const BORDER: usize = 32;

#[derive(Clone, Default)]
struct Plane {
    w: usize,
    h: usize,
    s: usize,
    b: usize,
    d: Vec<u8>,
}

impl Plane {
    fn new(w: usize, h: usize, b: usize) -> Plane {
        let s = w + 2 * b;
        Plane { w, h, s, b, d: vec![0; s * (h + 2 * b)] }
    }

    /// Indice del pixel (x, y), anche nel bordo.
    #[inline]
    fn at(&self, x: isize, y: isize) -> usize {
        ((y + self.b as isize) * self.s as isize + x + self.b as isize) as usize
    }

    /// Ripete i pixel estremi in tutto il bordo.
    fn extend(&mut self) {
        let (s, b, w) = (self.s, self.b, self.w);
        for y in 0..self.h {
            let r = (y + b) * s;
            let (l, rr) = (self.d[r + b], self.d[r + b + w - 1]);
            self.d[r..r + b].fill(l);
            self.d[r + b + w..r + s].fill(rr);
        }
        for y in 0..b {
            self.d.copy_within(b * s..(b + 1) * s, y * s);
            let last = (b + self.h - 1) * s;
            self.d.copy_within(last..last + s, (b + self.h + y) * s);
        }
    }

    /// Bordo per le predizioni intra: 127 sopra (angolo compreso), 129 a sinistra.
    fn intra_edges(&mut self) {
        let i = self.at(-1, -1);
        self.d[i..i + self.w + 5].fill(127);
        for y in 0..self.h as isize {
            let i = self.at(-1, y);
            self.d[i] = 129;
        }
    }
}

type Pic = [Plane; 3];

// ---------------------------------------------------------------- stato

#[derive(Clone, Copy, Default)]
struct Seg {
    enabled: bool,
    map: bool,
    abs: bool,
    q: [i32; 4],
    lf: [i32; 4],
    tree: [u8; 3],
}

#[derive(Clone)]
struct Probs {
    coef: [[[[u8; 11]; 3]; 8]; 4],
    ymode: [u8; 4],
    uv: [u8; 3],
    mv: [[u8; 19]; 2],
}

impl Default for Probs {
    fn default() -> Self {
        Probs { coef: DEFAULT_COEFF_PROBS, ymode: YMODE_PROBS, uv: UV_PROBS, mv: DEFAULT_MV_PROBS }
    }
}

/// Fattori di dequantizzazione [dc, ac] per un segmento.
#[derive(Clone, Copy, Default)]
struct Dq {
    y: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

struct Hdr {
    key: bool,
    bilinear: bool,
    fullpixel: bool,
    simple: bool,
    level: i32,
    sharp: i32,
    skip_prob: Option<u8>,
    prob_intra: u8,
    prob_last: u8,
    prob_gf: u8,
}

/// Decoder VP8: un pacchetto per chiamata (fotogramma IVF/WebM/AVI).
pub struct Vp8Decoder {
    w: usize,
    h: usize,
    mbw: usize,
    mbh: usize,
    pics: Vec<Pic>,
    /// Indici in `pics` di last, golden, altref.
    refs: [usize; 3],
    mbs: Vec<Mb>,
    probs: Probs,
    seg: Seg,
    lf_on: bool,
    lf_rf: [i32; 4],
    lf_mode: [i32; 4],
    bias: [bool; 4],
    dq: [Dq; 4],
    out: Frame,
    ready: bool,
}

impl Default for Vp8Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Vp8Decoder {
    pub fn new() -> Vp8Decoder {
        Vp8Decoder {
            w: 0,
            h: 0,
            mbw: 0,
            mbh: 0,
            pics: Vec::new(),
            refs: [0; 3],
            mbs: Vec::new(),
            probs: Probs::default(),
            seg: Seg::default(),
            lf_on: false,
            lf_rf: [0; 4],
            lf_mode: [0; 4],
            bias: [false; 4],
            dq: [Dq::default(); 4],
            out: Frame::default(),
            ready: false,
        }
    }

    /// Decodifica un pacchetto. Un pacchetto vuoto ripete il fotogramma precedente.
    /// `Frame::shown` è falso per i fotogrammi nascosti (altref), da non mostrare.
    pub fn decode(&mut self, data: &[u8]) -> Result<&Frame> {
        if data.is_empty() {
            return if self.ready { Ok(&self.out) } else { Err(Error::Eof) };
        }
        let tag = match data {
            [a, b, c, ..] => *a as u32 | (*b as u32) << 8 | (*c as u32) << 16,
            _ => return Err(Error::Eof),
        };
        let key = tag & 1 == 0;
        let version = (tag >> 1) & 7;
        let p0 = (tag >> 5) as usize;
        let mut off = 3;
        if key {
            if data.get(3..6) != Some(&[0x9d, 0x01, 0x2a][..]) {
                return Err(Error::Format);
            }
            let w = crate::image::u16le(data, 6)? as usize & 0x3fff;
            let h = crate::image::u16le(data, 8)? as usize & 0x3fff;
            crate::image::check_dims(w as u32, h as u32)?;
            if (w, h) != (self.w, self.h) || self.pics.is_empty() {
                self.alloc(w, h);
            }
            off = 10;
        } else if !self.ready {
            return Err(Error::Corrupt);
        }
        let first = data.get(off..off + p0).ok_or(Error::Eof)?;
        let mut b = Bool::new(first);
        let mut hd = Hdr {
            key,
            bilinear: matches!(version, 1..=3),
            fullpixel: version == 3,
            simple: false,
            level: 0,
            sharp: 0,
            skip_prob: None,
            prob_intra: 0,
            prob_last: 0,
            prob_gf: 0,
        };
        if key {
            self.probs = Probs::default();
            self.seg.abs = false;
            self.seg.q = [0; 4];
            self.seg.lf = [0; 4];
            self.lf_rf = [0; 4];
            self.lf_mode = [0; 4];
            self.bias = [false; 4];
            b.lit(2); // spazio colore e clamping: il clamping lo facciamo sempre
        }
        let s = &mut self.seg;
        s.enabled = b.bit();
        s.map = false;
        if s.enabled {
            s.map = b.bit();
            if b.bit() {
                s.abs = b.bit();
                s.q = [b.opt(7), b.opt(7), b.opt(7), b.opt(7)];
                s.lf = [b.opt(6), b.opt(6), b.opt(6), b.opt(6)];
            }
            if s.map {
                for t in &mut s.tree {
                    *t = if b.bit() { b.lit(8) as u8 } else { 255 };
                }
            }
        }
        hd.simple = b.bit();
        hd.level = b.lit(6) as i32;
        hd.sharp = b.lit(3) as i32;
        self.lf_on = b.bit();
        if self.lf_on && b.bit() {
            for d in self.lf_rf.iter_mut().chain(&mut self.lf_mode) {
                if b.bit() {
                    let v = b.lit(6) as i32;
                    *d = if b.bit() { -v } else { v };
                }
            }
        }
        let nparts = 1usize << b.lit(2);
        let q = b.lit(7) as i32;
        let d = [b.opt(4), b.opt(4), b.opt(4), b.opt(4), b.opt(4)];
        for (k, dq) in self.dq.iter_mut().enumerate() {
            let q = match (self.seg.enabled, self.seg.abs) {
                (false, _) => q,
                (true, true) => self.seg.q[k],
                (true, false) => q + self.seg.q[k],
            };
            let i = |x: i32| (q + x).clamp(0, 127) as usize;
            dq.y = [DC_QUANT[i(d[0])] as i32, AC_QUANT[i(0)] as i32];
            dq.y2 = [DC_QUANT[i(d[1])] as i32 * 2, (AC_QUANT[i(d[2])] as i32 * 155 / 100).max(8)];
            dq.uv = [(DC_QUANT[i(d[3])] as i32).min(132), AC_QUANT[i(d[4])] as i32];
        }
        let (mut copy_g, mut copy_a, mut ref_g, mut ref_a) = (0, 0, true, true);
        if !key {
            ref_g = b.bit();
            ref_a = b.bit();
            if !ref_g {
                copy_g = b.lit(2);
            }
            if !ref_a {
                copy_a = b.lit(2);
            }
            self.bias[2] = b.bit();
            self.bias[3] = b.bit();
        }
        let saved = if b.bit() { None } else { Some(self.probs.clone()) };
        let ref_last = key || b.bit();
        for (p, &u) in self.probs.coef.iter_mut().flatten().flatten().flatten().zip(COEFF_UPDATE_PROBS.iter().flatten().flatten().flatten()) {
            if b.read(u) {
                *p = b.lit(8) as u8;
            }
        }
        if b.bit() {
            hd.skip_prob = Some(b.lit(8) as u8);
        }
        if !key {
            hd.prob_intra = b.lit(8) as u8;
            hd.prob_last = b.lit(8) as u8;
            hd.prob_gf = b.lit(8) as u8;
            if b.bit() {
                for p in &mut self.probs.ymode {
                    *p = b.lit(8) as u8;
                }
            }
            if b.bit() {
                for p in &mut self.probs.uv {
                    *p = b.lit(8) as u8;
                }
            }
            for (p, &u) in self.probs.mv.iter_mut().flatten().zip(MV_UPDATE_PROBS.iter().flatten()) {
                if b.read(u) {
                    let x = b.lit(7) as u8;
                    *p = if x != 0 { x << 1 } else { 1 };
                }
            }
        }

        // partizioni dei coefficienti
        let rest = &data[off + p0..];
        let tab = 3 * (nparts - 1);
        let mut parts = Vec::with_capacity(nparts);
        let mut pos = tab.min(rest.len());
        for k in 0..nparts {
            let len = if k + 1 < nparts {
                rest.get(3 * k..3 * k + 3).map_or(0, |s| s[0] as usize | (s[1] as usize) << 8 | (s[2] as usize) << 16)
            } else {
                rest.len().saturating_sub(pos)
            };
            let end = (pos + len).min(rest.len());
            parts.push(Bool::new(&rest[pos..end]));
            pos = end;
        }

        self.modes(&mut b, &hd);
        let cur = (0..4).find(|i| !self.refs.contains(i)).unwrap_or(0);
        let mut pic = core::mem::take(&mut self.pics[cur]);
        if pic[0].d.is_empty() {
            // i quattro posti si riempiono solo quando servono
            let (w, h) = (self.mbw * 16, self.mbh * 16);
            pic = [Plane::new(w, h, BORDER), Plane::new(w / 2, h / 2, BORDER / 2), Plane::new(w / 2, h / 2, BORDER / 2)];
        }
        for p in pic.iter_mut() {
            p.intra_edges();
        }
        self.residuals(&mut pic, &mut parts, &hd);
        if hd.level != 0 {
            self.filter(&mut pic, &hd);
        }
        for p in pic.iter_mut() {
            p.extend();
        }
        self.pics[cur] = pic;
        if let Some(p) = saved {
            self.probs = p;
        }

        // riferimenti, nello stesso ordine di libvpx
        let [last, gold, alt] = &mut self.refs;
        if key {
            (*last, *gold, *alt) = (cur, cur, cur);
        } else {
            match copy_a {
                1 => *alt = *last,
                2 => *alt = *gold,
                _ => {}
            }
            match copy_g {
                1 => *gold = *last,
                2 => *gold = *alt,
                _ => {}
            }
            if ref_g {
                *gold = cur;
            }
            if ref_a {
                *alt = cur;
            }
            if ref_last {
                *last = cur;
            }
        }
        self.ready = true;
        self.output(cur, key, (tag >> 4) & 1 == 1);
        Ok(&self.out)
    }

    fn alloc(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.mbw = w.div_ceil(16);
        self.mbh = h.div_ceil(16);
        self.pics = vec![Pic::default(); 4];
        self.refs = [0, 0, 0];
        self.mbs = vec![Mb::default(); (self.mbw + 1) * (self.mbh + 1)];
    }

    fn output(&mut self, cur: usize, key: bool, shown: bool) {
        let (w, h) = (self.w, self.h);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let o = &mut self.out;
        o.w = w as u32;
        o.h = h as u32;
        o.key = key;
        o.shown = shown;
        o.colors = Default::default();
        for (k, (dst, pw, ph)) in [(&mut o.y, w, h), (&mut o.u, cw, ch), (&mut o.v, cw, ch)].into_iter().enumerate() {
            let p = &self.pics[cur][k];
            dst.clear();
            for y in 0..ph {
                let i = p.at(0, y as isize);
                dst.extend_from_slice(&p.d[i..i + pw]);
            }
        }
    }

    // ------------------------------------------------------------ modi e vettori

    fn modes(&mut self, b: &mut Bool, hd: &Hdr) {
        let st = self.mbw + 1;
        for r in 0..self.mbh {
            for c in 0..self.mbw {
                let i = (r + 1) * st + c + 1;
                let mut m = Mb { seg: self.mbs[i].seg, ..Default::default() };
                if self.seg.map {
                    let t = self.seg.tree;
                    m.seg = if b.read(t[0]) { 2 + b.read(t[2]) as u8 } else { b.read(t[1]) as u8 };
                } else if hd.key {
                    m.seg = 0;
                }
                m.skip = hd.skip_prob.is_some_and(|p| b.read(p));
                if hd.key {
                    m.ymode = b.tree(&KF_YMODE_TREE, &KF_YMODE_PROBS);
                    if m.ymode == BPRED {
                        for k in 0..16 {
                            let a = if k < 4 { self.mbs[i - st].bmodes[k + 12] } else { m.bmodes[k - 4] };
                            let l = if k & 3 == 0 { self.mbs[i - 1].bmodes[k + 3] } else { m.bmodes[k - 1] };
                            m.bmodes[k] = b.tree(&BMODE_TREE, &KF_BMODE_PROBS[a as usize][l as usize]);
                        }
                    } else {
                        // modo 4×4 implicito, contesto dei vicini: DC, V→VE, H→HE, TM→TM
                        m.bmodes = [[0, 2, 3, 1][m.ymode as usize]; 16];
                    }
                    m.uvmode = b.tree(&UV_TREE, &KF_UV_PROBS);
                } else if !b.read(hd.prob_intra) {
                    m.ymode = b.tree(&YMODE_TREE, &self.probs.ymode);
                    if m.ymode == BPRED {
                        for k in 0..16 {
                            m.bmodes[k] = b.tree(&BMODE_TREE, &BMODE_PROBS);
                        }
                    }
                    m.uvmode = b.tree(&UV_TREE, &self.probs.uv);
                } else {
                    m.rf = if b.read(hd.prob_last) { 2 + b.read(hd.prob_gf) as u8 } else { 1 };
                    self.inter_mode(b, &mut m, i, r, c);
                }
                self.mbs[i] = m;
            }
        }
    }

    fn inter_mode(&self, b: &mut Bool, m: &mut Mb, i: usize, r: usize, c: usize) {
        let st = self.mbw + 1;
        let (above, left, al) = (&self.mbs[i - st], &self.mbs[i - 1], &self.mbs[i - st - 1]);
        // vettori vicini e loro pesi (RFC 6386, 16.3)
        let mut mvs = [Mv::default(); 4];
        let mut cnt = [0u8; 4];
        let mut n = 0;
        for (nb, wgt) in [(above, 2), (left, 2), (al, 1)] {
            if nb.rf == 0 {
                continue;
            }
            if nb.mv == Mv::default() {
                cnt[0] += wgt;
                continue;
            }
            let mut v = nb.mv;
            if self.bias[nb.rf as usize] != self.bias[m.rf as usize] {
                v = Mv { x: v.x.wrapping_neg(), y: v.y.wrapping_neg() };
            }
            if n == 0 || v != mvs[n] {
                n += 1;
                mvs[n] = v;
            }
            cnt[n] += wgt;
        }
        if cnt[3] > 0 && mvs[3] == mvs[1] {
            cnt[1] += 1;
        }
        cnt[3] = (above.ymode == SPLIT) as u8 * 2 + (left.ymode == SPLIT) as u8 * 2 + (al.ymode == SPLIT) as u8;
        if cnt[2] > cnt[1] {
            cnt.swap(1, 2);
            mvs.swap(1, 2);
        }
        if cnt[1] >= cnt[0] {
            mvs[0] = mvs[1];
        }
        // limiti: un macroblocco oltre il bordo, in 1/8 di pixel
        let clamp = |v: Mv| Mv {
            x: (v.x as i32).clamp(-(((c + 1) << 7) as i32), ((self.mbw - c) << 7) as i32) as i16,
            y: (v.y as i32).clamp(-(((r + 1) << 7) as i32), ((self.mbh - r) << 7) as i32) as i16,
        };
        let p = [0, 1, 2, 3].map(|k| MODE_CONTEXTS[cnt[k] as usize][k]);
        m.ymode = b.tree(&MV_REF_TREE, &p);
        match m.ymode {
            NEAREST => m.mv = clamp(mvs[1]),
            NEAR => m.mv = clamp(mvs[2]),
            NEW => m.mv = read_mv(b, &self.probs.mv).add(clamp(mvs[0])),
            SPLIT => {
                let best = clamp(mvs[0]);
                let part = &PARTS[b.tree(&SPLIT_TREE, &SPLIT_PROBS) as usize];
                let parts = part[15] + 1;
                for j in 0..parts {
                    let k = part.iter().position(|&x| x == j).unwrap_or(0);
                    let lv = if k & 3 != 0 { m.mvs[k - 1] } else { left.mvs[k + 3] };
                    let av = if k >= 4 { m.mvs[k - 4] } else { above.mvs[k + 12] };
                    let z = Mv::default();
                    let ctx = if lv == av {
                        if av == z { 4 } else { 3 }
                    } else if av == z {
                        2
                    } else if lv == z {
                        1
                    } else {
                        0
                    };
                    let v = match b.tree(&SUBMV_TREE, &SUBMV_PROBS[ctx]) {
                        0 => lv,
                        1 => av,
                        2 => z,
                        _ => read_mv(b, &self.probs.mv).add(best),
                    };
                    for (kk, &x) in part.iter().enumerate() {
                        if x == j {
                            m.mvs[kk] = v;
                        }
                    }
                }
                m.mv = m.mvs[15];
                return;
            }
            _ => {}
        }
        m.mvs = [m.mv; 16];
    }

    // ------------------------------------------------------------ residui e ricostruzione

    fn residuals(&mut self, pic: &mut Pic, parts: &mut [Bool], hd: &Hdr) {
        let st = self.mbw + 1;
        let mut above = vec![[0u8; 9]; self.mbw];
        for r in 0..self.mbh {
            let mut left = [0u8; 9];
            // sopra a destra dell'ultimo macroblocco: ripete l'ultimo pixel della riga sopra
            if r > 0 {
                let y = &mut pic[0];
                let i = y.at(y.w as isize - 1, r as isize * 16 - 1);
                let v = y.d[i];
                y.d[i + 1..i + 5].fill(v);
            }
            let np = parts.len();
            let b = &mut parts[r % np];
            for c in 0..self.mbw {
                let i = (r + 1) * st + c + 1;
                let mut m = self.mbs[i];
                let mut co = [0i16; 400];
                m.coded = !m.skip && self.tokens(b, &m, &mut co, &mut above[c], &mut left);
                if m.skip {
                    let a = &mut above[c];
                    a[..8].fill(0);
                    left[..8].fill(0);
                    if m.ymode != BPRED && m.ymode != SPLIT {
                        a[8] = 0;
                        left[8] = 0;
                    }
                }
                self.mbs[i] = m;
                self.recon(pic, &m, &mut co, r, c, hd);
            }
        }
    }

    /// Token di un macroblocco, già dequantizzati in `co` (25 blocchi da 16).
    /// Vero se almeno un blocco ha token.
    fn tokens(&self, b: &mut Bool, m: &Mb, co: &mut [i16; 400], a: &mut [u8; 9], l: &mut [u8; 9]) -> bool {
        let dq = &self.dq[if self.seg.enabled { m.seg as usize } else { 0 }];
        let pr = &self.probs.coef;
        let mut any = false;
        let (mut first, mut ty) = (0, 3);
        if m.ymode != BPRED && m.ymode != SPLIT {
            let n = coeffs(b, &pr[1], (a[8] + l[8]) as usize, 0, dq.y2, &mut co[384..400]);
            a[8] = (n > 0) as u8;
            l[8] = a[8];
            any |= n > 0;
            (first, ty) = (1, 0);
        }
        for k in 0..16 {
            let (x, y) = (k & 3, k >> 2);
            let n = coeffs(b, &pr[ty], (a[x] + l[y]) as usize, first, dq.y, &mut co[k * 16..k * 16 + 16]);
            a[x] = (n > first) as u8;
            l[y] = a[x];
            any |= n > first;
        }
        for k in 0..8 {
            let (x, y) = (4 + (k & 1) + (k >> 2) * 2, 4 + ((k >> 1) & 1) + (k >> 2) * 2);
            let n = coeffs(b, &pr[2], (a[x] + l[y]) as usize, 0, dq.uv, &mut co[256 + k * 16..272 + k * 16]);
            a[x] = (n > 0) as u8;
            l[y] = a[x];
            any |= n > 0;
        }
        any
    }

    fn recon(&self, pic: &mut Pic, m: &Mb, co: &mut [i16; 400], r: usize, c: usize, hd: &Hdr) {
        let (x0, y0) = (c * 16, r * 16);
        if m.coded && m.ymode != BPRED && m.ymode != SPLIT {
            let mut dc = [0i16; 16];
            iwht(&co[384..400], &mut dc);
            for k in 0..16 {
                co[k * 16] = dc[k];
            }
        }
        let [py, pu, pv] = pic;
        if m.rf == 0 {
            if m.ymode == BPRED {
                // i 4 pixel sopra a destra valgono anche per i blocchi 7, 11 e 15
                let i = py.at(x0 as isize + 16, y0 as isize - 1);
                let ar = [py.d[i], py.d[i + 1], py.d[i + 2], py.d[i + 3]];
                for k in [3, 7, 11] {
                    let j = py.at(x0 as isize + 16, (y0 + k) as isize);
                    py.d[j..j + 4].copy_from_slice(&ar);
                }
                for k in 0..16 {
                    let o = py.at((x0 + (k & 3) * 4) as isize, (y0 + (k >> 2) * 4) as isize);
                    pred4(&mut py.d, o, py.s, m.bmodes[k]);
                    if m.coded {
                        idct_add(&co[k * 16..k * 16 + 16], &mut py.d, o, py.s);
                    }
                }
            } else {
                pred_block(py, x0, y0, 16, m.ymode, r > 0, c > 0);
            }
            pred_block(pu, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
            pred_block(pv, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
        } else {
            let rp = &self.pics[self.refs[m.rf as usize - 1]];
            let mask = if hd.fullpixel { !7 } else { !0 };
            if m.ymode == SPLIT {
                for k in 0..16 {
                    let v = m.mvs[k];
                    mc(py, &rp[0], x0 + (k & 3) * 4, y0 + (k >> 2) * 4, 4, v.x as i32, v.y as i32, hd.bilinear);
                }
                for k in 0..4 {
                    let (bx, by) = ((k & 1) * 2, (k >> 1) * 2);
                    let mut s = [0i32; 2];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let v = m.mvs[(by + dy) * 4 + bx + dx];
                        s[0] += v.x as i32;
                        s[1] += v.y as i32;
                    }
                    let [vx, vy] = s.map(|t| ((t + 4 + (t >> 31) * 8) / 8) & mask);
                    let (cx, cy) = (x0 / 2 + bx * 2, y0 / 2 + by * 2);
                    mc(pu, &rp[1], cx, cy, 4, vx, vy, hd.bilinear);
                    mc(pv, &rp[2], cx, cy, 4, vx, vy, hd.bilinear);
                }
            } else {
                let (vx, vy) = (m.mv.x as i32, m.mv.y as i32);
                mc(py, &rp[0], x0, y0, 16, vx, vy, hd.bilinear);
                let half = |t: i32| ((t + (1 | (t >> 31))) / 2) & mask;
                mc(pu, &rp[1], x0 / 2, y0 / 2, 8, half(vx), half(vy), hd.bilinear);
                mc(pv, &rp[2], x0 / 2, y0 / 2, 8, half(vx), half(vy), hd.bilinear);
            }
        }
        if !m.coded {
            return;
        }
        if m.ymode != BPRED || m.rf != 0 {
            for k in 0..16 {
                let o = py.at((x0 + (k & 3) * 4) as isize, (y0 + (k >> 2) * 4) as isize);
                idct_add(&co[k * 16..k * 16 + 16], &mut py.d, o, py.s);
            }
        }
        for k in 0..8 {
            let p = if k < 4 { &mut *pu } else { &mut *pv };
            let o = p.at((x0 / 2 + (k & 1) * 4) as isize, (y0 / 2 + ((k >> 1) & 1) * 4) as isize);
            idct_add(&co[256 + k * 16..272 + k * 16], &mut p.d, o, p.s);
        }
    }

    // ------------------------------------------------------------ filtro di anello

    fn level(&self, m: &Mb, base: i32) -> i32 {
        let mut l = base;
        if self.seg.enabled {
            let s = self.seg.lf[m.seg as usize];
            l = if self.seg.abs { s } else { l + s }.clamp(0, 63);
        }
        if self.lf_on {
            l += self.lf_rf[m.rf as usize];
            l += match (m.rf, m.ymode) {
                (0, BPRED) => self.lf_mode[0],
                (0, _) => 0,
                (_, ZERO) => self.lf_mode[1],
                (_, SPLIT) => self.lf_mode[3],
                _ => self.lf_mode[2],
            };
            l = l.clamp(0, 63);
        }
        l
    }

    fn filter(&self, pic: &mut Pic, hd: &Hdr) {
        let st = self.mbw + 1;
        let [py, pu, pv] = pic;
        for r in 0..self.mbh {
            for c in 0..self.mbw {
                let m = &self.mbs[(r + 1) * st + c + 1];
                let lvl = self.level(m, hd.level);
                if lvl == 0 {
                    continue;
                }
                let mut il = lvl >> ((hd.sharp > 0) as i32 + (hd.sharp > 4) as i32);
                if hd.sharp > 0 {
                    il = il.min(9 - hd.sharp);
                }
                let il = il.max(1);
                let hev = match (hd.key, lvl) {
                    (_, 40..) => 2 + !hd.key as i32,
                    (false, 20..) => 2,
                    (_, 15..) => 1,
                    _ => 0,
                };
                let (mbl, sbl) = ((lvl + 2) * 2 + il, lvl * 2 + il);
                let inner = m.coded || m.ymode == BPRED || m.ymode == SPLIT;
                if hd.simple {
                    let (s, o) = (py.s, py.at(c as isize * 16, r as isize * 16));
                    let d = &mut py.d;
                    if c > 0 {
                        simple(d, o, 1, s, 16, mbl);
                    }
                    if inner {
                        for k in [4, 8, 12] {
                            simple(d, o + k, 1, s, 16, sbl);
                        }
                    }
                    if r > 0 {
                        simple(d, o, s, 1, 16, mbl);
                    }
                    if inner {
                        for k in [4, 8, 12] {
                            simple(d, o + k * s, s, 1, 16, sbl);
                        }
                    }
                    continue;
                }
                let lim = Lim { e: mbl, i: il, h: hev };
                let sub = Lim { e: sbl, ..lim };
                for (p, n) in [(&mut *py, 16usize), (&mut *pu, 8), (&mut *pv, 8)] {
                    let s = p.s;
                    let o = p.at(c as isize * n as isize, r as isize * n as isize);
                    let d = &mut p.d;
                    if c > 0 {
                        edge(d, o, 1, s, n, lim, true);
                    }
                    if inner {
                        for k in (4..n).step_by(4) {
                            edge(d, o + k, 1, s, n, sub, false);
                        }
                    }
                    if r > 0 {
                        edge(d, o, s, 1, n, lim, true);
                    }
                    if inner {
                        for k in (4..n).step_by(4) {
                            edge(d, o + k * s, s, 1, n, sub, false);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- token

fn read_mv(b: &mut Bool, p: &[[u8; 19]; 2]) -> Mv {
    let y = mv_comp(b, &p[0]);
    let x = mv_comp(b, &p[1]);
    Mv { x, y }
}

fn mv_comp(b: &mut Bool, p: &[u8; 19]) -> i16 {
    let mut x;
    if b.read(p[0]) {
        x = 0;
        for i in (0..3).chain((4..10).rev()) {
            x += (b.read(p[9 + i]) as i32) << i;
        }
        if x & 0xfff0 == 0 || b.read(p[12]) {
            x += 8;
        }
    } else {
        x = b.tree(&SMALL_MV_TREE, &p[2..9]) as i32;
    }
    if x != 0 && b.read(p[1]) {
        x = -x;
    }
    (x * 2) as i16
}

/// Token di un blocco 4×4 da `n` in poi, dequantizzati in ordine naturale.
/// Restituisce la posizione dopo l'ultimo token (come libwebp/libvpx).
fn coeffs(b: &mut Bool, p: &[[[u8; 11]; 3]; 8], ctx: usize, mut n: usize, dq: [i32; 2], out: &mut [i16]) -> usize {
    let mut pr = &p[BANDS[n]][ctx];
    while n < 16 {
        if !b.read(pr[0]) {
            return n;
        }
        while !b.read(pr[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            pr = &p[BANDS[n]][0];
        }
        let (v, ctx) = if !b.read(pr[2]) {
            (1, 1)
        } else if !b.read(pr[3]) {
            (if !b.read(pr[4]) { 2 } else { 3 + b.read(pr[5]) as i32 }, 2)
        } else if !b.read(pr[6]) {
            let v = if !b.read(pr[7]) { 5 + b.read(159) as i32 } else { 7 + 2 * b.read(165) as i32 + b.read(145) as i32 };
            (v, 2)
        } else {
            let b1 = b.read(pr[8]) as usize;
            let cat = 2 * b1 + b.read(pr[9 + b1]) as usize;
            let tab: &[u8] = [&CAT3[..], &CAT4, &CAT5, &CAT6][cat];
            let v = tab.iter().fold(0, |v, &q| 2 * v + b.read(q) as i32);
            (v + 3 + (8 << cat), 2)
        };
        let v = if b.bit() { -v } else { v };
        out[ZZ[n]] = (v * dq[(n > 0) as usize]) as i16;
        n += 1;
        pr = &p[BANDS[n]][ctx];
    }
    16
}

// ---------------------------------------------------------------- trasformate

/// Walsh-Hadamard inversa del blocco Y2: i DC dei 16 blocchi luma.
fn iwht(i: &[i16], o: &mut [i16; 16]) {
    let mut t = [0i32; 16];
    for c in 0..4 {
        let (a, b) = (i[c] as i32 + i[12 + c] as i32, i[4 + c] as i32 + i[8 + c] as i32);
        let (cc, d) = (i[4 + c] as i32 - i[8 + c] as i32, i[c] as i32 - i[12 + c] as i32);
        t[c] = a + b;
        t[4 + c] = cc + d;
        t[8 + c] = a - b;
        t[12 + c] = d - cc;
    }
    for r in 0..4 {
        let s = &t[r * 4..r * 4 + 4];
        let (a, b, cc, d) = (s[0] + s[3], s[1] + s[2], s[1] - s[2], s[0] - s[3]);
        o[r * 4] = ((a + b + 3) >> 3) as i16;
        o[r * 4 + 1] = ((cc + d + 3) >> 3) as i16;
        o[r * 4 + 2] = ((a - b + 3) >> 3) as i16;
        o[r * 4 + 3] = ((d - cc + 3) >> 3) as i16;
    }
}

/// DCT inversa 4×4 di libvpx sommata alla predizione in `d[o..]`.
fn idct_add(c: &[i16], d: &mut [u8], o: usize, s: usize) {
    const C1: i32 = 20091;
    const S1: i32 = 35468;
    let mut out = [0i32; 16];
    if c[1..].iter().all(|&v| v == 0) {
        out = [(c[0] as i32 + 4) >> 3; 16];
    } else {
        let mut t = [0i16; 16];
        for k in 0..4 {
            let (i0, i1, i2, i3) = (c[k] as i32, c[4 + k] as i32, c[8 + k] as i32, c[12 + k] as i32);
            let (a, b) = (i0 + i2, i0 - i2);
            let cc = ((i1 * S1) >> 16) - (i3 + ((i3 * C1) >> 16));
            let dd = (i1 + ((i1 * C1) >> 16)) + ((i3 * S1) >> 16);
            t[k] = (a + dd) as i16;
            t[12 + k] = (a - dd) as i16;
            t[4 + k] = (b + cc) as i16;
            t[8 + k] = (b - cc) as i16;
        }
        for r in 0..4 {
            let (i0, i1, i2, i3) = (t[r * 4] as i32, t[r * 4 + 1] as i32, t[r * 4 + 2] as i32, t[r * 4 + 3] as i32);
            let (a, b) = (i0 + i2, i0 - i2);
            let cc = ((i1 * S1) >> 16) - (i3 + ((i3 * C1) >> 16));
            let dd = (i1 + ((i1 * C1) >> 16)) + ((i3 * S1) >> 16);
            out[r * 4] = ((a + dd + 4) >> 3) as i16 as i32;
            out[r * 4 + 3] = ((a - dd + 4) >> 3) as i16 as i32;
            out[r * 4 + 1] = ((b + cc + 4) >> 3) as i16 as i32;
            out[r * 4 + 2] = ((b - cc + 4) >> 3) as i16 as i32;
        }
    }
    for r in 0..4 {
        for k in 0..4 {
            let p = &mut d[o + r * s + k];
            *p = (*p as i32 + out[r * 4 + k]).clamp(0, 255) as u8;
        }
    }
}

// ---------------------------------------------------------------- predizione intra

/// Predizione 16×16 o 8×8 (DC, V, H, TM) dai pixel già nel piano.
fn pred_block(p: &mut Plane, x: usize, y: usize, n: usize, mode: u8, up: bool, left: bool) {
    let (s, o) = (p.s, p.at(x as isize, y as isize));
    let d = &mut p.d;
    match mode {
        DC => {
            let sh = n.trailing_zeros() - 1 + up as u32 + left as u32;
            let mut sum = 0u32;
            if up {
                sum += d[o - s..o - s + n].iter().map(|&v| v as u32).sum::<u32>();
            }
            if left {
                sum += (0..n).map(|r| d[o + r * s - 1] as u32).sum::<u32>();
            }
            let v = if up || left { ((sum + (1 << (sh - 1))) >> sh) as u8 } else { 128 };
            for r in 0..n {
                d[o + r * s..o + r * s + n].fill(v);
            }
        }
        V => {
            for r in 0..n {
                d.copy_within(o - s..o - s + n, o + r * s);
            }
        }
        H => {
            for r in 0..n {
                let v = d[o + r * s - 1];
                d[o + r * s..o + r * s + n].fill(v);
            }
        }
        _ => {
            // TM
            let tl = d[o - s - 1] as i32;
            for r in 0..n {
                let l = d[o + r * s - 1] as i32 - tl;
                for k in 0..n {
                    d[o + r * s + k] = (l + d[o - s + k] as i32).clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// Predizione di un sottoblocco 4×4 (dieci modi) in `d[o..]`.
fn pred4(d: &mut [u8], o: usize, s: usize, mode: u8) {
    let a: [i32; 8] = core::array::from_fn(|k| d[o - s + k] as i32);
    let l: [i32; 4] = core::array::from_fn(|k| d[o + k * s - 1] as i32);
    let p = d[o - s - 1] as i32;
    // bordo da sinistra-basso a destra-alto: L3 L2 L1 L0 P A0 A1 A2 A3
    let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
    let a3 = |x: i32, y: i32, z: i32| (x + 2 * y + z + 2) >> 2;
    let a2 = |x: i32, y: i32| (x + y + 1) >> 1;
    let mut b = [0i32; 16];
    match mode {
        0 => b = [(a[..4].iter().sum::<i32>() + l.iter().sum::<i32>() + 4) >> 3; 16],
        1 => {
            for r in 0..4 {
                for c in 0..4 {
                    b[r * 4 + c] = (l[r] + a[c] - p).clamp(0, 255);
                }
            }
        }
        2 => {
            for c in 0..4 {
                let v = a3(if c == 0 { p } else { a[c - 1] }, a[c], a[c + 1]);
                for r in 0..4 {
                    b[r * 4 + c] = v;
                }
            }
        }
        3 => {
            let v = [a3(p, l[0], l[1]), a3(l[0], l[1], l[2]), a3(l[1], l[2], l[3]), a3(l[2], l[3], l[3])];
            for r in 0..4 {
                b[r * 4..r * 4 + 4].fill(v[r]);
            }
        }
        4 => {
            for r in 0..4 {
                for c in 0..4 {
                    let i = r + c;
                    b[r * 4 + c] = if i == 6 { a3(a[6], a[7], a[7]) } else { a3(a[i], a[i + 1], a[i + 2]) };
                }
            }
        }
        _ => {
            // diagonali (RFC 6386, 12.3): HD è VR trasposto sul bordo rovesciato
            let mut er = e;
            er.reverse();
            for r in 0..4 {
                for c in 0..4 {
                    b[r * 4 + c] = match mode {
                        5 => a3(e[3 - r + c], e[4 - r + c], e[5 - r + c]),
                        6 => vr(&e, r, c),
                        8 => vr(&er, c, r),
                        7 => match (r, c) {
                            (2, 3) => a3(a[4], a[5], a[6]),
                            (3, 3) => a3(a[5], a[6], a[7]),
                            _ if r & 1 == 0 => a2(a[c + r / 2], a[c + r / 2 + 1]),
                            _ => a3(a[c + r / 2], a[c + r / 2 + 1], a[c + r / 2 + 2]),
                        },
                        _ => match c + 2 * r {
                            z @ 0..=4 if z & 1 == 0 => a2(l[z / 2], l[z / 2 + 1]),
                            z @ 1..=5 => a3(l[z / 2], l[z / 2 + 1], l[(z / 2 + 2).min(3)]),
                            _ => l[3],
                        },
                    };
                }
            }
        }
    }
    for r in 0..4 {
        for c in 0..4 {
            d[o + r * s + c] = b[r * 4 + c] as u8;
        }
    }
}

/// Verticale-destra sul bordo `e` (sinistra-basso → alto-destra).
fn vr(e: &[i32; 9], r: usize, c: usize) -> i32 {
    let z = 2 * c as isize - r as isize;
    let i = |k: isize| e[k as usize];
    if z < 0 {
        let k = 4 + z;
        (i(k) + 2 * i(k + 1) + i(k + 2) + 2) >> 2
    } else if z & 1 == 0 {
        let k = 4 + c as isize - r as isize / 2;
        (i(k) + i(k + 1) + 1) >> 1
    } else {
        let k = 3 + c as isize - (r as isize - 1) / 2;
        (i(k) + 2 * i(k + 1) + i(k + 2) + 2) >> 2
    }
}

// ---------------------------------------------------------------- predizione inter

/// Blocco n×n in (x, y) di `dst` da `src` spostato di (mx, my) ottavi di pixel.
/// Fuori dal bordo allocato i pixel vengono letti con le coordinate limitate.
#[allow(clippy::too_many_arguments)]
fn mc(dst: &mut Plane, src: &Plane, x: usize, y: usize, n: usize, mx: i32, my: i32, bil: bool) {
    let (ix, iy) = (x as isize + (mx >> 3) as isize, y as isize + (my >> 3) as isize);
    let (fx, fy) = ((mx & 7) as usize, (my & 7) as usize);
    let b = src.b as isize;
    let mut tmp = [0u8; 21 * 21];
    let (s, ss, so): (&[u8], usize, usize) =
        if ix - 2 >= -b && iy - 2 >= -b && ix + n as isize + 3 <= src.w as isize + b && iy + n as isize + 3 <= src.h as isize + b {
            (&src.d, src.s, src.at(ix, iy))
        } else {
            for r in 0..n + 5 {
                for c in 0..n + 5 {
                    let sx = (ix + c as isize - 2).clamp(0, src.w as isize - 1);
                    let sy = (iy + r as isize - 2).clamp(0, src.h as isize - 1);
                    tmp[r * 21 + c] = src.d[src.at(sx, sy)];
                }
            }
            (&tmp, 21, 2 * 21 + 2)
        };
    let (ds, o) = (dst.s, dst.at(x as isize, y as isize));
    let d = &mut dst.d;
    if fx == 0 && fy == 0 {
        for r in 0..n {
            d[o + r * ds..o + r * ds + n].copy_from_slice(&s[so + r * ss..so + r * ss + n]);
        }
        return;
    }
    // primo passo orizzontale (righe -2..n+3 per le sei prese), poi verticale
    let mut t = [0u8; 21 * 16];
    let (r0, rows) = if bil { (0, n + 1) } else { (2, n + 5) };
    for r in 0..rows {
        let i = so + r * ss - r0 * ss;
        for c in 0..n {
            let j = i + c;
            t[r * 16 + c] = if fx == 0 {
                s[j]
            } else if bil {
                ((s[j] as i32 * (128 - 16 * fx as i32) + s[j + 1] as i32 * 16 * fx as i32 + 64) >> 7) as u8
            } else {
                let f = &SIXTAP[fx];
                let v = s[j - 2] as i32 * f[0] + s[j - 1] as i32 * f[1] + s[j] as i32 * f[2] + s[j + 1] as i32 * f[3] + s[j + 2] as i32 * f[4] + s[j + 3] as i32 * f[5];
                ((v + 64) >> 7).clamp(0, 255) as u8
            };
        }
    }
    for r in 0..n {
        for c in 0..n {
            let j = (r + r0) * 16 + c;
            d[o + r * ds + c] = if fy == 0 {
                t[j]
            } else if bil {
                ((t[j] as i32 * (128 - 16 * fy as i32) + t[j + 16] as i32 * 16 * fy as i32 + 64) >> 7) as u8
            } else {
                let f = &SIXTAP[fy];
                let v = t[j - 32] as i32 * f[0] + t[j - 16] as i32 * f[1] + t[j] as i32 * f[2] + t[j + 16] as i32 * f[3] + t[j + 32] as i32 * f[4] + t[j + 48] as i32 * f[5];
                ((v + 64) >> 7).clamp(0, 255) as u8
            };
        }
    }
}

// ---------------------------------------------------------------- filtro

#[derive(Clone, Copy)]
struct Lim {
    e: i32,
    i: i32,
    h: i32,
}

#[inline]
fn c8(v: i32) -> i32 {
    v.clamp(-128, 127)
}

#[inline]
fn u2s(v: u8) -> i32 {
    v as i32 - 128
}

#[inline]
fn s2u(v: i32) -> u8 {
    (c8(v) + 128) as u8
}

/// Filtro normale su `n` pixel lungo un bordo: `step` attraversa il bordo,
/// `pitch` scorre lungo di esso. `mb`: bordo di macroblocco (filtro largo).
fn edge(d: &mut [u8], o: usize, step: usize, pitch: usize, n: usize, l: Lim, mb: bool) {
    for k in 0..n {
        let i = o + k * pitch;
        let px = |j: isize| d[(i as isize + j * step as isize) as usize] as i32;
        let (p3, p2, p1, p0, q0, q1, q2, q3) = (px(-4), px(-3), px(-2), px(-1), px(0), px(1), px(2), px(3));
        if (p3 - p2).abs() > l.i
            || (p2 - p1).abs() > l.i
            || (p1 - p0).abs() > l.i
            || (q1 - q0).abs() > l.i
            || (q2 - q1).abs() > l.i
            || (q3 - q2).abs() > l.i
            || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > l.e
        {
            continue;
        }
        let hev = (p1 - p0).abs() > l.h || (q1 - q0).abs() > l.h;
        let [p2, p1, p0, q0, q1, q2] = [p2, p1, p0, q0, q1, q2].map(|v| v - 128);
        let mut set = |j: isize, v: i32| d[(i as isize + j * step as isize) as usize] = s2u(v);
        if mb {
            let w = c8(c8(p1 - q1) + 3 * (q0 - p0));
            if hev {
                set(0, q0 - (c8(w + 4) >> 3));
                set(-1, p0 + (c8(w + 3) >> 3));
            } else {
                let a = c8((27 * w + 63) >> 7);
                set(0, q0 - a);
                set(-1, p0 + a);
                let a = c8((18 * w + 63) >> 7);
                set(1, q1 - a);
                set(-2, p1 + a);
                let a = c8((9 * w + 63) >> 7);
                set(2, q2 - a);
                set(-3, p2 + a);
            }
        } else {
            let a = c8(if hev { c8(p1 - q1) } else { 0 } + 3 * (q0 - p0));
            let f1 = c8(a + 4) >> 3;
            set(0, q0 - f1);
            set(-1, p0 + (c8(a + 3) >> 3));
            if !hev {
                let a = (f1 + 1) >> 1;
                set(1, q1 - a);
                set(-2, p1 + a);
            }
        }
    }
}

/// Filtro semplice (solo luma, due pixel per lato).
fn simple(d: &mut [u8], o: usize, step: usize, pitch: usize, n: usize, e: i32) {
    for k in 0..n {
        let i = o + k * pitch;
        let (p1, p0, q0, q1) = (d[i - 2 * step], d[i - step], d[i], d[i + step]);
        if (p0 as i32 - q0 as i32).abs() * 2 + (p1 as i32 - q1 as i32).abs() / 2 > e {
            continue;
        }
        let (p1, p0, q0, q1) = (u2s(p1), u2s(p0), u2s(q0), u2s(q1));
        let a = c8(c8(p1 - q1) + 3 * (q0 - p0));
        d[i] = s2u(q0 - (c8(a + 4) >> 3));
        d[i - step] = s2u(p0 + (c8(a + 3) >> 3));
    }
}
