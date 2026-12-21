//! VP9, un tile alla volta: partizioni, modi, vettori di moto, coefficienti, predizioni intra e inter, trasformate.

use super::vp8::Bool;
use super::vp9::{Counts, Frame, Hdr, Plane, Probs};
use super::vp9tab::*;
use alloc::vec;
use alloc::vec::Vec;

// blocchi BLOCK_4X4..BLOCK_64X64: larghezza e altezza in 4×4, log2 in 4×4
pub(super) const N4W: [usize; 13] = [1, 1, 2, 2, 2, 4, 4, 4, 8, 8, 8, 16, 16];
pub(super) const N4H: [usize; 13] = [1, 2, 1, 2, 4, 2, 4, 8, 4, 8, 16, 8, 16];
const BWL: [u8; 13] = [0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4];
const BHL: [u8; 13] = [0, 1, 0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4];
const MAXTX: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const SIZE_GROUP: [usize; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const TX_MAX: [u8; 5] = [0, 1, 2, 3, 3];

// modi: intra 0..9 (DC, V, H, D45, D135, D117, D153, D207, D63, TM), poi NEAREST, NEAR, ZERO, NEW
const DC: u8 = 0;
const V: u8 = 1;
const H: u8 = 2;
const D45: u8 = 3;
const D135: u8 = 4;
const D117: u8 = 5;
const D153: u8 = 6;
const D207: u8 = 7;
const D63: u8 = 8;
const NEAREST: u8 = 10;
const NEAR: u8 = 11;
const ZERO: u8 = 12;
const NEW: u8 = 13;
/// Tipo di trasformata per modo intra: 0 DCT, 1 ADST verticale, 2 ADST orizzontale, 3 entrambe.
const MODE_TX: [usize; 10] = [0, 1, 2, 0, 3, 1, 2, 2, 1, 3];
/// Scansione per tipo di trasformata (default, righe, colonne).
const ST: [usize; 4] = [0, 1, 2, 0];

pub(super) const INTRA_TREE: [i8; 18] = [-0, 2, -9, 4, -1, 6, 8, 12, -2, 10, -4, -5, -3, 14, -8, 16, -6, -7];
pub(super) const PART_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
const SEG_TREE: [i8; 14] = [2, 4, 6, 8, 10, 12, -0, -1, -2, -3, -4, -5, -6, -7];
pub(super) const TX_TREE: [&[i8]; 4] = [&[], &[-0, -1], &[-0, 2, -1, -2], &[-0, 2, -1, 4, -2, -3]];
pub(super) const INTER_TREE: [i8; 6] = [-2, 2, -0, 4, -1, -3];
pub(super) const INTERP_TREE: [i8; 4] = [-0, 2, -1, -2];
pub(super) const JOINT_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
pub(super) const CLASS_TREE: [i8; 20] = [-0, 2, -1, 4, 6, 8, -2, -3, 10, 12, -4, -5, -6, 14, 16, 18, -7, -8, -9, -10];
pub(super) const FR_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];

/// Candidati per la predizione dei vettori, [riga, colonna] relativi al blocco.
const MV_REF: [[[i8; 2]; 8]; 13] = [
    [[-1, 0], [0, -1], [-1, -1], [-2, 0], [0, -2], [-2, -1], [-1, -2], [-2, -2]],
    [[-1, 0], [0, -1], [-1, -1], [-2, 0], [0, -2], [-2, -1], [-1, -2], [-2, -2]],
    [[-1, 0], [0, -1], [-1, -1], [-2, 0], [0, -2], [-2, -1], [-1, -2], [-2, -2]],
    [[-1, 0], [0, -1], [-1, -1], [-2, 0], [0, -2], [-2, -1], [-1, -2], [-2, -2]],
    [[0, -1], [-1, 0], [1, -1], [-1, -1], [0, -2], [-2, 0], [-2, -1], [-1, -2]],
    [[-1, 0], [0, -1], [-1, 1], [-1, -1], [-2, 0], [0, -2], [-1, -2], [-2, -1]],
    [[-1, 0], [0, -1], [-1, 1], [1, -1], [-1, -1], [-3, 0], [0, -3], [-3, -3]],
    [[0, -1], [-1, 0], [2, -1], [-1, -1], [-1, 1], [0, -3], [-3, 0], [-3, -3]],
    [[-1, 0], [0, -1], [-1, 2], [-1, -1], [1, -1], [-3, 0], [0, -3], [-3, -3]],
    [[-1, 1], [1, -1], [-1, 2], [2, -1], [-1, -1], [-3, 0], [0, -3], [-3, -3]],
    [[0, -1], [-1, 0], [4, -1], [-1, 2], [-1, -1], [0, -3], [-3, 0], [2, -1]],
    [[-1, 0], [0, -1], [-1, 4], [2, -1], [-1, -1], [-3, 0], [0, -3], [-1, 2]],
    [[-1, 3], [3, -1], [-1, 4], [4, -1], [-1, -1], [-1, 0], [0, -1], [-1, 6]],
];
const MODE2CNT: [u8; 14] = [9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 0, 0, 3, 1];
const CNT2CTX: [u8; 19] = [2, 3, 4, 1, 3, 0, 0, 0, 0, 5, 5, 0, 5, 0, 0, 0, 0, 0, 6];
const BAND4: [u8; 16] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5];
const BAND8: [u8; 21] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];
const CAT: [&[u8]; 6] = [
    &[159],
    &[165, 145],
    &[173, 148, 140],
    &[176, 155, 140, 135],
    &[180, 157, 141, 134, 130],
    &[254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129],
];
const COS64: [i64; 33] = [
    16384, 16364, 16305, 16207, 16069, 15893, 15679, 15426, 15137, 14811, 14449, 14053, 13623, 13160, 12665, 12140, 11585, 11003, 10394, 9760, 9102, 8423,
    7723, 7005, 6270, 5520, 4756, 3981, 3196, 2404, 1606, 804, 0,
];

pub(super) fn n8(n4: usize) -> usize {
    (n4 >> 1).max(1)
}

pub(super) fn uv_tx(sz: usize, tx: u8) -> usize {
    if sz < 3 {
        0
    } else {
        tx.min(MAXTX[sz - 3]) as usize
    }
}

/// Informazioni di un blocco 8×8 (mode info).
#[derive(Clone, Copy, Default)]
pub(super) struct Mi {
    pub sz: u8,
    pub skip: bool,
    pub tx: u8,
    pub mode: u8,
    pub uv: u8,
    pub sub: [u8; 4],
    pub seg: u8,
    /// Riferimenti: 0 intra (o nessuno, nel secondo), 1 last, 2 golden, 3 altref.
    pub rf: [u8; 2],
    pub filt: u8,
    /// Vettori dei quattro sottoblocchi per riferimento, [riga, colonna] in ottavi di pixel.
    pub mv: [[[i16; 2]; 4]; 2],
}

type Mv = [i32; 2];

fn mv32(v: [i16; 2]) -> Mv {
    [v[0] as i32, v[1] as i32]
}

fn use_hp(v: Mv) -> bool {
    (v[0].abs() >> 3) < 8 && (v[1].abs() >> 3) < 8
}

/// Stato della decodifica dei tile di un fotogramma.
pub(super) struct Tile<'a> {
    pub h: &'a Hdr,
    pub p: &'a Probs,
    pub cnt: &'a mut Counts,
    pub mi: &'a mut [Mi],
    pub prev: &'a [Mi],
    pub pseg: &'a [u8],
    pub f: &'a mut Frame,
    pub refs: [Option<&'a Frame>; 3],
    pub b: Bool<'a>,
    pub c0: usize,
    pub c1: usize,
    /// Riferimento mancante o con dimensioni non valide.
    pub bad: bool,
    anz: [Vec<u8>; 3],
    lnz: [[u8; 16]; 3],
    apart: Vec<u8>,
    lpart: [u8; 8],
    aseg: Vec<u8>,
    lseg: [u8; 8],
    co: Vec<i32>,
    tc: Vec<u8>,
    mcb: Vec<u8>,
    mid: Vec<u8>,
    pb: [Vec<u8>; 2],
}

