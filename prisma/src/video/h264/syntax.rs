//! Sintassi di H.264 sopra i macroblocchi: lettore di bit, SPS, PPS e intestazione di fetta.
use super::tab::{DEF4, DEF8, ZIGZAG8};
use crate::{Error, Result};
use alloc::vec::Vec;

pub const ZIGZAG4: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

/// Toglie i byte di prevenzione dell'emulazione (00 00 03 → 00 00).
pub fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(nal.len());
    let mut z = 0;
    for &b in nal {
        if z >= 2 && b == 3 {
            z = 0;
            continue;
        }
        z = if b == 0 { z + 1 } else { 0 };
        v.push(b);
    }
    v
}

/// Lettore di bit con codici Exp-Golomb.
pub struct Bits<'a> {
    pub d: &'a [u8],
    pub pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(d: &'a [u8]) -> Bits<'a> {
        Bits { d, pos: 0 }
    }
    pub fn left(&self) -> isize {
        (self.d.len() * 8) as isize - self.pos as isize
    }
    #[inline]
    pub fn bit(&mut self) -> u32 {
        let b = self.d.get(self.pos >> 3).map_or(0, |x| (x >> (7 - (self.pos & 7))) & 1);
        self.pos += 1;
        b as u32
    }
    #[inline]
    pub fn bits(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.pos += n as usize;
        v
    }
    /// I prossimi `n` bit (fino a 32), senza consumarli. Oltre la fine arrivano zeri.
    #[inline]
    pub fn peek(&self, n: u32) -> u32 {
        let a = self.pos >> 3;
        let w = match self.d.get(a..a + 8) {
            Some(b) => u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            None => (0..8).fold(0, |v, i| v << 8 | self.d.get(a + i).map_or(0, |x| *x as u64)),
        };
        ((w << (self.pos & 7)) >> 32 >> (32 - n.min(32))) as u32
    }
    pub fn flag(&mut self) -> bool {
        self.bit() != 0
    }
    pub fn ue(&mut self) -> Result<u32> {
        let mut z = 0;
        while self.bit() == 0 {
            z += 1;
            if z > 31 || self.left() < 0 {
                return Err(Error::Corrupt);
            }
        }
        Ok(((1u64 << z) - 1 + self.bits(z) as u64) as u32)
    }
    pub fn se(&mut self) -> Result<i32> {
        let k = self.ue()? as i64;
        Ok(if k & 1 == 1 { (k + 1) / 2 } else { -(k / 2) } as i32)
    }
    /// Altri dati prima del bit di arresto (more_rbsp_data).
    pub fn more_data(&self) -> bool {
        let total = self.d.len() * 8;
        let mut last = total;
        while last > 0 {
            let b = self.d[(last - 1) >> 3] >> (7 - ((last - 1) & 7)) & 1;
            if b == 1 {
                break;
            }
            last -= 1;
        }
        // `last` è la posizione (1-based) del bit di arresto
        last > 0 && self.pos < last - 1
    }
    pub fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sps {
    pub id: u32,
    pub profile: u8,
    pub chroma_format: u32,
    pub bit_depth: u32,
    pub log2_max_frame_num: u32,
    pub poc_type: u32,
    pub log2_max_poc_lsb: u32,
    pub delta_pic_order_always_zero: bool,
    pub offset_non_ref: i32,
    pub offset_top_to_bottom: i32,
    pub offset_ref_frame: Vec<i32>,
    pub max_num_ref_frames: u32,
    pub gaps_allowed: bool,
    pub mbw: u32,
    pub mbh: u32,
    pub frame_mbs_only: bool,
    pub direct_8x8_inference: bool,
    pub crop: [u32; 4],
    /// Liste di scala 4×4 (6) e 8×8 (2) in ordine raster, già completate; `None` = piatte.
    pub scaling: Option<([[u8; 16]; 6], [[u8; 64]; 2])>,
}

fn scaling_list(b: &mut Bits, size: usize, out: &mut [u8]) -> Result<bool> {
    // true se si usa la lista predefinita
    let (mut last, mut next) = (8i32, 8i32);
    let mut use_default = false;
    let zz: &[u8] = if size == 16 { &ZIGZAG4 } else { &ZIGZAG8 };
    for j in 0..size {
        if next != 0 {
            let d = b.se()?;
            next = (last + d + 256) & 255;
            use_default = j == 0 && next == 0;
        }
        let v = if next == 0 { last } else { next };
        out[zz[j] as usize] = v as u8;
        last = v;
    }
    Ok(use_default)
}

/// Legge le liste di scala di SPS o PPS. `fallback` sono le liste da cui si ricade quando una non c'è
/// (quelle dell'SPS per il PPS, `None` = regole di default A dell'SPS).
fn scaling_matrices(b: &mut Bits, n8: usize, fallback: Option<&([[u8; 16]; 6], [[u8; 64]; 2])>) -> Result<([[u8; 16]; 6], [[u8; 64]; 2])> {
    let mut l4 = [[16u8; 16]; 6];
    let mut l8 = [[16u8; 64]; 2];
    let total = 6 + n8;
    for i in 0..total {
        let present = b.flag();
        if i < 6 {
            let def = &DEF4[if i < 3 { 0 } else { 1 }];
            // la voce d'avvio (0 e 3) ricade sul predefinito o sull'SPS; le altre sulla lista precedente
            let fb: [u8; 16] = if i == 0 || i == 3 {
                match fallback {
                    Some(f) => f.0[i],
                    None => *def,
                }
            } else {
                l4[i - 1]
            };
            if present {
                let mut t = [0u8; 16];
                if scaling_list(b, 16, &mut t)? {
                    t = *def;
                }
                l4[i] = t;
            } else {
                l4[i] = fb;
            }
        } else {
            let k8 = i - 6;
            let def = &DEF8[k8 & 1];
            let fb: [u8; 64] = if k8 < 2 {
                match fallback {
                    Some(f) => f.1[k8],
                    None => *def,
                }
            } else {
                l8[k8 - 2]
            };
            if present {
                let mut t = [0u8; 64];
                if scaling_list(b, 64, &mut t)? {
                    t = *def;
                }
                l8[k8] = t;
            } else {
                l8[k8] = fb;
            }
        }
    }
    Ok((l4, l8))
}

impl Sps {
    pub fn parse(rbsp: &[u8]) -> Result<Sps> {
        let mut b = Bits::new(rbsp);
        let profile = b.bits(8) as u8;
        b.bits(8);
        b.bits(8);
        let mut s = Sps { id: b.ue()?, profile, chroma_format: 1, bit_depth: 8, ..Default::default() };
        if s.id > 31 {
            return Err(Error::Corrupt);
        }
        if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
            s.chroma_format = b.ue()?;
            if s.chroma_format == 3 {
                b.bit();
            }
            let (bl, bc) = (b.ue()?, b.ue()?);
            s.bit_depth = 8 + bl;
            if bl != bc {
                return Err(Error::Unsupported);
            }
            b.bit();
            if b.flag() {
                let n8 = if s.chroma_format != 3 { 2 } else { 6 };
                if n8 > 2 {
                    return Err(Error::Unsupported);
                }
                s.scaling = Some(scaling_matrices(&mut b, n8, None)?);
            }
        }
        if s.chroma_format != 1 || s.bit_depth != 8 {
            return Err(Error::Unsupported);
        }
        s.log2_max_frame_num = b.ue()? + 4;
        s.poc_type = b.ue()?;
        match s.poc_type {
            0 => s.log2_max_poc_lsb = b.ue()? + 4,
            1 => {
                s.delta_pic_order_always_zero = b.flag();
                s.offset_non_ref = b.se()?;
                s.offset_top_to_bottom = b.se()?;
                let n = b.ue()?;
                if n > 255 {
                    return Err(Error::Corrupt);
                }
                for _ in 0..n {
                    s.offset_ref_frame.push(b.se()?);
                }
            }
            2 => {}
            _ => return Err(Error::Corrupt),
        }
        s.max_num_ref_frames = b.ue()?;
        s.gaps_allowed = b.flag();
        s.mbw = b.ue()? + 1;
        s.mbh = b.ue()? + 1;
        s.frame_mbs_only = b.flag();
        if !s.frame_mbs_only {
            // interlacciato (PAFF/MBAFF)
            return Err(Error::Unsupported);
        }
        s.direct_8x8_inference = b.flag();
        if b.flag() {
            for c in s.crop.iter_mut() {
                *c = b.ue()?;
            }
        }
        if s.crop.iter().any(|&c| c > 16384) || (s.crop[0] + s.crop[1]) * 2 >= s.mbw * 16 || (s.crop[2] + s.crop[3]) * 2 >= s.mbh * 16 {
            return Err(Error::Corrupt);
        }
        if s.mbw > 512 || s.mbh > 512 || s.mbw * s.mbh > 139264 || s.log2_max_frame_num > 16 || s.log2_max_poc_lsb > 16 || s.max_num_ref_frames > 16 || b.left() < 0 {
            return Err(Error::Corrupt);
        }
        Ok(s)
    }

    /// Dimensioni dell'immagine dopo il ritaglio.
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = (self.mbw * 16, self.mbh * 16);
        let (cl, cr, ct, cb) = (self.crop[0] * 2, self.crop[1] * 2, self.crop[2] * 2, self.crop[3] * 2);
        (w.saturating_sub(cl + cr).max(2), h.saturating_sub(ct + cb).max(2))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Pps {
    pub id: u32,
    pub sps: u32,
    pub cabac: bool,
    pub bottom_field_poc: bool,
    pub num_ref_idx: [u32; 2],
    pub weighted_pred: bool,
    pub weighted_bipred: u32,
    pub init_qp: i32,
    pub chroma_qp_offset: [i32; 2],
    pub deblock_control: bool,
    pub constrained_intra: bool,
    pub redundant_pic_cnt: bool,
    pub transform8x8: bool,
    pub scaling: Option<([[u8; 16]; 6], [[u8; 64]; 2])>,
}

impl Pps {
    pub fn parse(rbsp: &[u8], sps: &dyn Fn(u32) -> Option<Sps>) -> Result<Pps> {
        let mut b = Bits::new(rbsp);
        let mut p = Pps { id: b.ue()?, sps: b.ue()?, ..Default::default() };
        if p.id > 255 || p.sps > 31 {
            return Err(Error::Corrupt);
        }
        p.cabac = b.flag();
        p.bottom_field_poc = b.flag();
        if b.ue()? > 0 {
            // gruppi di fette (FMO)
            return Err(Error::Unsupported);
        }
        p.num_ref_idx = [b.ue()? + 1, b.ue()? + 1];
        p.weighted_pred = b.flag();
        p.weighted_bipred = b.bits(2);
        p.init_qp = 26 + b.se()?;
        b.se()?;
        p.chroma_qp_offset[0] = b.se()?;
        p.chroma_qp_offset[1] = p.chroma_qp_offset[0];
        p.deblock_control = b.flag();
        p.constrained_intra = b.flag();
        p.redundant_pic_cnt = b.flag();
        if b.more_data() {
            p.transform8x8 = b.flag();
            if b.flag() {
                let sp = sps(p.sps);
                let n8 = if p.transform8x8 { 2 } else { 0 };
                let fb = sp.as_ref().and_then(|s| s.scaling.as_ref());
                // senza matrici nell'SPS, le liste assenti ricadono sui predefiniti (regola A)
                p.scaling = Some(scaling_matrices(&mut b, n8, fb)?);
            }
            p.chroma_qp_offset[1] = b.se()?;
        }
        if p.num_ref_idx[0] > 32 || p.num_ref_idx[1] > 32 || b.left() < 0 {
            return Err(Error::Corrupt);
        }
        Ok(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SliceType {
    #[default]
    P,
    B,
    I,
}

#[derive(Clone, Copy, Debug)]
pub struct Mmco {
    pub op: u32,
    pub a: u32,
    pub b: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Weights {
    pub luma_log2: u32,
    pub chroma_log2: u32,
    /// [lista][indice] = (peso, scarto) per Y, Cb, Cr; `None` = predefinito.
    pub w: [Vec<Option<[(i32, i32); 3]>>; 2],
}

#[derive(Clone, Debug, Default)]
pub struct SliceHeader {
    pub first_mb: u32,
    pub kind: SliceType,
    pub pps: u32,
    pub frame_num: u32,
    pub idr: bool,
    pub nal_ref_idc: u8,
    pub idr_pic_id: u32,
    pub poc_lsb: u32,
    pub delta_poc_bottom: i32,
    pub delta_poc: [i32; 2],
    pub redundant_pic_cnt: u32,
    pub direct_spatial: bool,
    pub num_ref_idx: [usize; 2],
    pub reorder: [Vec<(u32, u32)>; 2],
    pub weights: Option<Weights>,
    pub no_output_prior: bool,
    pub long_term_ref: bool,
    pub adaptive_marking: bool,
    pub mmco: Vec<Mmco>,
    pub cabac_init_idc: u32,
    pub qp: i32,
    pub deblock_idc: u32,
    pub alpha_off: i32,
    pub beta_off: i32,
    /// Posizione del primo bit dei dati di fetta (nel RBSP).
    pub data_pos: usize,
}

impl SliceHeader {
    pub fn parse(rbsp: &[u8], nal_type: u8, nal_ref_idc: u8, sps_of: &dyn Fn(u32) -> Option<(Sps, Pps)>) -> Result<(SliceHeader, Sps, Pps)> {
        let mut b = Bits::new(rbsp);
        let mut h = SliceHeader { idr: nal_type == 5, nal_ref_idc, ..Default::default() };
        h.first_mb = b.ue()?;
        let t = b.ue()? % 5;
        h.kind = match t {
            0 => SliceType::P,
            1 => SliceType::B,
            2 => SliceType::I,
            _ => return Err(Error::Unsupported),
        };
        h.pps = b.ue()?;
        let (sps, pps) = sps_of(h.pps).ok_or(Error::Corrupt)?;
        h.frame_num = b.bits(sps.log2_max_frame_num);
        if h.idr {
            h.idr_pic_id = b.ue()?;
        }
        if sps.poc_type == 0 {
            h.poc_lsb = b.bits(sps.log2_max_poc_lsb);
            if pps.bottom_field_poc {
                h.delta_poc_bottom = b.se()?;
            }
        }
        if sps.poc_type == 1 && !sps.delta_pic_order_always_zero {
            h.delta_poc[0] = b.se()?;
            if pps.bottom_field_poc {
                h.delta_poc[1] = b.se()?;
            }
        }
        if pps.redundant_pic_cnt {
            h.redundant_pic_cnt = b.ue()?;
        }
        if h.kind == SliceType::B {
            h.direct_spatial = b.flag();
        }
        h.num_ref_idx = [pps.num_ref_idx[0] as usize, pps.num_ref_idx[1] as usize];
        if h.kind != SliceType::I {
            if b.flag() {
                h.num_ref_idx[0] = b.ue()? as usize + 1;
                if h.kind == SliceType::B {
                    h.num_ref_idx[1] = b.ue()? as usize + 1;
                }
            }
            if h.num_ref_idx[0] > 32 || h.num_ref_idx[1] > 32 {
                return Err(Error::Corrupt);
            }
            for l in 0..if h.kind == SliceType::B { 2 } else { 1 } {
                if b.flag() {
                    loop {
                        let idc = b.ue()?;
                        if idc == 3 {
                            break;
                        }
                        if idc > 3 || h.reorder[l].len() > 64 {
                            return Err(Error::Corrupt);
                        }
                        h.reorder[l].push((idc, b.ue()?));
                    }
                }
            }
        }
        if (pps.weighted_pred && h.kind == SliceType::P) || (pps.weighted_bipred == 1 && h.kind == SliceType::B) {
            let mut w = Weights { luma_log2: b.ue()?, chroma_log2: b.ue()?, ..Default::default() };
            if w.luma_log2 > 7 || w.chroma_log2 > 7 {
                return Err(Error::Corrupt);
            }
            for l in 0..if h.kind == SliceType::B { 2 } else { 1 } {
                for _ in 0..h.num_ref_idx[l] {
                    let mut e = [(1 << w.luma_log2, 0), (1 << w.chroma_log2, 0), (1 << w.chroma_log2, 0)];
                    let mut any = false;
                    if b.flag() {
                        e[0] = (b.se()?, b.se()?);
                        any = true;
                    }
                    if b.flag() {
                        e[1] = (b.se()?, b.se()?);
                        e[2] = (b.se()?, b.se()?);
                        any = true;
                    }
                    w.w[l].push(any.then_some(e));
                }
            }
            h.weights = Some(w);
        }
        if nal_ref_idc != 0 {
            if h.idr {
                h.no_output_prior = b.flag();
                h.long_term_ref = b.flag();
            } else if b.flag() {
                h.adaptive_marking = true;
                loop {
                    let op = b.ue()?;
                    if op == 0 {
                        break;
                    }
                    if op > 6 || h.mmco.len() > 64 {
                        return Err(Error::Corrupt);
                    }
                    let m = match op {
                        1 | 2 | 4 | 6 => Mmco { op, a: b.ue()?, b: 0 },
                        3 => Mmco { op, a: b.ue()?, b: b.ue()? },
                        _ => Mmco { op, a: 0, b: 0 },
                    };
                    h.mmco.push(m);
                }
            }
        }
        if pps.cabac && h.kind != SliceType::I {
            h.cabac_init_idc = b.ue()?;
            if h.cabac_init_idc > 2 {
                return Err(Error::Corrupt);
            }
        }
        h.qp = pps.init_qp + b.se()?;
        if !(0..=51).contains(&h.qp) {
            return Err(Error::Corrupt);
        }
        if pps.deblock_control {
            h.deblock_idc = b.ue()?;
            if h.deblock_idc != 1 {
                h.alpha_off = b.se()? * 2;
                h.beta_off = b.se()? * 2;
            }
        }
        if b.left() < 0 {
            return Err(Error::Eof);
        }
        h.data_pos = b.pos;
        Ok((h, sps, pps))
    }
}
