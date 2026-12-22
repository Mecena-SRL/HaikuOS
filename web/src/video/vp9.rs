//! Decodificatore VP9 (profilo 0: 8 bit 4:2:0) per il video WebM: keyframe, inter, intra-only, superframe,
//! tile, segmentazione, filtro di anello e adattamento delle probabilità, uguale bit per bit a libvpx.

use super::vp8::Bool;
use super::vp9blk::*;
use super::vp9tab::*;
use crate::image::{Image, ImageError, ImageError::*};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

type R<T> = Result<T, ImageError>;

/// Lettore dell'intestazione non compressa, bit più significativo prima.
struct Bits<'a> {
    d: &'a [u8],
    p: usize,
}

impl Bits<'_> {
    fn f(&mut self, n: u32) -> R<u32> {
        let mut v = 0;
        for _ in 0..n {
            let b = *self.d.get(self.p >> 3).ok_or(Truncated)?;
            v = v << 1 | (b >> (7 - (self.p & 7)) & 1) as u32;
            self.p += 1;
        }
        Ok(v)
    }

    fn b(&mut self) -> R<bool> {
        Ok(self.f(1)? == 1)
    }

    fn s(&mut self, n: u32) -> R<i32> {
        let v = self.f(n)? as i32;
        Ok(if self.b()? { -v } else { v })
    }

    /// Valore con segno presente solo se il flag è 1.
    fn opt(&mut self, n: u32) -> R<i32> {
        Ok(if self.b()? { self.s(n)? } else { 0 })
    }
}

#[derive(Clone, Default)]
pub(super) struct Seg {
    pub on: bool,
    pub map: bool,
    pub temporal: bool,
    pub abs: bool,
    pub tree: [u8; 7],
    pub pred: [u8; 3],
    /// Per segmento: qindex, livello del filtro, riferimento, salto.
    pub feat: [[Option<i32>; 4]; 8],
}

/// Parametri del fotogramma usati dai tile.
pub(super) struct Hdr {
    pub intra: bool,
    pub lossless: bool,
    pub tx_mode: u8,
    /// 0 regolare, 1 morbido, 2 netto, 3 bilineare, 4 scelto per blocco.
    pub interp: u8,
    pub hp: bool,
    /// 0 singolo, 1 composto, 2 scelto per blocco.
    pub ref_mode: u8,
    pub fix: u8,
    pub var: [u8; 2],
    pub bias: [bool; 4],
    pub mi_cols: usize,
    pub mi_rows: usize,
    pub seg: Seg,
    /// Per segmento e piano (luma, croma): passo DC e AC.
    pub dq: [[[i32; 2]; 2]; 8],
    pub use_prev: bool,
    /// Scala dei riferimenti in 1/16384.
    pub scale: [(i64, i64); 3],
}

#[derive(Clone, Copy)]
pub(super) struct MvP {
    pub sign: u8,
    pub class: [u8; 10],
    pub c0: u8,
    pub bits: [u8; 10],
    pub c0fr: [[u8; 3]; 2],
    pub fr: [u8; 3],
    pub c0hp: u8,
    pub hp: u8,
}

/// Contesto di probabilità (uno dei quattro salvati).
#[derive(Clone)]
pub(super) struct Probs {
    pub tx8: [[u8; 1]; 2],
    pub tx16: [[u8; 2]; 2],
    pub tx32: [[u8; 3]; 2],
    pub coef: Coef<u8, 3>,
    pub skip: [u8; 3],
    pub inter: [[u8; 3]; 7],
    pub interp: [[u8; 2]; 4],
    pub is_inter: [u8; 4],
    pub comp: [u8; 5],
    pub single: [[u8; 2]; 5],
    pub comp_ref: [u8; 5],
    pub ym: [[u8; 9]; 4],
    pub uvm: [[u8; 9]; 10],
    pub part: [[u8; 3]; 16],
    pub joint: [u8; 3],
    pub mv: [MvP; 2],
}