impl<'a> Tile<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        h: &'a Hdr,
        p: &'a Probs,
        cnt: &'a mut Counts,
        mi: &'a mut [Mi],
        prev: &'a [Mi],
        pseg: &'a [u8],
        f: &'a mut Frame,
        refs: [Option<&'a Frame>; 3],
    ) -> Self {
        let sb = (h.mi_cols + 7) >> 3;
        Tile {
            h,
            p,
            cnt,
            mi,
            prev,
            pseg,
            f,
            refs,
            b: Bool::new(&[]),
            c0: 0,
            c1: 0,
            bad: false,
            anz: [vec![0; sb * 16], vec![0; sb * 8], vec![0; sb * 8]],
            lnz: [[0; 16]; 3],
            apart: vec![0; sb * 8],
            lpart: [0; 8],
            aseg: vec![0; sb * 8],
            lseg: [0; 8],
            co: vec![0; 1024],
            tc: vec![0; 1024],
            mcb: vec![0; 136 * 136],
            mid: vec![0; 136 * 64],
            pb: [vec![0; 64 * 64], vec![0; 64 * 64]],
        }
    }

    /// Decodifica le righe di superblocchi [r0, r1) del tile corrente.
    pub fn rows(&mut self, r0: usize, r1: usize) {
        for r in (r0..r1).step_by(8) {
            self.lnz = [[0; 16]; 3];
            self.lpart = [0; 8];
            self.lseg = [0; 8];
            for c in (self.c0..self.c1).step_by(8) {
                self.partition(r, c, 12);
            }
        }
    }

    fn partition(&mut self, r: usize, c: usize, bs: usize) {
        let h = self.h;
        if r >= h.mi_rows || c >= h.mi_cols {
            return;
        }
        let n8 = N4W[bs] >> 1;
        let half = n8 >> 1;
        let (hr, hc) = (r + half < h.mi_rows, c + half < h.mi_cols);
        let bsl = BWL[bs] as usize - 1;
        let (mut a, mut l) = (0, 0);
        for i in 0..n8 {
            a |= self.apart[c + i];
            l |= self.lpart[(r + i) & 7];
        }
        let ctx = bsl * 4 + ((l >> (3 - bsl)) & 1) as usize * 2 + ((a >> (3 - bsl)) & 1) as usize;
        let pr = if h.intra { &KF_PART[ctx] } else { &self.p.part[ctx] };
        let part = if hr && hc {
            self.b.tree(&PART_TREE, pr) as usize
        } else if hc {
            if self.b.read(pr[1]) {
                3
            } else {
                1
            }
        } else if hr {
            if self.b.read(pr[2]) {
                3
            } else {
                2
            }
        } else {
            3
        };
        self.cnt.part[ctx][part] += 1;
        let sub = bs - [0, 1, 2, 3][part];
        if sub < 3 || part == 0 {
            self.block(r, c, sub);
        } else if part == 1 {
            self.block(r, c, sub);
            if hr {
                self.block(r + half, c, sub);
            }
        } else if part == 2 {
            self.block(r, c, sub);
            if hc {
                self.block(r, c + half, sub);
            }
        } else {
            for (dr, dc) in [(0, 0), (0, half), (half, 0), (half, half)] {
                self.partition(r + dr, c + dc, sub);
            }
        }
        if bs == 3 || part != 3 {
            for i in 0..n8 {
                self.apart[c + i] = 15 >> BWL[sub];
                self.lpart[(r + i) & 7] = 15 >> BHL[sub];
            }
        }
    }

    fn block(&mut self, r: usize, c: usize, sz: usize) {
        let h = self.h;
        let cols = h.mi_cols;
        let a = (r > 0).then(|| self.mi[(r - 1) * cols + c]);
        let l = (c > self.c0).then(|| self.mi[r * cols + c - 1]);
        let mut m = Mi { sz: sz as u8, ..Mi::default() };
        if h.intra {
            m.seg = if h.seg.on && h.seg.map { self.b.tree(&SEG_TREE, &h.seg.tree) } else { 0 };
            m.skip = self.skip(m.seg, a, l);
            m.tx = self.tx_size(sz, true, a, l);
            if sz >= 3 {
                let am = a.map_or(DC, |a| a.sub[2]) as usize;
                let lm = l.map_or(DC, |l| l.sub[1]) as usize;
                m.mode = self.b.tree(&INTRA_TREE, &KF_Y[am][lm]);
                m.sub = [m.mode; 4];
            } else {
                let (w4, h4) = (N4W[sz], N4H[sz]);
                for idy in (0..2).step_by(h4) {
                    for idx in (0..2).step_by(w4) {
                        let am = if idy > 0 { m.sub[idx] } else { a.map_or(DC, |a| a.sub[2 + idx]) } as usize;
                        let lm = if idx > 0 { m.sub[idy * 2] } else { l.map_or(DC, |l| l.sub[1 + idy * 2]) } as usize;
                        m.mode = self.b.tree(&INTRA_TREE, &KF_Y[am][lm]);
                        for y in 0..h4 {
                            for x in 0..w4 {
                                m.sub[(idy + y) * 2 + idx + x] = m.mode;
                            }
                        }
                    }
                }
            }
            m.uv = self.b.tree(&INTRA_TREE, &KF_UV[m.mode as usize]);
        } else {
            m.seg = self.inter_seg(sz, r, c);
            m.skip = self.skip(m.seg, a, l);
            let inter = if let Some(v) = self.feat(m.seg, 2) {
                v != 0
            } else {
                let (ai, li) = (a.map(|m| m.rf[0] == 0), l.map(|m| m.rf[0] == 0));
                let ctx = match (ai, li) {
                    (Some(ai), Some(li)) => {
                        if ai && li {
                            3
                        } else {
                            (ai || li) as usize
                        }
                    }
                    (Some(e), None) | (None, Some(e)) => 2 * e as usize,
                    _ => 0,
                };
                let v = self.b.read(self.p.is_inter[ctx]);
                self.cnt.is_inter[ctx][v as usize] += 1;
                v
            };
            m.tx = self.tx_size(sz, !m.skip || !inter, a, l);
            if inter {
                self.inter_info(&mut m, a.as_ref(), l.as_ref(), r, c);
            } else {
                let p = self.p;
                if sz >= 3 {
                    let g = SIZE_GROUP[sz];
                    m.mode = self.b.tree(&INTRA_TREE, &p.ym[g]);
                    self.cnt.ym[g][m.mode as usize] += 1;
                    m.sub = [m.mode; 4];
                } else {
                    let (w4, h4) = (N4W[sz], N4H[sz]);
                    for idy in (0..2).step_by(h4) {
                        for idx in (0..2).step_by(w4) {
                            m.mode = self.b.tree(&INTRA_TREE, &p.ym[0]);
                            self.cnt.ym[0][m.mode as usize] += 1;
                            for y in 0..h4 {
                                for x in 0..w4 {
                                    m.sub[(idy + y) * 2 + idx + x] = m.mode;
                                }
                            }
                        }
                    }
                }
                m.uv = self.b.tree(&INTRA_TREE, &p.uvm[m.mode as usize]);
                self.cnt.uvm[m.mode as usize][m.uv as usize] += 1;
            }
        }
        if self.residual(&m, r, c) == 0 && m.rf[0] > 0 && sz >= 3 {
            m.skip = true;
        }
        let (bw, bh) = (n8(N4W[sz]), n8(N4H[sz]));
        for y in r..(r + bh).min(h.mi_rows) {
            self.mi[y * cols + c..y * cols + (c + bw).min(cols)].fill(m);
        }
    }

    fn feat(&self, seg: u8, f: usize) -> Option<i32> {
        if self.h.seg.on {
            self.h.seg.feat[seg as usize][f]
        } else {
            None
        }
    }

    fn skip(&mut self, seg: u8, a: Option<Mi>, l: Option<Mi>) -> bool {
        if self.feat(seg, 3).is_some() {
            return true;
        }
        let ctx = a.map_or(0, |m| m.skip as usize) + l.map_or(0, |m| m.skip as usize);
        let s = self.b.read(self.p.skip[ctx]);
        self.cnt.skip[ctx][s as usize] += 1;
        s
    }

    fn tx_size(&mut self, sz: usize, allow: bool, a: Option<Mi>, l: Option<Mi>) -> u8 {
        let max = MAXTX[sz];
        if !(allow && self.h.tx_mode == 4 && sz >= 3) {
            return max.min(TX_MAX[self.h.tx_mode as usize]);
        }
        let mut above = a.map_or(max, |m| if m.skip { max } else { m.tx });
        let mut left = l.map_or(max, |m| if m.skip { max } else { m.tx });
        if l.is_none() {
            left = above;
        }
        if a.is_none() {
            above = left;
        }
        let ctx = (above + left > max) as usize;
        let p = self.p;
        let pr: &[u8] = match max {
            1 => &p.tx8[ctx],
            2 => &p.tx16[ctx],
            _ => &p.tx32[ctx],
        };
        let t = self.b.tree(TX_TREE[max as usize], pr);
        match max {
            1 => self.cnt.tx8[ctx][t as usize] += 1,
            2 => self.cnt.tx16[ctx][t as usize] += 1,
            _ => self.cnt.tx32[ctx][t as usize] += 1,
        }
        t
    }

    fn inter_seg(&mut self, sz: usize, r: usize, c: usize) -> u8 {
        let s = &self.h.seg;
        if !s.on {
            return 0;
        }
        let (bw, bh, cols) = (n8(N4W[sz]), n8(N4H[sz]), self.h.mi_cols);
        let mut pred = 7;
        for y in r..(r + bh).min(self.h.mi_rows) {
            for x in c..(c + bw).min(cols) {
                pred = pred.min(self.pseg[y * cols + x]);
            }
        }
        if !s.map {
            return pred;
        }
        if !s.temporal {
            return self.b.tree(&SEG_TREE, &s.tree);
        }
        let f = self.b.read(s.pred[(self.lseg[r & 7] + self.aseg[c]) as usize]);
        self.aseg[c..c + bw].fill(f as u8);
        for y in r..r + bh {
            self.lseg[y & 7] = f as u8;
        }
        if f {
            pred
        } else {
            self.b.tree(&SEG_TREE, &s.tree)
        }
    }

    fn inter_info(&mut self, m: &mut Mi, a: Option<&Mi>, l: Option<&Mi>, r: usize, c: usize) {
        let h = self.h;
        let p = self.p;
        if let Some(v) = self.feat(m.seg, 2) {
            m.rf = [v as u8 & 3, 0];
        } else {
            let comp = if h.ref_mode == 2 {
                let ctx = comp_ctx(a, l, h.fix);
                let v = self.b.read(p.comp[ctx]);
                self.cnt.comp[ctx][v as usize] += 1;
                v
            } else {
                h.ref_mode == 1
            };
            if comp {
                let ctx = comp_ref_ctx(a, l, h);
                let v = self.b.read(p.comp_ref[ctx]);
                self.cnt.comp_ref[ctx][v as usize] += 1;
                let i = h.bias[h.fix as usize] as usize;
                m.rf[i] = h.fix;
                m.rf[1 - i] = h.var[v as usize];
            } else {
                let ctx = single1_ctx(a, l);
                let v = self.b.read(p.single[ctx][0]);
                self.cnt.single[ctx][0][v as usize] += 1;
                m.rf[0] = if v {
                    let ctx = single2_ctx(a, l);
                    let v = self.b.read(p.single[ctx][1]);
                    self.cnt.single[ctx][1][v as usize] += 1;
                    2 + v as u8
                } else {
                    1
                };
            }
        }
        let comp = m.rf[1] > 0;
        let sz = m.sz as usize;
        // contesto dei modi dai primi due candidati
        let mut cc = 0;
        for d in &MV_REF[sz][..2] {
            if let Some(k) = self.cand(r, c, *d) {
                cc += MODE2CNT[self.mi[k].mode as usize] as usize;
            }
        }
        let mctx = CNT2CTX[cc] as usize;
        let skip_seg = self.feat(m.seg, 3).is_some();
        if skip_seg {
            m.mode = ZERO;
        } else if sz >= 3 {
            m.mode = self.inter_mode(mctx);
        }
        m.filt = if h.interp == 4 {
            let f = |e: Option<&Mi>| e.filter(|e| e.rf[0] > 0).map_or(3, |e| e.filt);
            let (lf, af) = (f(l), f(a));
            let ctx = if lf == af {
                lf
            } else if lf == 3 {
                af
            } else if af == 3 {
                lf
            } else {
                3
            } as usize;
            let v = self.b.tree(&INTERP_TREE, &p.interp[ctx]);
            self.cnt.interp[ctx][v as usize] += 1;
            v
        } else {
            h.interp
        };
        let mut best = [[0; 2]; 2];
        if sz >= 3 {
            let mut list = [[[0; 2]; 2]; 2];
            if m.mode != ZERO {
                for j in 0..1 + comp as usize {
                    list[j] = self.best_mvs(self.mv_refs(sz, r, c, m.rf[j], None));
                }
            }
            for j in 0..1 + comp as usize {
                let v = match m.mode {
                    NEW => self.read_mv(list[j][0]),
                    NEAREST => list[j][0],
                    NEAR => list[j][1],
                    _ => [0, 0],
                };
                m.mv[j] = [v.map(|x| x as i16); 4];
            }
        } else {
            let (w4, h4) = (N4W[sz], N4H[sz]);
            let mut got = false;
            for idy in (0..2).step_by(h4) {
                for idx in (0..2).step_by(w4) {
                    let bm = self.inter_mode(mctx);
                    let k = idy * 2 + idx;
                    if bm == NEW && !got {
                        for j in 0..1 + comp as usize {
                            best[j] = self.best_mvs(self.mv_refs(sz, r, c, m.rf[j], None))[0];
                        }
                        got = true;
                    }
                    for j in 0..1 + comp as usize {
                        let v = match bm {
                            NEW => self.read_mv(best[j]),
                            NEAREST | NEAR => {
                                let list = self.mv_refs(sz, r, c, m.rf[j], Some(k));
                                let bv = m.mv[j].map(mv32);
                                let (ne, cands): (Mv, &[Mv]) = match k {
                                    0 => (list[0], &[]),
                                    1 | 2 => (bv[0], &list),
                                    _ => (bv[2], &[bv[1], bv[0], list[0], list[1]]),
                                };
                                if bm == NEAREST {
                                    ne
                                } else if k == 0 {
                                    list[1]
                                } else {
                                    cands.iter().copied().find(|&x| x != ne).unwrap_or([0, 0])
                                }
                            }
                            _ => [0, 0],
                        };
                        for y in 0..h4 {
                            for x in 0..w4 {
                                m.mv[j][(idy + y) * 2 + idx + x] = v.map(|x| x as i16);
                            }
                        }
                    }
                    m.mode = bm;
                }
            }
        }
    }

    fn inter_mode(&mut self, ctx: usize) -> u8 {
        let v = self.b.tree(&INTER_TREE, &self.p.inter[ctx]);
        self.cnt.inter[ctx][v as usize] += 1;
        NEAREST + v
    }

    /// Indice nella griglia del candidato `d` se nel fotogramma e nelle colonne del tile.
    fn cand(&self, r: usize, c: usize, d: [i8; 2]) -> Option<usize> {
        let (rr, cc) = (r as isize + d[0] as isize, c as isize + d[1] as isize);
        (rr >= 0 && (rr as usize) < self.h.mi_rows && cc >= self.c0 as isize && (cc as usize) < self.c1).then(|| rr as usize * self.h.mi_cols + cc as usize)
    }

    /// Due vettori candidati per il riferimento `rf` (`blk`: sottoblocco per i blocchi sotto 8×8).
    fn mv_refs(&self, sz: usize, r: usize, c: usize, rf: u8, blk: Option<usize>) -> [Mv; 2] {
        let h = self.h;
        let mut list = [[0; 2]; 2];
        let mut n = 0;
        let mut add = |v: Mv| {
            if n < 2 && (n == 0 || v != list[0]) {
                list[n] = v;
                n += 1;
            }
        };
        let search = &MV_REF[sz];
        let mut found = false;
        let same = |e: &Mi, add: &mut dyn FnMut(Mv)| {
            if let Some(j) = (0..2).find(|&j| e.rf[j] == rf) {
                add(mv32(e.mv[j][3]));
            }
        };
        let diff = |e: &Mi, add: &mut dyn FnMut(Mv)| {
            let (m0, m1) = (mv32(e.mv[0][3]), mv32(e.mv[1][3]));
            let sc = |v: Mv, f: u8| if h.bias[f as usize] != h.bias[rf as usize] { [-v[0], -v[1]] } else { v };
            if e.rf[0] > 0 && e.rf[0] != rf {
                add(sc(m0, e.rf[0]));
            }
            if e.rf[1] > 0 && e.rf[1] != rf && m0 != m1 {
                add(sc(m1, e.rf[1]));
            }
        };
        for (i, d) in search.iter().enumerate() {
            if let Some(k) = self.cand(r, c, *d) {
                found = true;
                let e = &self.mi[k];
                if i < 2 {
                    if let Some(j) = (0..2).find(|&j| e.rf[j] == rf) {
                        let s = blk.map_or(3, |b| [[1, 2], [1, 3], [3, 2], [3, 3]][b][(d[1] == 0) as usize]);
                        add(mv32(e.mv[j][s]));
                    }
                } else {
                    same(e, &mut add);
                }
            }
        }
        let pv = h.use_prev.then(|| &self.prev[r * h.mi_cols + c]);
        if let Some(e) = pv {
            same(e, &mut add);
        }
        if found {
            for d in search {
                if let Some(k) = self.cand(r, c, *d) {
                    diff(&self.mi[k], &mut add);
                }
            }
        }
        if let Some(e) = pv {
            diff(e, &mut add);
        }
        list.map(|v| self.clamp_mv(v, sz, r, c, 128))
    }

    fn clamp_mv(&self, v: Mv, sz: usize, r: usize, c: usize, border: i32) -> Mv {
        let h = self.h;
        let (bw, bh) = (n8(N4W[sz]) as i32, n8(N4H[sz]) as i32);
        let (r, c) = (r as i32, c as i32);
        let row = v[0].min((h.mi_rows as i32 - bh - r) * 64 + border).max(-r * 64 - border);
        let col = v[1].min((h.mi_cols as i32 - bw - c) * 64 + border).max(-c * 64 - border);
        [row, col]
    }

    /// Precisione ridotta se non si usano gli ottavi: [più vicino, vicino].
    fn best_mvs(&self, list: [Mv; 2]) -> [Mv; 2] {
        list.map(|mut v| {
            if !(self.h.hp && use_hp(v)) {
                for x in &mut v {
                    if *x & 1 != 0 {
                        *x += if *x > 0 { -1 } else { 1 };
                    }
                }
            }
            v
        })
    }

    fn read_mv(&mut self, best: Mv) -> Mv {
        let hp = self.h.hp && use_hp(best);
        let j = self.b.tree(&JOINT_TREE, &self.p.joint);
        self.cnt.joint[j as usize] += 1;
        let mut d = [0, 0];
        if j >= 2 {
            d[0] = self.mv_comp(0, hp);
        }
        if j & 1 == 1 {
            d[1] = self.mv_comp(1, hp);
        }
        [best[0] + d[0], best[1] + d[1]]
    }

    fn mv_comp(&mut self, i: usize, hp: bool) -> i32 {
        let (p, c, b) = (&self.p.mv[i], &mut self.cnt.mv[i], &mut self.b);
        let s = b.read(p.sign);
        c.sign[s as usize] += 1;
        let cl = b.tree(&CLASS_TREE, &p.class) as usize;
        c.class[cl] += 1;
        let mag = if cl == 0 {
            let d = b.read(p.c0) as usize;
            c.c0[d] += 1;
            let fr = b.tree(&FR_TREE, &p.c0fr[d]) as usize;
            c.c0fr[d][fr] += 1;
            let e = if hp { b.read(p.c0hp) as usize } else { 1 };
            c.c0hp[e] += 1;
            (d << 3 | fr << 1 | e) + 1
        } else {
            let mut d = 0;
            for k in 0..cl {
                let v = b.read(p.bits[k]) as usize;
                c.bits[k][v] += 1;
                d |= v << k;
            }
            let fr = b.tree(&FR_TREE, &p.fr) as usize;
            c.fr[fr] += 1;
            let e = if hp { b.read(p.hp) as usize } else { 1 };
            c.hp[e] += 1;
            (2 << (cl + 2)) + (d << 3 | fr << 1 | e) + 1
        } as i32;
        if s {
            -mag
        } else {
            mag
        }
    }

    /// Predizione e residuo di un blocco; ritorna il numero di blocchi di trasformata con coefficienti.
    fn residual(&mut self, m: &Mi, r: usize, c: usize) -> usize {
        let h = self.h;
        let bs = (m.sz as usize).max(3);
        let inter = m.rf[0] > 0;
        if inter {
            self.inter(m, r, c);
        }
        let (au, al) = (r > 0, c > self.c0);
        let mut tot = 0;
        for pl in 0..3 {
            let ss = (pl > 0) as usize;
            let tx = if pl > 0 { uv_tx(m.sz as usize, m.tx) } else { m.tx as usize };
            let (w4, h4) = (N4W[bs] >> ss, N4H[bs] >> ss);
            let (bx, by) = ((c * 2) >> ss, (r * 2) >> ss);
            let (mx, my) = ((h.mi_cols * 2) >> ss, (h.mi_rows * 2) >> ss);
            let step = 1 << tx;
            let lm = 15 >> ss;
            let dq = h.dq[m.seg as usize][(pl > 0) as usize];
            let mut blk = 0;
            for y in (0..h4).step_by(step) {
                for x in (0..w4).step_by(step) {
                    let (x4, y4) = (bx + x, by + y);
                    let mut nz = 0;
                    if x4 < mx && y4 < my {
                        let mode = if pl > 0 {
                            m.uv
                        } else if m.sz >= 3 {
                            m.mode
                        } else {
                            m.sub[blk]
                        };
                        if !inter {
                            self.intra(pl, x4 * 4, y4 * 4, al || x > 0, au || y > 0, x + step < w4, tx, mode);
                        }
                        if !m.skip {
                            let tt = if pl > 0 || tx == 3 || inter || (tx == 0 && h.lossless) { 0 } else { MODE_TX[mode as usize] };
                            let eob = self.tokens(pl, x4, y4, tx, tt, inter, dq);
                            if eob > 0 {
                                self.recon(pl, x4 * 4, y4 * 4, tx, tt, eob);
                                nz = 1;
                                tot += 1;
                            }
                        }
                    }
                    self.anz[pl][x4..x4 + step].fill(nz);
                    for i in y4..y4 + step {
                        self.lnz[pl][i & lm] = nz;
                    }
                    blk += 1;
                }
            }
        }
        tot
    }

    #[allow(clippy::too_many_arguments)]
    fn tokens(&mut self, pl: usize, x4: usize, y4: usize, tx: usize, tt: usize, inter: bool, dq: [i32; 2]) -> usize {
        let h = self.h;
        let ss = (pl > 0) as usize;
        let (mx, my) = ((2 * h.mi_cols) >> ss, (2 * h.mi_rows) >> ss);
        let lm = 15 >> ss;
        let (mut a, mut l) = (0, 0);
        for i in 0..1 << tx {
            if x4 + i < mx {
                a |= self.anz[pl][x4 + i];
            }
            if y4 + i < my {
                l |= self.lnz[pl][(y4 + i) & lm];
            }
        }
        let scan: &[u16] = match tx {
            0 => &SCAN4[ST[tt]],
            1 => &SCAN8[ST[tt]],
            2 => &SCAN16[ST[tt]],
            _ => &SCAN32,
        };
        let (pt, rt) = ((pl > 0) as usize, inter as usize);
        let probs = &self.p.coef[tx][pt][rt];
        let (cnt, eobc) = (&mut self.cnt.coef[tx][pt][rt], &mut self.cnt.eob[tx][pt][rt]);
        let (b, tc, co) = (&mut self.b, &mut self.tc, &mut self.co);
        let (max, sh, lw) = (16 << (2 * tx), (tx == 3) as u32, tx + 2);
        let band = |c: usize| (if tx == 0 { BAND4[c] } else { *BAND8.get(c).unwrap_or(&5) }) as usize;
        let nctx = |c: usize, tc: &[u8]| {
            let pos = scan[c] as usize;
            let (i, j) = (pos >> lw, pos & ((4 << tx) - 1));
            let (up, left) = (pos.wrapping_sub(4 << tx), pos.wrapping_sub(1));
            let (n0, n1) = if i > 0 && j > 0 {
                match tt {
                    2 => (up, up),
                    1 => (left, left),
                    _ => (up, left),
                }
            } else if i > 0 {
                (up, up)
            } else {
                (left, left)
            };
            (1 + tc[n0] as usize + tc[n1] as usize) >> 1
        };
        let mut ctx = (a + l) as usize;
        let mut dqv = dq[0];
        let mut c = 0;
        'all: while c < max {
            let mut bd = band(c);
            let mut p = &probs[bd][ctx];
            eobc[bd][ctx] += 1;
            if !b.read(p[0]) {
                cnt[bd][ctx][3] += 1;
                break;
            }
            while !b.read(p[1]) {
                cnt[bd][ctx][0] += 1;
                dqv = dq[1];
                tc[scan[c] as usize] = 0;
                c += 1;
                if c == max {
                    break 'all;
                }
                ctx = nctx(c, tc);
                bd = band(c);
                p = &probs[bd][ctx];
            }
            let pos = scan[c] as usize;
            let v = if !b.read(p[2]) {
                cnt[bd][ctx][1] += 1;
                tc[pos] = 1;
                1
            } else {
                cnt[bd][ctx][2] += 1;
                let q = &PARETO[(p[2] as usize).max(1) - 1];
                let (e, v) = if !b.read(q[0]) {
                    if !b.read(q[1]) {
                        (2, 2)
                    } else {
                        (3, 3 + b.read(q[2]) as i32)
                    }
                } else if !b.read(q[3]) {
                    (4, if !b.read(q[4]) { 5 + ex(b, 0) } else { 7 + ex(b, 1) })
                } else if !b.read(q[5]) {
                    (5, if !b.read(q[6]) { 11 + ex(b, 2) } else { 19 + ex(b, 3) })
                } else {
                    (5, if !b.read(q[7]) { 35 + ex(b, 4) } else { 67 + ex(b, 5) })
                };
                tc[pos] = e;
                v
            };
            let v = (v * dqv) >> sh;
            co[pos] = if b.read(128) { -v } else { v };
            dqv = dq[1];
            c += 1;
            if c < max {
                ctx = nctx(c, tc);
            }
        }
        c
    }

    /// Predizione inter del blocco in tutti i piani (sotto 8×8: luma a 4×4, croma col vettore medio).
    fn inter(&mut self, m: &Mi, r: usize, c: usize) {
        let h = self.h;
        let sz = m.sz as usize;
        let (bw, bh) = (n8(N4W[sz]), n8(N4H[sz]));
        let nref = 1 + (m.rf[1] > 0) as usize;
        for pl in 0..3 {
            let ss = (pl > 0) as usize;
            let (w, hh) = ((bw * 8) >> ss, (bh * 8) >> ss);
            let (x0, y0) = ((c * 8) >> ss, (r * 8) >> ss);
            let n = if sz < 3 && pl == 0 { 4 } else { 1 };
            let (pw, ph) = if n == 4 { (4, 4) } else { (w, hh) };
            for k in 0..n {
                let (x, y) = (x0 + (k & 1) * 4, y0 + (k >> 1) * 4);
                for j in 0..nref {
                    let v = if pl == 0 {
                        mv32(m.mv[j][k])
                    } else if sz < 3 {
                        let s = |i: usize| m.mv[j].iter().map(|v| v[i] as i32).sum::<i32>();
                        [s(0), s(1)].map(|v| (if v < 0 { v - 2 } else { v + 2 }) / 4)
                    } else {
                        mv32(m.mv[j][0])
                    };
                    let rf = m.rf[j] as usize - 1;
                    let Some(f) = self.refs[rf] else {
                        self.bad = true;
                        return;
                    };
                    // limiti del vettore (in sedicesimi) e scala del riferimento
                    let (ri, ci) = ((r as i32 * 128) >> ss, (c as i32 * 128) >> ss);
                    let bot = ((h.mi_rows as i32 - (bh + r) as i32) * 128) >> ss;
                    let rgt = ((h.mi_cols as i32 - (bw + c) as i32) * 128) >> ss;
                    let (sl, st) = ((4 + w as i32) << 4, (4 + hh as i32) << 4);
                    let my = ((2 * v[0]) >> ss).min(bot + st - 16).max(-ri - st) as i64;
                    let mx = ((2 * v[1]) >> ss).min(rgt + sl - 16).max(-ci - sl) as i64;
                    let (xs, ys) = h.scale[rf];
                    let fx = ((16 * (x << ss) as i64 * xs) >> 14) & 15;
                    let fy = ((16 * (y << ss) as i64 * ys) >> 14) & 15;
                    let sx = (((x as i64 * xs) >> 14) << 4) + ((mx * xs) >> 14) + fx;
                    let sy = (((y as i64 * ys) >> 14) << 4) + ((my * ys) >> 14) + fy;
                    let p = &f.p[pl];
                    let (lx, ly) = (((f.w + ss) >> ss) as i64 - 1, ((f.h + ss) >> ss) as i64 - 1);
                    self.mc(p, lx, ly, sx, sy, (16 * xs) >> 14, (16 * ys) >> 14, pw, ph, m.filt as usize, j);
                }
                let p = &mut self.f.p[pl];
                for i in 0..ph {
                    let o = (y + i) * p.s + x;
                    let d = &mut p.d[o..o + pw];
                    let a = &self.pb[0][i * 64..i * 64 + pw];
                    if nref == 1 {
                        d.copy_from_slice(a);
                    } else {
                        let b = &self.pb[1][i * 64..i * 64 + pw];
                        for ((d, &a), &b) in d.iter_mut().zip(a).zip(b) {
                            *d = ((a as u16 + b as u16 + 1) >> 1) as u8;
                        }
                    }
                }
            }
        }
    }

    /// Filtro a 8 tap separabile da `src` (posizione e passo in sedicesimi) nel buffer `pb[o]`.
    #[allow(clippy::too_many_arguments)]
    fn mc(&mut self, src: &Plane, lx: i64, ly: i64, x: i64, y: i64, xs: i64, ys: i64, w: usize, h: usize, filt: usize, o: usize) {
        let (gx, gy) = ((x >> 4) - 3, (y >> 4) - 3);
        let (fx, fy) = ((x & 15) as usize, (y & 15) as usize);
        let (xs, ys) = (xs as usize, ys as usize);
        let gw = (((w - 1) * xs + fx) >> 4) + 8;
        let gh = (((h - 1) * ys + fy) >> 4) + 8;
        let (cp, mid, out) = (&mut self.mcb, &mut self.mid, &mut self.pb[o]);
        // copia con i bordi replicati
        for r in 0..gh {
            let sr = (gy + r as i64).clamp(0, ly) as usize * src.s;
            let row = &mut cp[r * 136..r * 136 + gw];
            if gx >= 0 && gx + gw as i64 <= lx + 1 {
                row.copy_from_slice(&src.d[sr + gx as usize..sr + gx as usize + gw]);
            } else {
                for (c, v) in row.iter_mut().enumerate() {
                    *v = src.d[sr + (gx + c as i64).clamp(0, lx) as usize];
                }
            }
        }
        let fl = &FILTERS[filt];
        let tap = |s: &[u8], st: usize, k: &[i16; 8]| {
            let v: i32 = (0..8).map(|t| s[t * st] as i32 * k[t] as i32).sum();
            ((v + 64) >> 7).clamp(0, 255) as u8
        };
        let (hid, vid) = (xs == 16 && fx == 0, ys == 16 && fy == 0);
        let (r0, r1) = if vid { (3, 3 + h) } else { (0, gh) };
        for r in r0..r1 {
            for c in 0..w {
                let p = fx + xs * c;
                mid[r * 64 + c] = if hid { cp[r * 136 + c + 3] } else { tap(&cp[r * 136 + (p >> 4)..], 1, &fl[p & 15]) };
            }
        }
        for r in 0..h {
            let p = fy + ys * r;
            for c in 0..w {
                out[r * 64 + c] = if vid { mid[(r + 3) * 64 + c] } else { tap(&mid[(p >> 4) * 64 + c..], 64, &fl[p & 15]) };
            }
        }
    }

    /// Predizione intra di un blocco di trasformata `4 << tx` in (x, y).
    #[allow(clippy::too_many_arguments)]
    fn intra(&mut self, pl: usize, x: usize, y: usize, hl: bool, ha: bool, nr: bool, tx: usize, mode: u8) {
        let ss = (pl > 0) as usize;
        let n = 4 << tx;
        let (mx, my) = (((self.h.mi_cols * 8) >> ss) - 1, ((self.h.mi_rows * 8) >> ss) - 1);
        let p = &mut self.f.p[pl];
        let s = p.s;
        let d = &mut p.d;
        // a[0] è l'angolo in alto a sinistra, a[1..] la riga sopra (con quella in alto a destra)
        let mut a = [127u8; 65];
        let mut l = [129u8; 32];
        if ha {
            let o = (y - 1) * s;
            let lim = if nr && tx == 0 { 2 * n } else { n };
            for i in 0..2 * n {
                a[1 + i] = if i < lim { d[o + (x + i).min(mx)] } else { a[n] };
            }
            a[0] = if hl { d[o + x - 1] } else { 129 };
        }
        if hl {
            for (i, v) in l[..n].iter_mut().enumerate() {
                *v = d[(y + i).min(my) * s + x - 1];
            }
        }
        let (a, l) = (a.map(|v| v as i32), l.map(|v| v as i32));
        let t = &a[1..];
        let avg = |v: &[i32]| (v.iter().sum::<i32>() + (v.len() as i32 >> 1)) / v.len() as i32;
        let mut pr = [0i32; 1024];
        let px = |i: usize, j: usize| i * n + j;
        match mode {
            V => (0..n * n).for_each(|k| pr[k] = t[k % n]),
            H => (0..n * n).for_each(|k| pr[k] = l[k / n]),
            D207 => {
                for j in 0..n {
                    pr[px(n - 1, j)] = l[n - 1];
                }
                for i in 0..n - 1 {
                    pr[px(i, 0)] = (l[i] + l[i + 1] + 1) >> 1;
                }
                for i in 0..n - 2 {
                    pr[px(i, 1)] = (l[i] + 2 * l[i + 1] + l[i + 2] + 2) >> 2;
                }
                pr[px(n - 2, 1)] = (l[n - 2] + 3 * l[n - 1] + 2) >> 2;
                for i in (0..n - 1).rev() {
                    for j in 2..n {
                        pr[px(i, j)] = pr[px(i + 1, j - 2)];
                    }
                }
            }
            D45 => (0..n * n).for_each(|k| {
                let q = k / n + k % n;
                pr[k] = if q + 2 < 2 * n { (t[q] + 2 * t[q + 1] + t[q + 2] + 2) >> 2 } else { t[2 * n - 1] };
            }),
            D63 => (0..n * n).for_each(|k| {
                let (i, q) = (k / n, k / n / 2 + k % n);
                pr[k] = if i & 1 == 1 { (t[q] + 2 * t[q + 1] + t[q + 2] + 2) >> 2 } else { (t[q] + t[q + 1] + 1) >> 1 };
            }),
            D117 => {
                for j in 0..n {
                    pr[px(0, j)] = (a[j] + a[j + 1] + 1) >> 1;
                }
                pr[px(1, 0)] = (l[0] + 2 * a[0] + a[1] + 2) >> 2;
                for j in 1..n {
                    pr[px(1, j)] = (a[j - 1] + 2 * a[j] + a[j + 1] + 2) >> 2;
                }
                pr[px(2, 0)] = (a[0] + 2 * l[0] + l[1] + 2) >> 2;
                for i in 3..n {
                    pr[px(i, 0)] = (l[i - 3] + 2 * l[i - 2] + l[i - 1] + 2) >> 2;
                }
                for i in 2..n {
                    for j in 1..n {
                        pr[px(i, j)] = pr[px(i - 2, j - 1)];
                    }
                }
            }
            D135 => {
                pr[0] = (l[0] + 2 * a[0] + a[1] + 2) >> 2;
                for j in 1..n {
                    pr[j] = (a[j - 1] + 2 * a[j] + a[j + 1] + 2) >> 2;
                }
                pr[px(1, 0)] = (a[0] + 2 * l[0] + l[1] + 2) >> 2;
                for i in 2..n {
                    pr[px(i, 0)] = (l[i - 2] + 2 * l[i - 1] + l[i] + 2) >> 2;
                }
                for i in 1..n {
                    for j in 1..n {
                        pr[px(i, j)] = pr[px(i - 1, j - 1)];
                    }
                }
            }
            D153 => {
                pr[0] = (l[0] + a[0] + 1) >> 1;
                for i in 1..n {
                    pr[px(i, 0)] = (l[i - 1] + l[i] + 1) >> 1;
                }
                pr[1] = (l[0] + 2 * a[0] + a[1] + 2) >> 2;
                pr[px(1, 1)] = (a[0] + 2 * l[0] + l[1] + 2) >> 2;
                for i in 2..n {
                    pr[px(i, 1)] = (l[i - 2] + 2 * l[i - 1] + l[i] + 2) >> 2;
                }
                for j in 2..n {
                    pr[j] = (a[j - 2] + 2 * a[j - 1] + a[j] + 2) >> 2;
                }
                for i in 1..n {
                    for j in 2..n {
                        pr[px(i, j)] = pr[px(i - 1, j - 2)];
                    }
                }
            }
            DC => {
                let v = match (hl, ha) {
                    (true, true) => avg(&[&l[..n], &t[..n]].concat()),
                    (true, false) => avg(&l[..n]),
                    (false, true) => avg(&t[..n]),
                    _ => 128,
                };
                pr[..n * n].fill(v);
            }
            _ => (0..n * n).for_each(|k| pr[k] = (t[k % n] + l[k / n] - a[0]).clamp(0, 255)),
        }
        for i in 0..n {
            for (j, v) in d[(y + i) * s + x..][..n].iter_mut().enumerate() {
                *v = pr[i * n + j] as u8;
            }
        }
    }

    /// Trasformata inversa dei coefficienti in `co` e somma alla predizione.
    fn recon(&mut self, pl: usize, x: usize, y: usize, tx: usize, tt: usize, eob: usize) {
        let n = 4 << tx;
        let co = &mut self.co[..n * n];
        itx(co, tx, tt, self.h.lossless, eob);
        let p = &mut self.f.p[pl];
        for i in 0..n {
            for (d, &v) in p.d[(y + i) * p.s + x..][..n].iter_mut().zip(&co[i * n..i * n + n]) {
                *d = (*d as i32).saturating_add(v).clamp(0, 255) as u8;
            }
        }
        co.fill(0);
    }
}

