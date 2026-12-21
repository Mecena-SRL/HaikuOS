//! VP9: decodifica delle piastrelle — partizioni, modi, vettori di moto, coefficienti, ricostruzione.
//! Le regole di contesto seguono libvpx (BSD-3-Clause, vedi prisma/data/NOTICE-vp9.txt).
use super::probs::{self, Bool, Counts, Probs, RefMode, DC, NEAR, NEAREST, NEW, ZERO};
use super::recon::{self, Edge, Mc, Pic, Scale};
use super::{tab, Hdr};
use crate::{Error, Result};
use alloc::{rc::Rc, vec::Vec};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Mv {
    pub y: i16,
    pub x: i16,
}

impl Mv {
    fn neg(self) -> Mv {
        Mv { y: self.y.wrapping_neg(), x: self.x.wrapping_neg() }
    }
}

/// Riferimento e vettori di un 8×8, tenuti per il fotogramma dopo.
#[derive(Clone, Copy, Default)]
pub struct MvRef {
    pub rf: [i8; 2],
    pub mv: [Mv; 2],
}

/// Un 8×8 del fotogramma. `rf`: 0 intra, 1 LAST, 2 GOLDEN, 3 ALTREF, −1 nessuno.
#[derive(Clone, Copy, Default)]
pub struct Mi {
    pub bs: u8,
    pub tx: u8,
    pub skip: bool,
    pub seg: u8,
    pub seg_pred: bool,
    pub filter: u8,
    pub mode: u8,
    pub uv_mode: u8,
    pub rf: [i8; 2],
    pub sub: [u8; 4],
    pub mv: [[Mv; 2]; 4],
}

impl Mi {
    pub fn inter(&self) -> bool {
        self.rf[0] > 0
    }
    fn comp(&self) -> bool {
        self.rf[1] > 0
    }
    fn mvref(&self) -> MvRef {
        MvRef { rf: self.rf, mv: self.mv[3] }
    }
}

// Dimensioni: 4×4, 4×8, 8×4, 8×8, 8×16, 16×8, 16×16, 16×32, 32×16, 32×32, 32×64, 64×32, 64×64.
pub const BW: [u8; 13] = [1, 1, 1, 1, 1, 2, 2, 2, 4, 4, 4, 8, 8];
pub const BH: [u8; 13] = [1, 1, 1, 1, 2, 1, 2, 4, 2, 4, 8, 4, 8];
const MAX_TX: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const MAX_UV: [u8; 13] = [0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3];
const SIZE_GROUP: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
/// Traccia lasciata nei contesti di partizione: 15 >> log2(lato / 4).
const PART_W: [u8; 13] = [15, 15, 7, 7, 7, 3, 3, 3, 1, 1, 1, 0, 0];
const PART_H: [u8; 13] = [15, 7, 15, 7, 3, 7, 3, 1, 3, 1, 0, 1, 0];

pub fn uv_tx(bs: u8, tx: u8) -> u8 {
    tx.min(MAX_UV[bs as usize])
}

/// Vicini da cui si copiano i vettori: (riga, colonna) in 8×8.
const NEIGH: [[(i8, i8); 8]; 10] = [
    [(-1, 0), (0, -1), (-1, -1), (-2, 0), (0, -2), (-2, -1), (-1, -2), (-2, -2)],
    [(0, -1), (-1, 0), (1, -1), (-1, -1), (0, -2), (-2, 0), (-2, -1), (-1, -2)],
    [(-1, 0), (0, -1), (-1, 1), (-1, -1), (-2, 0), (0, -2), (-1, -2), (-2, -1)],
    [(-1, 0), (0, -1), (-1, 1), (1, -1), (-1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(0, -1), (-1, 0), (2, -1), (-1, -1), (-1, 1), (0, -3), (-3, 0), (-3, -3)],
    [(-1, 0), (0, -1), (-1, 2), (-1, -1), (1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(-1, 1), (1, -1), (-1, 2), (2, -1), (-1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(0, -1), (-1, 0), (4, -1), (-1, 2), (-1, -1), (0, -3), (-3, 0), (2, -1)],
    [(-1, 0), (0, -1), (-1, 4), (2, -1), (-1, -1), (-3, 0), (0, -3), (-1, 2)],
    [(-1, 3), (3, -1), (-1, 4), (4, -1), (-1, -1), (-1, 0), (0, -1), (-1, 6)],
];

/// Contesto del modo inter dalla somma dei due vicini (intra 9, ZERO 3, NEW 1).
const MODE_CTX: [u8; 19] = [2, 3, 4, 1, 3, 0, 0, 0, 0, 5, 5, 0, 5, 0, 0, 0, 0, 0, 6];
const SUB_COL: [[u8; 2]; 4] = [[1, 2], [1, 3], [3, 2], [3, 3]];

/// Tipo di trasformata per modo intra: 1 ADST verticale, 2 orizzontale, 3 entrambe.
const TX_TYPE: [u8; 10] = [1, 2, 0, 0, 3, 1, 2, 1, 2, 3];

static BAND4: [u8; 16] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5];
static BAND8: [u8; 21] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];

static SCANS: [[&[u16]; 3]; 4] = [
    [&tab::DEFAULT_SCAN_4X4, &tab::ROW_SCAN_4X4, &tab::COL_SCAN_4X4],
    [&tab::DEFAULT_SCAN_8X8, &tab::ROW_SCAN_8X8, &tab::COL_SCAN_8X8],
    [&tab::DEFAULT_SCAN_16X16, &tab::ROW_SCAN_16X16, &tab::COL_SCAN_16X16],
    [&tab::DEFAULT_SCAN_32X32, &tab::DEFAULT_SCAN_32X32, &tab::DEFAULT_SCAN_32X32],
];
static NBS: [[&[u16]; 3]; 4] = [
    [&tab::DEFAULT_SCAN_4X4_NB, &tab::ROW_SCAN_4X4_NB, &tab::COL_SCAN_4X4_NB],
    [&tab::DEFAULT_SCAN_8X8_NB, &tab::ROW_SCAN_8X8_NB, &tab::COL_SCAN_8X8_NB],
    [&tab::DEFAULT_SCAN_16X16_NB, &tab::ROW_SCAN_16X16_NB, &tab::COL_SCAN_16X16_NB],
    [&tab::DEFAULT_SCAN_32X32_NB, &tab::DEFAULT_SCAN_32X32_NB, &tab::DEFAULT_SCAN_32X32_NB],
];

static CAT: [(i32, &[u8]); 6] = [
    (5, &[159]),
    (7, &[165, 145]),
    (11, &[173, 148, 140]),
    (19, &[176, 155, 140, 135]),
    (35, &[180, 157, 141, 134, 130]),
    (67, &[254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129]),
];

/// Stato di un fotogramma in decodifica.
pub struct Ctx<'a> {
    pub h: &'a Hdr,
    pub p: &'a Probs,
    /// Probabilità di partizione: quelle fisse nei fotogrammi intra.
    pub part: &'a [[u8; 3]; 16],
    pub counts: &'a mut Counts,
    pub cols: usize,
    pub rows: usize,
    pub mi: Vec<Mi>,
    pub prev: Option<&'a [MvRef]>,
    pub prev_seg: &'a [u8],
    pub seg: Vec<u8>,
    pub refs: &'a [Option<(Rc<Pic>, Scale)>; 3],
    pub cur: Pic,
    pub dq: [[[i32; 2]; 2]; 8],
    pub above_nz: [Vec<u8>; 3],
    pub left_nz: [[u8; 16]; 3],
    pub above_part: Vec<u8>,
    pub left_part: [u8; 8],
    pub r: Bool<'a>,
    /// Colonne della piastrella corrente.
    pub c0: usize,
    pub c1: usize,
    pub coef: [i32; 1024],
    /// Energia dei coefficienti già letti (i vicini di contesto vengono sempre prima: non si azzera).
    pub cache: [u8; 1024],
}