impl Default for Probs {
    fn default() -> Self {
        let mv = |class, c0| MvP {
            sign: 128,
            class,
            c0,
            bits: [136, 140, 148, 160, 176, 192, 224, 234, 234, 240],
            c0fr: [[128, 128, 64], [96, 112, 64]],
            fr: [64, 96, 64],
            c0hp: 160,
            hp: 128,
        };
        Probs {
            tx8: [[100], [66]],
            tx16: [[20, 152], [15, 101]],
            tx32: [[3, 136, 37], [5, 52, 13]],
            coef: COEF,
            skip: [192, 128, 64],
            inter: [[2, 173, 34], [7, 145, 85], [7, 166, 63], [7, 94, 66], [8, 64, 46], [17, 81, 31], [25, 29, 30]],
            interp: [[235, 162], [36, 255], [34, 3], [149, 144]],
            is_inter: [9, 102, 187, 225],
            comp: [239, 183, 119, 96, 41],
            single: [[33, 16], [77, 74], [142, 142], [172, 170], [238, 247]],
            comp_ref: [50, 126, 123, 221, 226],
            ym: IF_Y,
            uvm: IF_UV,
            part: PART,
            joint: [32, 64, 96],
            mv: [mv([224, 144, 192, 168, 192, 176, 192, 198, 198, 245], 216), mv([216, 128, 176, 160, 176, 176, 192, 198, 198, 208], 208)],
        }
    }
}

#[derive(Default)]
pub(super) struct MvC {
    pub sign: [u32; 2],
    pub class: [u32; 11],
    pub c0: [u32; 2],
    pub bits: [[u32; 2]; 10],
    pub c0fr: [[u32; 4]; 2],
    pub fr: [u32; 4],
    pub c0hp: [u32; 2],
    pub hp: [u32; 2],
}

/// Conteggi dei simboli per l'adattamento all'indietro.
#[derive(Default)]
pub(super) struct Counts {
    pub part: [[u32; 4]; 16],
    pub skip: [[u32; 2]; 3],
    pub is_inter: [[u32; 2]; 4],
    pub tx8: [[u32; 2]; 2],
    pub tx16: [[u32; 3]; 2],
    pub tx32: [[u32; 4]; 2],
    pub ym: [[u32; 10]; 4],
    pub uvm: [[u32; 10]; 10],
    pub comp: [[u32; 2]; 5],
    pub comp_ref: [[u32; 2]; 5],
    pub single: [[[u32; 2]; 2]; 5],
    pub interp: [[u32; 3]; 4],
    pub inter: [[u32; 4]; 7],
    pub joint: [u32; 4],
    pub mv: [MvC; 2],
    pub coef: Coef<u32, 4>,
    pub eob: [[[[[u32; 6]; 6]; 2]; 2]; 4],
}

pub(super) struct Plane {
    pub s: usize,
    pub d: Vec<u8>,
}

/// Fotogramma decodificato, con i piani allineati ai superblocchi da 64.
pub(super) struct Frame {
    pub w: usize,
    pub h: usize,
    pub p: [Plane; 3],
}

impl Frame {
    fn new(w: usize, h: usize) -> Frame {
        let (aw, ah) = ((w + 63) & !63, (h + 63) & !63);
        let pl = |w: usize, h: usize| Plane { s: w, d: vec![0; w * h] };
        Frame { w, h, p: [pl(aw, ah), pl(aw / 2, ah / 2), pl(aw / 2, ah / 2)] }
    }
}