/// Bit extra della categoria `k` (8 bit).
fn ex(b: &mut Bool, k: usize) -> i32 {
    CAT[k].iter().fold(0, |v, &q| 2 * v + b.read(q) as i32)
}

fn comp_ctx(a: Option<&Mi>, l: Option<&Mi>, fix: u8) -> usize {
    match (a, l) {
        (Some(a), Some(l)) => {
            let (asg, lsg) = (a.rf[1] == 0, l.rf[1] == 0);
            if asg && lsg {
                ((a.rf[0] == fix) ^ (l.rf[0] == fix)) as usize
            } else if asg {
                2 + (a.rf[0] == fix || a.rf[0] == 0) as usize
            } else if lsg {
                2 + (l.rf[0] == fix || l.rf[0] == 0) as usize
            } else {
                4
            }
        }
        (Some(e), None) | (None, Some(e)) => {
            if e.rf[1] == 0 {
                (e.rf[0] == fix) as usize
            } else {
                3
            }
        }
        _ => 1,
    }
}

fn comp_ref_ctx(a: Option<&Mi>, l: Option<&Mi>, h: &Hdr) -> usize {
    let (fix, var) = (h.fix, h.var);
    let vi = !h.bias[fix as usize] as usize;
    let vr = |e: &Mi| if e.rf[1] == 0 { e.rf[0] } else { e.rf[vi] };
    match (a, l) {
        (Some(a), Some(l)) => {
            let (ai, li, asg, lsg) = (a.rf[0] == 0, l.rf[0] == 0, a.rf[1] == 0, l.rf[1] == 0);
            if ai && li {
                2
            } else if li || ai {
                let e = if li { a } else { l };
                1 + 2 * (vr(e) != var[1]) as usize
            } else {
                let (va, vl) = (vr(a), vr(l));
                if va == vl && var[1] == va {
                    0
                } else if lsg && asg {
                    if (va == fix && vl == var[0]) || (vl == fix && va == var[0]) {
                        4
                    } else if va == vl {
                        3
                    } else {
                        1
                    }
                } else if lsg || asg {
                    let (vc, rfs) = (if lsg { va } else { vl }, if asg { va } else { vl });
                    if vc == var[1] && rfs != var[1] {
                        1
                    } else if rfs == var[1] && vc != var[1] {
                        2
                    } else {
                        4
                    }
                } else if va == vl {
                    4
                } else {
                    2
                }
            }
        }
        (Some(e), None) | (None, Some(e)) => {
            if e.rf[0] == 0 {
                2
            } else if e.rf[1] == 0 {
                3 * (e.rf[0] != var[1]) as usize
            } else {
                4 * (e.rf[vi] != var[1]) as usize
            }
        }
        _ => 2,
    }
}

