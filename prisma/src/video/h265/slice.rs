//! Decodifica di un segmento di fetta H.265: albero di codifica, predizione, residui.
use super::cabac::Cabac;
use super::dsp;
use super::frame::*;
use super::pic::*;
use super::syntax::*;
use crate::video::h264::syntax::Bits;
use crate::{Error, Result};
use alloc::{rc::Rc, vec::Vec};

pub struct RefEntry {
    pub pic: Rc<Pic>,
    pub poc: i32,
    pub long: bool,
}

pub struct Scans {
    pub grid: [[Vec<(u8, u8)>; 3]; 4],
    pub inner: [Vec<(u8, u8)>; 3],
}

impl Scans {
    pub fn new() -> Scans {
        Scans {
            grid: core::array::from_fn(|l| core::array::from_fn(|k| scan(l as u32, k))),
            inner: core::array::from_fn(|k| scan(2, k)),
        }
    }
}

// offset dei contesti
const SAO_MERGE: usize = 0;
const SAO_TYPE: usize = 1;
const SPLIT_CU: usize = 2;
const TQ_BYPASS: usize = 5;
const SKIP: usize = 6;
const QP_DELTA: usize = 9;
const PRED_MODE: usize = 12;
const PART_MODE: usize = 13;
const PREV_INTRA: usize = 17;
const CHROMA_PRED: usize = 18;
const MERGE_FLAG: usize = 20;
const MERGE_IDX: usize = 21;
const INTER_IDC: usize = 22;
const REF_IDX: usize = 27;
const MVD_GT0: usize = 31;
const MVD_GT1: usize = 34;
const MVP_FLAG: usize = 35;
const NO_RESIDUAL: usize = 36;
const SPLIT_TF: usize = 37;
const CBF_LUMA: usize = 40;
const CBF_CHROMA: usize = 42;
const TS_FLAG: usize = 47;
const LAST_X: usize = 53;
const LAST_Y: usize = 71;
const CSBF: usize = 89;
const SIG: usize = 93;
const GT1: usize = 137;
const GT2: usize = 161;

const PART_2NX2N: u8 = 0;
const PART_2NXN: u8 = 1;
const PART_NX2N: u8 = 2;
const PART_NXN: u8 = 3;
const PART_2NXNU: u8 = 4;
const PART_2NXND: u8 = 5;
const PART_NLX2N: u8 = 6;
const PART_NRX2N: u8 = 7;

const CTX_IDX_MAP: [u8; 16] = [0, 1, 4, 5, 2, 3, 4, 5, 6, 6, 8, 8, 7, 7, 8, 8];
const LEVEL_SCALE: [i64; 6] = [40, 45, 51, 57, 64, 72];
const QPC_TAB: [i32; 14] = [29, 30, 31, 32, 33, 33, 34, 34, 35, 35, 36, 36, 37, 37];
const CHROMA_MODE: [u8; 4] = [0, 26, 10, 1];

fn qp_chroma(qpi: i32) -> i32 {
    if qpi < 30 {
        qpi
    } else if qpi >= 44 {
        qpi - 6
    } else {
        QPC_TAB[(qpi - 30) as usize]
    }
}

fn same_motion(a: &MvField, b: &MvField) -> bool {
    for l in 0..2 {
        if a.ri[l] != b.ri[l] {
            return false;
        }
        if a.ri[l] >= 0 && a.mv[l] != b.mv[l] {
            return false;
        }
    }
    true
}

fn scale_mv(mv: Mv, td: i32, tb: i32) -> Mv {
    let td = td.clamp(-128, 127);
    let tb = tb.clamp(-128, 127);
    if td == 0 {
        return mv;
    }
    let tx = (0x4000 + (td / 2).abs()) / td;
    let f = ((tb * tx + 32) >> 6).clamp(-4096, 4095);
    let sc = |v: i16| -> i16 {
        let p = f * v as i32;
        let r = (p.abs() + 127) >> 8;
        (if p < 0 { -r } else { r }).clamp(-32768, 32767) as i16
    };
    Mv { x: sc(mv.x), y: sc(mv.y) }
}

pub struct Ctu<'a> {
    pub f: &'a mut Frame,
    pub h: &'a SliceHeader,
    pub pps: &'a Pps,
    pub c: Cabac<'a>,
    pub refs: [Vec<RefEntry>; 2],
    pub scans: &'a Scans,
    sidx: usize,
    cu_bypass: bool,
    delta_coded: bool,
    cu_delta: i32,
    qp_pred: i32,
    qp_y: i32,
    coef: [i32; 1024],
    mcs: dsp::McScratch,
    mcbuf: Vec<i16>,
    no_backward: bool,
    col: Option<(Rc<Pic>, i32)>,
    // per l'unità di codifica corrente
    cu_intra: bool,
    cu_part: u8,
    chroma_mode: u8,
    max_depth: u32,
    intra_split: bool,
    ctb_log2: u32,
    qg_log2: u32,
    err: bool,
    last_merge: bool,
}

