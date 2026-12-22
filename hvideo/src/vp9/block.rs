//! VP9, una colonna di tile alla volta: partizioni, modi, vettori di moto, coefficienti, predizioni.

use super::intra::{self, Edges, D117, D135, D153, D207, D45, D63, DC, H, V_};
use super::tab::*;
use super::{itx, Counts, Hdr, Pic};
use crate::bits::Bool;
use crate::mc;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

// blocchi BLOCK_4X4..BLOCK_64X64: larghezza e altezza in 4×4, log2 in 4×4
pub const N4W: [usize; 13] = [1, 1, 2, 2, 2, 4, 4, 4, 8, 8, 8, 16, 16];
pub const N4H: [usize; 13] = [1, 2, 1, 2, 4, 2, 4, 8, 4, 8, 16, 8, 16];
const BWL: [u8; 13] = [0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4];
const BHL: [u8; 13] = [0, 1, 0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4];
const MAXTX: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const SIZE_GROUP: [usize; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const TX_MAX: [u8; 5] = [0, 1, 2, 3, 3];

// modi inter, dopo quelli intra
const NEAREST: u8 = 10;
const NEAR: u8 = 11;
pub const ZERO: u8 = 12;
const NEW: u8 = 13;

/// Tipo di trasformata per modo intra: 0 DCT, 1 ADST sulle colonne, 2 sulle righe, 3 entrambe.
const MODE_TX: [u8; 10] = {
    let mut t = [0; 10];
    (t[V_ as usize], t[D117 as usize], t[D63 as usize]) = (1, 1, 1);
    (t[H as usize], t[D153 as usize], t[D207 as usize]) = (2, 2, 2);
    (t[D135 as usize], t[9]) = (3, 3);
    t
};
/// Scansione per tipo di trasformata.
const ST: [usize; 4] = [0, 1, 2, 0];

/// Candidati per la predizione dei vettori, [riga, colonna] relativi al blocco.
const MV_REF: [[[i8; 2]; 8]; 13] = {
    const S: [[i8; 2]; 8] = [[-1, 0], [0, -1], [-1, -1], [-2, 0], [0, -2], [-2, -1], [-1, -2], [-2, -2]];
    [
        S,
        S,
        S,
        S,
        [[0, -1], [-1, 0], [1, -1], [-1, -1], [0, -2], [-2, 0], [-2, -1], [-1, -2]],
        [[-1, 0], [0, -1], [-1, 1], [-1, -1], [-2, 0], [0, -2], [-1, -2], [-2, -1]],
        [[-1, 0], [0, -1], [-1, 1], [1, -1], [-1, -1], [-3, 0], [0, -3], [-3, -3]],
        [[0, -1], [-1, 0], [2, -1], [-1, -1], [-1, 1], [0, -3], [-3, 0], [-3, -3]],
        [[-1, 0], [0, -1], [-1, 2], [-1, -1], [1, -1], [-3, 0], [0, -3], [-3, -3]],
        [[-1, 1], [1, -1], [-1, 2], [2, -1], [-1, -1], [-3, 0], [0, -3], [-3, -3]],
        [[0, -1], [-1, 0], [4, -1], [-1, 2], [-1, -1], [0, -3], [-3, 0], [2, -1]],
        [[-1, 0], [0, -1], [-1, 4], [2, -1], [-1, -1], [-3, 0], [0, -3], [-1, 2]],
        [[-1, 3], [3, -1], [-1, 4], [4, -1], [-1, -1], [-1, 0], [0, -1], [-1, 6]],
    ]
};
const MODE2CNT: [u8; 14] = [9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 0, 0, 3, 1];
const CNT2CTX: [u8; 19] = [2, 3, 4, 1, 3, 0, 0, 0, 0, 5, 5, 0, 5, 0, 0, 0, 0, 0, 6];
/// Bit in più di ogni categoria di coefficienti grandi.
const CAT: [&[u8]; 6] = [
    &[159],
    &[165, 145],
    &[173, 148, 140],
    &[176, 155, 140, 135],
    &[180, 157, 141, 134, 130],
    &[254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129],
];

#[inline(always)]
pub fn n8(n4: usize) -> usize {
    (n4 >> 1).max(1)
}

#[inline(always)]
pub fn uv_tx(sz: usize, tx: u8) -> usize {
    if sz < 3 {
        0
    } else {
        tx.min(MAXTX[sz - 3]) as usize
    }
}

/// [riga, colonna] in ottavi di pixel.
type Mv = [i16; 2];

/// Descrizione di un blocco.
#[derive(Clone, Copy, Default)]
pub struct Mi {
    pub sz: u8,
    pub skip: bool,
    pub tx: u8,
    pub mode: u8,
    uv: u8,
    sub: [u8; 4],
    pub seg: u8,
    /// Riferimenti: 0 intra (o nessuno, nel secondo), 1 last, 2 golden, 3 altref.
    pub rf: [u8; 2],
    filt: u8,
    /// Vettori dei quattro sottoblocchi per riferimento.
    mv: [[Mv; 4]; 2],
}

impl Mi {
    fn intra(&self) -> bool {
        self.rf[0] == 0
    }
    fn single(&self) -> bool {
        self.rf[1] == 0
    }
    fn has(&self, f: u8) -> usize {
        (self.rf[0] == f || self.rf[1] == f) as usize
    }
}

fn use_hp(v: Mv) -> bool {
    v[0].unsigned_abs() < 64 && v[1].unsigned_abs() < 64
}

/// Stato di una colonna di tile: contesti sopra (relativi alla sua prima colonna) e a sinistra, conteggi, memoria di lavoro.
pub struct Col<'a> {
    i: usize,
    b: Bool<'a>,
    c0: usize,
    c1: usize,
    /// Dati rovinati o riferimento mancante.
    pub bad: bool,
    pub cnt: Box<Counts>,
    anz: [Vec<u8>; 3],
    lnz: [[u8; 16]; 3],
    apart: Vec<u8>,
    lpart: [u8; 8],
    aseg: Vec<u8>,
    lseg: [u8; 8],
    co: [i16; 1024],
    tc: [u8; 1024],
    wk: mc::Work,
}