/// Posizione e vicini del blocco corrente.
#[derive(Clone, Copy)]
struct Pos {
    r: usize,
    c: usize,
    bs: u8,
    /// Larghezza e altezza in 8×8, intere e tagliate al fotogramma.
    bw: usize,
    bh: usize,
    vw: usize,
    vh: usize,
    a: Option<usize>,
    l: Option<usize>,
}

impl Ctx<'_> {
    pub fn tile(&mut self, r0: usize, r1: usize) -> Result<()> {
        for r in (r0..r1).step_by(8) {
            self.left_nz = [[0; 16]; 3];
            self.left_part = [0; 8];
            for c in (self.c0..self.c1).step_by(8) {
                self.partition(r, c, 0)?;
                if self.r.overrun() {
                    return Err(Error::Corrupt);
                }
            }
        }
        Ok(())
    }

    /// `lev`: 0 = 64×64 … 3 = 8×8.
    fn partition(&mut self, r: usize, c: usize, lev: usize) -> Result<()> {
        if r >= self.rows || c >= self.cols {
            return Ok(());
        }
        let n = 8usize >> lev;
        let half = n / 2;
        let bit = |v: &[u8]| v.iter().any(|&x| x >> lev & 1 != 0) as usize;
        let ctx = lev * 4 + bit(&self.left_part[r & 7..][..1]) * 2 + bit(&self.above_part[c..][..1]);
        let p = &self.part[ctx];
        let part = match (r + half < self.rows, c + half < self.cols) {
            (true, true) => self.r.tree(&probs::PARTITION_TREE, p),
            (false, true) => 1 + 2 * self.r.read(p[1]) as usize,
            (true, false) => 2 + self.r.read(p[2]) as usize,
            _ => 3,
        };
        self.counts.partition[ctx][part] += 1;
        let bs = (12 - 3 * lev - part) as u8;
        if lev == 3 {
            self.block(r, c, bs)?;
        } else {
            match part {
                0 => self.block(r, c, bs)?,
                1 => {
                    self.block(r, c, bs)?;
                    if r + half < self.rows {
                        self.block(r + half, c, bs)?;
                    }
                }
                2 => {
                    self.block(r, c, bs)?;
                    if c + half < self.cols {
                        self.block(r, c + half, bs)?;
                    }
                }
                _ => {
                    for (y, x) in [(0, 0), (0, half), (half, 0), (half, half)] {
                        self.partition(r + y, c + x, lev + 1)?;
                    }
                }
            }
        }
        if lev == 3 || part != 3 {
            self.above_part[c..c + n].fill(PART_W[bs as usize]);
            self.left_part[r & 7..][..n].fill(PART_H[bs as usize]);
        }
        Ok(())
    }

    fn block(&mut self, r: usize, c: usize, bs: u8) -> Result<()> {
        let (bw, bh) = (BW[bs as usize] as usize, BH[bs as usize] as usize);
        let at = r * self.cols + c;
        let b = Pos {
            r,
            c,
            bs,
            bw,
            bh,
            vw: bw.min(self.cols - c),
            vh: bh.min(self.rows - r),
            a: (r > 0).then(|| at - self.cols),
            l: (c > self.c0).then(|| at - 1),
        };
        let mut m = Mi { bs, rf: [0, -1], filter: 3, ..Default::default() };
        if self.h.intra {
            self.intra_frame_modes(&b, &mut m);
        } else {
            self.inter_frame_modes(&b, &mut m)?;
        }
        if m.skip {
            for p in 0..3 {
                let (w, h, x, y) = self.plane_units(&b, p);
                self.above_nz[p][x..x + w].fill(0);
                self.left_nz[p][y..y + h].fill(0);
            }
        }
        if m.inter() {
            self.predict_inter(&b, &m)?;
            if !m.skip && !self.residual(&b, &m) && bs >= 3 {
                m.skip = true;
            }
        } else {
            self.residual(&b, &m);
        }
        for y in 0..b.vh {
            self.mi[at + y * self.cols..][..b.vw].fill(m);
        }
        Ok(())
    }

    /// Larghezza e altezza del blocco nel piano, in 4×4, e posizione nei contesti.
    fn plane_units(&self, b: &Pos, p: usize) -> (usize, usize, usize, usize) {
        let s = (p > 0) as usize;
        (2 * b.bw >> s, 2 * b.bh >> s, 2 * b.c >> s, 2 * (b.r & 7) >> s)
    }

    // -------------------------------------------------------- modi

    fn feature(&self, seg: u8, f: usize) -> Option<i32> {
        if self.h.seg.enabled {
            self.h.seg.data[seg as usize][f]
        } else {
            None
        }
    }

    fn seg_fill(&mut self, b: &Pos, v: Option<u8>) {
        for y in 0..b.vh {
            let i = (b.r + y) * self.cols + b.c;
            match v {
                Some(v) => self.seg[i..i + b.vw].fill(v),
                None => self.seg[i..i + b.vw].copy_from_slice(&self.prev_seg[i..i + b.vw]),
            }
        }
    }

    fn read_skip(&mut self, b: &Pos, m: &mut Mi) {
        if self.feature(m.seg, 3).is_some() {
            m.skip = true;
            return;
        }
        let ctx = b.a.map_or(0, |i| self.mi[i].skip as usize) + b.l.map_or(0, |i| self.mi[i].skip as usize);
        m.skip = self.r.read(self.p.skip[ctx]);
        self.counts.skip[ctx][m.skip as usize] += 1;
    }

    fn read_tx(&mut self, b: &Pos, m: &mut Mi, select: bool) {
        let max = MAX_TX[b.bs as usize];
        if !select || self.h.tx_mode != 4 || b.bs < 3 {
            m.tx = max.min(self.h.tx_mode.min(3));
            return;
        }
        let of = |i: usize| if self.mi[i].skip { max } else { self.mi[i].tx };
        let (a, l) = match (b.a, b.l) {
            (Some(a), Some(l)) => (of(a), of(l)),
            (Some(i), None) | (None, Some(i)) => (of(i), of(i)),
            _ => (max, max),
        };
        let ctx = (a + l > max) as usize;
        let p: &[u8] = match max {
            1 => &self.p.tx8[ctx],
            2 => &self.p.tx16[ctx],
            _ => &self.p.tx32[ctx],
        };
        while m.tx < max && self.r.read(p[m.tx as usize]) {
            m.tx += 1;
        }
        self.counts.tx[max as usize - 1][ctx][m.tx as usize] += 1;
    }

    fn intra_frame_modes(&mut self, b: &Pos, m: &mut Mi) {
        if self.h.seg.enabled {
            if self.h.seg.update_map {
                m.seg = self.r.tree(&probs::SEG_TREE, &self.h.seg.tree) as u8;
                self.seg_fill(b, Some(m.seg));
            } else {
                self.seg_fill(b, None);
            }
        }
        self.read_skip(b, m);
        self.read_tx(b, m, true);
        let above = b.a.map_or([DC; 2], |i| [self.mi[i].sub[2], self.mi[i].sub[3]]);
        let left = b.l.map_or([DC; 2], |i| [self.mi[i].sub[1], self.mi[i].sub[3]]);
        let mut read = |a: u8, l: u8| self.r.tree(&probs::INTRA_TREE, &tab::KF_YMODE_PROBS[(a as usize * 10 + l as usize) * 9..][..9]) as u8;
        if b.bs >= 3 {
            m.sub = [read(above[0], left[0]); 4];
        } else {
            let (dx, dy) = (if b.bs == 2 { 2 } else { 1 }, if b.bs == 1 { 2 } else { 1 });
            for y in (0..2).step_by(dy) {
                for x in (0..2).step_by(dx) {
                    let a = if y > 0 { m.sub[x] } else { above[x] };
                    let l = if x > 0 { m.sub[y * 2] } else { left[y] };
                    let v = read(a, l);
                    fill_sub(&mut m.sub, y * 2 + x, dx, dy, v);
                }
            }
        }
        m.mode = m.sub[3];
        m.uv_mode = self.r.tree(&probs::INTRA_TREE, &tab::KF_UVMODE_PROBS[m.mode as usize * 9..][..9]) as u8;
    }

    fn inter_frame_modes(&mut self, b: &Pos, m: &mut Mi) -> Result<()> {
        if self.h.seg.enabled {
            let mut pred = 7;
            for y in 0..b.vh {
                let i = (b.r + y) * self.cols + b.c;
                pred = self.prev_seg[i..i + b.vw].iter().fold(pred, |a, &v| a.min(v));
            }
            if !self.h.seg.update_map {
                m.seg = pred;
                self.seg_fill(b, None);
            } else {
                if self.h.seg.temporal {
                    let ctx = b.a.map_or(0, |i| self.mi[i].seg_pred as usize) + b.l.map_or(0, |i| self.mi[i].seg_pred as usize);
                    m.seg_pred = self.r.read(self.h.seg.pred[ctx]);
                }
                m.seg = if m.seg_pred { pred } else { self.r.tree(&probs::SEG_TREE, &self.h.seg.tree) as u8 };
                self.seg_fill(b, Some(m.seg));
            }
        }
        self.read_skip(b, m);
        let (a, l) = (b.a.map(|i| self.mi[i]), b.l.map(|i| self.mi[i]));
        let inter = match self.feature(m.seg, 2) {
            Some(v) => v != 0,
            None => {
                let ctx = match (&a, &l) {
                    (Some(a), Some(l)) => match (a.inter(), l.inter()) {
                        (false, false) => 3,
                        (true, true) => 0,
                        _ => 1,
                    },
                    (Some(e), None) | (None, Some(e)) => 2 * !e.inter() as usize,
                    _ => 0,
                };
                let v = self.r.read(self.p.is_inter[ctx]);
                self.counts.is_inter[ctx][v as usize] += 1;
                v
            }
        };
        self.read_tx(b, m, !m.skip || !inter);
        if inter {
            return self.inter_modes(b, m, a.as_ref(), l.as_ref());
        }
        let mut read = |g: usize| {
            let v = self.r.tree(&probs::INTRA_TREE, &self.p.y_mode[g]);
            self.counts.y_mode[g][v] += 1;
            v as u8
        };
        if b.bs >= 3 {
            m.sub = [read(SIZE_GROUP[b.bs as usize] as usize); 4];
        } else {
            let (dx, dy) = (if b.bs == 2 { 2 } else { 1 }, if b.bs == 1 { 2 } else { 1 });
            for y in (0..2).step_by(dy) {
                for x in (0..2).step_by(dx) {
                    let v = read(0);
                    fill_sub(&mut m.sub, y * 2 + x, dx, dy, v);
                }
            }
        }
        m.mode = m.sub[3];
        let uv = self.r.tree(&probs::INTRA_TREE, &self.p.uv_mode[m.mode as usize]);
        self.counts.uv_mode[m.mode as usize][uv] += 1;
        m.uv_mode = uv as u8;
        Ok(())
    }

    fn read_refs(&mut self, m: &mut Mi, a: Option<&Mi>, l: Option<&Mi>) {
        if let Some(v) = self.feature(m.seg, 2) {
            m.rf = [v as i8, -1];
            return;
        }
        let (fixed, var) = (self.h.comp_fixed, self.h.comp_var);
        let mut comp = self.h.ref_mode == RefMode::Compound;
        if self.h.ref_mode == RefMode::Select {
            let ctx = ctx_comp(a, l, fixed);
            comp = self.r.read(self.p.comp[ctx]);
            self.counts.comp[ctx][comp as usize] += 1;
        }
        if comp {
            let i = self.h.sign_bias[fixed as usize] as usize;
            let ctx = ctx_comp_ref(a, l, fixed, var, 1 - i);
            let v = self.r.read(self.p.comp_ref[ctx]) as usize;
            self.counts.comp_ref[ctx][v] += 1;
            m.rf[i] = fixed;
            m.rf[1 - i] = var[v];
            return;
        }
        let ctx = ctx_single1(a, l);
        let v = self.r.read(self.p.single_ref[ctx][0]) as usize;
        self.counts.single_ref[ctx][0][v] += 1;
        m.rf[0] = 1;
        if v == 1 {
            let ctx = ctx_single2(a, l);
            let v = self.r.read(self.p.single_ref[ctx][1]) as usize;
            self.counts.single_ref[ctx][1][v] += 1;
            m.rf[0] = 2 + v as i8;
        }
    }

    fn neighbours(&self, b: &Pos) -> [Option<usize>; 8] {
        NEIGH[(b.bs as usize).saturating_sub(3)].map(|(y, x)| {
            let (r, c) = (b.r as isize + y as isize, b.c as isize + x as isize);
            (r >= 0 && r < self.rows as isize && c >= self.c0 as isize && c < self.c1 as isize).then(|| r as usize * self.cols + c as usize)
        })
    }

    /// I due vettori candidati per un riferimento; `sub` è il sottoblocco 4×4 (o nessuno).
    fn find_mvs(&self, b: &Pos, nb: &[Option<usize>; 8], rf: i8, sub: Option<usize>) -> [Mv; 2] {
        let mut out = [Mv::default(); 2];
        self.gather(b, nb, rf, sub, &mut out);
        let border = 128;
        let lim = |v: i16, at: usize, size: usize, total: usize| {
            let lo = -(at as i32 * 64) - border;
            let hi = (total as i32 - size as i32 - at as i32) * 64 + border;
            (v as i32).min(hi).max(lo) as i16
        };
        out.map(|v| Mv { y: lim(v.y, b.r, b.bh, self.rows), x: lim(v.x, b.c, b.bw, self.cols) })
    }

    fn gather(&self, b: &Pos, nb: &[Option<usize>; 8], rf: i8, sub: Option<usize>, out: &mut [Mv; 2]) {
        let mut n = 0;
        // vero quando la lista è completa
        let mut add = |v: Mv| {
            if n == 0 {
                out[0] = v;
                n = 1;
                false
            } else if v != out[0] {
                out[1] = v;
                true
            } else {
                false
            }
        };
        for (i, p) in nb.iter().enumerate() {
            let Some(p) = *p else { continue };
            let k = &self.mi[p];
            let Some(j) = k.rf.iter().position(|&x| x == rf) else { continue };
            let v = match sub {
                Some(s) if i < 2 && k.bs < 3 => {
                    let col0 = NEIGH[0][i].1 == 0;
                    k.mv[SUB_COL[s][col0 as usize] as usize][j]
                }
                _ => k.mv[3][j],
            };
            if add(v) {
                return;
            }
        }
        let pv = self.prev.map(|p| p[b.r * self.cols + b.c]);
        if let Some(p) = &pv {
            if let Some(j) = p.rf.iter().position(|&x| x == rf) {
                if add(p.mv[j]) {
                    return;
                }
            }
        }
        let bias = &self.h.sign_bias;
        let mut other = |k: MvRef| {
            let turn = |j: usize| if bias[k.rf[j] as usize] != bias[rf as usize] { k.mv[j].neg() } else { k.mv[j] };
            (k.rf[0] > 0 && k.rf[0] != rf && add(turn(0))) || (k.rf[1] > 0 && k.rf[1] != rf && k.mv[1] != k.mv[0] && add(turn(1)))
        };
        for p in nb.iter().flatten() {
            if self.mi[*p].inter() && other(self.mi[*p].mvref()) {
                return;
            }
        }
        if let Some(p) = pv {
            other(p);
        }
    }

    /// Senza l'ottavo di pixel i vettori dispari si accorciano verso zero.
    fn lower(&self, v: Mv) -> Mv {
        if self.h.hp && small(v) {
            return v;
        }
        let f = |x: i16| if x & 1 != 0 { x - x.signum() } else { x };
        Mv { y: f(v.y), x: f(v.x) }
    }

    fn read_mv(&mut self, base: Mv) -> Result<Mv> {
        let hp = self.h.hp && small(base);
        let j = self.r.tree(&probs::PARTITION_TREE, &self.p.joint);
        self.counts.joint[j] += 1;
        let dy = if j >= 2 { self.mv_comp(0, hp) } else { 0 };
        let dx = if j & 1 != 0 { self.mv_comp(1, hp) } else { 0 };
        let (y, x) = (base.y as i32 + dy, base.x as i32 + dx);
        if y.abs() >= 1 << 14 || x.abs() >= 1 << 14 {
            return Err(Error::Corrupt);
        }
        Ok(Mv { y: y as i16, x: x as i16 })
    }

    fn mv_comp(&mut self, k: usize, use_hp: bool) -> i32 {
        let (p, n, r) = (&self.p.mv[k], &mut self.counts.mv[k], &mut self.r);
        let sign = r.read(p.sign);
        n.sign[sign as usize] += 1;
        let class = r.tree(&probs::CLASS_TREE, &p.classes);
        n.classes[class] += 1;
        let mut d = 0usize;
        let mut mag = 0;
        if class == 0 {
            d = r.read(p.class0) as usize;
            n.class0[d] += 1;
        } else {
            for i in 0..class {
                let v = r.read(p.bits[i]) as usize;
                n.bits[i][v] += 1;
                d |= v << i;
            }
            mag = 2 << (class + 2);
        }
        let (fp, nf) = if class == 0 { (&p.class0_fp[d], &mut n.class0_fp[d]) } else { (&p.fp, &mut n.fp) };
        let f = r.tree(&probs::PARTITION_TREE, fp);
        nf[f] += 1;
        let (hp, nh) = if class == 0 { (p.class0_hp, &mut n.class0_hp) } else { (p.hp, &mut n.hp) };
        // il bit mancante vale 1 e si conta lo stesso
        let h = !use_hp || r.read(hp);
        nh[h as usize] += 1;
        mag += (d << 3 | f << 1 | h as usize) as i32 + 1;
        if sign {
            -mag
        } else {
            mag
        }
    }

    fn inter_modes(&mut self, b: &Pos, m: &mut Mi, a: Option<&Mi>, l: Option<&Mi>) -> Result<()> {
        self.read_refs(m, a, l);
        let nr = 1 + m.comp() as usize;
        if m.rf[..nr].iter().any(|&f| !(1..4).contains(&f) || self.refs[f as usize - 1].is_none()) {
            return Err(Error::Corrupt);
        }
        let nb = self.neighbours(b);
        let sum: usize = nb[..2]
            .iter()
            .flatten()
            .map(|&i| match self.mi[i].mode {
                NEAREST | NEAR => 0,
                ZERO => 3,
                NEW => 1,
                _ => 9,
            })
            .sum();
        let ctx = MODE_CTX[sum] as usize;
        let read_mode = |s: &mut Self| {
            let v = s.r.tree(&probs::INTER_TREE, &s.p.inter_mode[ctx]);
            s.counts.inter_mode[ctx][v] += 1;
            NEAREST + v as u8
        };
        if self.feature(m.seg, 3).is_some() {
            if b.bs < 3 {
                return Err(Error::Corrupt);
            }
            m.mode = ZERO;
        } else if b.bs >= 3 {
            m.mode = read_mode(self);
        }
        m.filter = self.h.filter;
        if self.h.filter == 4 {
            let of = |e: Option<&Mi>| e.map_or(3, |e| e.filter as usize);
            let (x, y) = (of(l), of(a));
            let ctx = match () {
                _ if x == y => x,
                _ if x == 3 => y,
                _ if y == 3 => x,
                _ => 3,
            };
            let v = self.r.tree(&probs::FILTER_TREE, &self.p.filter[ctx.min(3)]);
            self.counts.filter[ctx.min(3)][v] += 1;
            m.filter = v as u8;
        }
        if b.bs >= 3 {
            let mut mv = [Mv::default(); 2];
            if m.mode != ZERO {
                for j in 0..nr {
                    mv[j] = self.lower(self.find_mvs(b, &nb, m.rf[j], None)[(m.mode == NEAR) as usize]);
                }
                if m.mode == NEW {
                    for v in &mut mv[..nr] {
                        *v = self.read_mv(*v)?;
                    }
                }
            }
            m.mv = [mv; 4];
            return Ok(());
        }
        let (dx, dy) = (if b.bs == 2 { 2 } else { 1 }, if b.bs == 1 { 2 } else { 1 });
        let mut best: Option<[Mv; 2]> = None;
        for y in (0..2).step_by(dy) {
            for x in (0..2).step_by(dx) {
                let k = y * 2 + x;
                m.mode = read_mode(self);
                let mut mv = [Mv::default(); 2];
                match m.mode {
                    NEAREST | NEAR => {
                        for j in 0..nr {
                            mv[j] = self.sub_mv(b, &nb, m, k, j);
                        }
                    }
                    NEW => {
                        let base = *best.get_or_insert_with(|| {
                            let mut v = [Mv::default(); 2];
                            for j in 0..nr {
                                v[j] = self.lower(self.find_mvs(b, &nb, m.rf[j], None)[0]);
                            }
                            v
                        });
                        for j in 0..nr {
                            mv[j] = self.read_mv(base[j])?;
                        }
                    }
                    _ => {}
                }
                fill_sub(&mut m.mv, k, dx, dy, mv);
            }
        }
        Ok(())
    }

    /// NEAREST e NEAR di un sottoblocco: contano prima i sottoblocchi già letti.
    fn sub_mv(&self, b: &Pos, nb: &[Option<usize>; 8], m: &Mi, k: usize, j: usize) -> Mv {
        let near = m.mode == NEAR;
        let list = || self.find_mvs(b, nb, m.rf[j], Some(k));
        if k == 0 {
            return list()[near as usize];
        }
        let nearest = m.mv[if k == 3 { 2 } else { 0 }][j];
        if !near {
            return nearest;
        }
        if k == 3 {
            for i in [1, 0] {
                if m.mv[i][j] != nearest {
                    return m.mv[i][j];
                }
            }
        }
        list().into_iter().find(|&v| v != nearest).unwrap_or_default()
    }

    // -------------------------------------------------------- predizione inter

    fn predict_inter(&mut self, b: &Pos, m: &Mi) -> Result<()> {
        for j in 0..1 + m.comp() as usize {
            let Some((rp, sc)) = self.refs[m.rf[j] as usize - 1].as_ref() else { return Err(Error::Corrupt) };
            if b.bs >= 3 {
                for p in 0..3 {
                    let s = (p > 0) as usize;
                    mc_block(&mut self.cur, rp, sc, b, (self.rows, self.cols), p, (0, 0), (8 * b.bw >> s, 8 * b.bh >> s), m.mv[3][j], m.filter, j > 0);
                }
                continue;
            }
            for k in 0..4 {
                mc_block(&mut self.cur, rp, sc, b, (self.rows, self.cols), 0, ((k & 1) * 4, (k >> 1) * 4), (4, 4), m.mv[k][j], m.filter, j > 0);
            }
            // il vettore della crominanza è la media dei quattro
            let q = |f: fn(&Mv) -> i16| {
                let v: i32 = m.mv.iter().map(|v| f(&v[j]) as i32).sum();
                ((if v < 0 { v - 2 } else { v + 2 }) / 4) as i16
            };
            let mv = Mv { y: q(|v| v.y), x: q(|v| v.x) };
            for p in 1..3 {
                mc_block(&mut self.cur, rp, sc, b, (self.rows, self.cols), p, (0, 0), (4, 4), mv, m.filter, j > 0);
            }
        }
        Ok(())
    }

    // -------------------------------------------------------- residui

    /// Predizione intra e residui di tutti i piani; vero se c'è almeno un coefficiente.
    fn residual(&mut self, b: &Pos, m: &Mi) -> bool {
        let inter = m.inter();
        let mut any = false;
        for p in 0..3 {
            let s = (p > 0) as usize;
            let tx = if p == 0 { m.tx } else { uv_tx(m.bs, m.tx) } as usize;
            let step = 1usize << tx;
            let (w4, h4, cx, cy) = self.plane_units(b, p);
            // blocchi che cominciano dentro il fotogramma allineato a 8
            let (fw, fh) = (2 * self.cols >> s, 2 * self.rows >> s);
            // con un numero dispari di 8×8 la crominanza arriva a metà: vale il conto dei quarti di blocco
            let vw = (w4 as isize - ((2 * (b.bw - b.vw)) >> s) as isize) as usize;
            let vh = (h4 as isize - ((2 * (b.bh - b.vh)) >> s) as isize) as usize;
            let (px, py) = (8 * b.c >> s, 8 * b.r >> s);
            let st = self.cur.stride[p];
            for y in (0..vh).step_by(step) {
                for x in (0..vw).step_by(step) {
                    let mut ty = 0;
                    if !inter {
                        let mode = if p > 0 { m.uv_mode } else if b.bs < 3 { m.sub[y * 2 + x] } else { m.mode };
                        let e = Edge { up: y > 0 || b.a.is_some(), left: x > 0 || b.l.is_some(), right: x + step < w4, fw: 4 * fw, fh: 4 * fh };
                        recon::intra(&mut self.cur.p[p], st, px + 4 * x, py + 4 * y, tx, mode, &e);
                        if p == 0 && !self.h.lossless && tx < 3 {
                            ty = TX_TYPE[mode as usize] as usize;
                        }
                    }
                    if m.skip {
                        continue;
                    }
                    // contesto del primo coefficiente, limitato a quel che sta nel fotogramma
                    let (aw, ah) = (step.min(vw - x), step.min(vh - y));
                    let nz = |v: &[u8]| v.iter().any(|&k| k != 0) as usize;
                    let ctx = nz(&self.above_nz[p][cx + x..][..step]) + nz(&self.left_nz[p][cy + y..][..step]);
                    let (eob, rows) = self.tokens(p, tx, ty, inter, m.seg as usize, ctx);
                    let v = (eob > 0) as u8;
                    let (a, l) = (&mut self.above_nz[p][cx + x..][..step], &mut self.left_nz[p][cy + y..][..step]);
                    a[..aw].fill(v);
                    a[aw..].fill(0);
                    l[..ah].fill(v);
                    l[ah..].fill(0);
                    if eob > 0 {
                        any = true;
                        recon::inverse(&mut self.coef, &mut self.cur.p[p][(py + 4 * y) * st + px + 4 * x..], st, tx, ty, self.h.lossless, rows, eob == 1);
                    }
                }
            }
        }
        any
    }

    /// Coefficienti di una trasformata in `coef`; ritorna quanti e quante righe toccano.
    fn tokens(&mut self, p: usize, tx: usize, ty: usize, inter: bool, seg: usize, mut ctx: usize) -> (usize, usize) {
        let pt = (p > 0) as usize;
        let max = 16usize << (2 * tx);
        let sc = if ty == 3 { 0 } else { ty };
        let (scan, nb) = (&SCANS[tx][sc][..max], &NBS[tx][sc][..2 * max]);
        let bands: &[u8] = if tx == 0 { &BAND4 } else { &BAND8 };
        let probs = &self.p.coef[tx][pt][inter as usize];
        let nc = &mut self.counts.coef[tx][pt][inter as usize];
        let ne = &mut self.counts.eob[tx][pt][inter as usize];
        let dq = self.dq[seg][pt];
        let sh = (tx == 3) as u32;
        let r = &mut self.r;
        let cache = &mut self.cache;
        let mut top = 0usize;
        let mut c = 0usize;
        let mut check = true;
        while c < max {
            let band = bands.get(c).map_or(5, |&b| b as usize);
            if c > 0 {
                ctx = (1 + cache[nb[2 * c - 2] as usize & 1023] as usize + cache[nb[2 * c - 1] as usize & 1023] as usize) >> 1;
            }
            let q = &probs[band][ctx];
            let n = &mut nc[band][ctx];
            if check {
                ne[band][ctx] += 1;
                if !r.read(q[0]) {
                    n[3] += 1;
                    break;
                }
            }
            let pos = scan[c] as usize & 1023;
            let d = dq[(c > 0) as usize];
            c += 1;
            if !r.read(q[1]) {
                n[0] += 1;
                cache[pos] = 0;
                check = false;
                continue;
            }
            check = true;
            let (v, e) = if !r.read(q[2]) {
                n[1] += 1;
                (1, 1)
            } else {
                n[2] += 1;
                let t = &tab::MODEL_PARETO8[q[2] as usize * 8..][..8];
                if !r.read(t[0]) {
                    if !r.read(t[1]) {
                        (2, 2)
                    } else {
                        (3 + r.read(t[2]) as i32, 3)
                    }
                } else {
                    let k = if !r.read(t[3]) {
                        r.read(t[4]) as usize
                    } else if !r.read(t[5]) {
                        2 + r.read(t[6]) as usize
                    } else {
                        4 + r.read(t[7]) as usize
                    };
                    let (base, bits) = CAT[k];
                    (base + bits.iter().fold(0, |a, &p| a << 1 | r.read(p) as i32), if k < 2 { 4 } else { 5 })
                }
            };
            cache[pos] = e;
            let v = v.wrapping_mul(d) >> sh;
            self.coef[pos] = if r.read(128) { -v } else { v };
            top = top.max(pos);
        }
        (c, (top >> (2 + tx)) + 1)
    }
}