/// Decodificatore di un flusso VP9: un blocco WebM (anche superframe) per chiamata, in ordine.
pub struct Decoder {
    max: usize,
    refs: [Option<Rc<Frame>>; 8],
    out: Option<Rc<Frame>>,
    ctx: Box<[Probs; 4]>,
    seg: Seg,
    lf_ref: [i32; 4],
    lf_mode: [i32; 2],
    pseg: Vec<u8>,
    mi: Vec<Mi>,
    prev: Vec<Mi>,
    w: usize,
    h: usize,
    last_show: bool,
    last_intra_only: bool,
    last_key: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

fn merge(pre: u8, c: [u32; 2], sat: u32, upd: u32) -> u8 {
    let den = c[0] + c[1];
    if den == 0 {
        return pre;
    }
    let p = ((c[0] as u64 * 256 + (den as u64 >> 1)) / den as u64).clamp(1, 255) as u32;
    let f = upd * den.min(sat) / sat;
    ((pre as u32 * (256 - f) + p * f + 128) >> 8) as u8
}

fn mrg(pre: u8, c: [u32; 2]) -> u8 {
    merge(pre, c, 20, 128)
}

/// Adatta le probabilità di un albero dai conteggi delle foglie; ritorna il totale.
fn tree(t: &[i8], i: usize, pre: &[u8], c: &[u32], out: &mut [u8]) -> u32 {
    let mut side = |k: i8| if k <= 0 { c[-k as usize] } else { tree(t, k as usize, pre, c, out) };
    let (l, r) = (side(t[i]), side(t[i + 1]));
    out[i >> 1] = mrg(pre[i >> 1], [l, r]);
    l + r
}

/// Aggiornamento differenziale di una probabilità (diff_update_prob).
fn upd(b: &mut Bool, p: &mut u8) {
    if !b.read(252) {
        return;
    }
    let v = if !b.bit() {
        b.lit(4)
    } else if !b.bit() {
        b.lit(4) + 16
    } else if !b.bit() {
        b.lit(5) + 32
    } else {
        let v = b.lit(7);
        (if v < 65 { v } else { (v << 1) - 65 + b.bit() as u32 }) + 64
    };
    let v = INV_MAP[(v as usize).min(254)] as i32;
    let m = *p as i32 - 1;
    let rc = |v: i32, m: i32| {
        if v > 2 * m {
            v
        } else if v & 1 == 1 {
            m - ((v + 1) >> 1)
        } else {
            m + (v >> 1)
        }
    };
    *p = (if m << 1 <= 255 { 1 + rc(v, m) } else { 255 - rc(v, 254 - m) }) as u8;
}

fn upd_all(b: &mut Bool, p: &mut [u8]) {
    p.iter_mut().for_each(|p| upd(b, p));
}

fn upd_mv(b: &mut Bool, p: &mut [u8]) {
    for p in p {
        if b.read(252) {
            *p = (b.lit(7) << 1 | 1) as u8;
        }
    }
}

/// Divide un superframe nei suoi fotogrammi (indice in coda).
fn frames(d: &[u8]) -> R<Vec<&[u8]>> {
    let m = *d.last().ok_or(Truncated)?;
    let (n, sz) = ((m & 7) as usize + 1, ((m >> 3) & 3) as usize + 1);
    let ix = 2 + sz * n;
    if m & 0xe0 != 0xc0 || d.len() < ix || d[d.len() - ix] != m {
        return Ok(vec![d]);
    }
    let (mut o, mut v) = (0, Vec::new());
    for i in 0..n {
        let s = d[d.len() - ix + 1 + i * sz..][..sz].iter().rev().fold(0, |v, &b| v << 8 | b as usize);
        v.push(d.get(o..o + s).filter(|_| o + s <= d.len() - ix).ok_or(Corrupt)?);
        o += s;
    }
    Ok(v)
}

impl Decoder {
    /// Fotogrammi fino a 1920×1080 pixel.
    pub fn new() -> Self {
        Self::with_max(1920 * 1080)
    }

    pub(crate) fn with_max(max: usize) -> Self {
        let ctx = Box::new([Probs::default(), Probs::default(), Probs::default(), Probs::default()]);
        Decoder {
            max,
            refs: Default::default(),
            out: None,
            ctx,
            seg: Seg::default(),
            lf_ref: [1, 0, -1, -1],
            lf_mode: [0, 0],
            pseg: Vec::new(),
            mi: Vec::new(),
            prev: Vec::new(),
            w: 0,
            h: 0,
            last_show: false,
            last_intra_only: false,
            last_key: false,
        }
    }

    /// Decodifica un blocco VP9 (anche un superframe). `None` se nessun fotogramma è da mostrare.
    pub fn decode(&mut self, frame: &[u8]) -> R<Option<Image>> {
        let mut show = false;
        for f in frames(frame)?.into_iter().filter(|f| !f.is_empty()) {
            show |= self.frame(f)?;
        }
        Ok(if show { self.rgba() } else { None })
    }

    /// Ultimo fotogramma mostrato in YUV 4:2:0 planare, ritagliato alla dimensione visibile.
    pub fn yuv420(&self) -> Option<Vec<u8>> {
        let f = self.out.as_ref()?;
        let mut o = Vec::new();
        for (k, p) in f.p.iter().enumerate() {
            let (w, h) = if k == 0 { (f.w, f.h) } else { (f.w.div_ceil(2), f.h.div_ceil(2)) };
            (0..h).for_each(|y| o.extend_from_slice(&p.d[y * p.s..y * p.s + w]));
        }
        Some(o)
    }

    /// RGBA (BT.601 ristretto, croma replicato come swscale).
    fn rgba(&self) -> Option<Image> {
        let f = self.out.as_ref()?;
        let clip = |v: i32| {
            (if v & !16383 == 0 {
                v >> 6
            } else if v < 0 {
                0
            } else {
                255
            }) as u32
        };
        let mut pixels = Vec::with_capacity(f.w * f.h);
        for y in 0..f.h {
            let (o, oc) = (y * f.p[0].s, (y / 2) * f.p[1].s);
            for x in 0..f.w {
                let (u, v) = (f.p[1].d[oc + x / 2] as i32, f.p[2].d[oc + x / 2] as i32);
                let yy = (19077 * f.p[0].d[o + x] as i32) >> 8;
                let r = clip(yy + ((26149 * v) >> 8) - 14234);
                let g = clip(yy - ((6419 * u) >> 8) - ((13320 * v) >> 8) + 8708);
                let bl = clip(yy + ((33050 * u) >> 8) - 17685);
                pixels.push(0xff00_0000 | r << 16 | g << 8 | bl);
            }
        }
        Some(Image { width: f.w as u32, height: f.h as u32, pixels })
    }