type Near<'a> = Option<&'a Mi>;

impl<'a> Col<'a> {
    pub fn new(i: usize, c0: usize, c1: usize) -> Box<Self> {
        let n = (c1 - c0).next_multiple_of(8);
        Box::new(Col {
            i,
            b: Bool::new(&[]),
            c0,
            c1,
            bad: false,
            cnt: Box::default(),
            anz: [vec![0; n * 2], vec![0; n], vec![0; n]],
            lnz: [[0; 16]; 3],
            apart: vec![0; n],
            lpart: [0; 8],
            aseg: vec![0; n],
            lseg: [0; 8],
            co: [0; 1024],
            tc: [0; 1024],
            wk: mc::Work::default(),
        })
    }

    /// Decodifica la riga di superblocchi `r` di questa colonna.
    pub fn row(&mut self, p: &Pic<'a>, r: usize) {
        if let Some(t) = p.start[r] {
            self.b = Bool::new(p.tiles[t + self.i]);
            self.bad |= self.b.bit();
        }
        self.lnz = [[0; 16]; 3];
        self.lpart = [0; 8];
        self.lseg = [0; 8];
        for c in (self.c0..self.c1).step_by(8) {
            self.partition(p, r * 8, c, 12);
        }
        self.bad |= self.b.over();
    }

    fn partition(&mut self, p: &Pic, r: usize, c: usize, bs: usize) {
        let h = &p.h;
        if r >= h.mi_rows || c >= h.mi_cols {
            return;
        }
        let n8 = N4W[bs] >> 1;
        let half = n8 >> 1;
        let (hr, hc) = (r + half < h.mi_rows, c + half < h.mi_cols);
        let bsl = BWL[bs] as usize - 1;
        let k = c - self.c0;
        // Basta la prima cella: se il blocco sopra (o a sinistra) è largo quanto questo le copre tutte.
        let ctx = bsl * 4 + ((self.lpart[r & 7] >> (3 - bsl)) & 1) as usize * 2 + ((self.apart[k] >> (3 - bsl)) & 1) as usize;
        let pr = if h.intra { &KF_PART[ctx] } else { &p.p.part[ctx] };
        let part = match (hr, hc) {
            (true, true) => self.b.tree(&PART_TREE, pr) as usize,
            (false, true) => 1 + 2 * self.b.read(pr[1]) as usize,
            (true, false) => 2 + self.b.read(pr[2]) as usize,
            _ => 3,
        };
        self.cnt.part[ctx][part] += 1;
        let sub = bs - part;
        if sub < 3 || part == 0 {
            self.block(p, r, c, sub);
        } else if part == 3 {
            for (dr, dc) in [(0, 0), (0, half), (half, 0), (half, half)] {
                self.partition(p, r + dr, c + dc, sub);
            }
        } else {
            self.block(p, r, c, sub);
            if part == 1 && hr {
                self.block(p, r + half, c, sub);
            } else if part == 2 && hc {
                self.block(p, r, c + half, sub);
            }
        }
        if bs == 3 || part != 3 {
            self.apart[k..k + n8].fill(15 >> BWL[sub]);
            self.lpart[r & 7..][..n8].fill(15 >> BHL[sub]);
        }
    }