fn small(v: Mv) -> bool {
    (v.y as i32).abs() < 64 && (v.x as i32).abs() < 64
}

fn fill_sub<T: Copy>(d: &mut [T; 4], k: usize, dx: usize, dy: usize, v: T) {
    for y in 0..dy {
        for x in 0..dx {
            d[k + y * 2 + x] = v;
        }
    }
}

/// Un rettangolo di un piano: posizione nel riferimento (scalato o no) e predizione.
#[allow(clippy::too_many_arguments)]
fn mc_block(cur: &mut Pic, rp: &Pic, sc: &Scale, b: &Pos, size: (usize, usize), p: usize, off: (usize, usize), wh: (usize, usize), mv: Mv, filter: u8, avg: bool) {
    let s = (p > 0) as usize;
    let (bx, by) = ((8 * b.c >> s) as i32, (8 * b.r >> s) as i32);
    let (x, y) = (bx + off.0 as i32, by + off.1 as i32);
    let (mut my, mut mx) = ((mv.y as i32) << (1 - s), (mv.x as i32) << (1 - s));
    let (mut x0, mut y0, mut xs, mut ys) = (x, y, 16, 16);
    if sc.scaled {
        // limiti del vettore rispetto al bordo, poi scala di posizione e vettore separate (come libvpx)
        let (pw, ph) = ((8 * b.bw >> s) as i32, (8 * b.bh >> s) as i32);
        let lim = |v: i32, at: usize, n: usize, total: usize, px: i32| {
            let k = 64 << (1 - s);
            let sp = (4 + px) << 4;
            let hi = (total as i32 - n as i32 - at as i32) * k + sp - 16;
            v.min(hi).max(-(at as i32 * k) - sp)
        };
        my = lim(my, b.r, b.bh, size.0, ph);
        mx = lim(mx, b.c, b.bw, size.1, pw);
        x0 = sc.sx(x);
        y0 = sc.sy(y);
        // la frazione si prende dalla posizione in luminanza del blocco più lo scarto nel piano
        let (lx, ly) = (8 * b.c as i32 + off.0 as i32, 8 * b.r as i32 + off.1 as i32);
        mx = sc.sx(mx) + (sc.sx(lx << 4) & 15);
        my = sc.sy(my) + (sc.sy(ly << 4) & 15);
        xs = sc.xs;
        ys = sc.ys;
    }
    let (rw, rh) = rp.dim(p);
    let m = Mc { x: x0 + (mx >> 4), y: y0 + (my >> 4), fx: mx & 15, fy: my & 15, xs, ys, w: wh.0, h: wh.1, filter: filter as usize, avg };
    let st = cur.stride[p];
    recon::mc(&rp.p[p], rp.stride[p], rw, rh, &m, &mut cur.p[p][y as usize * st + x as usize..], st);
}

