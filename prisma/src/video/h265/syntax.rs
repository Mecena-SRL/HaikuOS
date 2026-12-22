//! Sintassi di H.265 sopra i CTU: SPS, PPS e intestazione di fetta.
use super::tab::{DEF_INTER, DEF_INTRA};
use crate::video::h264::syntax::Bits;
use crate::{Error, Result};
use alloc::vec::Vec;

fn ceil_log2(n: u32) -> u32 {
    if n <= 1 {
        0
    } else {
        32 - (n - 1).leading_zeros()
    }
}

/// Scansioni (x, y) di un blocco di lato 2^log2: 0 = diagonale, 1 = orizzontale, 2 = verticale.
pub fn scan(log2: u32, kind: usize) -> Vec<(u8, u8)> {
    let n = 1usize << log2;
    let mut v = Vec::with_capacity(n * n);
    match kind {
        0 => {
            let (mut x, mut y) = (0i32, 0i32);
            while v.len() < n * n {
                while y >= 0 {
                    if (x as usize) < n && (y as usize) < n {
                        v.push((x as u8, y as u8));
                    }
                    y -= 1;
                    x += 1;
                }
                y = x;
                x = 0;
            }
        }
        1 => {
            for y in 0..n {
                for x in 0..n {
                    v.push((x as u8, y as u8));
                }
            }
        }
        _ => {
            for x in 0..n {
                for y in 0..n {
                    v.push((x as u8, y as u8));
                }
            }
        }
    }
    v
}

/// Insieme di immagini di riferimento a breve termine: (delta POC, usata dall'immagine corrente).
#[derive(Clone, Debug, Default)]
pub struct Rps {
    pub s0: Vec<(i32, bool)>,
    pub s1: Vec<(i32, bool)>,
}

fn parse_rps(b: &mut Bits, idx: usize, sets: &[Rps], in_slice: bool) -> Result<Rps> {
    let inter = idx != 0 && b.flag();
    if inter {
        let delta_idx = if in_slice { b.ue()? as usize + 1 } else { 1 };
        if delta_idx > idx {
            return Err(Error::Corrupt);
        }
        let sign = b.bit() as i32;
        let abs = b.ue()? as i32 + 1;
        let delta = (1 - 2 * sign) * abs;
        let r = &sets[idx - delta_idx];
        let (nn, np) = (r.s0.len(), r.s1.len());
        let mut used = alloc::vec![false; nn + np + 1];
        let mut usedelta = alloc::vec![true; nn + np + 1];
        for j in 0..=nn + np {
            used[j] = b.flag();
            if !used[j] {
                usedelta[j] = b.flag();
            }
        }
        let mut o = Rps::default();
        for j in (0..np).rev() {
            let d = r.s1[j].0 + delta;
            if d < 0 && usedelta[nn + j] {
                o.s0.push((d, used[nn + j]));
            }
        }
        if delta < 0 && usedelta[nn + np] {
            o.s0.push((delta, used[nn + np]));
        }
        for j in 0..nn {
            let d = r.s0[j].0 + delta;
            if d < 0 && usedelta[j] {
                o.s0.push((d, used[j]));
            }
        }
        for j in (0..nn).rev() {
            let d = r.s0[j].0 + delta;
            if d > 0 && usedelta[j] {
                o.s1.push((d, used[j]));
            }
        }
        if delta > 0 && usedelta[nn + np] {
            o.s1.push((delta, used[nn + np]));
        }
        for j in 0..np {
            let d = r.s1[j].0 + delta;
            if d > 0 && usedelta[nn + j] {
                o.s1.push((d, used[nn + j]));
            }
        }
        Ok(o)
    } else {
        let nn = b.ue()? as usize;
        let np = b.ue()? as usize;
        if nn > 16 || np > 16 {
            return Err(Error::Corrupt);
        }
        let mut o = Rps::default();
        let mut p = 0;
        for _ in 0..nn {
            p -= b.ue()? as i32 + 1;
            o.s0.push((p, b.flag()));
        }
        p = 0;
        for _ in 0..np {
            p += b.ue()? as i32 + 1;
            o.s1.push((p, b.flag()));
        }
        Ok(o)
    }
}