    fn block(&mut self, p: &Pic, r: usize, c: usize, sz: usize) {
        let h = &p.h;
        let cols = h.mi_cols;
        let me = r * cols + c;
        let a: Near = (r > 0).then(|| p.mi.at(*p.own.at(me - cols) as usize));
        let l: Near = (c > self.c0).then(|| p.mi.at(*p.own.at(me - 1) as usize));
        let mut m = Mi { sz: sz as u8, ..Mi::default() };
        let (bw, bh) = (n8(N4W[sz]).min(cols - c), n8(N4H[sz]).min(h.mi_rows - r));
        if h.intra {
            m.seg = if h.seg.on && h.seg.map { self.b.tree(&SEG_TREE, &h.seg.tree) } else { 0 };
            m.skip = self.skip(p, m.seg, a, l);
            m.tx = self.tx_size(p, sz, true, a, l);
            self.intra_modes(&mut m, |b, s, idx, idy| {
                let am = if idy > 0 { s[idx] } else { a.map_or(DC, |a| a.sub[2 + idx]) };
                let lm = if idx > 0 { s[idy * 2] } else { l.map_or(DC, |l| l.sub[1 + idy * 2]) };
                b.tree(&INTRA_TREE, &KF_Y[am as usize][lm as usize])
            });
            m.uv = self.b.tree(&INTRA_TREE, &KF_UV[m.mode as usize]);
        } else {
            m.seg = self.inter_seg(p, sz, r, c, bw, bh);
            m.skip = self.skip(p, m.seg, a, l);
            let inter = if let Some(v) = feat(h, m.seg, 2) {
                v != 0
            } else {
                let ctx = match (a.map(Mi::intra), l.map(Mi::intra)) {
                    (Some(true), Some(true)) => 3,
                    (Some(a), Some(l)) => (a || l) as usize,
                    (Some(e), None) | (None, Some(e)) => 2 * e as usize,
                    _ => 0,
                };
                let v = self.b.read(p.p.is_inter[ctx]);
                self.cnt.is_inter[ctx][v as usize] += 1;
                v
            };
            m.tx = self.tx_size(p, sz, !m.skip || !inter, a, l);
            if inter {
                self.inter_info(p, &mut m, a, l, r, c);
            } else {
                let g = SIZE_GROUP[sz];
                let mut n = [0; 10];
                self.intra_modes(&mut m, |b, _, _, _| {
                    let v = b.tree(&INTRA_TREE, &p.p.ym[g]);
                    n[v as usize] += 1;
                    v
                });
                self.cnt.ym[g].iter_mut().zip(n).for_each(|(a, b)| *a += b);
                m.uv = self.b.tree(&INTRA_TREE, &p.p.uvm[m.mode as usize]);
                self.cnt.uvm[m.mode as usize][m.uv as usize] += 1;
            }
        }
        if !self.residual(p, &m, r, c) && !m.intra() && sz >= 3 {
            m.skip = true;
        }
        // SAFETY: le celle del blocco stanno nella colonna di questo tile, e nessuno le guarda prima che siano finite.
        unsafe {
            p.mi.of(me..me + 1)[0] = m;
            for y in 0..bh {
                let o = me + y * cols;
                p.own.of(o..o + bw).fill(me as u32);
                if h.seg.map {
                    p.seg.of(o..o + bw).fill(m.seg);
                }
            }
        }
    }

    /// Modi intra di luma: uno per blocco, o uno per sottoblocco sotto 8×8. `f` legge il modo in (`idx`, `idy`).
    #[inline(always)]
    fn intra_modes(&mut self, m: &mut Mi, mut f: impl FnMut(&mut Bool, &[u8; 4], usize, usize) -> u8) {
        let (w4, h4) = (N4W[m.sz as usize].min(2), N4H[m.sz as usize].min(2));
        for idy in (0..2).step_by(h4) {
            for idx in (0..2).step_by(w4) {
                m.mode = f(&mut self.b, &m.sub, idx, idy);
                for y in 0..h4 {
                    m.sub[(idy + y) * 2 + idx..][..w4].fill(m.mode);
                }
            }
        }
    }

    fn skip(&mut self, p: &Pic, seg: u8, a: Near, l: Near) -> bool {
        if feat(&p.h, seg, 3).is_some() {
            return true;
        }
        let ctx = a.is_some_and(|m| m.skip) as usize + l.is_some_and(|m| m.skip) as usize;
        let s = self.b.read(p.p.skip[ctx]);
        self.cnt.skip[ctx][s as usize] += 1;
        s
    }

    fn tx_size(&mut self, p: &Pic, sz: usize, allow: bool, a: Near, l: Near) -> u8 {
        let max = MAXTX[sz];
        if !(allow && p.h.tx_mode == 4 && sz >= 3) {
            return max.min(TX_MAX[p.h.tx_mode as usize]);
        }
        let of = |m: &Mi| if m.skip { max } else { m.tx };
        let (above, left) = match (a.map(of), l.map(of)) {
            (Some(a), Some(l)) => (a, l),
            (Some(e), None) | (None, Some(e)) => (e, e),
            _ => (max, max),
        };
        let ctx = (above + left > max) as usize;
        let pr: &[u8] = match max {
            1 => &p.p.tx8[ctx],
            2 => &p.p.tx16[ctx],
            _ => &p.p.tx32[ctx],
        };
        let t = self.b.tree(TX_TREE[max as usize], pr);
        match max {
            1 => self.cnt.tx8[ctx][t as usize] += 1,
            2 => self.cnt.tx16[ctx][t as usize] += 1,
            _ => self.cnt.tx32[ctx][t as usize] += 1,
        }
        t
    }