fn single1_ctx(a: Option<&Mi>, l: Option<&Mi>) -> usize {
    let has = |e: &Mi, f: u8| (e.rf[0] == f || e.rf[1] == f) as usize;
    match (a, l) {
        (Some(a), Some(l)) => {
            let (ai, li, asg, lsg) = (a.rf[0] == 0, l.rf[0] == 0, a.rf[1] == 0, l.rf[1] == 0);
            if ai && li {
                2
            } else if li || ai {
                let (e, sg) = if li { (a, asg) } else { (l, lsg) };
                if sg {
                    4 * (e.rf[0] == 1) as usize
                } else {
                    1 + has(e, 1)
                }
            } else if asg && lsg {
                2 * (a.rf[0] == 1) as usize + 2 * (l.rf[0] == 1) as usize
            } else if !asg && !lsg {
                1 + (has(a, 1) | has(l, 1))
            } else {
                let (rfs, o) = if asg { (a.rf[0], l) } else { (l.rf[0], a) };
                if rfs == 1 {
                    3 + has(o, 1)
                } else {
                    has(o, 1)
                }
            }
        }
        (Some(e), None) | (None, Some(e)) => {
            if e.rf[0] == 0 {
                2
            } else if e.rf[1] == 0 {
                4 * (e.rf[0] == 1) as usize
            } else {
                1 + has(e, 1)
            }
        }
        _ => 2,
    }
}