impl<'a> Ctu<'a> {
    pub fn new(f: &'a mut Frame, h: &'a SliceHeader, pps: &'a Pps, data: &'a [u8], refs: [Vec<RefEntry>; 2], scans: &'a Scans, sidx: usize) -> Ctu<'a> {
        let cur = f.pic.poc;
        let no_backward = refs.iter().all(|l| l.iter().all(|r| r.poc <= cur));
        let col = if h.temporal_mvp && h.kind != SliceType::I {
            let l = if h.col_from_l0 { 0 } else { 1 };
            refs[l].get(h.col_ref).map(|r| (r.pic.clone(), r.poc))
        } else {
            None
        };
        let ctb_log2 = f.sps.ctb_log2;
        let qg_log2 = ctb_log2 - pps.qp_delta_depth.min(ctb_log2 - f.sps.min_cb_log2);
        Ctu {
            f,
            h,
            pps,
            c: Cabac::new(data),
            refs,
            scans,
            sidx,
            cu_bypass: false,
            delta_coded: false,
            cu_delta: 0,
            qp_pred: 0,
            qp_y: 0,
            coef: [0; 1024],
            mcs: dsp::McScratch::new(),
            mcbuf: alloc::vec![0i16; 2 * 4096],
            no_backward,
            col,
            cu_intra: false,
            cu_part: 0,
            chroma_mode: 0,
            max_depth: 0,
            intra_split: false,
            ctb_log2,
            qg_log2,
            err: false,
            last_merge: false,
        }
    }

    fn init_ctx(&mut self) {
        let t = match self.h.kind {
            SliceType::I => 0,
            SliceType::P => {
                if self.h.cabac_init {
                    2
                } else {
                    1
                }
            }
            SliceType::B => {
                if self.h.cabac_init {
                    1
                } else {
                    2
                }
            }
        };
        self.c.init_contexts(t, self.h.qp);
    }

    /// Decodifica tutti i CTU del segmento. `byte`: inizio dei dati CABAC.
    pub fn decode(&mut self, byte: usize) -> Result<()> {
        let (cw, ch) = (self.f.cw, self.f.ch);
        let total = cw * ch;
        let mut ts = self.f.rs2ts[self.h.address];
        let sync = self.pps.sync;
        self.c.start(byte);
        let mut first = true;
        loop {
            let rs = self.f.ts2rs[ts];
            let (rx, ry) = (rs % cw, rs / cw);
            let tile = self.f.tile_id[rs];
            let tile_start = {
                let tx = (0..self.f.col_bd.len() - 1).find(|&i| rx >= self.f.col_bd[i] && rx < self.f.col_bd[i + 1]).unwrap_or(0);
                let ty = (0..self.f.row_bd.len() - 1).find(|&i| ry >= self.f.row_bd[i] && ry < self.f.row_bd[i + 1]).unwrap_or(0);
                (rx == self.f.col_bd[tx], ry == self.f.row_bd[ty], self.f.col_bd[tx])
            };
            let first_in_tile = tile_start.0 && tile_start.1;
            let row_start = sync && tile_start.0;
            self.f.ctb_slice[rs] = self.sidx as i32;
            let (x0, y0) = (rx << self.ctb_log2, ry << self.ctb_log2);
            // contesti
            if first_in_tile {
                self.init_ctx();
            } else if row_start {
                let n = 1usize << self.ctb_log2;
                if self.f.avail(x0, y0, (x0 + n) as i32, y0 as i32 - n as i32) && self.f.wpp_ctx.is_some() {
                    self.c.st = self.f.wpp_ctx.unwrap();
                } else {
                    self.init_ctx();
                }
            } else if first {
                if self.h.dependent {
                    match self.f.ds_ctx {
                        Some(s) => self.c.st = s,
                        None => self.init_ctx(),
                    }
                } else {
                    self.init_ctx();
                }
            }
            if first_in_tile || row_start || (first && !self.h.dependent) {
                self.f.last_qp = self.h.qp;
            }
            first = false;
            self.sao_syntax(rx, ry, rs)?;
            self.coding_quadtree(x0, y0, self.ctb_log2, 0)?;
            if self.err || self.c.overrun() {
                return Err(Error::Corrupt);
            }
            self.f.decoded += 1;
            if sync && rx == tile_start.2 + 1 {
                self.f.wpp_ctx = Some(self.c.st);
            }
            let end = self.c.terminate();
            if end {
                self.f.ds_ctx = Some(self.c.st);
                return Ok(());
            }
            ts += 1;
            if ts >= total {
                return Err(Error::Corrupt);
            }
            let nrs = self.f.ts2rs[ts];
            let ntile = self.f.tile_id[nrs];
            let nrow_start = sync && {
                let nx = nrs % cw;
                nx == self.f.col_bd[(0..self.f.col_bd.len() - 1).find(|&i| nx >= self.f.col_bd[i] && nx < self.f.col_bd[i + 1]).unwrap_or(0)]
            };
            if (self.pps.tiles && ntile != tile) || nrow_start {
                if !self.c.terminate() {
                    return Err(Error::Corrupt);
                }
                let nb = self.c.next_byte();
                self.c.start(nb);
            }
        }
    }

    // ----- SAO -----
    fn sao_syntax(&mut self, rx: usize, ry: usize, rs: usize) -> Result<()> {
        let h = self.h;
        if !h.sao_luma && !h.sao_chroma {
            self.f.sao[rs] = Sao::default();
            return Ok(());
        }
        let cw = self.f.cw;
        let saddr = self.f.slices[self.sidx].addr;
        let mut merge_left = false;
        let mut merge_up = false;
        if rx > 0 {
            let in_slice = rs > saddr;
            let in_tile = self.f.tile_id[rs] == self.f.tile_id[rs - 1];
            if in_slice && in_tile {
                merge_left = self.c.decision(SAO_MERGE) != 0;
            }
        }
        if ry > 0 && !merge_left {
            let in_slice = rs - cw >= saddr;
            let in_tile = self.f.tile_id[rs] == self.f.tile_id[rs - cw];
            if in_slice && in_tile {
                merge_up = self.c.decision(SAO_MERGE) != 0;
            }
        }
        if merge_left {
            self.f.sao[rs] = self.f.sao[rs - 1];
            return Ok(());
        }
        if merge_up {
            self.f.sao[rs] = self.f.sao[rs - cw];
            return Ok(());
        }
        let mut s = Sao::default();
        for c in 0..3 {
            if (c == 0 && !h.sao_luma) || (c > 0 && !h.sao_chroma) {
                continue;
            }
            if c == 0 || c == 1 {
                s.typ[c] = if self.c.decision(SAO_TYPE) == 0 {
                    0
                } else if self.c.bypass() == 0 {
                    1
                } else {
                    2
                };
            } else {
                s.typ[2] = s.typ[1];
            }
            if s.typ[c] == 0 {
                continue;
            }
            let mut abs = [0i32; 4];
            for a in abs.iter_mut() {
                let mut v = 0;
                while v < 7 && self.c.bypass() != 0 {
                    v += 1;
                }
                *a = v;
            }
            if s.typ[c] == 1 {
                for i in 0..4 {
                    if abs[i] != 0 && self.c.bypass() != 0 {
                        abs[i] = -abs[i];
                    }
                }
                s.band[c] = self.c.bypass_bits(5) as u8;
            } else {
                if c == 0 || c == 1 {
                    s.eo[c] = self.c.bypass_bits(2) as u8;
                } else {
                    s.eo[2] = s.eo[1];
                }
                abs[2] = -abs[2];
                abs[3] = -abs[3];
            }
            for i in 0..4 {
                s.off[c][i] = abs[i] as i8;
            }
        }
        self.f.sao[rs] = s;
        Ok(())
    }

    // ----- albero di codifica -----
    fn coding_quadtree(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<()> {
        let (w, h) = (self.f.pic.w, self.f.pic.h);
        let size = 1usize << log2;
        let min_cb = self.f.sps.min_cb_log2;
        let split = if x0 + size <= w && y0 + size <= h && log2 > min_cb {
            let mut inc = 0;
            if self.f.avail(x0, y0, x0 as i32 - 1, y0 as i32) && self.f.depth[self.f.i4(x0 - 1, y0)] as u32 > depth {
                inc += 1;
            }
            if self.f.avail(x0, y0, x0 as i32, y0 as i32 - 1) && self.f.depth[self.f.i4(x0, y0 - 1)] as u32 > depth {
                inc += 1;
            }
            self.c.decision(SPLIT_CU + inc) != 0
        } else {
            log2 > min_cb
        };
        if log2 >= self.qg_log2 {
            if self.pps.cu_qp_delta {
                self.delta_coded = false;
                self.cu_delta = 0;
            }
            self.qp_pred_start(x0, y0);
        }
        if split {
            let half = size / 2;
            let (x1, y1) = (x0 + half, y0 + half);
            self.coding_quadtree(x0, y0, log2 - 1, depth + 1)?;
            if x1 < w {
                self.coding_quadtree(x1, y0, log2 - 1, depth + 1)?;
            }
            if y1 < h {
                self.coding_quadtree(x0, y1, log2 - 1, depth + 1)?;
            }
            if x1 < w && y1 < h {
                self.coding_quadtree(x1, y1, log2 - 1, depth + 1)?;
            }
            Ok(())
        } else {
            self.coding_unit(x0, y0, log2, depth)
        }
    }

    fn qp_pred_start(&mut self, x0: usize, y0: usize) {
        let q = 1usize << self.qg_log2;
        let (xq, yq) = (x0 & !(q - 1), y0 & !(q - 1));
        let prev = self.f.last_qp;
        let sh = self.ctb_log2;
        let same_ctb = |x: usize, y: usize| (x >> sh == xq >> sh) && (y >> sh == yq >> sh);
        let a = if xq > 0 && same_ctb(xq - 1, yq) && self.f.avail(xq, yq, xq as i32 - 1, yq as i32) { self.f.qp[self.f.i4(xq - 1, yq)] as i32 } else { prev };
        let b = if yq > 0 && same_ctb(xq, yq - 1) && self.f.avail(xq, yq, xq as i32, yq as i32 - 1) { self.f.qp[self.f.i4(xq, yq - 1)] as i32 } else { prev };
        self.qp_pred = (a + b + 1) >> 1;
        self.qp_y = (self.qp_pred + self.cu_delta + 52) % 52;
    }

    fn fill_u8(&mut self, which: u8, x: usize, y: usize, size: usize, v: u8) {
        let w4 = self.f.w4;
        let arr = match which {
            0 => &mut self.f.flags,
            1 => &mut self.f.depth,
            _ => &mut self.f.ipm,
        };
        Frame::fill(arr, w4, x, y, size, size, v);
    }

    fn mark_edges(&mut self, x: usize, y: usize, w: usize, h: usize, v_bit: u8, h_bit: u8) {
        let w4 = self.f.w4;
        for r in 0..h / 4 {
            self.f.edges[((y >> 2) + r) * w4 + (x >> 2)] |= v_bit;
        }
        for c in 0..w / 4 {
            self.f.edges[(y >> 2) * w4 + (x >> 2) + c] |= h_bit;
        }
    }

    fn coding_unit(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<()> {
        let size = 1usize << log2;
        let slice_i = self.h.kind == SliceType::I;
        self.cu_bypass = self.pps.transquant_bypass && self.c.decision(TQ_BYPASS) != 0;
        let mut skip = false;
        if !slice_i {
            let mut inc = 0;
            if self.f.avail(x0, y0, x0 as i32 - 1, y0 as i32) && self.f.flags[self.f.i4(x0 - 1, y0)] & F_SKIP != 0 {
                inc += 1;
            }
            if self.f.avail(x0, y0, x0 as i32, y0 as i32 - 1) && self.f.flags[self.f.i4(x0, y0 - 1)] & F_SKIP != 0 {
                inc += 1;
            }
            skip = self.c.decision(SKIP + inc) != 0;
        }
        self.fill_u8(1, x0, y0, size, depth as u8);
        self.mark_edges(x0, y0, size, size, E_TU_V | E_PU_V, E_TU_H | E_PU_H);
        let mut intra = false;
        let mut part = PART_2NX2N;
        let mut pcm = false;
        let mut root_cbf = true;
        self.intra_split = false;
        let mut cu_flags = 0u8;
        if self.cu_bypass {
            cu_flags |= F_NOFILT;
        }
        if skip {
            cu_flags |= F_SKIP;
            self.fill_u8(0, x0, y0, size, cu_flags);
            self.cu_intra = false;
            self.cu_part = PART_2NX2N;
            self.prediction_unit(x0, y0, size, x0, y0, size, size, 0, true)?;
            root_cbf = false;
        } else {
            if !slice_i {
                intra = self.c.decision(PRED_MODE) != 0;
            } else {
                intra = true;
            }
            self.cu_intra = intra;
            if intra {
                cu_flags |= F_INTRA;
            }
            let min_cb = self.f.sps.min_cb_log2;
            if !intra || log2 == min_cb {
                part = self.part_mode(log2, intra);
            }
            self.cu_part = part;
            self.fill_u8(0, x0, y0, size, cu_flags);
            if intra {
                self.fill_u8(2, x0, y0, size, 1);
                self.intra_split = part == PART_NXN;
                if part == PART_2NX2N && self.f.sps.pcm && log2 >= self.f.sps.pcm_min_log2 && log2 <= self.f.sps.pcm_max_log2 {
                    pcm = self.c.terminate();
                }
                if pcm {
                    if self.f.sps.pcm_loop_filter_disabled {
                        cu_flags |= F_NOFILT;
                        self.fill_u8(0, x0, y0, size, cu_flags);
                    }
                    self.pcm_samples(x0, y0, log2)?;
                    root_cbf = false;
                } else {
                    self.intra_modes(x0, y0, log2, part == PART_NXN);
                }
            } else {
                let h2 = size / 2;
                let q = size / 4;
                match part {
                    PART_2NX2N => self.prediction_unit(x0, y0, size, x0, y0, size, size, 0, false)?,
                    PART_2NXN => {
                        self.prediction_unit(x0, y0, size, x0, y0, size, h2, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0, y0 + h2, size, h2, 1, false)?;
                    }
                    PART_NX2N => {
                        self.prediction_unit(x0, y0, size, x0, y0, h2, size, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0 + h2, y0, h2, size, 1, false)?;
                    }
                    PART_2NXNU => {
                        self.prediction_unit(x0, y0, size, x0, y0, size, q, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0, y0 + q, size, size - q, 1, false)?;
                    }
                    PART_2NXND => {
                        self.prediction_unit(x0, y0, size, x0, y0, size, size - q, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0, y0 + size - q, size, q, 1, false)?;
                    }
                    PART_NLX2N => {
                        self.prediction_unit(x0, y0, size, x0, y0, q, size, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0 + q, y0, size - q, size, 1, false)?;
                    }
                    PART_NRX2N => {
                        self.prediction_unit(x0, y0, size, x0, y0, size - q, size, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0 + size - q, y0, q, size, 1, false)?;
                    }
                    _ => {
                        self.prediction_unit(x0, y0, size, x0, y0, h2, h2, 0, false)?;
                        self.prediction_unit(x0, y0, size, x0 + h2, y0, h2, h2, 1, false)?;
                        self.prediction_unit(x0, y0, size, x0, y0 + h2, h2, h2, 2, false)?;
                        self.prediction_unit(x0, y0, size, x0 + h2, y0 + h2, h2, h2, 3, false)?;
                    }
                }
                if !(part == PART_2NX2N && self.last_merge) {
                    root_cbf = self.c.decision(NO_RESIDUAL) != 0;
                }
            }
        }
        if !skip && !pcm && root_cbf {
            self.max_depth = if intra { self.f.sps.depth_intra + self.intra_split as u32 } else { self.f.sps.depth_inter };
            self.transform_tree(x0, y0, x0, y0, log2, 0, 0, true, true)?;
        }
        // QP del CU
        let q = self.qp_y as i8;
        let w4 = self.f.w4;
        for r in 0..size / 4 {
            for c in 0..size / 4 {
                self.f.qp[((y0 >> 2) + r) * w4 + (x0 >> 2) + c] = q;
            }
        }
        self.f.last_qp = self.qp_y;
        Ok(())
    }

    fn part_mode(&mut self, log2: u32, intra: bool) -> u8 {
        if self.c.decision(PART_MODE) != 0 {
            return PART_2NX2N;
        }
        if intra {
            return PART_NXN;
        }
        if log2 == self.f.sps.min_cb_log2 {
            if self.c.decision(PART_MODE + 1) != 0 {
                return PART_2NXN;
            }
            if log2 == 3 {
                return PART_NX2N;
            }
            if self.c.decision(PART_MODE + 2) != 0 {
                return PART_NX2N;
            }
            return PART_NXN;
        }
        if !self.f.sps.amp {
            return if self.c.decision(PART_MODE + 1) != 0 { PART_2NXN } else { PART_NX2N };
        }
        if self.c.decision(PART_MODE + 1) != 0 {
            if self.c.decision(PART_MODE + 3) != 0 {
                return PART_2NXN;
            }
            return if self.c.bypass() != 0 { PART_2NXND } else { PART_2NXNU };
        }
        if self.c.decision(PART_MODE + 3) != 0 {
            return PART_NX2N;
        }
        if self.c.bypass() != 0 {
            PART_NRX2N
        } else {
            PART_NLX2N
        }
    }

    fn pcm_samples(&mut self, x0: usize, y0: usize, log2: u32) -> Result<()> {
        let pos = self.c.next_byte();
        let d = self.c.data();
        if pos >= d.len() {
            return Err(Error::Eof);
        }
        let mut b = Bits::new(&d[pos..]);
        let n = 1usize << log2;
        let (bl, bc) = (self.f.sps.pcm_bits[0], self.f.sps.pcm_bits[1]);
        let w = self.f.pic.w;
        for y in 0..n {
            for x in 0..n {
                self.f.pic.y[(y0 + y) * w + x0 + x] = (b.bits(bl) << (8 - bl)) as u8;
            }
        }
        for p in 0..2 {
            for y in 0..n / 2 {
                for x in 0..n / 2 {
                    let v = (b.bits(bc) << (8 - bc)) as u8;
                    let i = (y0 / 2 + y) * (w / 2) + x0 / 2 + x;
                    if p == 0 {
                        self.f.pic.u[i] = v;
                    } else {
                        self.f.pic.v[i] = v;
                    }
                }
            }
        }
        if b.left() < 0 {
            return Err(Error::Eof);
        }
        let used = (b.pos + 7) >> 3;
        self.c.start(pos + used);
        Ok(())
    }

    // ----- modi intra -----
    fn intra_modes(&mut self, x0: usize, y0: usize, log2: u32, nxn: bool) {
        let n = if nxn { 4 } else { 1 };
        let pb = (1usize << log2) >> (nxn as usize);
        let mut prev = [false; 4];
        for p in prev.iter_mut().take(n) {
            *p = self.c.decision(PREV_INTRA) != 0;
        }
        let mut first_mode = 1u8;
        for i in 0..n {
            let (x, y) = (x0 + (i & 1) * pb, y0 + (i >> 1) * pb);
            let mut mpm_idx = 0;
            let mut rem = 0;
            if prev[i] {
                mpm_idx = if self.c.bypass() == 0 {
                    0
                } else if self.c.bypass() == 0 {
                    1
                } else {
                    2
                };
            } else {
                rem = self.c.bypass_bits(5);
            }
            // candidati
            let a = if self.f.avail(x, y, x as i32 - 1, y as i32) {
                let i4 = self.f.i4(x - 1, y);
                if self.f.flags[i4] & F_INTRA != 0 {
                    self.f.ipm[i4]
                } else {
                    1
                }
            } else {
                1
            };
            let b = if y > 0 && (y - 1) >> self.ctb_log2 == y >> self.ctb_log2 && self.f.avail(x, y, x as i32, y as i32 - 1) {
                let i4 = self.f.i4(x, y - 1);
                if self.f.flags[i4] & F_INTRA != 0 {
                    self.f.ipm[i4]
                } else {
                    1
                }
            } else {
                1
            };
            let mut cand = [0u8; 3];
            if a == b {
                if a < 2 {
                    cand = [0, 1, 26];
                } else {
                    cand = [a, 2 + ((a + 29) % 32), 2 + ((a - 2 + 1) % 32)];
                }
            } else {
                cand[0] = a;
                cand[1] = b;
                cand[2] = if a != 0 && b != 0 {
                    0
                } else if a != 1 && b != 1 {
                    1
                } else {
                    26
                };
            }
            let mode = if prev[i] {
                cand[mpm_idx]
            } else {
                cand.sort();
                let mut m = rem as u8;
                for c in cand {
                    if m >= c {
                        m += 1;
                    }
                }
                m
            };
            self.fill_u8(2, x, y, pb, mode);
            if i == 0 {
                first_mode = mode;
            }
        }
        let cm = if self.c.decision(CHROMA_PRED) == 0 { 4 } else { self.c.bypass_bits(2) as usize };
        self.chroma_mode = if cm == 4 {
            first_mode
        } else {
            let m = CHROMA_MODE[cm];
            if m == first_mode {
                34
            } else {
                m
            }
        };
    }

    // ----- unità di predizione -----
    fn prediction_unit(&mut self, xcb: usize, ycb: usize, ncbs: usize, xp: usize, yp: usize, w: usize, h: usize, pidx: usize, skip: bool) -> Result<()> {
        self.mark_edges(xp, yp, w, h, E_PU_V, E_PU_H);
        let max_merge = self.h.max_merge as usize;
        let merge = skip || self.c.decision(MERGE_FLAG) != 0;
        self.last_merge = merge;
        let mut mf;
        if merge {
            let mut idx = 0;
            if max_merge > 1 {
                if self.c.decision(MERGE_IDX) != 0 {
                    idx = 1;
                    while idx < max_merge - 1 && self.c.bypass() != 0 {
                        idx += 1;
                    }
                }
            }
            mf = self.merge_cand(xcb, ycb, ncbs, xp, yp, w, h, pidx, idx);
        } else {
            let b = self.h.kind == SliceType::B;
            let mut idc = 0; // 0 = L0, 1 = L1, 2 = BI
            if b {
                let ct = self.f.depth[self.f.i4(xcb, ycb)] as usize;
                if w + h != 12 && self.c.decision(INTER_IDC + ct) != 0 {
                    idc = 2;
                } else {
                    idc = self.c.decision(INTER_IDC + 4) as usize;
                }
            }
            mf = MvField::default();
            let mut mvd = [(0i32, 0i32); 2];
            let mut mvp = [0usize; 2];
            for l in 0..2 {
                if (l == 0 && idc == 1) || (l == 1 && idc == 0) {
                    continue;
                }
                let nref = self.h.num_ref[l];
                let mut ri = 0;
                if nref > 1 {
                    while ri < nref - 1 {
                        let bin = if ri < 2 { self.c.decision(REF_IDX + ri) } else { self.c.bypass() };
                        if bin == 0 {
                            break;
                        }
                        ri += 1;
                    }
                }
                mf.ri[l] = ri as i8;
                if l == 1 && self.h.mvd_l1_zero && idc == 2 {
                    mvd[1] = (0, 0);
                } else {
                    mvd[l] = self.mvd_coding();
                }
                mvp[l] = self.c.decision(MVP_FLAG) as usize;
            }
            for l in 0..2 {
                if mf.ri[l] < 0 {
                    continue;
                }
                if mf.ri[l] as usize >= self.refs[l].len() {
                    return Err(Error::Corrupt);
                }
                let p = self.amvp(xcb, ycb, ncbs, xp, yp, w, h, pidx, l, mf.ri[l] as usize, mvp[l]);
                mf.mv[l] = Mv { x: (p.x as i32 + mvd[l].0) as i16, y: (p.y as i32 + mvd[l].1) as i16 };
            }
        }
        // riferimenti
        for l in 0..2 {
            if mf.ri[l] >= 0 {
                match self.refs[l].get(mf.ri[l] as usize) {
                    Some(r) => {
                        mf.rpoc[l] = r.poc;
                        mf.rlt[l] = r.long;
                    }
                    None => return Err(Error::Corrupt),
                }
            } else {
                mf.mv[l] = Mv::default();
                mf.rpoc[l] = 0;
                mf.rlt[l] = false;
            }
        }
        // memorizza il movimento
        let w4 = self.f.w4;
        for r in 0..h / 4 {
            for c in 0..w / 4 {
                self.f.pic.mvf[((yp >> 2) + r) * w4 + (xp >> 2) + c] = mf;
            }
        }
        self.mc_pu(xp, yp, w, h, &mf);
        Ok(())
    }

    fn mvd_coding(&mut self) -> (i32, i32) {
        let g0x = self.c.decision(MVD_GT0) != 0;
        let g0y = self.c.decision(MVD_GT0) != 0;
        let g1x = g0x && self.c.decision(MVD_GT1) != 0;
        let g1y = g0y && self.c.decision(MVD_GT1) != 0;
        let mut r = [0i32; 2];
        for (i, (g0, g1)) in [(g0x, g1x), (g0y, g1y)].into_iter().enumerate() {
            if g0 {
                let mut a = 1;
                if g1 {
                    a = 2 + self.eg(1) as i32;
                }
                r[i] = if self.c.bypass() != 0 { -a } else { a };
            }
        }
        (r[0], r[1])
    }

    fn eg(&mut self, mut k: u32) -> u32 {
        let mut v = 0u32;
        while k < 24 && self.c.bypass() != 0 {
            v += 1 << k;
            k += 1;
        }
        v + self.c.bypass_bits(k)
    }

    fn pb_avail(&self, xcb: usize, ycb: usize, ncbs: usize, xp: usize, yp: usize, w: usize, h: usize, pidx: usize, xn: i32, yn: i32) -> Option<MvField> {
        let same_cb = xn >= xcb as i32 && yn >= ycb as i32 && xn < (xcb + ncbs) as i32 && yn < (ycb + ncbs) as i32;
        let ok = if !same_cb {
            self.f.avail(xp, yp, xn, yn)
        } else {
            !(w << 1 == ncbs && h << 1 == ncbs && pidx == 1 && ycb + h <= yn as usize && xcb + w > xn as usize)
        };
        if !ok {
            return None;
        }
        let (xn, yn) = (xn as usize, yn as usize);
        if self.f.flags[self.f.i4(xn, yn)] & F_INTRA != 0 {
            return None;
        }
        let m = self.f.pic.mvf[self.f.i4(xn, yn)];
        if m.is_inter() {
            Some(m)
        } else {
            None
        }
    }

    fn merge_cand(&mut self, xcb: usize, ycb: usize, ncbs: usize, xp0: usize, yp0: usize, w0: usize, h0: usize, pidx0: usize, merge_idx: usize) -> MvField {
        let pml = self.pps.merge_level;
        let (mut xp, mut yp, mut w, mut h, mut pidx, mut part) = (xp0, yp0, w0, h0, pidx0, self.cu_part);
        if pml > 2 && ncbs == 8 {
            xp = xcb;
            yp = ycb;
            w = ncbs;
            h = ncbs;
            pidx = 0;
            part = PART_2NX2N;
        }
        let max = self.h.max_merge as usize;
        let mer = |xn: i32, yn: i32| (xp >> pml) as i32 == xn >> pml && (yp >> pml) as i32 == yn >> pml;
        let (xi, yi, wi, hi) = (xp as i32, yp as i32, w as i32, h as i32);
        let mut list: Vec<MvField> = Vec::with_capacity(6);
        let av = |s: &Self, xn: i32, yn: i32| s.pb_avail(xcb, ycb, ncbs, xp, yp, w, h, pidx, xn, yn);
        let a1 = if mer(xi - 1, yi + hi - 1) || (pidx == 1 && matches!(part, PART_NX2N | PART_NLX2N | PART_NRX2N)) { None } else { av(self, xi - 1, yi + hi - 1) };
        let b1 = if mer(xi + wi - 1, yi - 1) || (pidx == 1 && matches!(part, PART_2NXN | PART_2NXNU | PART_2NXND)) { None } else { av(self, xi + wi - 1, yi - 1) };
        let b0 = if mer(xi + wi, yi - 1) { None } else { av(self, xi + wi, yi - 1) };
        let a0 = if mer(xi - 1, yi + hi) { None } else { av(self, xi - 1, yi + hi) };
        let b2 = if mer(xi - 1, yi - 1) { None } else { av(self, xi - 1, yi - 1) };
        if let Some(a) = a1 {
            list.push(a);
        }
        let add_b1 = b1.is_some() && !(a1.is_some() && same_motion(&a1.unwrap(), &b1.unwrap()));
        if add_b1 {
            list.push(b1.unwrap());
        }
        let add_b0 = b0.is_some() && !(b1.is_some() && same_motion(&b1.unwrap(), &b0.unwrap()));
        if add_b0 {
            list.push(b0.unwrap());
        }
        let add_a0 = a0.is_some() && !(a1.is_some() && same_motion(&a1.unwrap(), &a0.unwrap()));
        if add_a0 {
            list.push(a0.unwrap());
        }
        let add_b2 = b2.is_some() && !(a1.is_some() && same_motion(&a1.unwrap(), &b2.unwrap())) && !(b1.is_some() && same_motion(&b1.unwrap(), &b2.unwrap())) && list.len() != 4;
        if add_b2 {
            list.push(b2.unwrap());
        }
        let slice_b = self.h.kind == SliceType::B;
        if list.len() < max && self.h.temporal_mvp {
            let mut t = MvField::default();
            let mut any = false;
            if let Some(mv) = self.temporal_mv(xp, yp, w, h, 0, 0) {
                t.ri[0] = 0;
                t.mv[0] = mv;
                any = true;
            }
            if slice_b {
                if let Some(mv) = self.temporal_mv(xp, yp, w, h, 0, 1) {
                    t.ri[1] = 0;
                    t.mv[1] = mv;
                    any = true;
                }
            }
            if any {
                list.push(t);
            }
        }
        // combinati bi-predittivi
        if slice_b && list.len() > 1 && list.len() < max {
            const COMB: [(usize, usize); 12] = [(0, 1), (1, 0), (0, 2), (2, 0), (1, 2), (2, 1), (0, 3), (3, 0), (1, 3), (3, 1), (2, 3), (3, 2)];
            let orig = list.len();
            let mut k = 0;
            while k < orig * (orig - 1) && list.len() < max {
                let (i0, i1) = COMB[k];
                let (c0, c1) = (list[i0], list[i1]);
                if c0.ri[0] >= 0 && c1.ri[1] >= 0 {
                    let p0 = self.refs[0].get(c0.ri[0] as usize).map(|r| r.poc);
                    let p1 = self.refs[1].get(c1.ri[1] as usize).map(|r| r.poc);
                    if p0 != p1 || c0.mv[0] != c1.mv[1] {
                        let mut m = MvField::default();
                        m.ri = [c0.ri[0], c1.ri[1]];
                        m.mv = [c0.mv[0], c1.mv[1]];
                        list.push(m);
                    }
                }
                k += 1;
            }
        }
        // zero
        let nref = if slice_b { self.h.num_ref[0].min(self.h.num_ref[1]) } else { self.h.num_ref[0] };
        let mut z = 0;
        while list.len() < max.max(merge_idx + 1) {
            let r = if z < nref { z as i8 } else { 0 };
            let mut m = MvField::default();
            m.ri = [r, if slice_b { r } else { -1 }];
            list.push(m);
            z += 1;
        }
        let mut m = list[merge_idx.min(list.len() - 1)];
        if m.ri[0] >= 0 && m.ri[1] >= 0 && w0 + h0 == 12 {
            m.ri[1] = -1;
            m.mv[1] = Mv::default();
        }
        m
    }

    fn temporal_mv(&self, xp: usize, yp: usize, w: usize, h: usize, ri: usize, lx: usize) -> Option<Mv> {
        let (col, col_poc) = self.col.as_ref()?;
        let (pw, ph) = (self.f.pic.w, self.f.pic.h);
        let (xb, yb) = (xp + w, yp + h);
        if (yp >> self.ctb_log2) == (yb >> self.ctb_log2) && yb < ph && xb < pw {
            if let Some(m) = self.col_mv(col, *col_poc, (xb >> 4) << 4, (yb >> 4) << 4, ri, lx) {
                return Some(m);
            }
        }
        let (xc, yc) = (xp + w / 2, yp + h / 2);
        self.col_mv(col, *col_poc, (xc >> 4) << 4, (yc >> 4) << 4, ri, lx)
    }

    fn col_mv(&self, col: &Pic, col_poc: i32, x: usize, y: usize, ri: usize, lx: usize) -> Option<Mv> {
        let m = col.mvf.get((y >> 2) * col.w4 + (x >> 2))?;
        if !m.is_inter() {
            return None;
        }
        let l = if m.ri[0] < 0 {
            1
        } else if m.ri[1] < 0 {
            0
        } else if self.no_backward {
            lx
        } else if self.h.col_from_l0 {
            1
        } else {
            0
        };
        let target = self.refs[lx].get(ri)?;
        if target.long != m.rlt[l] {
            return None;
        }
        let col_diff = col_poc - m.rpoc[l];
        let cur_diff = self.f.pic.poc - target.poc;
        if target.long || col_diff == cur_diff || col_diff == 0 {
            Some(m.mv[l])
        } else {
            Some(scale_mv(m.mv[l], col_diff, cur_diff))
        }
    }

    fn amvp(&self, xcb: usize, ycb: usize, ncbs: usize, xp: usize, yp: usize, w: usize, h: usize, pidx: usize, lx: usize, ri: usize, flag: usize) -> Mv {
        let ly = 1 - lx;
        let target = &self.refs[lx][ri];
        let (tpoc, tlong) = (target.poc, target.long);
        let cur = self.f.pic.poc;
        let (xi, yi, wi, hi) = (xp as i32, yp as i32, w as i32, h as i32);
        let av = |xn: i32, yn: i32| self.pb_avail(xcb, ycb, ncbs, xp, yp, w, h, pidx, xn, yn);
        let a = [av(xi - 1, yi + hi), av(xi - 1, yi + hi - 1)];
        let b = [av(xi + wi, yi - 1), av(xi + wi - 1, yi - 1), av(xi - 1, yi - 1)];
        let is_scaled = a[0].is_some() || a[1].is_some();
        let direct = |nbs: &[Option<MvField>]| -> Option<Mv> {
            for nb in nbs.iter().flatten() {
                if nb.ri[lx] >= 0 && nb.rpoc[lx] == tpoc {
                    return Some(nb.mv[lx]);
                }
                if nb.ri[ly] >= 0 && nb.rpoc[ly] == tpoc {
                    return Some(nb.mv[ly]);
                }
            }
            None
        };
        let scaled = |nbs: &[Option<MvField>]| -> Option<Mv> {
            for nb in nbs.iter().flatten() {
                for l in [lx, ly] {
                    if nb.ri[l] >= 0 && nb.rlt[l] == tlong {
                        return Some(if !tlong && !nb.rlt[l] { scale_mv(nb.mv[l], cur - nb.rpoc[l], cur - tpoc) } else { nb.mv[l] });
                    }
                }
            }
            None
        };
        let mut mva = direct(&a);
        if mva.is_none() {
            mva = scaled(&a);
        }
        let mut mvb = direct(&b);
        if !is_scaled {
            if mvb.is_some() {
                mva = mvb;
            }
            mvb = scaled(&b);
        }
        let mut list: [Mv; 2] = [Mv::default(); 2];
        let mut n = 0;
        if let Some(m) = mva {
            list[n] = m;
            n += 1;
        }
        if let Some(m) = mvb {
            if !(n == 1 && list[0] == m) {
                list[n] = m;
                n += 1;
            }
        }
        if n < 2 && self.h.temporal_mvp {
            if let Some(m) = self.temporal_mv(xp, yp, w, h, ri, lx) {
                list[n] = m;
                n += 1;
            }
        }
        let _ = n;
        list[flag]
    }

    // ----- compensazione del movimento -----
    fn mc_pu(&mut self, xp: usize, yp: usize, w: usize, h: usize, mf: &MvField) {
        let weighted = self.h.weights.is_some() && ((self.h.kind == SliceType::P && self.pps.weighted_pred) || (self.h.kind == SliceType::B && self.pps.weighted_bipred));
        for c in 0..3 {
            let (pw, ph) = if c == 0 { (self.f.pic.w, self.f.pic.h) } else { (self.f.pic.w / 2, self.f.pic.h / 2) };
            let (bx, by, bw, bh) = if c == 0 { (xp, yp, w, h) } else { (xp / 2, yp / 2, w / 2, h / 2) };
            let mut used = 0;
            let mut lists = [0usize; 2];
            for l in 0..2 {
                if mf.ri[l] < 0 {
                    continue;
                }
                let r = &self.refs[l][mf.ri[l] as usize];
                let (p, _, _) = r.pic.plane(c);
                let mv = mf.mv[l];
                let (xi, yi, fx, fy) = if c == 0 {
                    (bx as i32 + (mv.x as i32 >> 2), by as i32 + (mv.y as i32 >> 2), (mv.x & 3) as usize, (mv.y & 3) as usize)
                } else {
                    (bx as i32 + (mv.x as i32 >> 3), by as i32 + (mv.y as i32 >> 3), (mv.x & 7) as usize, (mv.y & 7) as usize)
                };
                dsp::mc(&mut self.mcs, p, pw, ph, xi, yi, fx, fy, bw, bh, c == 0, &mut self.mcbuf[used * 4096..(used + 1) * 4096]);
                lists[used] = l;
                used += 1;
            }
            let wts = if weighted {
                let pwt = self.h.weights.as_ref().unwrap();
                let denom = if c == 0 { pwt.luma_denom } else { pwt.chroma_denom };
                let mut ws = [(1, 0); 2];
                for k in 0..used {
                    let l = lists[k];
                    let e = pwt.w[l].get(mf.ri[l] as usize).map_or((1 << denom, 0), |e| e[c]);
                    ws[k] = e;
                }
                Some((denom, ws))
            } else {
                None
            };
            let (pl, pstride) = match c {
                0 => (&mut self.f.pic.y, pw),
                1 => (&mut self.f.pic.u, pw),
                _ => (&mut self.f.pic.v, pw),
            };
            let dst = &mut pl[by * pstride + bx..];
            let (a, b) = self.mcbuf.split_at(4096);
            if used == 1 {
                dsp::weighted(dst, pstride, bw, bh, a, None, wts);
            } else if used == 2 {
                dsp::weighted(dst, pstride, bw, bh, a, Some(b), wts);
            }
        }
    }

    // ----- albero di trasformata -----
    fn transform_tree(&mut self, x0: usize, y0: usize, xb: usize, yb: usize, log2: u32, depth: u32, blk: usize, pcb: bool, pcr: bool) -> Result<()> {
        let sps_max = self.f.sps.max_tb_log2;
        let sps_min = self.f.sps.min_tb_log2;
        let split = if log2 <= sps_max && log2 > sps_min && depth < self.max_depth && !(self.intra_split && depth == 0) {
            self.c.decision(SPLIT_TF + (5 - log2 as usize)) != 0
        } else {
            let inter_split = self.f.sps.depth_inter == 0 && !self.cu_intra && self.cu_part != PART_2NX2N && depth == 0;
            log2 > sps_max || (self.intra_split && depth == 0) || inter_split
        };
        let (mut cb, mut cr) = (false, false);
        if log2 > 2 {
            if depth == 0 || pcb {
                cb = self.c.decision(CBF_CHROMA + depth as usize) != 0;
            }
            if depth == 0 || pcr {
                cr = self.c.decision(CBF_CHROMA + depth as usize) != 0;
            }
        } else {
            cb = pcb;
            cr = pcr;
        }
        if split {
            let half = 1usize << (log2 - 1);
            let (x1, y1) = (x0 + half, y0 + half);
            self.transform_tree(x0, y0, x0, y0, log2 - 1, depth + 1, 0, cb, cr)?;
            self.transform_tree(x1, y0, x0, y0, log2 - 1, depth + 1, 1, cb, cr)?;
            self.transform_tree(x0, y1, x0, y0, log2 - 1, depth + 1, 2, cb, cr)?;
            self.transform_tree(x1, y1, x0, y0, log2 - 1, depth + 1, 3, cb, cr)?;
            Ok(())
        } else {
            let cbf_luma = if self.cu_intra || depth != 0 || cb || cr { self.c.decision(CBF_LUMA + (depth == 0) as usize) != 0 } else { true };
            self.transform_unit(x0, y0, xb, yb, log2, blk, cbf_luma, cb, cr)
        }
    }

    fn transform_unit(&mut self, x0: usize, y0: usize, xb: usize, yb: usize, log2: u32, blk: usize, cbf_luma: bool, cb: bool, cr: bool) -> Result<()> {
        let size = 1usize << log2;
        self.mark_edges(x0, y0, size, size, E_TU_V, E_TU_H);
        let cbf_chroma = cb || cr;
        if cbf_luma {
            let w4 = self.f.w4;
            for r in 0..size / 4 {
                for c in 0..size / 4 {
                    self.f.flags[((y0 >> 2) + r) * w4 + (x0 >> 2) + c] |= F_NZ;
                }
            }
        }
        if (cbf_luma || cbf_chroma) && self.pps.cu_qp_delta && !self.delta_coded {
            let mut v = 0;
            while v < 5 && self.c.decision(QP_DELTA + (v > 0) as usize) != 0 {
                v += 1;
            }
            if v == 5 {
                v += self.eg(0) as i32;
            }
            if v > 0 && self.c.bypass() != 0 {
                v = -v;
            }
            self.delta_coded = true;
            self.cu_delta = v;
            self.qp_y = (self.qp_pred + v + 52).rem_euclid(52);
        }
        // luma
        let mode = self.f.ipm[self.f.i4(x0, y0)] as usize;
        if self.cu_intra {
            self.intra_block(0, x0, y0, log2, mode);
        }
        if cbf_luma {
            self.residual_block(0, x0, y0, log2, mode)?;
        }
        // croma
        if log2 > 2 {
            let lc = log2 - 1;
            for (ci, cbf) in [(1usize, cb), (2usize, cr)] {
                if self.cu_intra {
                    self.intra_block(ci, x0 / 2, y0 / 2, lc, self.chroma_mode as usize);
                }
                if cbf {
                    self.residual_block(ci, x0 / 2, y0 / 2, lc, self.chroma_mode as usize)?;
                }
            }
        } else if blk == 3 {
            for (ci, cbf) in [(1usize, cb), (2usize, cr)] {
                if self.cu_intra {
                    self.intra_block(ci, xb / 2, yb / 2, 2, self.chroma_mode as usize);
                }
                if cbf {
                    self.residual_block(ci, xb / 2, yb / 2, 2, self.chroma_mode as usize)?;
                }
            }
        }
        Ok(())
    }

    // ----- intra -----
    fn intra_block(&mut self, cidx: usize, px: usize, py: usize, log2: u32, mode: usize) {
        let n = 1usize << log2;
        let sub = (cidx > 0) as usize;
        let (pw, ph) = (self.f.pic.w >> sub, self.f.pic.h >> sub);
        let (cx, cy) = (px << sub, py << sub);
        let unit = 4 >> sub;
        let cip = self.pps.constrained_intra;
        let total = 4 * n + 1;
        let mut lin = [0i32; 129];
        let mut av = [false; 129];
        let mut last_key = (usize::MAX, usize::MAX);
        let mut last_av = false;
        {
            let plane: &[u8] = match cidx {
                0 => &self.f.pic.y,
                1 => &self.f.pic.u,
                _ => &self.f.pic.v,
            };
            for i in 0..total {
                // posizione del campione (può essere negativa)
                let (sx, sy): (i32, i32) = if i < 2 * n {
                    (px as i32 - 1, py as i32 + (2 * n - 1 - i) as i32)
                } else if i == 2 * n {
                    (px as i32 - 1, py as i32 - 1)
                } else {
                    (px as i32 + (i - 2 * n - 1) as i32, py as i32 - 1)
                };
                if sx < 0 || sy < 0 || sx as usize >= pw || sy as usize >= ph {
                    av[i] = false;
                    continue;
                }
                let key = (sx as usize / unit, sy as usize / unit);
                if key != last_key {
                    last_key = key;
                    let (lx, ly) = ((sx as usize) << sub, (sy as usize) << sub);
                    last_av = self.f.avail(cx, cy, lx as i32, ly as i32) && (!cip || self.f.flags[self.f.i4(lx, ly)] & F_INTRA != 0);
                }
                av[i] = last_av;
                if last_av {
                    lin[i] = plane[sy as usize * pw + sx as usize] as i32;
                }
            }
        }
        // sostituzione
        if !av[..total].iter().any(|&a| a) {
            for v in lin[..total].iter_mut() {
                *v = 128;
            }
        } else {
            if !av[0] {
                let k = av[..total].iter().position(|&a| a).unwrap();
                lin[0] = lin[k];
            }
            for i in 1..total {
                if !av[i] {
                    lin[i] = lin[i - 1];
                }
            }
        }
        let mut left = [0i32; 65];
        let mut top = [0i32; 65];
        left[0] = lin[2 * n];
        top[0] = lin[2 * n];
        for y in 0..2 * n {
            left[1 + y] = lin[2 * n - 1 - y];
        }
        for x in 0..2 * n {
            top[1 + x] = lin[2 * n + 1 + x];
        }
        // filtro dei vicini (solo luma)
        if cidx == 0 && mode != 1 && n != 4 {
            let dist = (mode as i32 - 26).abs().min((mode as i32 - 10).abs());
            let thr = match n {
                8 => 7,
                16 => 1,
                _ => 0,
            };
            if dist > thr {
                let mut fl = left;
                let mut ft = top;
                let corner = left[0];
                if self.f.sps.strong_intra && n == 32 && (corner + top[2 * n] - 2 * top[n]).abs() < 8 && (corner + left[2 * n] - 2 * left[n]).abs() < 8 {
                    for i in 0..63 {
                        fl[1 + i] = ((63 - i as i32) * corner + (i as i32 + 1) * left[64] + 32) >> 6;
                        ft[1 + i] = ((63 - i as i32) * corner + (i as i32 + 1) * top[64] + 32) >> 6;
                    }
                } else {
                    let c2 = (left[1] + 2 * corner + top[1] + 2) >> 2;
                    fl[0] = c2;
                    ft[0] = c2;
                    for i in 1..2 * n {
                        fl[i] = (left[i + 1] + 2 * left[i] + left[i - 1] + 2) >> 2;
                        ft[i] = (top[i + 1] + 2 * top[i] + top[i - 1] + 2) >> 2;
                    }
                    // i = 1 usa left[0] = angolo: già corretto (non filtrato)
                }
                left = fl;
                top = ft;
            }
        }
        let stride = pw;
        let plane: &mut [u8] = match cidx {
            0 => &mut self.f.pic.y,
            1 => &mut self.f.pic.u,
            _ => &mut self.f.pic.v,
        };
        dsp::intra_predict(&mut plane[py * stride + px..], stride, n, mode, &left, &top, cidx == 0);
    }

    // ----- residui -----
    fn residual_block(&mut self, cidx: usize, px: usize, py: usize, log2: u32, mode: usize) -> Result<()> {
        let n = 1usize << log2;
        let mut scan_idx = 0;
        if self.cu_intra && (log2 == 2 || (log2 == 3 && cidx == 0)) {
            if (6..=14).contains(&mode) {
                scan_idx = 2;
            } else if (22..=30).contains(&mode) {
                scan_idx = 1;
            }
        }
        let ts = self.residual_coding(log2, cidx, scan_idx)?;
        if self.err {
            return Err(Error::Corrupt);
        }
        if !self.cu_bypass {
            // quantizzazione inversa
            let qp = if cidx == 0 {
                self.qp_y
            } else {
                let off = if cidx == 1 { self.pps.cb_off + self.h.cb_off } else { self.pps.cr_off + self.h.cr_off };
                qp_chroma((self.qp_y + off).clamp(-0, 57))
            };
            let shift = log2 as i64 + 3;
            let scale = LEVEL_SCALE[(qp % 6) as usize] << (qp / 6);
            let add = 1i64 << (shift - 1);
            let sc = if self.f.sps.scaling_enabled { self.pps.scaling.as_ref().or(self.f.sps.scaling.as_ref()) } else { None };
            let mid = (if self.cu_intra { 0 } else { 3 }) + cidx;
            let mat = sc.map(|s| &s.m[log2 as usize - 2][mid]);
            for i in 0..n * n {
                let v = self.coef[i];
                if v != 0 {
                    let m = mat.map_or(16, |m| m[i] as i64);
                    self.coef[i] = ((v as i64 * m * scale + add) >> shift).clamp(-32768, 32767) as i32;
                }
            }
            if ts {
                dsp::transform_skip(&mut self.coef, n);
            } else {
                dsp::inverse_transform(&mut self.coef, log2, self.cu_intra && cidx == 0 && log2 == 2);
            }
        }
        let sub = (cidx > 0) as usize;
        let stride = self.f.pic.w >> sub;
        let plane: &mut [u8] = match cidx {
            0 => &mut self.f.pic.y,
            1 => &mut self.f.pic.u,
            _ => &mut self.f.pic.v,
        };
        for y in 0..n {
            let row = &mut plane[(py + y) * stride + px..(py + y) * stride + px + n];
            for x in 0..n {
                row[x] = (row[x] as i32 + self.coef[y * n + x]).clamp(0, 255) as u8;
            }
        }
        Ok(())
    }

    fn residual_coding(&mut self, log2: u32, cidx: usize, scan_idx: usize) -> Result<bool> {
        let n = 1usize << log2;
        for v in self.coef[..n * n].iter_mut() {
            *v = 0;
        }
        let ts = self.pps.transform_skip && !self.cu_bypass && log2 <= 2 && self.c.decision(TS_FLAG + (cidx > 0) as usize) != 0;
        let (off, shift) = if cidx == 0 { (3 * (log2 - 2) + ((log2 - 1) >> 2), (log2 + 1) >> 2) } else { (15, log2 - 2) };
        let cmax = (log2 << 1) - 1;
        let mut px = 0;
        while px < cmax && self.c.decision(LAST_X + (off + (px >> shift)) as usize) != 0 {
            px += 1;
        }
        let mut py = 0;
        while py < cmax && self.c.decision(LAST_Y + (off + (py >> shift)) as usize) != 0 {
            py += 1;
        }
        let mut lx = px;
        if px > 3 {
            let nb = (px >> 1) - 1;
            lx = ((2 + (px & 1)) << nb) + self.c.bypass_bits(nb);
        }
        let mut ly = py;
        if py > 3 {
            let nb = (py >> 1) - 1;
            ly = ((2 + (py & 1)) << nb) + self.c.bypass_bits(nb);
        }
        if scan_idx == 2 {
            core::mem::swap(&mut lx, &mut ly);
        }
        let (lx, ly) = (lx as usize, ly as usize);
        if lx >= n || ly >= n {
            self.err = true;
            return Err(Error::Corrupt);
        }
        let scans = self.scans;
        let sb_scan = &scans.grid[log2 as usize - 2][scan_idx];
        let in_scan = &scans.inner[scan_idx];
        let last_sb = sb_scan.iter().position(|&(x, y)| x as usize == lx >> 2 && y as usize == ly >> 2).unwrap_or(0);
        let last_pos = in_scan.iter().position(|&(x, y)| x as usize == lx & 3 && y as usize == ly & 3).unwrap_or(0);
        let mut csbf = [0u8; 81];
        let mut g1ctx = 1usize;
        let sign_hiding = self.pps.sign_hiding && !self.cu_bypass;
        for i in (0..=last_sb).rev() {
            let (xs, ys) = (sb_scan[i].0 as usize, sb_scan[i].1 as usize);
            let mut infer_dc = false;
            let coded;
            if i < last_sb && i > 0 {
                let inc = (csbf[ys * 9 + xs + 1] | csbf[(ys + 1) * 9 + xs]).min(1) as usize + if cidx > 0 { 2 } else { 0 };
                coded = self.c.decision(CSBF + inc) != 0;
                infer_dc = true;
            } else {
                coded = true;
            }
            csbf[ys * 9 + xs] = coded as u8;
            if !coded {
                continue;
            }
            let prev_csbf = csbf[ys * 9 + xs + 1] | (csbf[(ys + 1) * 9 + xs] << 1);
            let mut sig = [0u8; 16];
            let mut nsig = 0;
            let mut start = 15i32;
            if i == last_sb {
                sig[0] = last_pos as u8;
                nsig = 1;
                start = last_pos as i32 - 1;
            }
            let mut p = start;
            while p >= 0 {
                let pn = p as usize;
                let (xp, yp) = (in_scan[pn].0 as usize, in_scan[pn].1 as usize);
                if pn > 0 || !infer_dc {
                    let sig_ctx = if log2 == 2 {
                        CTX_IDX_MAP[(yp << 2) + xp] as usize
                    } else if xs == 0 && ys == 0 && xp == 0 && yp == 0 {
                        0
                    } else {
                        let mut s = match prev_csbf {
                            0 => {
                                if xp + yp == 0 {
                                    2
                                } else if xp + yp < 3 {
                                    1
                                } else {
                                    0
                                }
                            }
                            1 => {
                                if yp == 0 {
                                    2
                                } else if yp == 1 {
                                    1
                                } else {
                                    0
                                }
                            }
                            2 => {
                                if xp == 0 {
                                    2
                                } else if xp == 1 {
                                    1
                                } else {
                                    0
                                }
                            }
                            _ => 2,
                        };
                        if cidx == 0 {
                            if xs + ys > 0 {
                                s += 3;
                            }
                            s += if log2 == 3 {
                                if scan_idx == 0 {
                                    9
                                } else {
                                    15
                                }
                            } else {
                                21
                            };
                        } else {
                            s += if log2 == 3 { 9 } else { 12 };
                        }
                        s
                    };
                    let ctx = SIG + if cidx == 0 { sig_ctx } else { 27 + sig_ctx };
                    if self.c.decision(ctx) != 0 {
                        sig[nsig] = pn as u8;
                        nsig += 1;
                        infer_dc = false;
                    }
                } else {
                    // pn == 0 && infer_dc: significativo per inferenza
                    sig[nsig] = 0;
                    nsig += 1;
                }
                p -= 1;
            }
            if nsig == 0 {
                continue;
            }
            // greater1 / greater2
            let mut ctx_set = if i > 0 && cidx == 0 { 2 } else { 0 };
            if i != last_sb && g1ctx == 0 {
                ctx_set += 1;
            }
            g1ctx = 1;
            let ng = nsig.min(8);
            let mut g1 = [0u8; 8];
            let mut first_g1: Option<usize> = None;
            for m in 0..ng {
                let ctx = GT1 + (ctx_set << 2) + g1ctx + if cidx > 0 { 16 } else { 0 };
                let f = self.c.decision(ctx) as u8;
                g1[m] = f;
                if f != 0 {
                    g1ctx = 0;
                    if first_g1.is_none() {
                        first_g1 = Some(m);
                    }
                } else if g1ctx > 0 && g1ctx < 3 {
                    g1ctx += 1;
                }
            }
            let mut g2 = 0;
            if first_g1.is_some() {
                g2 = self.c.decision(GT2 + ctx_set + if cidx > 0 { 4 } else { 0 }) as i32;
            }
            let hidden = sign_hiding && (sig[0] as i32 - sig[nsig - 1] as i32) > 3;
            let nsign = nsig - hidden as usize;
            let mut signs = 0u32;
            for _ in 0..nsign {
                signs = signs << 1 | self.c.bypass();
            }
            signs <<= 32 - nsign as u32;
            let mut rice = 0u32;
            let mut sum = 0i32;
            for m in 0..nsig {
                let base = 1 + if m < 8 { g1[m] as i32 } else { 0 } + if Some(m) == first_g1 { g2 } else { 0 };
                let thr = if m < 8 {
                    if Some(m) == first_g1 {
                        3
                    } else {
                        2
                    }
                } else {
                    1
                };
                let mut abs = base;
                if base == thr {
                    let mut prefix = 0u32;
                    while prefix < 24 && self.c.bypass() != 0 {
                        prefix += 1;
                    }
                    let rem = if prefix <= 3 {
                        (prefix << rice) + self.c.bypass_bits(rice)
                    } else {
                        let pm3 = prefix - 3;
                        (((1u32 << pm3) + 2) << rice) + self.c.bypass_bits((pm3 + rice).min(31))
                    };
                    abs = base + rem as i32;
                    if abs > 3 * (1 << rice) {
                        rice = (rice + 1).min(4);
                    }
                }
                sum += abs;
                let neg = if m < nsign {
                    let s = signs >> 31 != 0;
                    signs <<= 1;
                    s
                } else {
                    sum & 1 != 0
                };
                let (xp, yp) = (in_scan[sig[m] as usize].0 as usize, in_scan[sig[m] as usize].1 as usize);
                let (xc, yc) = (xs * 4 + xp, ys * 4 + yp);
                self.coef[yc * n + xc] = (if neg { -abs } else { abs }).clamp(-32768, 32767);
            }
        }
        Ok(ts)
    }
}