    fn inter_seg(&mut self, p: &Pic, sz: usize, r: usize, c: usize, bw: usize, bh: usize) -> u8 {
        let s = &p.h.seg;
        if !s.on {
            return 0;
        }
        let old = || (r..r + bh).flat_map(|y| &p.pseg[y * p.h.mi_cols + c..][..bw]).fold(7, |a, &b| a.min(b));
        if !s.map {
            return old();
        }
        if !s.temporal {
            return self.b.tree(&SEG_TREE, &s.tree);
        }
        let k = c - self.c0;
        let f = self.b.read(s.pred[(self.lseg[r & 7] + self.aseg[k]) as usize]);
        self.aseg[k..k + n8(N4W[sz])].fill(f as u8);
        self.lseg[r & 7..][..n8(N4H[sz])].fill(f as u8);
        if f {
            old()
        } else {
            self.b.tree(&SEG_TREE, &s.tree)
        }
    }

    fn inter_info(&mut self, pic: &Pic, m: &mut Mi, a: Near, l: Near, r: usize, c: usize) {
        let (h, p) = (&pic.h, pic.p);
        if let Some(v) = feat(h, m.seg, 2) {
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
        let nref = 1 + !m.single() as usize;
        let sz = m.sz as usize;
        // contesto dei modi dai primi due candidati
        let cc: u8 = MV_REF[sz][..2].iter().filter_map(|&d| self.cand(pic, r, c, d)).map(|e| MODE2CNT[e.mode as usize]).sum();
        let mctx = CNT2CTX[cc as usize] as usize;
        if feat(h, m.seg, 3).is_some() {
            m.mode = ZERO;
        } else if sz >= 3 {
            m.mode = self.inter_mode(pic, mctx);
        }
        m.filt = if h.interp == 4 {
            let f = |e: Near| e.filter(|e| !e.intra()).map_or(3, |e| e.filt);
            let ctx = match (f(l), f(a)) {
                (l, a) if l == a || a == 3 => l,
                (3, a) => a,
                _ => 3,
            } as usize;
            let v = self.b.tree(&INTERP_TREE, &p.interp[ctx]);
            self.cnt.interp[ctx][v as usize] += 1;
            v
        } else {
            h.interp
        };
        if sz >= 3 {
            for j in 0..nref {
                m.mv[j] = [match m.mode {
                    ZERO => [0, 0],
                    k => {
                        let near = (k == NEAR) as usize;
                        let v = round(h, self.mv_refs(pic, sz, r, c, m.rf[j], None, 1 + near)[near]);
                        if k == NEW {
                            self.read_mv(pic, v)
                        } else {
                            v
                        }
                    }
                }; 4];
            }
            return;
        }
        let (w4, h4) = (N4W[sz], N4H[sz]);
        let mut best = None;
        for idy in (0..2).step_by(h4) {
            for idx in (0..2).step_by(w4) {
                let bm = self.inter_mode(pic, mctx);
                let k = idy * 2 + idx;
                if bm == NEW && best.is_none() {
                    best = Some([0, 1].map(|j| if j < nref { round(h, self.mv_refs(pic, sz, r, c, m.rf[j], None, 1)[0]) } else { [0, 0] }));
                }
                for j in 0..nref {
                    let v = match bm {
                        NEW => self.read_mv(pic, best.unwrap_or_default()[j]),
                        ZERO => [0, 0],
                        _ => {
                            let list = self.mv_refs(pic, sz, r, c, m.rf[j], Some(k), 2);
                            let bv = m.mv[j];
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
                                cands.iter().copied().find(|&x| x != ne).unwrap_or_default()
                            }
                        }
                    };
                    for y in 0..h4 {
                        m.mv[j][(idy + y) * 2 + idx..][..w4].fill(v);
                    }
                }
                m.mode = bm;
            }
        }
    }

    fn inter_mode(&mut self, p: &Pic, ctx: usize) -> u8 {
        let v = self.b.tree(&INTER_TREE, &p.p.inter[ctx]);
        self.cnt.inter[ctx][v as usize] += 1;
        NEAREST + v
    }