fn single2_ctx(a: Option<&Mi>, l: Option<&Mi>) -> usize {
    let has = |e: &Mi, f: u8| (e.rf[0] == f || e.rf[1] == f) as usize;
    match (a, l) {
        (Some(a), Some(l)) => {
            let (ai, li, asg, lsg) = (a.rf[0] == 0, l.rf[0] == 0, a.rf[1] == 0, l.rf[1] == 0);
            if ai && li {
                2
            } else if li || ai {
                let (e, sg) = if li { (a, asg) } else { (l, lsg) };
                if sg {
                    if e.rf[0] == 1 {
                        3
                    } else {
                        4 * (e.rf[0] == 2) as usize
                    }
                } else {
                    1 + 2 * has(e, 2)
                }
            } else if asg && lsg {
                let (x, y) = (a.rf[0], l.rf[0]);
                if x == 1 && y == 1 {
                    3
                } else if x == 1 {
                    4 * (y == 2) as usize
                } else if y == 1 {
                    4 * (x == 2) as usize
                } else {
                    2 * (x == 2) as usize + 2 * (y == 2) as usize
                }
            } else if !asg && !lsg {
                if a.rf == l.rf {
                    3 * has(a, 2)
                } else {
                    2
                }
            } else {
                let (rfs, o) = if asg { (a.rf[0], l) } else { (l.rf[0], a) };
                match rfs {
                    2 => 3 + has(o, 2),
                    3 => has(o, 2),
                    _ => 1 + 2 * has(o, 2),
                }
            }
        }
        (Some(e), None) | (None, Some(e)) => {
            if e.rf[0] == 0 || (e.rf[0] == 1 && e.rf[1] == 0) {
                2
            } else if e.rf[1] == 0 {
                4 * (e.rf[0] == 2) as usize
            } else {
                3 * has(e, 2)
            }
        }
        _ => 2,
    }
}