/// Liste di scala: [dimensione 4/8/16/32][matrice 0..6] -> coefficienti in ordine raster
/// (lato × lato). Per 16 e 32 il valore DC è già messo in posizione 0.
#[derive(Clone, Debug)]
pub struct Scaling {
    pub m: [[Vec<u8>; 6]; 4],
}

impl Scaling {
    pub fn default_lists() -> Scaling {
        let mk = |size: usize, intra: bool| -> Vec<u8> {
            if size == 0 {
                return alloc::vec![16u8; 16];
            }
            let src = if intra { &DEF_INTRA } else { &DEF_INTER };
            expand(&src[..], size)
        };
        let m = core::array::from_fn(|s| core::array::from_fn(|i| mk(s, i < 3)));
        Scaling { m }
    }

    fn parse(b: &mut Bits) -> Result<Scaling> {
        let mut sc = Scaling::default_lists();
        // elenchi in ordine di scansione, prima dell'espansione
        let mut lists: [[Vec<u8>; 6]; 4] = Default::default();
        let mut dc = [[16u8; 6]; 4];
        for s in 0..4 {
            let step = if s == 3 { 3 } else { 1 };
            let mut mi = 0;
            while mi < 6 {
                let n = if s == 0 { 16 } else { 64 };
                if !b.flag() {
                    let d = b.ue()? as usize * step;
                    if d > mi {
                        return Err(Error::Corrupt);
                    }
                    if d == 0 {
                        // predefinita
                        lists[s][mi] = Vec::new();
                        dc[s][mi] = 16;
                    } else {
                        lists[s][mi] = lists[s][mi - d].clone();
                        dc[s][mi] = dc[s][mi - d];
                    }
                } else {
                    let mut next = 8i32;
                    if s > 1 {
                        next = b.se()? + 8;
                        dc[s][mi] = next as u8;
                    }
                    let mut l = Vec::with_capacity(n);
                    for _ in 0..n {
                        next = (next + b.se()? + 256) & 255;
                        l.push(next as u8);
                    }
                    lists[s][mi] = l;
                }
                mi += step;
            }
        }
        for s in 0..4 {
            for mi in 0..6 {
                if s == 3 && mi % 3 != 0 {
                    // 4:2:0 non usa 32×32 cromatico: si ricava dal 16×16 per completezza
                    sc.m[3][mi] = sc.m[3][mi / 3 * 3].clone();
                    continue;
                }
                let l = &lists[s][mi];
                if l.is_empty() {
                    continue; // resta la predefinita
                }
                let sc_idx = if s == 0 { 2 } else { 3 };
                let sz = 4usize << s;
                let order = scan(sc_idx, 0);
                let base = if s == 0 { 4 } else { 8 };
                let mut r = alloc::vec![0u8; sz * sz];
                let k = sz / base;
                for (i, &(x, y)) in order.iter().enumerate() {
                    for yy in 0..k {
                        for xx in 0..k {
                            r[(y as usize * k + yy) * sz + x as usize * k + xx] = l[i];
                        }
                    }
                }
                if s > 1 {
                    r[0] = dc[s][mi];
                }
                sc.m[s][mi] = r;
            }
        }
        Ok(sc)
    }
}

fn expand(src: &[u8], size: usize) -> Vec<u8> {
    // src: 8×8 raster; size 1 = 8, 2 = 16, 3 = 32
    let sz = 4usize << size;
    let k = sz / 8;
    let mut r = alloc::vec![0u8; sz * sz];
    for y in 0..sz {
        for x in 0..sz {
            r[y * sz + x] = src[(y / k) * 8 + x / k];
        }
    }
    r
}

#[derive(Clone, Debug, Default)]
pub struct Sps {
    pub id: u32,
    pub w: u32,
    pub h: u32,
    pub crop: [u32; 4], // sx, dx, alto, basso (campioni luma)
    pub log2_max_poc_lsb: u32,
    pub min_cb_log2: u32,
    pub ctb_log2: u32,
    pub min_tb_log2: u32,
    pub max_tb_log2: u32,
    pub depth_inter: u32,
    pub depth_intra: u32,
    pub scaling_enabled: bool,
    pub scaling: Option<Scaling>,
    pub amp: bool,
    pub sao: bool,
    pub pcm: bool,
    pub pcm_bits: [u32; 2],
    pub pcm_min_log2: u32,
    pub pcm_max_log2: u32,
    pub pcm_loop_filter_disabled: bool,
    pub rps: Vec<Rps>,
    pub long_term_present: bool,
    pub lt_poc_lsb: Vec<u32>,
    pub lt_used: Vec<bool>,
    pub temporal_mvp: bool,
    pub strong_intra: bool,
    pub full_range: bool,
    pub matrix: u8,
    pub max_dec: u32,
}