// ------------------------------------------------------------ contesti dei riferimenti

fn ctx_comp(a: Option<&Mi>, l: Option<&Mi>, fixed: i8) -> usize {
    match (a, l) {
        (Some(a), Some(l)) => match (a.comp(), l.comp()) {
            (false, false) => ((a.rf[0] == fixed) ^ (l.rf[0] == fixed)) as usize,
            (false, true) => 2 + (a.rf[0] == fixed || !a.inter()) as usize,
            (true, false) => 2 + (l.rf[0] == fixed || !l.inter()) as usize,
            _ => 4,
        },
        (Some(e), None) | (None, Some(e)) => {
            if e.comp() {
                3
            } else {
                (e.rf[0] == fixed) as usize
            }
        }
        _ => 1,
    }
}

fn ctx_comp_ref(a: Option<&Mi>, l: Option<&Mi>, fixed: i8, var: [i8; 2], vi: usize) -> usize {
    let vr = |e: &Mi| if e.comp() { e.rf[vi] } else { e.rf[0] };
    match (a, l) {
        (Some(a), Some(l)) => match (a.inter(), l.inter()) {
            (false, false) => 2,
            (true, false) | (false, true) => {
                let e = if a.inter() { a } else { l };
                1 + 2 * (vr(e) != var[1]) as usize
            }
            _ => {
                let (va, vl) = (vr(a), vr(l));
                if va == vl && var[1] == va {
                    return 0;
                }
                match (a.comp(), l.comp()) {
                    (false, false) => {
                        if (va == fixed && vl == var[0]) || (vl == fixed && va == var[0]) {
                            4
                        } else if va == vl {
                            3
                        } else {
                            1
                        }
                    }
                    (true, true) => {
                        if va == vl {
                            4
                        } else {
                            2
                        }
                    }
                    (ac, _) => {
                        let (c, s) = if ac { (va, vl) } else { (vl, va) };
                        if c == var[1] && s != var[1] {
                            1
                        } else if s == var[1] && c != var[1] {
                            2
                        } else {
                            4
                        }
                    }
                }
            }
        },
        (Some(e), None) | (None, Some(e)) => {
            if !e.inter() {
                2
            } else {
                (vr(e) != var[1]) as usize * if e.comp() { 4 } else { 3 }
            }
        }
        _ => 2,
    }
}