fn cos64(a: i32) -> i64 {
    let a = (a & 127) as usize;
    match a {
        0..=32 => COS64[a],
        33..=64 => -COS64[64 - a],
        65..=96 => -COS64[a - 64],
        _ => COS64[128 - a],
    }
}

fn r14(v: i64) -> i64 {
    (v + 8192) >> 14
}

/// Rotazione B(a, b, angolo, flip) della specifica.
fn bf(t: &mut [i64], a: usize, b: usize, ang: i32, flip: bool) {
    let (c, s) = (cos64(ang), cos64(ang - 32));
    let (x, y) = (r14(t[a] * c - t[b] * s), r14(t[a] * s + t[b] * c));
    (t[a], t[b]) = if flip { (y, x) } else { (x, y) };
}

/// Hadamard H(a, b, flip).
fn hd(t: &mut [i64], a: usize, b: usize, flip: bool) {
    let (a, b) = if flip { (b, a) } else { (a, b) };
    (t[a], t[b]) = (t[a] + t[b], t[a] - t[b]);
}

/// Rotazione SB senza arrotondamento nell'array `s`, poi SH.
fn sb(t: &[i64], s: &mut [i64], a: usize, b: usize, ang: i32) {
    let (c, si) = (cos64(ang), cos64(ang - 32));
    (s[b], s[a]) = (t[a] * c - t[b] * si, t[a] * si + t[b] * c);
}