impl Sps {
    pub fn parse(rbsp: &[u8]) -> Result<Sps> {
        let mut b = Bits::new(rbsp);
        let mut s = Sps::default();
        b.bits(4);
        let max_sub = b.bits(3);
        b.bit();
        // profile_tier_level
        b.bits(2);
        b.bit();
        let profile = b.bits(5);
        let compat = b.bits(32);
        b.bits(16);
        b.bits(16);
        b.bits(16);
        b.bits(8);
        let _ = (profile, compat);
        let mut sp = [false; 8];
        let mut sl = [false; 8];
        for i in 0..max_sub as usize {
            sp[i] = b.flag();
            sl[i] = b.flag();
        }
        if max_sub > 0 {
            for _ in max_sub..8 {
                b.bits(2);
            }
        }
        for i in 0..max_sub as usize {
            if sp[i] {
                b.bits(32);
                b.bits(32);
                b.bits(24);
            }
            if sl[i] {
                b.bits(8);
            }
        }
        s.id = b.ue()?;
        if s.id > 15 {
            return Err(Error::Corrupt);
        }
        let chroma = b.ue()?;
        if chroma != 1 {
            return Err(Error::Unsupported);
        }
        s.w = b.ue()?;
        s.h = b.ue()?;
        if s.w == 0 || s.h == 0 || s.w > 8192 || s.h > 8192 {
            return Err(Error::Unsupported);
        }
        let conf = b.flag();
        if conf {
            for i in 0..4 {
                s.crop[i] = b.ue()? * 2;
            }
        }
        if b.ue()? != 0 || b.ue()? != 0 {
            return Err(Error::Unsupported); // oltre 8 bit
        }
        s.log2_max_poc_lsb = b.ue()? + 4;
        if s.log2_max_poc_lsb > 16 {
            return Err(Error::Corrupt);
        }
        let ordering = b.flag();
        let first = if ordering { 0 } else { max_sub };
        for _ in first..=max_sub {
            s.max_dec = b.ue()? + 1;
            b.ue()?;
            b.ue()?;
        }
        s.min_cb_log2 = b.ue()? + 3;
        s.ctb_log2 = s.min_cb_log2 + b.ue()?;
        s.min_tb_log2 = b.ue()? + 2;
        s.max_tb_log2 = s.min_tb_log2 + b.ue()?;
        s.depth_inter = b.ue()?;
        s.depth_intra = b.ue()?;
        if s.ctb_log2 > 6 || s.ctb_log2 < 4 || s.max_tb_log2 > 5 || s.min_tb_log2 >= s.min_cb_log2 || s.max_tb_log2 > s.ctb_log2 {
            return Err(Error::Unsupported);
        }
        if s.w % (1 << s.min_cb_log2) != 0 || s.h % (1 << s.min_cb_log2) != 0 {
            return Err(Error::Corrupt);
        }
        s.scaling_enabled = b.flag();
        if s.scaling_enabled {
            s.scaling = Some(if b.flag() { Scaling::parse(&mut b)? } else { Scaling::default_lists() });
        }
        s.amp = b.flag();
        s.sao = b.flag();
        s.pcm = b.flag();
        if s.pcm {
            s.pcm_bits = [b.bits(4) + 1, b.bits(4) + 1];
            // Mai più della profondità dei campioni, che qui è 8.
            if s.pcm_bits.iter().any(|&b| b > 8) {
                return Err(Error::Corrupt);
            }
            s.pcm_min_log2 = b.ue()? + 3;
            s.pcm_max_log2 = s.pcm_min_log2 + b.ue()?;
            s.pcm_loop_filter_disabled = b.flag();
        }
        let n = b.ue()? as usize;
        if n > 64 {
            return Err(Error::Corrupt);
        }
        for i in 0..n {
            let r = parse_rps(&mut b, i, &s.rps, false)?;
            s.rps.push(r);
        }
        s.long_term_present = b.flag();
        if s.long_term_present {
            let n = b.ue()?;
            if n > 32 {
                return Err(Error::Corrupt);
            }
            for _ in 0..n {
                s.lt_poc_lsb.push(b.bits(s.log2_max_poc_lsb));
                s.lt_used.push(b.flag());
            }
        }
        s.temporal_mvp = b.flag();
        s.strong_intra = b.flag();
        s.full_range = false;
        s.matrix = 2;
        if b.flag() {
            // VUI: solo la descrizione dei colori
            if b.flag() && b.bits(8) == 255 {
                b.bits(32);
            }
            if b.flag() {
                b.bit();
            }
            if b.flag() {
                b.bits(3);
                s.full_range = b.flag();
                if b.flag() {
                    b.bits(8);
                    b.bits(8);
                    s.matrix = b.bits(8) as u8;
                }
            }
        }
        if b.left() < 0 {
            return Err(Error::Corrupt);
        }
        Ok(s)
    }