    /// Il blocco vicino `d`, se sta nel fotogramma e nelle colonne del tile.
    #[inline(always)]
    fn cand<'p>(&self, p: &Pic<'p>, r: usize, c: usize, d: [i8; 2]) -> Option<&'p Mi> {
        let (r, c) = (r.wrapping_add_signed(d[0] as isize), c.wrapping_add_signed(d[1] as isize));
        (r < p.h.mi_rows && c >= self.c0 && c < self.c1).then(|| p.mi.at(*p.own.at(r * p.h.mi_cols + c) as usize))
    }

    /// I primi `want` vettori diversi per il riferimento `rf` (`blk`: sottoblocco per i blocchi sotto 8×8).
    #[allow(clippy::too_many_arguments)]
    fn mv_refs(&self, p: &Pic, sz: usize, r: usize, c: usize, rf: u8, blk: Option<usize>, want: usize) -> [Mv; 2] {
        let h = &p.h;
        let mut list = [[0; 2]; 2];
        let mut n = 0;
        'fine: {
            macro_rules! add {
                ($v:expr) => {{
                    let v: Mv = $v;
                    if n == 0 || v != list[0] {
                        list[n] = v;
                        n += 1;
                        if n == want {
                            break 'fine;
                        }
                    }
                }};
            }
            // Vettori verso lo stesso riferimento, prima dei vicini poi del fotogramma precedente.
            let search = &MV_REF[sz];
            let mut found = false;
            for (i, d) in search.iter().enumerate() {
                if let Some(e) = self.cand(p, r, c, *d) {
                    found = true;
                    if let Some(j) = (0..2).find(|&j| e.rf[j] == rf) {
                        let s = blk.filter(|_| i < 2).map_or(3, |b| [[1, 2], [1, 3], [3, 2], [3, 3]][b][(d[1] == 0) as usize]);
                        add!(e.mv[j][s]);
                    }
                }
            }
            let prev = h.use_prev.then(|| &p.pmi[p.pown[r * h.mi_cols + c] as usize]);
            if let Some(e) = prev {
                if let Some(j) = (0..2).find(|&j| e.rf[j] == rf) {
                    add!(e.mv[j][3]);
                }
            }
            // Poi verso gli altri, girati se stanno dall'altra parte nel tempo.
            macro_rules! other {
                ($e:expr) => {{
                    let e: &Mi = $e;
                    let (v0, v1) = (e.mv[0][3], e.mv[1][3]);
                    let turn = |v: Mv, f: u8| if h.bias[f as usize] != h.bias[rf as usize] { v.map(i16::wrapping_neg) } else { v };
                    if e.rf[0] > 0 && e.rf[0] != rf {
                        add!(turn(v0, e.rf[0]));
                    }
                    if e.rf[1] > 0 && e.rf[1] != rf && v0 != v1 {
                        add!(turn(v1, e.rf[1]));
                    }
                }};
            }
            if found {
                for d in search {
                    if let Some(e) = self.cand(p, r, c, *d) {
                        other!(e);
                    }
                }
            }
            if let Some(e) = prev {
                other!(e);
            }
        }
        // Non oltre 16 pixel fuori dal fotogramma.
        let lim = |v: i16, at: usize, n: usize, all: usize| {
            let (at, n, all) = (at as i32, n as i32, all as i32);
            (v as i32).min((all - n - at) * 64 + 128).max(-at * 64 - 128) as i16
        };
        list.map(|v| [lim(v[0], r, n8(N4H[sz]), h.mi_rows), lim(v[1], c, n8(N4W[sz]), h.mi_cols)])
    }

    fn read_mv(&mut self, p: &Pic, best: Mv) -> Mv {
        let hp = p.h.hp && use_hp(best);
        let j = self.b.tree(&JOINT_TREE, &p.p.joint);
        self.cnt.joint[j as usize] += 1;
        let mut d = [0, 0];
        if j >= 2 {
            d[0] = self.mv_comp(p, 0, hp);
        }
        if j & 1 == 1 {
            d[1] = self.mv_comp(p, 1, hp);
        }
        [0, 1].map(|i| (best[i] as i32 + d[i]) as i16)
    }

    fn mv_comp(&mut self, p: &Pic, i: usize, hp: bool) -> i32 {
        let (p, c, b) = (&p.p.mv[i], &mut self.cnt.mv[i], &mut self.b);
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

    /// Predizione e residuo di un blocco; vero se qualche coefficiente c'è.
    fn residual(&mut self, p: &Pic, m: &Mi, r: usize, c: usize) -> bool {
        let h = &p.h;
        let bs = (m.sz as usize).max(3);
        let inter = !m.intra();
        if inter {
            self.inter(p, m, r, c);
        }
        let (au, al) = (r > 0, c > self.c0);
        let mut any = false;
        for pl in 0..3 {
            let ss = (pl > 0) as usize;
            let tx = if pl > 0 { uv_tx(m.sz as usize, m.tx) } else { m.tx as usize };
            let (w4, h4) = (N4W[bs] >> ss, N4H[bs] >> ss);
            let (bx, by) = ((c * 2) >> ss, (r * 2) >> ss);
            // Parte dentro il fotogramma, e posizione nei contesti.
            let (vw, vh) = (w4.min(((h.mi_cols * 2) >> ss) - bx), h4.min(((h.mi_rows * 2) >> ss) - by));
            let (ka, kl) = (((c - self.c0) * 2) >> ss, by & (15 >> ss));
            if m.skip {
                self.anz[pl][ka..ka + w4].fill(0);
                self.lnz[pl][kl..kl + h4].fill(0);
                if inter {
                    continue;
                }
            }
            let step = 1 << tx;
            let dq = h.dq[m.seg as usize][ss];
            for y in (0..vh).step_by(step) {
                for x in (0..vw).step_by(step) {
                    let (px, py, n) = ((bx + x) * 4, (by + y) * 4, 4 * step);
                    let d = p.f.area(pl, px, py, n, n);
                    let mode = match pl {
                        0 if m.sz >= 3 => m.mode,
                        0 => m.sub[y * 2 + x],
                        _ => m.uv,
                    };
                    if !inter {
                        self.intra(p, pl, px, py, (al || x > 0, au || y > 0, x + step < w4), n, mode, d);
                    }
                    if m.skip {
                        continue;
                    }
                    let tt = if pl > 0 || tx == 3 || inter || h.lossless { 0 } else { MODE_TX[mode as usize] as usize };
                    let (a, l) = (&self.anz[pl][ka + x..][..step], &self.lnz[pl][kl + y..][..step]);
                    let ctx = a.iter().fold(0, |v, a| v | a) + l.iter().fold(0, |v, l| v | l);
                    let (eob, far) = self.tokens(p.p, pl, tx, tt, inter, ctx as usize, dq);
                    self.anz[pl][ka + x..][..step].fill((eob > 0) as u8);
                    self.lnz[pl][kl + y..][..step].fill((eob > 0) as u8);
                    if eob > 0 {
                        any = true;
                        // SAFETY: `area` ha controllato gli n×n pixel.
                        unsafe {
                            if h.lossless {
                                itx::wht(&mut self.co, d, p.f.stride(pl));
                            } else {
                                itx::add(&mut self.co, tx, tt, eob, far, d, p.f.stride(pl));
                            }
                        }
                    }
                }
            }
            // Fuori dal fotogramma non ci sono coefficienti.
            self.anz[pl][ka + vw..ka + w4].fill(0);
            self.lnz[pl][kl + vh..kl + h4].fill(0);
        }
        any
    }

    /// Legge i coefficienti di un blocco in `co`; quanti ne ha passati e l'OR delle posizioni non nulle.
    #[allow(clippy::too_many_arguments)]
    fn tokens(&mut self, p: &super::Probs, pl: usize, tx: usize, tt: usize, inter: bool, ctx: usize, dq: [i32; 2]) -> (usize, usize) {
        let (pt, rt) = ((pl > 0) as usize, inter as usize);
        let probs = p.coef[tx][pt][rt].as_flattened();
        let (cnt, eobc) = (self.cnt.coef[tx][pt][rt].as_flattened_mut(), self.cnt.eob[tx][pt][rt].as_flattened_mut());
        let (tc, co) = (&mut self.tc, &mut self.co);
        let s = STEPS[tx][ST[tt]];
        let sh = (tx == 3) as u32;
        // Copia locale: i suoi campi restano nei registri per tutto il ciclo.
        let mut b = self.b;
        let (mut q, mut far, mut c, mut i) = (dq[0], 0, 0, ctx);
        'fine: {
            macro_rules! next {
                () => {{
                    q = dq[1];
                    c += 1;
                    let Some(e) = s.get(c) else { break 'fine };
                    i = e[3] as usize + ((1 + tc[e[1] as usize & 1023] + tc[e[2] as usize & 1023]) >> 1) as usize;
                }};
            }
            loop {
                eobc[i] += 1;
                if !b.read(probs[i][0]) {
                    cnt[i][3] += 1;
                    break;
                }
                while !b.read(probs[i][1]) {
                    cnt[i][0] += 1;
                    tc[s[c][0] as usize & 1023] = 0;
                    next!();
                }
                let pos = s[c][0] as usize & 1023;
                let (e, v) = if !b.read(probs[i][2]) {
                    cnt[i][1] += 1;
                    (1, 1)
                } else {
                    cnt[i][2] += 1;
                    large(&mut b, &PARETO[probs[i][2] as usize])
                };
                tc[pos] = e;
                let v = (v * q) >> sh;
                co[pos] = if b.bit() { -v } else { v } as i16;
                far |= pos;
                next!();
            }
        }
        self.b = b;
        (c, far)
    }

    /// Predizione inter del blocco in tutti i piani (sotto 8×8: luma a sottoblocchi, croma col vettore medio).
    fn inter(&mut self, p: &Pic, m: &Mi, r: usize, c: usize) {
        let h = &p.h;
        let sz = m.sz as usize;
        let (bw, bh) = (n8(N4W[sz]), n8(N4H[sz]));
        for j in 0..1 + !m.single() as usize {
            let rf = m.rf[j] as usize - 1;
            let Some(f) = p.refs[rf] else {
                self.bad = true;
                return;
            };
            let scaled = h.scale[rf] != (1 << 14, 1 << 14);
            for pl in 0..3 {
                let ss = (pl > 0) as usize;
                let (w, hh) = ((bw * 8) >> ss, (bh * 8) >> ss);
                let (x0, y0) = ((c * 8) >> ss, (r * 8) >> ss);
                let (pw, ph) = match (sz < 3 && pl == 0, scaled) {
                    (false, _) => (w, hh),
                    (true, true) => (4, 4),
                    _ => (N4W[sz] * 4, N4H[sz] * 4),
                };
                // Le righe sotto il fotogramma non le guarda nessuno.
                let see = ((h.mi_rows - r) * 8) >> ss;
                for y in (0..hh).step_by(ph) {
                    for x in (0..w).step_by(pw) {
                        let v = if pl == 0 {
                            m.mv[j][if sz < 3 { y / 4 * 2 + x / 4 } else { 0 }].map(|v| v as i32)
                        } else if sz < 3 {
                            [0, 1].map(|i| {
                                let v = m.mv[j].iter().map(|v| v[i] as i32).sum::<i32>();
                                (if v < 0 { v - 2 } else { v + 2 }) / 4
                            })
                        } else {
                            m.mv[j][0].map(|v| v as i32)
                        };
                        // Vettore in sedicesimi, che porta al massimo appena fuori dal fotogramma.
                        let lim = |v: i32, at: usize, n: usize, all: usize, px: usize| {
                            let e = (4 + px as i32) << 4;
                            let (lo, hi) = ((at as i32 * 128) >> ss, ((all as i32 - (n + at) as i32) * 128) >> ss);
                            ((2 * v) >> ss).min(hi + e - 16).max(-lo - e) as isize
                        };
                        let (my, mx) = (lim(v[0], r, bh, h.mi_rows, hh), lim(v[1], c, bw, h.mi_cols, w));
                        let (x, y) = (x0 + x, y0 + y);
                        let d = mc::Dst { p: p.f.area(pl, x, y, pw, ph), s: p.f.stride(pl) };
                        let (lx, ly) = (((f.w + ss) >> ss) - 1, ((f.h + ss) >> ss) - 1);
                        let k = &FILTERS[m.filt as usize];
                        // SAFETY: `area` ha controllato i pw×ph pixel.
                        unsafe {
                            if scaled {
                                let of = |at: usize, m: isize, s: i64| {
                                    let fr = ((16 * (at << ss) as i64 * s) >> 14) & 15;
                                    ((((at as i64 * s) >> 14) << 4) + ((m as i64 * s) >> 14) + fr) as isize
                                };
                                let (xs, ys) = h.scale[rf];
                                let st = [(16 * xs) >> 14, (16 * ys) >> 14].map(|v| v as usize);
                                mc::scaled(&mut self.wk, &f.p[pl], lx, ly, of(x, mx, xs), of(y, my, ys), st, pw, ph, k, d, j == 1);
                            } else {
                                let (x, y) = (x as isize * 16 + mx, y as isize * 16 + my);
                                let t = |v: isize| (v & 15 != 0).then(|| &k[v as usize & 15]);
                                mc::block(&mut self.wk, &f.p[pl], lx, ly, x >> 4, y >> 4, pw, ph.min(see), t(x), t(y), d, j == 1);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Predizione intra di un blocco di trasformata `n`×`n` in (x, y). `have`: ci sono a sinistra, sopra, in alto a destra.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn intra(&mut self, p: &Pic, pl: usize, x: usize, y: usize, have: (bool, bool, bool), n: usize, mode: u8, d: *mut u8) {
        let ss = (pl > 0) as usize;
        let s = p.f.stride(pl);
        // Pixel del fotogramma da (x, y) in poi: oltre si ripete l'ultimo.
        let (rx, ry) = (((p.h.mi_cols * 8) >> ss) - x, ((p.h.mi_rows * 8) >> ss) - y);
        let (hl, ha, hr) = have;
        let mut e = Edges { a: [127; 80], l: [129; 32] };
        // SAFETY: riga sopra e colonna a sinistra stanno nel piano, dentro la parte già decodificata di questo tile o del
        // tile accanto, riga di superblocchi prima (già finita).
        unsafe {
            if ha {
                let want = if hr && n == 4 { 8 } else { n };
                let got = want.min(rx);
                let t = d.sub(s);
                e.a[16..16 + got].copy_from_slice(core::slice::from_raw_parts(t, got));
                if got < 2 * n && (got < n || mode == D45 || mode == D63) {
                    let v = e.a[15 + got];
                    e.a[16 + got..16 + 2 * n].fill(v);
                }
                e.a[15] = if hl { *t.sub(1) } else { 129 };
            }
            if hl {
                let got = n.min(ry);
                for (i, v) in e.l[..got].iter_mut().enumerate() {
                    *v = *d.add(i * s).sub(1);
                }
                if got < n {
                    let v = e.l[got - 1];
                    e.l[got..n].fill(v);
                }
            }
            intra::predict(mode, n, d, s, &e, ha, hl);
        }
    }
}

fn feat(h: &Hdr, seg: u8, f: usize) -> Option<i32> {
    h.seg.feat[seg as usize][f].filter(|_| h.seg.on)
}

/// Toglie gli ottavi di pixel dove non si usano.
fn round(h: &Hdr, v: Mv) -> Mv {
    if h.hp && use_hp(v) {
        v
    } else {
        v.map(|x| x - (x & 1) * x.signum())
    }
}

/// Valore oltre 1, dopo il terzo bit: energia per il contesto e valore.
#[inline(always)]
fn large(b: &mut Bool, q: &[u8; 8]) -> (u8, i32) {
    if !b.read(q[0]) {
        if !b.read(q[1]) {
            (2, 2)
        } else {
            (3, 3 + b.read(q[2]) as i32)
        }
    } else {
        let (e, k, base) = if !b.read(q[3]) {
            [(4, 0, 5), (4, 1, 7)][b.read(q[4]) as usize]
        } else if !b.read(q[5]) {
            [(5, 2, 11), (5, 3, 19)][b.read(q[6]) as usize]
        } else {
            [(5, 4, 35), (5, 5, 67)][b.read(q[7]) as usize]
        };
        (e, base + CAT[k].iter().fold(0, |v, &q| 2 * v + b.read(q) as i32))
    }
}

fn comp_ctx(a: Near, l: Near, fix: u8) -> usize {
    match (a, l) {
        (Some(a), Some(l)) => match (a.single(), l.single()) {
            (true, true) => ((a.rf[0] == fix) ^ (l.rf[0] == fix)) as usize,
            (true, false) => 2 + (a.rf[0] == fix || a.intra()) as usize,
            (false, true) => 2 + (l.rf[0] == fix || l.intra()) as usize,
            _ => 4,
        },
        (Some(e), None) | (None, Some(e)) if e.single() => (e.rf[0] == fix) as usize,
        (None, None) => 1,
        _ => 3,
    }
}

fn comp_ref_ctx(a: Near, l: Near, h: &Hdr) -> usize {
    let (fix, var) = (h.fix, h.var);
    let vi = !h.bias[fix as usize] as usize;
    let vr = |e: &Mi| if e.single() { e.rf[0] } else { e.rf[vi] };
    match (a, l) {
        (Some(a), Some(l)) => match (a.intra(), l.intra()) {
            (true, true) => 2,
            (true, false) => 1 + 2 * (vr(l) != var[1]) as usize,
            (false, true) => 1 + 2 * (vr(a) != var[1]) as usize,
            _ => {
                let (va, vl, asg, lsg) = (vr(a), vr(l), a.single(), l.single());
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
                    let (vc, rfs) = if lsg { (va, vl) } else { (vl, va) };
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
        },
        (Some(e), None) | (None, Some(e)) => {
            if e.intra() {
                2
            } else {
                (if e.single() { 3 } else { 4 }) * (vr(e) != var[1]) as usize
            }
        }
        _ => 2,
    }
}

fn single1_ctx(a: Near, l: Near) -> usize {
    let one = |e: &Mi| if e.single() { 4 * (e.rf[0] == 1) as usize } else { 1 + e.has(1) };
    match (a, l) {
        (Some(a), Some(l)) => match (a.intra(), l.intra()) {
            (true, true) => 2,
            (true, false) => one(l),
            (false, true) => one(a),
            _ => match (a.single(), l.single()) {
                (true, true) => 2 * (a.rf[0] == 1) as usize + 2 * (l.rf[0] == 1) as usize,
                (false, false) => 1 + (a.has(1) | l.has(1)),
                (asg, _) => {
                    let (s, o) = if asg { (a, l) } else { (l, a) };
                    3 * (s.rf[0] == 1) as usize + o.has(1)
                }
            },
        },
        (Some(e), None) | (None, Some(e)) if !e.intra() => one(e),
        _ => 2,
    }
}

fn single2_ctx(a: Near, l: Near) -> usize {
    match (a, l) {
        (Some(a), Some(l)) => match (a.intra(), l.intra()) {
            (true, true) => 2,
            (ai, li) if ai || li => {
                let e = if li { a } else { l };
                if !e.single() {
                    1 + 2 * e.has(2)
                } else if e.rf[0] == 1 {
                    3
                } else {
                    4 * (e.rf[0] == 2) as usize
                }
            }
            _ => match (a.single(), l.single()) {
                (true, true) => match (a.rf[0], l.rf[0]) {
                    (1, 1) => 3,
                    (1, x) | (x, 1) => 4 * (x == 2) as usize,
                    (x, y) => 2 * (x == 2) as usize + 2 * (y == 2) as usize,
                },
                (false, false) => {
                    if a.rf == l.rf {
                        3 * a.has(2)
                    } else {
                        2
                    }
                }
                (asg, _) => {
                    let (s, o) = if asg { (a, l) } else { (l, a) };
                    match s.rf[0] {
                        2 => 3 + o.has(2),
                        3 => o.has(2),
                        _ => 1 + 2 * o.has(2),
                    }
                }
            },
        },
        (Some(e), None) | (None, Some(e)) => {
            if e.intra() || (e.rf[0] == 1 && e.single()) {
                2
            } else if e.single() {
                4 * (e.rf[0] == 2) as usize
            } else {
                3 * e.has(2)
            }
        }
        _ => 2,
    }
}