fn sh(t: &mut [i64], s: &[i64], a: usize, b: usize) {
    (t[a], t[b]) = (r14(s[a] + s[b]), r14(s[a] - s[b]));
}

fn brev(n: usize, x: usize) -> usize {
    x.reverse_bits() >> (usize::BITS as usize - n)
}

/// DCT inversa ricorsiva su `t` già permutato, lunghezza `1 << n`.
fn idct(t: &mut [i64], n: usize) {
    let (n0, n1, n2, n3) = (1 << n, 1 << (n - 1), 1 << (n - 2), (1 << n) >> 3);
    if n == 2 {
        bf(t, 0, 1, 16, true);
    } else {
        idct(t, n - 1);
    }
    for i in 0..n2 {
        bf(t, n1 + i, n0 - 1 - i, 32 - brev(5, n1 + i) as i32, false);
    }
    for i in 0..n3 {
        for j in 0..2 {
            hd(t, n1 + 4 * i + 2 * j, n1 + 1 + 4 * i + 2 * j, j == 1);
        }
    }
    if n == 5 {
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            bf(t, n0 - n + 3 - n2 * j - 4 * i, n1 + n - 4 + n2 * j + 4 * i, (28 - 16 * i + 56 * j) as i32, true);
        }
        for i in 0..2 {
            for j in 0..4 {
                hd(t, n1 + n3 * j + i, n1 + n2 - 5 + n3 * j - i, j & 1 == 1);
            }
        }
    }
    if n >= 4 {
        for i in 0..=(n == 5) as usize {
            for j in 0..2 {
                bf(t, n0 - n + 2 - i - n2 * j, n1 + n - 3 + i + n2 * j, 24 + 48 * j as i32, true);
            }
        }
        for i in 0..2 * n - 6 {
            for j in 0..2 {
                hd(t, n1 + n2 * j + i, n1 + n2 - 1 + n2 * j - i, j & 1 == 1);
            }
        }
    }
    for i in 0..n3 {
        bf(t, n0 - n3 - 1 - i, n1 + n3 + i, 16, true);
    }
    for i in 0..n1 {
        hd(t, i, n0 - 1 - i, false);
    }
}