    /// Decodifica un fotogramma; ritorna `show_frame`.
    fn frame(&mut self, d: &[u8]) -> R<bool> {
        let mut b = Bits { d, p: 0 };
        if b.f(2)? != 2 {
            return Err(Corrupt);
        }
        let profile = b.f(1)? | b.f(1)? << 1;
        if profile != 0 {
            return Err(Unsupported);
        }
        if b.b()? {
            self.out = Some(self.refs[b.f(3)? as usize].clone().ok_or(Corrupt)?);
            return Ok(true);
        }
        let key = !b.b()?;
        let show = b.b()?;
        let er = b.b()?;
        let sync = |b: &mut Bits| -> R<()> {
            if b.f(24)? == 0x49_83_42 {
                Ok(())
            } else {
                Err(Corrupt)
            }
        };
        let size = |b: &mut Bits| -> R<(usize, usize)> { Ok((b.f(16)? as usize + 1, b.f(16)? as usize + 1)) };
        let (mut intra_only, mut reset, mut hp, mut interp) = (false, 0, false, 0);
        let (mut ri, mut bias) = ([0usize; 3], [false; 4]);
        let (refresh, (w, h)) = if key {
            sync(&mut b)?;
            if b.f(3)? == 7 {
                return Err(Unsupported);
            }
            b.f(1)?;
            (0xff, size(&mut b)?)
        } else {
            intra_only = !show && b.b()?;
            if !er {
                reset = b.f(2)?;
            }
            if intra_only {
                sync(&mut b)?;
                (b.f(8)?, size(&mut b)?)
            } else {
                let refresh = b.f(8)?;
                for i in 0..3 {
                    ri[i] = b.f(3)? as usize;
                    bias[i + 1] = b.b()?;
                }
                let mut s = None;
                for &i in &ri {
                    if b.b()? {
                        let f = self.refs[i].as_ref().ok_or(Corrupt)?;
                        s = Some((f.w, f.h));
                        break;
                    }
                }
                let s = match s {
                    Some(s) => s,
                    None => size(&mut b)?,
                };
                (refresh, s)
            }
        };
        if b.b()? {
            b.f(32)?;
        }
        if !key && !intra_only {
            hp = b.b()?;
            interp = if b.b()? { 4 } else { [1, 0, 2, 3][b.f(2)? as usize] };
        }
        if w * h > self.max {
            return Err(TooLarge);
        }
        let (mi_cols, mi_rows) = ((w + 7) >> 3, (h + 7) >> 3);
        let n = mi_cols * mi_rows;
        let same = (w, h) == (self.w, self.h);
        if !same {
            self.pseg = vec![0; n];
            self.mi = vec![Mi::default(); n];
            self.prev = vec![Mi::default(); n];
            (self.w, self.h) = (w, h);
        }
        let (refresh_ctx, parallel) = if er { (false, true) } else { (b.b()?, b.b()?) };
        let mut ci = b.f(2)? as usize;
        let intra = key || intra_only;
        if intra || er {
            self.seg.feat = Default::default();
            self.seg.abs = false;
            self.pseg.fill(0);
            (self.lf_ref, self.lf_mode) = ([1, 0, -1, -1], [0, 0]);
            if key || er || reset == 3 {
                *self.ctx = Default::default();
            } else if reset == 2 {
                self.ctx[ci] = Probs::default();
            }
            bias = [false; 4];
            ci = 0;
        }
        // filtro di anello
        let lvl = b.f(6)? as i32;
        let sharp = b.f(3)? as i32;
        let delta = b.b()?;
        if delta && b.b()? {
            for v in self.lf_ref.iter_mut().chain(self.lf_mode.iter_mut()) {
                if b.b()? {
                    *v = b.s(6)?;
                }
            }
        }
        // quantizzatori
        let q = b.f(8)? as i32;
        let (ydc, uvdc, uvac) = (b.opt(4)?, b.opt(4)?, b.opt(4)?);
        let lossless = q == 0 && ydc == 0 && uvdc == 0 && uvac == 0;
        // segmentazione
        let s = &mut self.seg;
        (s.on, s.map) = (b.b()?, false);
        if s.on {
            s.map = b.b()?;
            let p8 = |b: &mut Bits| -> R<u8> { Ok(if b.b()? { b.f(8)? as u8 } else { 255 }) };
            if s.map {
                for p in &mut s.tree {
                    *p = p8(&mut b)?;
                }
                s.temporal = b.b()?;
                for p in &mut s.pred {
                    *p = if s.temporal { p8(&mut b)? } else { 255 };
                }
            }
            if b.b()? {
                s.abs = b.b()?;
                for f in &mut s.feat {
                    for (k, f) in f.iter_mut().enumerate() {
                        *f = None;
                        if b.b()? {
                            let v = b.f([8, 6, 2, 0][k])? as i32;
                            *f = Some(if k < 2 && b.b()? { -v } else { v });
                        }
                    }
                }
            }
        }
        let seg = s.clone();
        // tile
        let sb = (mi_cols + 7) >> 3;
        let (mut lo, mut hi) = (0, 1);
        while (64 << lo) < sb {
            lo += 1;
        }
        while (sb >> hi) >= 4 {
            hi += 1;
        }
        let mut tcl = lo;
        while tcl < hi - 1 && b.b()? {
            tcl += 1;
        }
        let trl = if b.b()? { 1 + b.f(1)? } else { 0 };
        let hs = b.f(16)? as usize;
        if hs == 0 {
            return Err(Corrupt);
        }
        let start = b.p.div_ceil(8);
        let ch = d.get(start..start + hs).ok_or(Truncated)?;

        // intestazione compressa
        let mut p = self.ctx[ci].clone();
        let mut bd = Bool::new(ch);
        if bd.bit() {
            return Err(Corrupt);
        }
        let tx_mode = if lossless {
            0
        } else {
            let t = bd.lit(2) as u8;
            if t == 3 {
                3 + bd.bit() as u8
            } else {
                t
            }
        };
        if tx_mode == 4 {
            p.tx8.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.tx16.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.tx32.iter_mut().for_each(|p| upd_all(&mut bd, p));
        }
        for t in &mut p.coef[..=(tx_mode.min(3) as usize)] {
            if bd.bit() {
                for (k, c) in t.iter_mut().flatten().flatten().enumerate() {
                    let nc = if k % 6 == 0 { 3 } else { 6 };
                    c[..nc].iter_mut().for_each(|p| upd_all(&mut bd, p));
                }
            }
        }
        upd_all(&mut bd, &mut p.skip);
        let (mut ref_mode, mut fix, mut var) = (0, 0, [0, 0]);
        if !intra {
            p.inter.iter_mut().for_each(|p| upd_all(&mut bd, p));
            if interp == 4 {
                p.interp.iter_mut().for_each(|p| upd_all(&mut bd, p));
            }
            upd_all(&mut bd, &mut p.is_inter);
            if bias[2] != bias[1] || bias[3] != bias[1] {
                ref_mode = if !bd.bit() {
                    0
                } else if !bd.bit() {
                    1
                } else {
                    2
                };
                (fix, var) = if bias[1] == bias[2] {
                    (3, [1, 2])
                } else if bias[1] == bias[3] {
                    (2, [1, 3])
                } else {
                    (1, [2, 3])
                };
            }
            if ref_mode == 2 {
                upd_all(&mut bd, &mut p.comp);
            }
            if ref_mode != 1 {
                p.single.iter_mut().for_each(|p| upd_all(&mut bd, p));
            }
            if ref_mode != 0 {
                upd_all(&mut bd, &mut p.comp_ref);
            }
            p.ym.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.part.iter_mut().for_each(|p| upd_all(&mut bd, p));
            upd_mv(&mut bd, &mut p.joint);
            for m in &mut p.mv {
                upd_mv(&mut bd, core::slice::from_mut(&mut m.sign));
                upd_mv(&mut bd, &mut m.class);
                upd_mv(&mut bd, core::slice::from_mut(&mut m.c0));
                upd_mv(&mut bd, &mut m.bits);
            }
            for m in &mut p.mv {
                m.c0fr.iter_mut().for_each(|p| upd_mv(&mut bd, p));
                upd_mv(&mut bd, &mut m.fr);
            }
            if hp {
                for m in &mut p.mv {
                    upd_mv(&mut bd, core::slice::from_mut(&mut m.c0hp));
                    upd_mv(&mut bd, core::slice::from_mut(&mut m.hp));
                }
            }
        }

        // riferimenti e scale
        let mut refs: [Option<&Frame>; 3] = [None; 3];
        let mut scale = [(0, 0); 3];
        if !intra {
            for i in 0..3 {
                let f = self.refs[ri[i]].as_deref().ok_or(Corrupt)?;
                if 2 * w >= f.w && 2 * h >= f.h && w <= 16 * f.w && h <= 16 * f.h {
                    refs[i] = Some(f);
                    scale[i] = (((f.w as i64) << 14) / w as i64, ((f.h as i64) << 14) / h as i64);
                }
            }
            if refs.iter().all(|r| r.is_none()) {
                return Err(Corrupt);
            }
        }
        let mut dq = [[[0; 2]; 2]; 8];
        for (i, d) in dq.iter_mut().enumerate() {
            let qi = match seg.feat[i][0].filter(|_| seg.on) {
                Some(v) => if seg.abs { v } else { q + v }.clamp(0, 255),
                None => q,
            };
            let g = |t: &[i16; 256], dl: i32| t[(qi + dl).clamp(0, 255) as usize] as i32;
            *d = [[g(&DC_Q, ydc), g(&AC_Q, 0)], [g(&DC_Q, uvdc), g(&AC_Q, uvac)]];
        }
        let hdr = Hdr {
            intra,
            lossless,
            tx_mode,
            interp,
            hp,
            ref_mode,
            fix,
            var,
            bias,
            mi_cols,
            mi_rows,
            seg,
            dq,
            use_prev: !er && same && !self.last_intra_only && self.last_show && !self.last_key,
            scale,
        };

        // tile
        let mut cur = Frame::new(w, h);
        let mut cnt = Box::<Counts>::default();
        let mut t = Tile::new(&hdr, &p, &mut cnt, &mut self.mi, &self.prev, &self.pseg, &mut cur, refs);
        let mut data = &d[start + hs..];
        let off = |i: usize, l: u32, n: usize| (((i * ((n + 7) >> 3)) >> l) << 3).min(n);
        for r in 0..1usize << trl {
            for c in 0..1usize << tcl {
                let last = r + 1 == 1 << trl && c + 1 == 1 << tcl;
                let n = if last {
                    data.len()
                } else {
                    let n = data.get(..4).ok_or(Truncated)?.iter().fold(0, |v, &b| v << 8 | b as usize);
                    data = &data[4..];
                    n
                };
                t.b = Bool::new(data.get(..n).ok_or(Truncated)?);
                data = &data[n..];
                if t.b.bit() {
                    return Err(Corrupt);
                }
                (t.c0, t.c1) = (off(c, tcl, mi_cols), off(c + 1, tcl, mi_cols));
                t.rows(off(r, trl, mi_rows), off(r + 1, trl, mi_rows));
            }
        }
        if t.bad {
            return Err(Corrupt);
        }
        drop(t);
        if lvl > 0 {
            let mut lut = [[[0u8; 2]; 4]; 8];
            for (s, l) in lut.iter_mut().enumerate() {
                let mut v = lvl;
                if let Some(f) = hdr.seg.feat[s][1].filter(|_| hdr.seg.on) {
                    v = if hdr.seg.abs { f } else { v + f }.clamp(0, 63);
                }
                let sh = lvl >> 5;
                for (rf, l) in l.iter_mut().enumerate() {
                    for (m, l) in l.iter_mut().enumerate() {
                        *l = if !delta {
                            v
                        } else if rf == 0 {
                            v + (self.lf_ref[0] << sh)
                        } else {
                            v + (self.lf_ref[rf] << sh) + (self.lf_mode[m] << sh)
                        }
                        .clamp(0, 63) as u8;
                    }
                }
            }
            filter(&mut cur, &self.mi, &hdr, &lut, sharp);
        }

        // adattamento
        if !er && !parallel {
            let pre = &self.ctx[ci];
            let (sat, up) = (
                24,
                if intra {
                    112
                } else if self.last_key {
                    128
                } else {
                    112
                },
            );
            for t in 0..4 {
                for i in 0..2 {
                    for j in 0..2 {
                        for k in 0..6 {
                            for l in 0..6 {
                                let (c, e, pp) = (cnt.coef[t][i][j][k][l], cnt.eob[t][i][j][k][l], &pre.coef[t][i][j][k][l]);
                                let br = [[c[3], e - c[3]], [c[0], c[1] + c[2]], [c[1], c[2]]];
                                for m in 0..3 {
                                    p.coef[t][i][j][k][l][m] = merge(pp[m], br[m], sat, up);
                                }
                            }
                        }
                    }
                }
            }
            if !intra {
                for i in 0..4 {
                    p.is_inter[i] = mrg(pre.is_inter[i], cnt.is_inter[i]);
                }
                for i in 0..5 {
                    p.comp[i] = mrg(pre.comp[i], cnt.comp[i]);
                    p.comp_ref[i] = mrg(pre.comp_ref[i], cnt.comp_ref[i]);
                    for j in 0..2 {
                        p.single[i][j] = mrg(pre.single[i][j], cnt.single[i][j]);
                    }
                }
                for i in 0..7 {
                    tree(&INTER_TREE, 0, &pre.inter[i], &cnt.inter[i], &mut p.inter[i]);
                }
                for i in 0..4 {
                    tree(&INTRA_TREE, 0, &pre.ym[i], &cnt.ym[i], &mut p.ym[i]);
                }
                for i in 0..10 {
                    tree(&INTRA_TREE, 0, &pre.uvm[i], &cnt.uvm[i], &mut p.uvm[i]);
                }
                for i in 0..16 {
                    tree(&PART_TREE, 0, &pre.part[i], &cnt.part[i], &mut p.part[i]);
                }
                if interp == 4 {
                    for i in 0..4 {
                        tree(&INTERP_TREE, 0, &pre.interp[i], &cnt.interp[i], &mut p.interp[i]);
                    }
                }
                if tx_mode == 4 {
                    for i in 0..2 {
                        tree(TX_TREE[1], 0, &pre.tx8[i], &cnt.tx8[i], &mut p.tx8[i]);
                        tree(TX_TREE[2], 0, &pre.tx16[i], &cnt.tx16[i], &mut p.tx16[i]);
                        tree(TX_TREE[3], 0, &pre.tx32[i], &cnt.tx32[i], &mut p.tx32[i]);
                    }
                }
                for i in 0..3 {
                    p.skip[i] = mrg(pre.skip[i], cnt.skip[i]);
                }
                tree(&JOINT_TREE, 0, &pre.joint, &cnt.joint, &mut p.joint);
                for i in 0..2 {
                    let (m, c, q) = (&mut p.mv[i], &cnt.mv[i], &pre.mv[i]);
                    m.sign = mrg(q.sign, c.sign);
                    tree(&CLASS_TREE, 0, &q.class, &c.class, &mut m.class);
                    m.c0 = mrg(q.c0, c.c0);
                    for j in 0..10 {
                        m.bits[j] = mrg(q.bits[j], c.bits[j]);
                    }
                    for j in 0..2 {
                        tree(&FR_TREE, 0, &q.c0fr[j], &c.c0fr[j], &mut m.c0fr[j]);
                    }
                    tree(&FR_TREE, 0, &q.fr, &c.fr, &mut m.fr);
                    if hp {
                        m.c0hp = mrg(q.c0hp, c.c0hp);
                        m.hp = mrg(q.hp, c.hp);
                    }
                }
            }
        }
        if refresh_ctx {
            self.ctx[ci] = p;
        }
        if hdr.seg.on && hdr.seg.map {
            for (s, m) in self.pseg.iter_mut().zip(&self.mi) {
                *s = m.seg;
            }
        }
        let cur = Rc::new(cur);
        for (i, r) in self.refs.iter_mut().enumerate() {
            if refresh >> i & 1 == 1 {
                *r = Some(cur.clone());
            }
        }
        core::mem::swap(&mut self.mi, &mut self.prev);
        (self.last_show, self.last_intra_only, self.last_key) = (show, intra_only, key);
        if show {
            self.out = Some(cur);
        }
        Ok(show)
    }
}

/// Filtro di anello del fotogramma, superblocco per superblocco, a tratti di 8 campioni.
fn filter(f: &mut Frame, mi: &[Mi], h: &Hdr, lut: &[[[u8; 2]; 4]; 8], sharp: i32) {
    let (rows, cols) = (h.mi_rows, h.mi_cols);
    for row in (0..rows).step_by(8) {
        for col in (0..cols).step_by(8) {
            for pl in 0..3 {
                let ss = (pl > 0) as usize;
                let p = &mut f.p[pl];
                for pass in 0..2 {
                    for edge in 0..16 >> ss {
                        for sg in 0..8 >> ss {
                            let (x, y) = if pass == 0 {
                                (col * 8 + edge * (4 << ss), row * 8 + ((sg * 8) << ss))
                            } else {
                                (col * 8 + ((sg * 8) << ss), row * 8 + edge * (4 << ss))
                            };
                            if x >= 8 * cols || y >= 8 * rows || (pass == 0 && x == 0) || (pass == 1 && y == 0) {
                                continue;
                            }
                            let m = &mi[(((y >> 3) >> ss) << ss) * cols + (((x >> 3) >> ss) << ss)];
                            let sz = m.sz as usize;
                            let tx = if pl > 0 { uv_tx(sz, m.tx) } else { m.tx as usize };
                            let sbs = if ss == 1 { sz.max(6) } else { sz };
                            let blk = if pass == 0 { x % (8 * n8(N4W[sbs])) == 0 } else { y % (8 * n8(N4H[sbs])) == 0 };
                            let txe = !(pass == 1 && ss == 1 && cols & 1 == 1 && edge & 1 == 1 && x + 8 >= cols * 8) && edge % (1 << tx) == 0;
                            if !(blk || (txe && (m.rf[0] == 0 || !m.skip))) {
                                continue;
                            }
                            let base = if tx == 0 && edge % 8 == 0 { 1 } else { tx.min(2) };
                            let last = if pass == 0 { x >> 3 == cols - 1 } else { y >> 3 == rows - 1 };
                            let fs = if ss == 1 && base == 2 && last { 1 } else { base };
                            let lvl = lut[m.seg as usize][m.rf[0] as usize][(m.mode >= 10 && m.mode != 12) as usize] as i32;
                            if lvl == 0 {
                                continue;
                            }
                            let sh = if sharp > 4 { 2 } else { (sharp > 0) as i32 };
                            let lim = if sharp > 0 { (lvl >> sh).clamp(1, 9 - sharp) } else { (lvl >> sh).max(1) };
                            let (px, py) = (x >> ss, y >> ss);
                            let (st, along) = if pass == 0 { (1, p.s) } else { (p.s, 1) };
                            for k in 0..8 {
                                samples(&mut p.d, py * p.s + px + k * along, st, lim, 2 * (lvl + 2) + lim, lvl >> 4, fs);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Filtra un campione del bordo in `o` (`st`: passo perpendicolare al bordo).
fn samples(d: &mut [u8], o: usize, st: usize, lim: i32, blim: i32, thr: i32, fs: usize) {
    let g = |d: &[u8], k: isize| d[(o as isize + k * st as isize) as usize] as i32;
    let (p3, p2, p1, p0, q0, q1, q2, q3) = (g(d, -4), g(d, -3), g(d, -2), g(d, -1), g(d, 0), g(d, 1), g(d, 2), g(d, 3));
    if (p3 - p2).abs() > lim
        || (p2 - p1).abs() > lim
        || (p1 - p0).abs() > lim
        || (q1 - q0).abs() > lim
        || (q2 - q1).abs() > lim
        || (q3 - q2).abs() > lim
        || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > blim
    {
        return;
    }
    let flat = |d: &[u8], a: isize| (a..a + 3).all(|k| (g(d, -k - 1) - p0).abs() <= 1 && (g(d, k) - q0).abs() <= 1);
    let n = if fs == 0 || !flat(d, 1) {
        0
    } else if fs == 1 || !flat(d, 4) || (g(d, -8) - p0).abs() > 1 || (g(d, 7) - q0).abs() > 1 {
        3
    } else {
        7
    };
    if n == 0 {
        let hev = (p1 - p0).abs() > thr || (q1 - q0).abs() > thr;
        let c = |v: i32| v.clamp(-128, 127);
        let (ps1, ps0, qs0, qs1) = (p1 - 128, p0 - 128, q0 - 128, q1 - 128);
        let f = c(if hev { c(ps1 - qs1) } else { 0 } + 3 * (qs0 - ps0));
        let (f1, f2) = (c(f + 4) >> 3, c(f + 3) >> 3);
        let mut put = |k: isize, v: i32| d[(o as isize + k * st as isize) as usize] = (c(v) + 128) as u8;
        put(0, qs0 - f1);
        put(-1, ps0 + f2);
        if !hev {
            let f = (f1 + 1) >> 1;
            put(1, qs1 - f);
            put(-2, ps1 + f);
        }
        return;
    }
    let n = n as isize;
    let lg = if n == 3 { 3 } else { 4 };
    let v: [i32; 16] = core::array::from_fn(|i| if (i as isize) < 2 * n + 2 { g(d, i as isize - n - 1) } else { 0 });
    let at = |k: isize| v[(k.clamp(-(n + 1), n) + n + 1) as usize];
    let mut out = [0i32; 16];
    for i in -n..n {
        out[(i + n) as usize] = (at(i) + (-n..=n).map(|j| at(i + j)).sum::<i32>() + (1 << (lg - 1))) >> lg;
    }
    for i in -n..n {
        d[(o as isize + i * st as isize) as usize] = out[(i + n) as usize] as u8;
    }
}
