//! Lettura delle fette H.265: albero di codifica, moto e livelli dei residui. I pixel li fa `recon`.
use super::cabac::{bypass_bits, Cabac};
use super::frame::*;
use super::pic::*;
use super::syntax::*;
use crate::video::h264::syntax::Bits;
use crate::mem::Free;
use crate::{Error, Result};
use alloc::vec::Vec;
use hvideo::Hand;

/// Ordine dei coefficienti (diagonale, orizzontale, verticale) e il suo inverso.
pub struct Scans {
    /// Sottoblocchi (x, y), per lato 2^i.
    grid: [[Vec<(u8, u8)>; 3]; 4],
    /// Dove sta il sottoblocco `y * 8 + x`.
    at: [[[u8; 64]; 3]; 4],
    /// Posizioni in un sottoblocco, `y * 4 + x`, e l'inverso.
    inner: [[u8; 16]; 3],
    inner_at: [[u8; 16]; 3],
}

impl Scans {
    pub fn new() -> Scans {
        let grid: [[Vec<(u8, u8)>; 3]; 4] = core::array::from_fn(|l| core::array::from_fn(|k| scan(l as u32, k)));
        let mut s = Scans { at: [[[0; 64]; 3]; 4], inner: [[0; 16]; 3], inner_at: [[0; 16]; 3], grid };
        for k in 0..3 {
            for l in 0..4 {
                for (i, &(x, y)) in s.grid[l][k].iter().enumerate() {
                    s.at[l][k][y as usize * 8 + x as usize] = i as u8;
                }
            }
            for (i, &(x, y)) in s.grid[2][k].iter().enumerate() {
                s.inner[k][i] = y * 4 + x;
                s.inner_at[k][(y * 4 + x) as usize] = i as u8;
            }
        }
        s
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
/// Contesto di `sig_coeff_flag` in un sottoblocco, secondo i vicini già codificati (destra, sotto).
const SIG_NEAR: [[u8; 16]; 4] = [[2, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0], [2, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0], [2, 1, 0, 0, 2, 1, 0, 0, 2, 1, 0, 0, 2, 1, 0, 0], [2; 16]];
const QPC_TAB: [i32; 14] = [29, 30, 31, 32, 33, 33, 34, 34, 35, 35, 36, 36, 37, 37];
const CHROMA_MODE: [u8; 4] = [0, 26, 10, 1];

pub fn qp_chroma(qpi: i32) -> i32 {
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

/// Le righe di CTB in lettura. Una riga si consegna quando sono passati tutti i suoi CTB: con le tile può restare
/// aperta mentre si leggono quelle sotto.
pub struct Reader<'b> {
    pub g: &'b Geo,
    slices: &'b [SliceInfo],
    scans: &'b Scans,
    out: &'b [Hand<Row>],
    /// Memoria da riusare.
    pub free: Vec<Row>,
    /// La riga corrente, `r`.
    row: Row,
    r: usize,
    /// Righe aperte che non sono la corrente.
    open: Vec<Option<Row>>,
    sent: usize,
    /// Primo CTB, nell'ordine delle tile, che può ancora arrivare.
    next: usize,
    pub decoded: usize,
    last_qp: i32,
    /// Contesti dopo il secondo CTB della riga sopra (WPP) e alla fine del segmento precedente.
    wpp: Option<[u8; 512]>,
    seg_end: Option<[u8; 512]>,
    mem: Free,
}

impl<'b> Reader<'b> {
    pub fn new(g: &'b Geo, slices: &'b [SliceInfo], scans: &'b Scans, out: &'b [Hand<Row>], free: Vec<Row>, mem: Free) -> Reader<'b> {
        let open = (0..g.ch).map(|_| None).collect();
        Reader { g, slices, scans, out, free, row: Row::default(), r: g.ch, open, sent: 0, next: 0, decoded: 0, last_qp: 0, wpp: None, seg_end: None, mem }
    }

    /// Va alla riga del CTB `ts` e consegna quelle complete; oltre l'ultimo CTB le consegna tutte.
    pub fn go(&mut self, ts: usize) {
        let g = self.g;
        let r = g.ts2rs.get(ts).map_or(g.ch, |rs| rs / g.cw);
        // Alla fine si passa di qui anche se non è mai arrivato un CTB: le righe vanno consegnate comunque.
        if r == self.r && r < g.ch {
            return;
        }
        if self.r < g.ch {
            self.open[self.r] = Some(core::mem::take(&mut self.row));
        }
        while self.sent < g.ch && g.rs2ts[self.sent * g.cw + g.cw - 1] < ts {
            let mut row = self.take(self.sent);
            // Un CTB mai arrivato non ha moto.
            for cx in (0..g.cw).filter(|&cx| row.slice[cx] < 0).collect::<Vec<_>>() {
                let (a, n) = (cx << (g.sh - 2), 1 << (g.sh - 2));
                row.mvf.chunks_mut(g.w4).for_each(|l| l[a..(a + n).min(g.w4)].fill(MvField::default()));
            }
            self.out[self.sent].give(row);
            self.sent += 1;
        }
        self.r = r;
        if r < g.ch {
            self.row = self.take(r);
        }
    }

    fn take(&mut self, r: usize) -> Row {
        self.open[r].take().unwrap_or_else(|| {
            let mut n = self.free.pop().unwrap_or_default();
            n.clear(self.g);
            n
        })
    }

    #[inline]
    fn row(&self, r: usize) -> Option<&Row> {
        if r == self.r {
            Some(&self.row)
        } else if r < self.sent {
            self.out[r].get()
        } else {
            self.open[r].as_ref()
        }
    }

    #[inline]
    fn avail(&self, xc: usize, yc: usize, xn: i32, yn: i32) -> bool {
        self.g.avail(xc, yc, xn, yn, |cx, cy| self.row(cy).map_or(-1, |r| r.slice[cx]))
    }

    /// La riga del pixel (x, y), che deve essere disponibile, e il suo indice nelle mappe.
    #[inline]
    fn at(&self, x: usize, y: usize) -> (&Row, usize) {
        (self.row(y >> self.g.sh).unwrap_or(&self.row), self.g.i4(x, y))
    }
}

pub struct Ctu<'a, 'b> {
    f: &'a mut Reader<'b>,
    g: &'b Geo,
    h: &'b SliceHeader,
    /// Inizio e tipo del segmento.
    seg: &'b SliceHeader,
    pps: &'b Pps,
    c: Cabac<'b>,
    refs: &'b [Vec<RefEntry>; 2],
    sidx: usize,
    /// POC dell'immagine corrente.
    poc: i32,
    cu_bypass: bool,
    delta_coded: bool,
    cu_delta: i32,
    qp_pred: i32,
    qp_y: i32,
    no_backward: bool,
    col: Option<&'b RefEntry>,
    // per l'unità di codifica corrente
    cu_intra: bool,
    cu_part: u8,
    chroma_mode: u8,
    max_depth: u32,
    intra_split: bool,
    ctb_log2: u32,
    qg_log2: u32,
    last_merge: bool,
}

impl<'a, 'b> Ctu<'a, 'b> {
    pub fn new(f: &'a mut Reader<'b>, seg: &'b Segment, poc: i32) -> Ctu<'a, 'b> {
        let (g, sl) = (f.g, &f.slices[seg.slice]);
        let h = &sl.hdr;
        let col = if h.temporal_mvp && h.kind != SliceType::I { sl.refs[if h.col_from_l0 { 0 } else { 1 }].get(h.col_ref) } else { None };
        let qg_log2 = g.sh - g.pps.qp_delta_depth.min(g.sh - g.sps.min_cb_log2);
        Ctu {
            f,
            g,
            h,
            seg: &seg.hdr,
            pps: &g.pps,
            c: Cabac::new(&seg.data, seg.hdr.data_bit / 8),
            refs: &sl.refs,
            sidx: seg.slice,
            poc,
            cu_bypass: false,
            delta_coded: false,
            cu_delta: 0,
            qp_pred: 0,
            qp_y: 0,
            no_backward: sl.no_backward,
            col,
            cu_intra: false,
            cu_part: 0,
            chroma_mode: 0,
            max_depth: 0,
            intra_split: false,
            ctb_log2: g.sh,
            qg_log2,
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

    /// Legge tutti i CTU del segmento.
    pub fn decode(&mut self) -> Result<()> {
        let g = self.g;
        let (cw, total, sync) = (g.cw, g.cw * g.ch, self.pps.sync);
        let mut ts = g.rs2ts[self.seg.address];
        if ts < self.f.next {
            return Err(Error::Corrupt);
        }
        let mut first = true;
        loop {
            self.f.go(ts);
            // al più un passo per ogni 4×4 dei tre piani e uno per ogni 4×8 mosso, un livello per campione
            let side = 1 << self.ctb_log2;
            self.f.mem.grow(&self.f.row.ops, side * side / 8)?;
            self.f.mem.grow(&self.f.row.coef, side * side * 3 / 2)?;
            let rs = g.ts2rs[ts];
            let (rx, ry) = (rs % cw, rs / cw);
            let col0 = g.col0[rx];
            let first_in_tile = rx == col0 && ry == g.row0[ry];
            let row_start = sync && rx == col0;
            self.f.row.slice[rx] = self.sidx as i32;
            let (x0, y0) = (rx << self.ctb_log2, ry << self.ctb_log2);
            // contesti
            let seg_end = if first && self.seg.dependent { self.f.seg_end } else { None };
            if first_in_tile {
                self.init_ctx();
            } else if row_start {
                let n = 1i32 << self.ctb_log2;
                match self.f.wpp {
                    Some(st) if self.f.avail(x0, y0, x0 as i32 + n, y0 as i32 - n) => self.c.st = st,
                    _ => self.init_ctx(),
                }
            } else if first {
                match seg_end {
                    Some(st) => self.c.st = st,
                    None => self.init_ctx(),
                }
            }
            if first_in_tile || row_start || (first && !self.seg.dependent) {
                self.f.last_qp = self.h.qp;
            }
            first = false;
            self.f.next = ts + 1;
            let start = self.f.row.ops.len() as u32;
            let mut r = self.sao_syntax(rx, ry, rs);
            if r.is_ok() {
                r = self.coding_quadtree(x0, y0, self.ctb_log2, 0);
            }
            if r.is_err() || self.c.e.overrun() {
                // Rotto a metà: come se non fosse arrivato.
                self.f.row.slice[rx] = -1;
                return Err(Error::Corrupt);
            }
            self.f.row.span[rx] = (start, self.f.row.ops.len() as u32);
            self.f.decoded += 1;
            if sync && rx == col0 + 1 {
                self.f.wpp = Some(self.c.st);
            }
            if self.c.e.terminate() {
                self.f.seg_end = Some(self.c.st);
                return Ok(());
            }
            ts += 1;
            if ts >= total {
                return Err(Error::Corrupt);
            }
            let next = g.ts2rs[ts];
            if (self.pps.tiles && g.tile[next] != g.tile[rs]) || (sync && next % cw == g.col0[next % cw]) {
                if !self.c.e.terminate() {
                    return Err(Error::Corrupt);
                }
                let nb = self.c.next_byte();
                self.c.e.restart(nb);
            }
        }
    }

    // ----- SAO -----
    fn sao_syntax(&mut self, rx: usize, ry: usize, rs: usize) -> Result<()> {
        let h = self.h;
        if !h.sao_luma && !h.sao_chroma {
            return Ok(());
        }
        let (g, cw) = (self.g, self.g.cw);
        let saddr = h.address;
        let mut merge_left = false;
        let mut merge_up = false;
        if rx > 0 {
            let in_slice = rs > saddr;
            let in_tile = g.tile[rs] == g.tile[rs - 1];
            if in_slice && in_tile {
                merge_left = self.c.decision(SAO_MERGE) != 0;
            }
        }
        if ry > 0 && !merge_left {
            let in_slice = rs - cw >= saddr;
            let in_tile = g.tile[rs] == g.tile[rs - cw];
            if in_slice && in_tile {
                merge_up = self.c.decision(SAO_MERGE) != 0;
            }
        }
        if merge_left {
            self.f.row.sao[rx] = self.f.row.sao[rx - 1];
            return Ok(());
        }
        if merge_up {
            self.f.row.sao[rx] = self.f.row(ry - 1).map_or(Sao::default(), |r| r.sao[rx]);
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
        self.f.row.sao[rx] = s;
        Ok(())
    }

    // ----- albero di codifica -----
    fn coding_quadtree(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<()> {
        let (w, h) = (self.g.w, self.g.h);
        let size = 1usize << log2;
        let min_cb = self.g.sps.min_cb_log2;
        let split = if x0 + size <= w && y0 + size <= h && log2 > min_cb {
            let mut inc = 0;
            if self.f.avail(x0, y0, x0 as i32 - 1, y0 as i32) && self.depth(x0 - 1, y0) as u32 > depth {
                inc += 1;
            }
            if self.f.avail(x0, y0, x0 as i32, y0 as i32 - 1) && self.depth(x0, y0 - 1) as u32 > depth {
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
        let a = if xq > 0 && same_ctb(xq - 1, yq) && self.f.avail(xq, yq, xq as i32 - 1, yq as i32) { self.qp(xq - 1, yq) as i32 } else { prev };
        let b = if yq > 0 && same_ctb(xq, yq - 1) && self.f.avail(xq, yq, xq as i32, yq as i32 - 1) { self.qp(xq, yq - 1) as i32 } else { prev };
        self.qp_pred = (a + b + 1) >> 1;
        self.qp_y = (self.qp_pred + self.cu_delta + 52) % 52;
    }

    #[inline]
    fn flags(&self, x: usize, y: usize) -> u8 {
        let (r, i) = self.f.at(x, y);
        r.flags[i]
    }

    #[inline]
    fn depth(&self, x: usize, y: usize) -> u8 {
        let (r, i) = self.f.at(x, y);
        r.depth[i]
    }

    /// Modo intra di un vicino, che sta nella stessa riga di CTB.
    #[inline]
    fn ipm(&self, x: usize, y: usize) -> u8 {
        self.f.row.ipm[self.g.i4(x, y)]
    }

    #[inline]
    fn qp(&self, x: usize, y: usize) -> i8 {
        self.f.row.qp[self.g.i4(x, y)]
    }

    /// Scrive `v` sull'area in una mappa della riga corrente.
    #[inline]
    fn fill<T: Copy>(g: &Geo, a: &mut [T], x: usize, y: usize, w: usize, h: usize, v: T) {
        a[g.i4(x, y)..].chunks_mut(g.w4).take(h >> 2).for_each(|l| l[..w >> 2].fill(v));
    }

    fn mark_edges(&mut self, x: usize, y: usize, w: usize, h: usize, v_bit: u8, h_bit: u8) {
        let e = &mut self.f.row.edges[self.g.i4(x, y)..];
        e.chunks_mut(self.g.w4).take(h >> 2).for_each(|l| l[0] |= v_bit);
        e[..w >> 2].iter_mut().for_each(|e| *e |= h_bit);
    }

    fn coding_unit(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<()> {
        let size = 1usize << log2;
        let slice_i = self.h.kind == SliceType::I;
        self.cu_bypass = self.pps.transquant_bypass && self.c.decision(TQ_BYPASS) != 0;
        let mut skip = false;
        if !slice_i {
            let mut inc = 0;
            if self.f.avail(x0, y0, x0 as i32 - 1, y0 as i32) && self.flags(x0 - 1, y0) & F_SKIP != 0 {
                inc += 1;
            }
            if self.f.avail(x0, y0, x0 as i32, y0 as i32 - 1) && self.flags(x0, y0 - 1) & F_SKIP != 0 {
                inc += 1;
            }
            skip = self.c.decision(SKIP + inc) != 0;
        }
        Self::fill(self.g, &mut self.f.row.depth, x0, y0, size, size, depth as u8);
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
            Self::fill(self.g, &mut self.f.row.flags, x0, y0, size, size, cu_flags);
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
            let min_cb = self.g.sps.min_cb_log2;
            if !intra || log2 == min_cb {
                part = self.part_mode(log2, intra);
            }
            self.cu_part = part;
            Self::fill(self.g, &mut self.f.row.flags, x0, y0, size, size, cu_flags);
            if intra {
                Self::fill(self.g, &mut self.f.row.ipm, x0, y0, size, size, 1);
                Self::fill(self.g, &mut self.f.row.mvf, x0, y0, size, size, MvField::default());
                self.intra_split = part == PART_NXN;
                if part == PART_2NX2N && self.g.sps.pcm && log2 >= self.g.sps.pcm_min_log2 && log2 <= self.g.sps.pcm_max_log2 {
                    pcm = self.c.e.terminate();
                }
                if pcm {
                    if self.g.sps.pcm_loop_filter_disabled {
                        cu_flags |= F_NOFILT;
                        Self::fill(self.g, &mut self.f.row.flags, x0, y0, size, size, cu_flags);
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
            self.max_depth = if intra { self.g.sps.depth_intra + self.intra_split as u32 } else { self.g.sps.depth_inter };
            self.transform_tree(x0, y0, x0, y0, log2, 0, 0, true, true)?;
        }
        // QP del CU
        Self::fill(self.g, &mut self.f.row.qp, x0, y0, size, size, self.qp_y as i8);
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
        if log2 == self.g.sps.min_cb_log2 {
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
        if !self.g.sps.amp {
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
        let d = self.c.d;
        if pos >= d.len() {
            return Err(Error::Eof);
        }
        let mut b = Bits::new(&d[pos..]);
        let n = 1usize << log2;
        let bits = self.g.sps.pcm_bits;
        let row = &mut self.f.row;
        let y = (y0 & ((1 << self.ctb_log2) - 1)) as u16;
        row.ops.push(Op::Pcm { x: x0 as u16, y, log2: log2 as u8, at: row.coef.len() as u32 });
        for i in 0..n * n * 3 / 2 {
            let k = bits[(i >= n * n) as usize];
            row.coef.push((0, (b.bits(k) << (8 - k)) as i16));
        }
        if b.left() < 0 {
            return Err(Error::Eof);
        }
        let used = (b.pos + 7) >> 3;
        self.c.e.restart(pos + used);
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
                if self.flags(x - 1, y) & F_INTRA != 0 {
                    self.ipm(x - 1, y)
                } else {
                    1
                }
            } else {
                1
            };
            let b = if y > 0 && (y - 1) >> self.ctb_log2 == y >> self.ctb_log2 && self.f.avail(x, y, x as i32, y as i32 - 1) {
                if self.flags(x, y - 1) & F_INTRA != 0 {
                    self.ipm(x, y - 1)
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
            Self::fill(self.g, &mut self.f.row.ipm, x, y, pb, pb, mode);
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
                let ct = self.depth(xcb, ycb) as usize;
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
        Self::fill(self.g, &mut self.f.row.mvf, xp, yp, w, h, mf);
        let y = (yp & ((1 << self.ctb_log2) - 1)) as u16;
        self.f.row.ops.push(Op::Inter { x: xp as u16, y, w: w as u8, h: h as u8 });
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
        let (r, i) = self.f.at(xn, yn);
        Some(r.mvf[i]).filter(|m| m.is_inter())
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
        let col = self.col?;
        let (pw, ph) = (self.g.w, self.g.h);
        let (xb, yb) = (xp + w, yp + h);
        if (yp >> self.ctb_log2) == (yb >> self.ctb_log2) && yb < ph && xb < pw {
            if let Some(m) = self.col_mv(col, (xb >> 4) << 4, (yb >> 4) << 4, ri, lx) {
                return Some(m);
            }
        }
        let (xc, yc) = (xp + w / 2, yp + h / 2);
        self.col_mv(col, (xc >> 4) << 4, (yc >> 4) << 4, ri, lx)
    }

    fn col_mv(&self, col: &RefEntry, x: usize, y: usize, ri: usize, lx: usize) -> Option<Mv> {
        let m = col.pic.motion(x, y)?;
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
        let col_diff = col.poc - m.rpoc[l];
        let cur_diff = self.poc - target.poc;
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
        let cur = self.poc;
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

    // ----- albero di trasformata -----
    fn transform_tree(&mut self, x0: usize, y0: usize, xb: usize, yb: usize, log2: u32, depth: u32, blk: usize, pcb: bool, pcr: bool) -> Result<()> {
        let sps_max = self.g.sps.max_tb_log2;
        let sps_min = self.g.sps.min_tb_log2;
        let split = if log2 <= sps_max && log2 > sps_min && depth < self.max_depth && !(self.intra_split && depth == 0) {
            self.c.decision(SPLIT_TF + (5 - log2 as usize)) != 0
        } else {
            let inter_split = self.g.sps.depth_inter == 0 && !self.cu_intra && self.cu_part != PART_2NX2N && depth == 0;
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
            let i = self.g.i4(x0, y0);
            self.f.row.flags[i..].chunks_mut(self.g.w4).take(size >> 2).for_each(|l| l[..size >> 2].iter_mut().for_each(|f| *f |= F_NZ));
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
        let mode = self.ipm(x0, y0) as usize;
        self.block(0, x0, y0, log2, mode, cbf_luma)?;
        // croma
        let (lc, x, y) = if log2 > 2 {
            (log2 - 1, x0, y0)
        } else if blk == 3 {
            (2, xb, yb)
        } else {
            return Ok(());
        };
        self.block(1, x / 2, y / 2, lc, self.chroma_mode as usize, cb)?;
        self.block(2, x / 2, y / 2, lc, self.chroma_mode as usize, cr)
    }

    /// Un blocco di trasformata del piano `c`, in (px, py) sul piano: `cbf` se ha residui.
    fn block(&mut self, c: usize, px: usize, py: usize, log2: u32, mode: usize, cbf: bool) -> Result<()> {
        if !cbf && !self.cu_intra {
            return Ok(());
        }
        let at = self.f.row.coef.len();
        let (mut how, mut qp) = (How::Dct, 0);
        if cbf {
            let mut scan_idx = 0;
            if self.cu_intra && (log2 == 2 || (log2 == 3 && c == 0)) {
                if (6..=14).contains(&mode) {
                    scan_idx = 2;
                } else if (22..=30).contains(&mode) {
                    scan_idx = 1;
                }
            }
            let skip = self.residual_coding(log2, c, scan_idx)?;
            how = if self.cu_bypass {
                How::Bypass
            } else if skip {
                How::Skip
            } else if self.cu_intra && c == 0 && log2 == 2 {
                How::Dst
            } else {
                How::Dct
            };
            qp = match c {
                0 => self.qp_y,
                1 => qp_chroma((self.qp_y + self.pps.cb_off + self.h.cb_off).clamp(0, 57)),
                _ => qp_chroma((self.qp_y + self.pps.cr_off + self.h.cr_off).clamp(0, 57)),
            };
        }
        let y = py & ((1 << self.ctb_log2 >> (c > 0) as u32) - 1);
        let row = &mut self.f.row;
        row.ops.push(Op::Block {
            c: c as u8,
            log2: log2 as u8,
            mode: if self.cu_intra { mode as u8 } else { NO_PRED },
            qp: qp as u8,
            how,
            x: px as u16,
            y: y as u16,
            n: (row.coef.len() - at) as u16,
            at: at as u32,
        });
        Ok(())
    }

    /// Legge i livelli di un blocco in `Row::coef`; vero se la trasformata si salta.
    fn residual_coding(&mut self, log2: u32, cidx: usize, scan_idx: usize) -> Result<bool> {
        let n = 1usize << log2;
        let chroma = cidx > 0;
        let ts = self.pps.transform_skip && !self.cu_bypass && log2 <= 2 && self.c.decision(TS_FLAG + chroma as usize) != 0;
        let (mut c, st) = (self.c.e, &mut self.c.st);
        let (off, shift) = if !chroma { (3 * (log2 - 2) + ((log2 - 1) >> 2), (log2 + 1) >> 2) } else { (15, log2 - 2) };
        let cmax = (log2 << 1) - 1;
        let mut px = 0;
        while px < cmax && c.decision(st, LAST_X + (off + (px >> shift)) as usize) != 0 {
            px += 1;
        }
        let mut py = 0;
        while py < cmax && c.decision(st, LAST_Y + (off + (py >> shift)) as usize) != 0 {
            py += 1;
        }
        let mut full = |p: u32| {
            if p > 3 {
                let nb = (p >> 1) - 1;
                ((2 + (p & 1)) << nb) + bypass_bits(&mut c, nb)
            } else {
                p
            }
        };
        let mut lx = full(px) as usize;
        let mut ly = full(py) as usize;
        if scan_idx == 2 {
            core::mem::swap(&mut lx, &mut ly);
        }
        if lx >= n || ly >= n {
            return Err(Error::Corrupt);
        }
        let scans = self.f.scans;
        let l = log2 as usize - 2;
        let sb_scan = &scans.grid[l][scan_idx][..];
        let in_scan = &scans.inner[scan_idx];
        let last_sb = scans.at[l][scan_idx][(ly >> 2) * 8 + (lx >> 2)] as usize;
        let last_pos = scans.inner_at[scan_idx][(ly & 3) * 4 + (lx & 3)];
        let out = &mut self.f.row.coef;
        let mut csbf = [0u8; 81];
        let mut g1ctx = 1usize;
        let sign_hiding = self.pps.sign_hiding && !self.cu_bypass;
        let sig_base = SIG + if chroma { 27 } else { 0 };
        for i in (0..=last_sb).rev() {
            let (xs, ys) = (sb_scan[i].0 as usize, sb_scan[i].1 as usize);
            let near = csbf[ys * 9 + xs + 1] | (csbf[(ys + 1) * 9 + xs] << 1);
            let middle = i < last_sb && i > 0;
            if middle && c.decision(st, CSBF + (near != 0) as usize + if chroma { 2 } else { 0 }) == 0 {
                continue;
            }
            csbf[ys * 9 + xs] = 1;
            let mut sig = [0u8; 16];
            let mut nsig = 0;
            let mut start = 16;
            if i == last_sb {
                sig[0] = last_pos;
                nsig = 1;
                start = last_pos as usize;
            }
            // Contesti dei flag: una tabella sola per tutto il sottoblocco, tranne il coefficiente DC.
            let (tab, base) = if log2 == 2 {
                (&CTX_IDX_MAP, sig_base)
            } else {
                let k = match (chroma, log2) {
                    (false, 3) => (if scan_idx == 0 { 9 } else { 15 }) + if xs + ys > 0 { 3 } else { 0 },
                    (false, _) => 21 + if xs + ys > 0 { 3 } else { 0 },
                    (true, 3) => 9,
                    (true, _) => 12,
                };
                (&SIG_NEAR[near as usize & 3], sig_base + k)
            };
            for pn in (1..start).rev() {
                let ctx = base + tab[in_scan[pn] as usize & 15] as usize;
                sig[nsig & 15] = pn as u8;
                nsig += c.decision(st, ctx) as usize;
            }
            if start > 0 {
                // Il DC: sottinteso se in un sottoblocco intermedio non c'è altro.
                let on = (middle && nsig == 0) || {
                    let ctx = if i == 0 { sig_base } else { base + tab[0] as usize };
                    c.decision(st, ctx) != 0
                };
                if on {
                    sig[nsig & 15] = 0;
                    nsig += 1;
                }
            }
            if nsig == 0 {
                continue;
            }
            let sig = &sig[..nsig.min(16)];
            // greater1 / greater2
            let mut ctx_set = if i > 0 && !chroma { 2 } else { 0 };
            if i != last_sb && g1ctx == 0 {
                ctx_set += 1;
            }
            g1ctx = 1;
            let g1base = GT1 + (ctx_set << 2) + if chroma { 16 } else { 0 };
            // Un bit per coefficiente, e il primo che supera 1.
            let mut g1 = 0u32;
            let mut first_g1 = 16;
            for m in 0..nsig.min(8) {
                if c.decision(st, g1base + g1ctx) != 0 {
                    g1 |= 1 << m;
                    g1ctx = 0;
                    first_g1 = first_g1.min(m);
                } else if g1ctx > 0 && g1ctx < 3 {
                    g1ctx += 1;
                }
            }
            let g2 = if g1 != 0 { c.decision(st, GT2 + ctx_set + if chroma { 4 } else { 0 }) as i32 } else { 0 };
            let hidden = sign_hiding && sig[0] as i32 - sig[nsig - 1] as i32 > 3;
            let nsign = nsig - hidden as usize;
            let signs = bypass_bits(&mut c, nsign as u32);
            let mut rice = 0u32;
            let mut sum = 0i32;
            for (m, &p) in sig.iter().enumerate() {
                let mut abs = 1 + (g1 >> m & 1) as i32 + if m == first_g1 { g2 } else { 0 };
                let thr = if m >= 8 {
                    1
                } else if m == first_g1 {
                    3
                } else {
                    2
                };
                if abs == thr {
                    let mut prefix = 0u32;
                    while prefix < 24 && c.bypass() != 0 {
                        prefix += 1;
                    }
                    let rem = if prefix <= 3 {
                        (prefix << rice) + bypass_bits(&mut c, rice)
                    } else {
                        let k = prefix - 3;
                        (((1u32 << k) + 2) << rice) + bypass_bits(&mut c, (k + rice).min(31))
                    };
                    abs += rem as i32;
                    if abs > 3 * (1 << rice) {
                        rice = (rice + 1).min(4);
                    }
                }
                sum += abs;
                let neg = if m < nsign { signs >> (nsign - 1 - m) & 1 != 0 } else { sum & 1 != 0 };
                let p = in_scan[p as usize & 15] as usize;
                let v = if neg { -abs } else { abs };
                out.push((((ys * 4 + (p >> 2)) * n + xs * 4 + (p & 3)) as u16, v.clamp(-32768, 32767) as i16));
            }
        }
        self.c.e = c;
        Ok(ts)
    }
}