fn adst4(t: &mut [i64]) {
    let (s0, s1, s2, s3) = (5283 * t[0], 9929 * t[0], 13377 * t[1], 15212 * t[2]);
    let (s4, s5, s6, s7) = (5283 * t[2], 9929 * t[3], 15212 * t[3], 13377 * (t[0] - t[2] + t[3]));
    let (x0, x1) = (s0 + s3 + s5, s1 - s4 - s6);
    t[0] = r14(x0 + s2);
    t[1] = r14(x1 + s2);
    t[2] = r14(s7);
    t[3] = r14(x0 + x1 - s2);
}

/// ADST 8 o 16 (`n` = 3 o 4).
fn adst(t: &mut [i64], n: usize) {
    let n0 = 1 << n;
    let c: [i64; 16] = core::array::from_fn(|i| if i < n0 { t[i] } else { 0 });
    for i in 0..n0 / 2 {
        t[2 * i] = c[n0 - 1 - 2 * i];
        t[2 * i + 1] = c[2 * i];
    }
    let mut s = [0i64; 16];
    if n == 3 {
        (0..4).for_each(|i| sb(t, &mut s, 2 * i, 1 + 2 * i, 30 - 8 * i as i32));
        (0..4).for_each(|i| sh(t, &s, i, 4 + i));
        (0..2).for_each(|i| sb(t, &mut s, 4 + 3 * i, 5 + i, 24 - 16 * i as i32));
        (0..2).for_each(|i| sh(t, &s, 4 + i, 6 + i));
        (0..2).for_each(|i| hd(t, i, 2 + i, false));
        (0..2).for_each(|i| bf(t, 2 + 4 * i, 3 + 4 * i, 16, true));
    } else {
        (0..8).for_each(|i| sb(t, &mut s, 2 * i, 1 + 2 * i, 31 - 4 * i as i32));
        (0..8).for_each(|i| sh(t, &s, i, 8 + i));
        (0..4).for_each(|i| sb(t, &mut s, 8 + 2 * i, 9 + 2 * i, 28 - 16 * i as i32));
        (0..4).for_each(|i| sh(t, &s, 8 + i, 12 + i));
        (0..4).for_each(|i| hd(t, i, 4 + i, false));
        for i in 0..2 {
            for j in 0..2 {
                sb(t, &mut s, 4 + 8 * i + 3 * j, 5 + 8 * i + j, 24 - 16 * j as i32);
            }
        }
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            sh(t, &s, 4 + 8 * j + i, 6 + 8 * j + i);
        }
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            hd(t, 8 * j + i, 2 + 8 * j + i, false);
        }
        for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            bf(t, 2 + 4 * j + 8 * i, 3 + 4 * j + 8 * i, 48 + 64 * (i ^ j) as i32, false);
        }
    }
    let c: [i64; 16] = core::array::from_fn(|i| if i < n0 { t[i] } else { 0 });
    for (k, v) in t[..n0].iter_mut().enumerate() {
        let b = |i: usize| (k >> i) & 1;
        *v = if n == 3 { c[4 * (b(0) ^ b(1)) + 2 * (b(1) ^ b(2)) + b(2)] } else { c[8 * (b(0) ^ b(1)) + 4 * (b(1) ^ b(2)) + 2 * (b(2) ^ b(3)) + b(3)] };
    }
    for i in 0..n0 / 2 {
        if n == 3 || matches!(i, 0 | 1 | 6 | 7) {
            t[1 + 2 * i] = -t[1 + 2 * i];
        }
    }
}

fn wht(t: &mut [i64], sh: u32) {
    let (mut a, mut c, mut d, mut b) = (t[0] >> sh, t[1] >> sh, t[2] >> sh, t[3] >> sh);
    a += c;
    d -= b;
    let e = (a - d) >> 1;
    b = e - b;
    c = e - c;
    a -= b;
    d += c;
    t[..4].copy_from_slice(&[a, b, c, d]);
}

/// 1D: DCT o ADST in place.
fn tx1(t: &mut [i64], n: usize, ad: bool) {
    if ad {
        if n == 2 {
            adst4(t)
        } else {
            adst(t, n)
        }
    } else {
        let c: [i64; 32] = core::array::from_fn(|i| if i < 1 << n { t[brev(n, i)] } else { 0 });
        t[..1 << n].copy_from_slice(&c[..1 << n]);
        idct(t, n);
    }
}

/// 2D inversa in place sui coefficienti di un blocco `4 << tx`; `tt` = 0 DCT_DCT, 1 ADST_DCT, 2 DCT_ADST, 3 ADST_ADST.
fn itx(co: &mut [i32], tx: usize, tt: usize, ll: bool, eob: usize) {
    let (n, w) = (tx + 2, 4 << tx);
    let sh = (n + 2).min(6);
    if ll {
        let mut t = [0i64; 4];
        for i in 0..4 {
            (0..4).for_each(|j| t[j] = co[i * 4 + j] as i64);
            wht(&mut t, 2);
            (0..4).for_each(|j| co[i * 4 + j] = t[j] as i32);
        }
        for j in 0..4 {
            (0..4).for_each(|i| t[i] = co[i * 4 + j] as i64);
            wht(&mut t, 0);
            (0..4).for_each(|i| co[i * 4 + j] = t[i] as i32);
        }
        return;
    }
    if tt == 0 && eob == 1 {
        let v = r14(r14(co[0] as i64 * 11585) * 11585);
        co.fill(((v + (1 << (sh - 1))) >> sh) as i32);
        return;
    }
    let mut t = [0i64; 32];
    for i in 0..w {
        let row = &mut co[i * w..i * w + w];
        if row.iter().all(|&v| v == 0) {
            continue;
        }
        (0..w).for_each(|j| t[j] = row[j] as i64);
        tx1(&mut t, n, tt >= 2);
        (0..w).for_each(|j| row[j] = t[j] as i32);
    }
    for j in 0..w {
        (0..w).for_each(|i| t[i] = co[i * w + j] as i64);
        tx1(&mut t, n, tt & 1 == 1);
        (0..w).for_each(|i| co[i * w + j] = ((t[i] + (1 << (sh - 1))) >> sh) as i32);
    }
}