fn has(e: &Mi, f: i8) -> bool {
    e.rf[0] == f || e.rf[1] == f
}

fn ctx_single1(a: Option<&Mi>, l: Option<&Mi>) -> usize {
    let edge = |e: &Mi| if e.comp() { 1 + has(e, 1) as usize } else { 4 * (e.rf[0] == 1) as usize };
    match (a, l) {
        (Some(a), Some(l)) => match (a.inter(), l.inter()) {
            (false, false) => 2,
            (true, false) => edge(a),
            (false, true) => edge(l),
            _ => match (a.comp(), l.comp()) {
                (true, true) => 1 + (has(a, 1) || has(l, 1)) as usize,
                (false, false) => 2 * (a.rf[0] == 1) as usize + 2 * (l.rf[0] == 1) as usize,
                (ac, _) => {
                    let (c, s) = if ac { (a, l) } else { (l, a) };
                    has(c, 1) as usize + if s.rf[0] == 1 { 3 } else { 0 }
                }
            },
        },
        (Some(e), None) | (None, Some(e)) => {
            if e.inter() {
                edge(e)
            } else {
                2
            }
        }
        _ => 2,
    }
}

fn ctx_single2(a: Option<&Mi>, l: Option<&Mi>) -> usize {
    match (a, l) {
        (Some(a), Some(l)) => match (a.inter(), l.inter()) {
            (false, false) => 2,
            (true, false) | (false, true) => {
                let e = if a.inter() { a } else { l };
                if e.comp() {
                    1 + 2 * has(e, 2) as usize
                } else if e.rf[0] == 1 {
                    3
                } else {
                    4 * (e.rf[0] == 2) as usize
                }
            }
            _ => match (a.comp(), l.comp()) {
                (true, true) => {
                    if a.rf == l.rf {
                        3 * has(a, 2) as usize
                    } else {
                        2
                    }
                }
                (false, false) => match (a.rf[0], l.rf[0]) {
                    (1, 1) => 3,
                    (1, o) | (o, 1) => 4 * (o == 2) as usize,
                    (x, y) => 2 * (x == 2) as usize + 2 * (y == 2) as usize,
                },
                (ac, _) => {
                    let (c, s) = if ac { (a, l) } else { (l, a) };
                    let g = has(c, 2) as usize;
                    match s.rf[0] {
                        2 => 3 + g,
                        3 => g,
                        _ => 1 + 2 * g,
                    }
                }
            },
        },
        (Some(e), None) | (None, Some(e)) => {
            if !e.inter() || (e.rf[0] == 1 && !e.comp()) {
                2
            } else if e.comp() {
                3 * has(e, 2) as usize
            } else {
                4 * (e.rf[0] == 2) as usize
            }
        }
        _ => 2,
    }
}