    pub fn ctb_w(&self) -> usize {
        (self.w as usize).div_ceil(1 << self.ctb_log2)
    }
    pub fn ctb_h(&self) -> usize {
        (self.h as usize).div_ceil(1 << self.ctb_log2)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Pps {
    pub id: u32,
    pub sps: u32,
    pub dependent_slices: bool,
    pub output_flag_present: bool,
    pub extra_bits: u32,
    pub sign_hiding: bool,
    pub cabac_init_present: bool,
    pub num_ref_default: [u32; 2],
    pub init_qp: i32,
    pub constrained_intra: bool,
    pub transform_skip: bool,
    pub cu_qp_delta: bool,
    pub qp_delta_depth: u32,
    pub cb_off: i32,
    pub cr_off: i32,
    pub slice_chroma_offsets: bool,
    pub weighted_pred: bool,
    pub weighted_bipred: bool,
    pub transquant_bypass: bool,
    pub tiles: bool,
    pub sync: bool,
    pub tile_cols: Vec<u32>,
    pub tile_rows: Vec<u32>,
    pub uniform: bool,
    pub lf_across_tiles: bool,
    pub lf_across_slices: bool,
    pub deblock_override: bool,
    pub deblock_disabled: bool,
    pub beta_off: i32,
    pub tc_off: i32,
    pub scaling: Option<Scaling>,
    pub lists_mod: bool,
    pub merge_level: u32,
    pub header_ext: bool,
}

impl Pps {
    pub fn parse(rbsp: &[u8]) -> Result<Pps> {
        let mut b = Bits::new(rbsp);
        let mut p = Pps::default();
        p.id = b.ue()?;
        p.sps = b.ue()?;
        if p.id > 63 || p.sps > 15 {
            return Err(Error::Corrupt);
        }
        p.dependent_slices = b.flag();
        p.output_flag_present = b.flag();
        p.extra_bits = b.bits(3);
        p.sign_hiding = b.flag();
        p.cabac_init_present = b.flag();
        p.num_ref_default = [b.ue()? + 1, b.ue()? + 1];
        p.init_qp = 26 + b.se()?;
        p.constrained_intra = b.flag();
        p.transform_skip = b.flag();
        p.cu_qp_delta = b.flag();
        if p.cu_qp_delta {
            p.qp_delta_depth = b.ue()?;
        }
        p.cb_off = b.se()?;
        p.cr_off = b.se()?;
        p.slice_chroma_offsets = b.flag();
        p.weighted_pred = b.flag();
        p.weighted_bipred = b.flag();
        p.transquant_bypass = b.flag();
        p.tiles = b.flag();
        p.sync = b.flag();
        p.lf_across_tiles = true;
        if p.tiles {
            let nc = b.ue()? + 1;
            let nr = b.ue()? + 1;
            if nc > 20 || nr > 22 {
                return Err(Error::Corrupt);
            }
            p.uniform = b.flag();
            if !p.uniform {
                for _ in 0..nc - 1 {
                    p.tile_cols.push(b.ue()? + 1);
                }
                for _ in 0..nr - 1 {
                    p.tile_rows.push(b.ue()? + 1);
                }
            } else {
                p.tile_cols = alloc::vec![0; nc as usize - 1];
                p.tile_rows = alloc::vec![0; nr as usize - 1];
            }
            p.lf_across_tiles = b.flag();
        }
        p.lf_across_slices = b.flag();
        if b.flag() {
            p.deblock_override = b.flag();
            p.deblock_disabled = b.flag();
            if !p.deblock_disabled {
                p.beta_off = b.se()? * 2;
                p.tc_off = b.se()? * 2;
            }
        }
        if b.flag() {
            p.scaling = Some(Scaling::parse(&mut b)?);
        }
        p.lists_mod = b.flag();
        p.merge_level = b.ue()? + 2;
        p.header_ext = b.flag();
        if b.flag() {
            // estensioni: range extension non supportata
            if b.flag() {
                return Err(Error::Unsupported);
            }
        }
        if b.left() < 0 {
            return Err(Error::Corrupt);
        }
        Ok(p)
    }

    /// Larghezze/altezze delle tile in CTB.
    pub fn tile_layout(&self, cw: usize, ch: usize) -> Result<(Vec<usize>, Vec<usize>)> {
        let split = |explicit: &Vec<u32>, total: usize| -> Result<Vec<usize>> {
            let n = explicit.len() + 1;
            let mut v = Vec::new();
            if self.uniform {
                for i in 0..n {
                    v.push(((i + 1) * total) / n - (i * total) / n);
                }
            } else {
                let mut sum = 0;
                for &e in explicit {
                    v.push(e as usize);
                    sum += e as usize;
                }
                if sum >= total {
                    return Err(Error::Corrupt);
                }
                v.push(total - sum);
            }
            if v.iter().any(|&x| x == 0) {
                return Err(Error::Corrupt);
            }
            Ok(v)
        };
        if !self.tiles {
            return Ok((alloc::vec![cw], alloc::vec![ch]));
        }
        Ok((split(&self.tile_cols, cw)?, split(&self.tile_rows, ch)?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SliceType {
    B,
    P,
    #[default]
    I,
}

#[derive(Clone, Debug, Default)]
pub struct PredWeights {
    pub luma_denom: u32,
    pub chroma_denom: u32,
    /// [lista][indice] -> (peso, offset) per Y, Cb, Cr
    pub w: [Vec<[(i32, i32); 3]>; 2],
}

#[derive(Clone, Debug, Default)]
pub struct SliceHeader {
    pub first: bool,
    pub no_output_prior: bool,
    pub pps: u32,
    pub dependent: bool,
    pub address: usize,
    pub kind: SliceType,
    pub pic_output: bool,
    pub poc_lsb: u32,
    pub rps: Rps,
    /// (poc_lsb, usata, msb_presente, ciclo msb)
    pub lt: Vec<(u32, bool, bool, u32)>,
    pub temporal_mvp: bool,
    pub sao_luma: bool,
    pub sao_chroma: bool,
    pub num_ref: [usize; 2],
    pub list_mod: [Option<Vec<u32>>; 2],
    pub mvd_l1_zero: bool,
    pub cabac_init: bool,
    pub col_from_l0: bool,
    pub col_ref: usize,
    pub weights: Option<PredWeights>,
    pub max_merge: u32,
    pub qp: i32,
    pub cb_off: i32,
    pub cr_off: i32,
    pub deblock_disabled: bool,
    pub beta_off: i32,
    pub tc_off: i32,
    pub lf_across_slices: bool,
    pub entry_points: Vec<u32>,
    /// Byte (nel RBSP originale con emulazione) dove inizia il dato di fetta.
    pub data_bit: usize,
    pub nal_type: u8,
}

impl SliceHeader {
    pub fn num_pic_total_curr(&self) -> usize {
        self.rps.s0.iter().filter(|x| x.1).count() + self.rps.s1.iter().filter(|x| x.1).count() + self.lt.iter().filter(|x| x.1).count()
    }

    pub fn parse(rbsp: &[u8], nal_type: u8, sps_tab: &[Option<Sps>], pps_tab: &[Option<Pps>], prev: Option<&SliceHeader>) -> Result<SliceHeader> {
        let mut b = Bits::new(rbsp);
        let mut h = SliceHeader { nal_type, ..Default::default() };
        h.first = b.flag();
        if (16..=23).contains(&nal_type) {
            h.no_output_prior = b.flag();
        }
        h.pps = b.ue()?;
        let pps = pps_tab.get(h.pps as usize).and_then(|x| x.as_ref()).ok_or(Error::Corrupt)?;
        let sps = sps_tab.get(pps.sps as usize).and_then(|x| x.as_ref()).ok_or(Error::Corrupt)?;
        if !h.first {
            if pps.dependent_slices {
                h.dependent = b.flag();
            }
            let n = (sps.ctb_w() * sps.ctb_h()) as u32;
            h.address = b.bits(ceil_log2(n)) as usize;
            if h.address >= n as usize {
                return Err(Error::Corrupt);
            }
        }
        if h.dependent {
            let p = prev.ok_or(Error::Corrupt)?;
            let (first, address, pps_id, nt) = (h.first, h.address, h.pps, h.nal_type);
            h = p.clone();
            h.first = first;
            h.dependent = true;
            h.address = address;
            h.pps = pps_id;
            h.nal_type = nt;
            h.entry_points = Vec::new();
        } else {
            b.bits(pps.extra_bits);
            h.kind = match b.ue()? {
                0 => SliceType::B,
                1 => SliceType::P,
                2 => SliceType::I,
                _ => return Err(Error::Corrupt),
            };
            h.pic_output = true;
            if pps.output_flag_present {
                h.pic_output = b.flag();
            }
            if nal_type != 19 && nal_type != 20 {
                h.poc_lsb = b.bits(sps.log2_max_poc_lsb);
                if !b.flag() {
                    h.rps = parse_rps(&mut b, sps.rps.len(), &sps.rps, true)?;
                } else {
                    let n = sps.rps.len();
                    if n == 0 {
                        return Err(Error::Corrupt);
                    }
                    let i = if n > 1 { b.bits(ceil_log2(n as u32)) as usize } else { 0 };
                    h.rps = sps.rps.get(i).ok_or(Error::Corrupt)?.clone();
                }
                if sps.long_term_present {
                    let nsps = sps.lt_poc_lsb.len() as u32;
                    let n_lt_sps = if nsps > 0 { b.ue()? } else { 0 };
                    let n_lt = b.ue()?;
                    if n_lt_sps > nsps || n_lt_sps + n_lt > 32 {
                        return Err(Error::Corrupt);
                    }
                    let mut prev_cycle = 0;
                    for i in 0..n_lt_sps + n_lt {
                        let (lsb, used);
                        if i < n_lt_sps {
                            let idx = if nsps > 1 { b.bits(ceil_log2(nsps)) as usize } else { 0 };
                            lsb = *sps.lt_poc_lsb.get(idx).ok_or(Error::Corrupt)?;
                            used = sps.lt_used[idx];
                        } else {
                            lsb = b.bits(sps.log2_max_poc_lsb);
                            used = b.flag();
                        }
                        let present = b.flag();
                        let mut cycle = if present { b.ue()? } else { 0 };
                        if i != 0 && i != n_lt_sps {
                            cycle += prev_cycle;
                        }
                        prev_cycle = cycle;
                        h.lt.push((lsb, used, present, cycle));
                    }
                }
                if sps.temporal_mvp {
                    h.temporal_mvp = b.flag();
                }
            }
            if sps.sao {
                h.sao_luma = b.flag();
                h.sao_chroma = b.flag();
            }
            h.col_from_l0 = true;
            if h.kind != SliceType::I {
                h.num_ref = [pps.num_ref_default[0] as usize, if h.kind == SliceType::B { pps.num_ref_default[1] as usize } else { 0 }];
                if b.flag() {
                    h.num_ref[0] = b.ue()? as usize + 1;
                    if h.kind == SliceType::B {
                        h.num_ref[1] = b.ue()? as usize + 1;
                    }
                }
                if h.num_ref[0] > 16 || h.num_ref[1] > 16 {
                    return Err(Error::Corrupt);
                }
                let total = h.num_pic_total_curr() as u32;
                if pps.lists_mod && total > 1 {
                    let bits = ceil_log2(total);
                    for l in 0..(if h.kind == SliceType::B { 2 } else { 1 }) {
                        if b.flag() {
                            let mut v = Vec::new();
                            for _ in 0..h.num_ref[l] {
                                v.push(b.bits(bits));
                            }
                            h.list_mod[l] = Some(v);
                        }
                    }
                }
                if h.kind == SliceType::B {
                    h.mvd_l1_zero = b.flag();
                }
                if pps.cabac_init_present {
                    h.cabac_init = b.flag();
                }
                if h.temporal_mvp {
                    if h.kind == SliceType::B {
                        h.col_from_l0 = b.flag();
                    }
                    if (h.col_from_l0 && h.num_ref[0] > 1) || (!h.col_from_l0 && h.num_ref[1] > 1) {
                        h.col_ref = b.ue()? as usize;
                    }
                    if h.col_ref >= h.num_ref[if h.col_from_l0 { 0 } else { 1 }] {
                        return Err(Error::Corrupt);
                    }
                }
                if (pps.weighted_pred && h.kind == SliceType::P) || (pps.weighted_bipred && h.kind == SliceType::B) {
                    h.weights = Some(Self::pred_weights(&mut b, &h)?);
                }
                let m = b.ue()?;
                if m > 4 {
                    return Err(Error::Corrupt);
                }
                h.max_merge = 5 - m;
            }
            h.qp = pps.init_qp + b.se()?;
            if !(0..=51).contains(&h.qp) {
                return Err(Error::Corrupt);
            }
            if pps.slice_chroma_offsets {
                h.cb_off = b.se()?;
                h.cr_off = b.se()?;
            }
            let mut over = false;
            if pps.deblock_override {
                over = b.flag();
            }
            h.deblock_disabled = pps.deblock_disabled;
            h.beta_off = pps.beta_off;
            h.tc_off = pps.tc_off;
            if over {
                h.deblock_disabled = b.flag();
                if !h.deblock_disabled {
                    h.beta_off = b.se()? * 2;
                    h.tc_off = b.se()? * 2;
                }
            }
            h.lf_across_slices = pps.lf_across_slices;
            if pps.lf_across_slices && (h.sao_luma || h.sao_chroma || !h.deblock_disabled) {
                h.lf_across_slices = b.flag();
            }
        }
        if pps.tiles || pps.sync {
            let n = b.ue()?;
            if n > 4096 {
                return Err(Error::Corrupt);
            }
            if n > 0 {
                let len = b.ue()? + 1;
                if len > 32 {
                    return Err(Error::Corrupt);
                }
                for _ in 0..n {
                    h.entry_points.push(b.bits(len).saturating_add(1));
                }
            }
        }
        if pps.header_ext {
            let n = b.ue()?;
            b.pos += n as usize * 8;
        }
        // byte_alignment()
        b.bit();
        b.align();
        if b.left() < 0 {
            return Err(Error::Corrupt);
        }
        h.data_bit = b.pos;
        Ok(h)
    }

    fn pred_weights(b: &mut Bits, h: &SliceHeader) -> Result<PredWeights> {
        let mut pw = PredWeights { luma_denom: b.ue()?, ..Default::default() };
        if pw.luma_denom > 7 {
            return Err(Error::Corrupt);
        }
        let cd = pw.luma_denom as i32 + b.se()?;
        if !(0..=7).contains(&cd) {
            return Err(Error::Corrupt);
        }
        pw.chroma_denom = cd as u32;
        for l in 0..(if h.kind == SliceType::B { 2 } else { 1 }) {
            let n = h.num_ref[l];
            let lf: Vec<bool> = (0..n).map(|_| b.flag()).collect();
            let cf: Vec<bool> = (0..n).map(|_| b.flag()).collect();
            for i in 0..n {
                let mut e = [(1 << pw.luma_denom, 0), (1 << pw.chroma_denom, 0), (1 << pw.chroma_denom, 0)];
                if lf[i] {
                    e[0].0 += b.se()?;
                    e[0].1 = b.se()?;
                }
                if cf[i] {
                    for j in 1..3 {
                        let dw = b.se()?;
                        let wt = (1 << pw.chroma_denom) + dw;
                        let doff = b.se()?;
                        let off = (128 + doff - ((128 * wt) >> pw.chroma_denom)).clamp(-128, 127);
                        e[j] = (wt, off);
                    }
                }
                pw.w[l].push(e);
            }
        }
        Ok(pw)
    }
}
