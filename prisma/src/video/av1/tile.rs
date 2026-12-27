//! Lettura delle piastrelle: partizioni, modi, coefficienti, predizione e ricostruzione dei blocchi
//! (sezioni 5.11 e 8.3 della specifica).
use super::cdf::{Cdfs, Sym};
use super::inter::{self, Blend, Pos, Pred, Rnd, Src, Wedge, PST};
use super::intra::{self, At, Edge};
use super::mv::{Mv, Proj, Stack};
use super::obu::{recenter, seg_q, Hdr, Lr, Seq};
use super::tab::*;
use super::txfm::{Txfm, H2, W2};
use super::Pic;
use crate::{Error, Result};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

/// Lati dei blocchi in log2 di unità da 4.
pub static BW: [u8; 22] = [0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 0, 2, 1, 3, 2, 4];
pub static BH: [u8; 22] = [0, 1, 0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4, 5, 4, 5, 2, 0, 3, 1, 4, 2];

pub fn dims(bs: usize) -> (usize, usize) {
    (4 << BW[bs], 4 << BH[bs])
}

/// Trasformata di lati dati in log2 di unità da 4 (0..=4).
static TXF: [[u8; 5]; 5] = [[0, 5, 13, 99, 99], [6, 1, 7, 15, 99], [14, 8, 2, 9, 17], [99, 16, 10, 3, 11], [99, 99, 18, 12, 4]];

pub const SMOOTH: u8 = 9;
pub const CFL: u8 = 13;
pub const NEARESTMV: u8 = 14;
pub const NEARMV: u8 = 15;
pub const GLOBALMV: u8 = 16;
pub const NEWMV: u8 = 17;
pub const GLOBAL2: u8 = 24;
const NEW2: u8 = 25;

/// Quel che si ricorda di ogni quadretto 4×4.
#[derive(Clone, Copy)]
pub struct Mi {
    pub mv: [Mv; 2],
    /// Riferimenti: 0 interno, -1 nessuno, -2 non ancora letto.
    pub refs: [i8; 2],
    pub mode: u8,
    pub uv: u8,
    pub bs: u8,
    pub inter: bool,
    pub skip: bool,
    skip_mode: bool,
    grp: u8,
    idx: u8,
    pub seg: u8,
    filt: [u8; 2],
    pal: [u8; 2],
    /// Livelli del filtro antiblocchi: luma verticale e orizzontale, U, V.
    pub lvl: [u8; 4],
}

pub const NO_MI: Mi = Mi {
    mv: [[0; 2]; 2],
    refs: [-2, -1],
    mode: 0,
    uv: 0,
    bs: 0,
    inter: false,
    skip: false,
    skip_mode: false,
    grp: 0,
    idx: 0,
    seg: 0,
    filt: [0; 2],
    pal: [0; 2],
    lvl: [0; 4],
};

#[derive(Clone, Copy)]
pub enum Unit {
    None,
    /// Verticale e orizzontale.
    Wiener([[i32; 3]; 2]),
    Sgr(usize, [i32; 2]),
}

/// Unità di ripristino di un piano.
pub struct Units {
    pub cols: usize,
    pub rows: usize,
    pub u: Vec<Unit>,
}

/// Riferimento pronto per la compensazione.
pub struct Ref {
    pub pic: Arc<Pic>,
    pub xs: i64,
    pub ys: i64,
}

impl Ref {
    pub fn scaled(&self) -> bool {
        self.xs != 1 << 14 || self.ys != 1 << 14
    }
}

const LS: usize = 40;

/// Spazi di lavoro riusati da un fotogramma all'altro.
pub struct Work {
    edge: Edge,
    sc: Box<inter::Scratch>,
    pred: Box<[Pred; 2]>,
    mask: Box<[u8; PST * PST]>,
    wedge: Wedge,
    tx: Box<Txfm>,
    coef: Box<[i32; 1024]>,
    lev: [u8; LS * 37],
    /// Per trasformata: ordine di scansione in diagonale e a colonne.
    scan: Vec<Vec<u16>>,
    mcol: Vec<Vec<u16>>,
    map: Box<[[u8; 64 * 64]; 2]>,
    /// Memoria del fotogramma precedente, per non chiederla ogni volta.
    mi: Vec<Mi>,
    txs: [Vec<u8>; 2],
}

impl Work {
    /// Byte per ogni quadretto, in `mi` e in `txs`.
    pub const CELL: usize = size_of::<Mi>() + 2;

    /// Byte che `Tile::new` prenderà per un fotogramma di `cells` quadretti.
    pub fn lacks(&self, cells: usize) -> usize {
        if self.mi.capacity() < cells { cells * Work::CELL } else { 0 }
    }

    pub fn new() -> Box<Work> {
        let sides = |t: usize| (1usize << W2[t].min(5), 1usize << H2[t].min(5));
        let scan = |t: usize| {
            let (w, h) = sides(t);
            let mut v = Vec::with_capacity(w * h);
            for d in 0..w + h - 1 {
                let rows = (d + 1).saturating_sub(w)..(d + 1).min(h);
                let up = w > h || (w == h && d & 1 == 0);
                if up {
                    v.extend(rows.rev().map(|r| (r * w + d - r) as u16));
                } else {
                    v.extend(rows.map(|r| (r * w + d - r) as u16));
                }
            }
            v
        };
        let mcol = |t: usize| {
            let (w, h) = sides(t);
            (0..w * h).map(|i| (i % h * w + i / h) as u16).collect()
        };
        Box::new(Work {
            edge: Edge::new(),
            sc: Box::new(inter::Scratch::new()),
            pred: super::heap([0; PST * PST]),
            mask: super::heap(0),
            wedge: Wedge::new(),
            tx: Box::new(Txfm::new()),
            coef: super::heap(0),
            lev: [0; LS * 37],
            scan: (0..19).map(scan).collect(),
            mcol: (0..19).map(mcol).collect(),
            map: super::heap([0; 64 * 64]),
            mi: Vec::new(),
            txs: Default::default(),
        })
    }
}

/// Il blocco in corso.
#[derive(Clone, Copy)]
struct Cur {
    m: Mi,
    has_uv: bool,
    up: bool,
    left: bool,
    up_uv: bool,
    left_uv: bool,
    lossless: bool,
    ibc: bool,
    angle: [i32; 2],
    alpha: [i32; 2],
    fi: Option<usize>,
    /// Trasformata unica del blocco; con `tree` conta la mappa.
    tx: usize,
    tree: bool,
    /// 0 semplice, 1 sovrapposta, 2 deformata.
    motion: u8,
    /// 0 cuneo, 1 differenza, 2 media, 3 interna, 4 distanza.
    comp: u8,
    /// Predizione mista: modo (0 DC, 1 V, 2 H, 3 morbida).
    ii: Option<u8>,
    wedge: (usize, usize),
    mask_inv: bool,
    luma_end: (usize, usize),
    pal: [[u16; 8]; 3],
}

#[derive(Clone, Copy)]
pub struct Bounds {
    pub r0: usize,
    pub r1: usize,
    pub c0: usize,
    pub c1: usize,
}

/// Contesti di sopra (per tutta la larghezza) e di sinistra (per superblocco).
struct Ctx {
    lvl: [Vec<u8>; 3],
    tx: Vec<u8>,
    seg: Vec<bool>,
    pal: [Vec<[u16; 8]>; 2],
}

impl Ctx {
    fn new(n: usize, pal: usize) -> Ctx {
        Ctx { lvl: [vec![0; n], vec![0; n], vec![0; n]], tx: vec![0; n], seg: vec![false; n], pal: [vec![[0; 8]; pal], vec![[0; 8]; pal]] }
    }
    fn clear(&mut self) {
        self.lvl.iter_mut().for_each(|l| l.fill(0));
        self.tx.fill(0);
        self.seg.fill(false);
    }
}

pub struct Tile<'a> {
    pub h: &'a Hdr,
    pub s: &'a Seq,
    pub refs: &'a [Option<Ref>; 8],
    pub shear: [Option<[i32; 4]>; 8],
    pub field: &'a [Proj],
    pub prev_seg: Option<&'a [u8]>,
    pub k: &'a mut Work,
    pub pic: Pic,
    pub mi: Vec<Mi>,
    pub mst: usize,
    /// Trasformata di ogni quadretto, luma e croma.
    pub txs: [Vec<u8>; 2],
    pub cdef: Vec<i8>,
    pub lr: [Units; 3],
    pub t: Bounds,
    sy: Sym<'a>,
    pub cdf: Box<Cdfs>,
    above: Ctx,
    side: Ctx,
    /// Quadretti già ricostruiti del superblocco, con un margine di uno.
    done: [[u64; 34]; 3],
    q: i32,
    read_deltas: bool,
    dlf: [i32; 4],
    ref_wiener: [[[i32; 3]; 2]; 3],
    ref_sgr: [[i32; 2]; 3],
    /// Quantizzatore per cui vale `dq`: continua e alterna di ogni piano.
    dq_for: i32,
    dq: [[u32; 2]; 3],
    /// Angolo del blocco in quadretti.
    pub at: (usize, usize),
    b: Cur,
    pub stack: Stack,
    txt: [u8; 1024],
    itx: [u8; 1024],
}

/// Tipi di trasformata nell'ordine dei simboli.
static INTRA1: [u8; 7] = [9, 0, 10, 11, 3, 1, 2];
static INTRA2: [u8; 5] = [9, 0, 3, 1, 2];
static INTER1: [u8; 16] = [9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 4, 5, 3, 6, 7, 8];
static INTER2: [u8; 12] = [9, 10, 11, 0, 1, 2, 4, 5, 3, 6, 7, 8];
static MODE_TX: [u8; 14] = [0, 1, 2, 0, 3, 1, 2, 2, 1, 3, 1, 2, 3, 0];
static ANGLE: [i32; 9] = [0, 90, 180, 45, 135, 113, 157, 203, 67];

fn directional(m: u8) -> bool {
    (1..=8).contains(&m)
}

/// Contesto dal confronto fra due conteggi.
fn versus(a: i32, b: i32) -> usize {
    (a.cmp(&b) as i32 + 1) as usize
}

impl<'a> Tile<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(h: &'a Hdr, s: &'a Seq, refs: &'a [Option<Ref>; 8], field: &'a [Proj], prev_seg: Option<&'a [u8]>, k: &'a mut Work, pic: Pic) -> Self {
        // margine per i blocchi che escono dal bordo
        let mst = h.mi_cols + 32;
        let rows = h.mi_rows + 32;
        let (sx, sy) = (s.ssx, s.ssy);
        let units = |p: usize| {
            if h.lr[p] == Lr::None {
                return Units { cols: 0, rows: 0, u: Vec::new() };
            }
            let (sx, sy) = if p > 0 { (sx, sy) } else { (0, 0) };
            let n = |v: usize| ((v + (1 << h.lr_size[p] >> 1)) >> h.lr_size[p]).max(1);
            let (cols, rows) = (n((h.up_w + sx) >> sx), n((h.h + sy) >> sy));
            Units { cols, rows, u: vec![Unit::None; cols * rows] }
        };
        let shear = core::array::from_fn(|i| if h.gm_type[i] > 1 { inter::shear(&h.gm[i]) } else { None });
        let pal = if h.sct { mst } else { 0 };
        // il contenuto vecchio non conta: `run` prepara la sua parte
        let mut mi = core::mem::take(&mut k.mi);
        mi.resize(mst * rows, NO_MI);
        let mut txs = core::mem::take(&mut k.txs);
        txs[0].resize(mst * rows, 0);
        txs[1].resize(if s.mono { 0 } else { mst * rows }, 0);
        Tile {
            h,
            s,
            refs,
            shear,
            field,
            prev_seg,
            k,
            pic,
            mi,
            mst,
            txs,
            cdef: vec![-1; h.mi_cols.div_ceil(16).next_multiple_of(2) * (h.mi_rows.div_ceil(16) + 1)],
            lr: core::array::from_fn(units),
            t: Bounds { r0: 0, r1: 0, c0: 0, c1: 0 },
            sy: Sym::new(&[], false),
            cdf: Cdfs::new(0),
            above: Ctx::new(mst, pal),
            side: Ctx::new(64, if h.sct { 32 } else { 0 }),
            done: [[0; 34]; 3],
            q: 0,
            read_deltas: false,
            dlf: [0; 4],
            ref_wiener: [[[0; 3]; 2]; 3],
            ref_sgr: [[0; 2]; 3],
            dq_for: -1,
            dq: [[0; 2]; 3],
            at: (0, 0),
            b: Cur {
                m: NO_MI,
                has_uv: false,
                up: false,
                left: false,
                up_uv: false,
                left_uv: false,
                lossless: false,
                ibc: false,
                angle: [0; 2],
                alpha: [0; 2],
                fi: None,
                tx: 0,
                tree: false,
                motion: 0,
                comp: 2,
                ii: None,
                wedge: (0, 0),
                mask_inv: false,
                luma_end: (0, 0),
                pal: [[0; 8]; 3],
            },
            stack: Stack::new(),
            txt: [0; 1024],
            itx: [0; 1024],
        }
    }

    /// Finito il fotogramma: la memoria resta per il prossimo.
    pub fn give_back(self) -> Pic {
        (self.k.mi, self.k.txs) = (self.mi, self.txs);
        self.pic
    }

    /// Ricuce le piastrelle decodificate altrove.
    pub fn join(&mut self, others: &[(Tile, Vec<Bounds>)]) {
        if others.iter().all(|(_, v)| v.is_empty()) {
            return;
        }
        let (h, mst, ss) = (self.h, self.mst, (self.s.ssx, self.s.ssy));
        let ist = h.mi_cols.div_ceil(16).next_multiple_of(2);
        for (o, v) in others {
            for t in v {
                for y in t.r0 >> 4..t.r1.div_ceil(16) {
                    let at = y * ist + (t.c0 >> 4)..y * ist + t.c1.div_ceil(16);
                    self.cdef[at.clone()].copy_from_slice(&o.cdef[at]);
                }
            }
            for (a, b) in self.lr.iter_mut().zip(&o.lr) {
                a.u.iter_mut().zip(&b.u).filter(|(_, b)| !matches!(b, Unit::None)).for_each(|(a, b)| *a = *b);
            }
        }
        // righe di quadretti: informazioni, trasformate e campioni insieme
        let [t0, t1] = &mut self.txs;
        let bands = self.pic.bands(h.h, 0);
        let (mut mi, mut t0, mut t1) = (&mut self.mi[..], &mut t0[..], &mut t1[..]);
        let mut jobs = Vec::new();
        for b in bands {
            let rows = if b.last { h.mi_rows } else { b.end / 4 } - b.y / 4;
            let (m, rest) = core::mem::take(&mut mi).split_at_mut(rows * mst);
            mi = rest;
            let (a, rest) = core::mem::take(&mut t0).split_at_mut(rows * mst);
            t0 = rest;
            let n = if t1.is_empty() { 0 } else { (rows + ss.1 >> ss.1) * mst };
            let (c, rest) = core::mem::take(&mut t1).split_at_mut(n);
            t1 = rest;
            jobs.push((b, m, a, c, rows));
        }
        hvideo::share(&mut jobs, |(b, mi, t0, t1, rows)| {
            let top = b.y / 4;
            for (o, t) in others.iter().flat_map(|(o, v)| v.iter().map(move |t| (o, t))) {
                for r in t.r0.max(top)..t.r1.min(top + *rows) {
                    let (to, from) = ((r - top) * mst, r * mst);
                    mi[to + t.c0..to + t.c1].copy_from_slice(&o.mi[from + t.c0..from + t.c1]);
                    t0[to + t.c0..to + t.c1].copy_from_slice(&o.txs[0][from + t.c0..from + t.c1]);
                    for p in 0..if t1.is_empty() { 1 } else { 3 } {
                        let (sx, sy) = if p > 0 { ss } else { (0, 0) };
                        if r & sy != 0 {
                            continue;
                        }
                        let (c0, c1) = (t.c0 >> sx, t.c1 + sx >> sx);
                        let (to, from) = (((r >> sy) - (top >> sy)), r >> sy);
                        if p == 1 {
                            t1[to * mst + c0..to * mst + c1].copy_from_slice(&o.txs[1][from * mst + c0..from * mst + c1]);
                        }
                        for y in 0..4 {
                            let (to, from) = ((to * 4 + y) * b.st[p], (from * 4 + y) * b.st[p]);
                            b.p[p][to + c0 * 4..to + c1 * 4].copy_from_slice(&o.pic.p[p][from + c0 * 4..from + c1 * 4]);
                        }
                    }
                }
            }
        });
    }

    fn planes(&self) -> usize {
        if self.s.mono {
            1
        } else {
            3
        }
    }

    fn ss(&self, p: usize) -> (usize, usize) {
        if p > 0 {
            (self.s.ssx, self.s.ssy)
        } else {
            (0, 0)
        }
    }

    pub fn inside(&self, r: isize, c: isize) -> bool {
        let t = &self.t;
        c >= t.c0 as isize && c < t.c1 as isize && r >= t.r0 as isize && r < t.r1 as isize
    }

    /// Decodifica una piastrella partendo dalle distribuzioni `first`; quelle finali restano in `cdf`.
    pub fn run(&mut self, d: &'a [u8], t: Bounds, first: &Cdfs) -> Result<()> {
        self.sy = Sym::new(d, !self.h.no_cdf_update);
        // da heap a heap: sono 16 KB, la pila dei processori secondari
        *self.cdf = *first;
        self.t = t;
        for row in self.mi.chunks_exact_mut(self.mst).take(self.t.r1).skip(self.t.r0) {
            row[self.t.c0..self.t.c1].fill(NO_MI);
        }
        self.above.clear();
        self.q = self.h.q_idx;
        self.dlf = [0; 4];
        self.ref_wiener = [[[3, -7, 15]; 2]; 3];
        self.ref_sgr = [[-32, 31]; 3];
        let bl = if self.s.sb128 { 5 } else { 4 };
        let n = 1 << bl;
        for r in (self.t.r0..self.t.r1).step_by(n) {
            self.side.clear();
            for c in (self.t.c0..self.t.c1).step_by(n) {
                self.read_deltas = self.h.delta_q.is_some();
                self.clear_done(r, c, n);
                self.read_lr(r, c, n);
                self.partition(r, c, bl)?;
                if self.sy.over() {
                    return Err(Error::Corrupt);
                }
            }
        }
        Ok(())
    }

    fn clear_done(&mut self, r: usize, c: usize, n: usize) {
        for p in 0..self.planes() {
            let (sx, sy) = self.ss(p);
            let (w, h) = ((self.t.c1 - c) >> sx, (self.t.r1 - r) >> sy);
            let d = &mut self.done[p];
            d[0] = (1u64 << (w + 1).min((n >> sx) + 2)) - 1;
            for (y, row) in d[1..=(n >> sy) + 1].iter_mut().enumerate() {
                *row = (y < h && y < n >> sy) as u64;
            }
        }
    }

    fn read_lr(&mut self, r: usize, c: usize, n: usize) {
        if self.h.intrabc {
            return;
        }
        for p in 0..self.planes() {
            if self.h.lr[p] == Lr::None {
                continue;
            }
            let (sx, sy) = self.ss(p);
            let sz = 1 << self.h.lr_size[p];
            let (num, den) = if self.h.w != self.h.up_w { ((4 >> sx) * self.h.denom, sz * 8) } else { (4 >> sx, sz) };
            let row = |r: usize| (r * (4 >> sy) + sz - 1) / sz;
            let col = |c: usize| (c * num + den - 1) / den;
            for y in row(r)..row(r + n).min(self.lr[p].rows) {
                for x in col(c)..col(c + n).min(self.lr[p].cols) {
                    let u = self.lr_unit(p);
                    let i = y * self.lr[p].cols + x;
                    self.lr[p].u[i] = u;
                }
            }
        }
    }

    fn lr_unit(&mut self, p: usize) -> Unit {
        let m = &mut self.cdf.m;
        let ty = match self.h.lr[p] {
            Lr::Wiener => self.sy.sym(&mut m.wiener),
            Lr::Sgr => 2 * self.sy.sym(&mut m.sgr),
            _ => self.sy.sym(&mut m.lr),
        };
        match ty {
            1 => {
                let mut c = [[0; 3]; 2];
                for (pass, c) in c.iter_mut().enumerate() {
                    for j in (p > 0) as usize..3 {
                        let (lo, hi) = ([-5, -23, -17][j], [10, 8, 46][j]);
                        c[j] = self.subexp(lo, hi + 1, j as u32 + 1, self.ref_wiener[p][pass][j]);
                        self.ref_wiener[p][pass][j] = c[j];
                    }
                }
                Unit::Wiener(c)
            }
            2 => {
                let set = self.sy.lit(4) as usize;
                let mut x = [0; 2];
                for i in 0..2 {
                    let (lo, hi) = ([-96, -32][i], [31, 95][i]);
                    x[i] = if SGR[set][2 * i] != 0 {
                        self.subexp(lo, hi + 1, 4, self.ref_sgr[p][i])
                    } else if i == 1 {
                        (128 - self.ref_sgr[p][0]).clamp(lo, hi)
                    } else {
                        0
                    };
                    self.ref_sgr[p][i] = x[i];
                }
                Unit::Sgr(set, x)
            }
            _ => Unit::None,
        }
    }

    fn subexp(&mut self, lo: i32, hi: i32, k: u32, r: i32) -> i32 {
        let (mx, r) = (hi - lo, r - lo);
        let (mut i, mut mk) = (0, 0);
        let v = loop {
            let b = if i > 0 { k + i - 1 } else { k };
            let a = 1 << b;
            if mx <= mk + 3 * a {
                break self.sy.ns((mx - mk) as u32) as i32 + mk;
            }
            if self.sy.bit() == 0 {
                break self.sy.lit(b) as i32 + mk;
            }
            i += 1;
            mk += a;
        };
        lo + if r << 1 <= mx { recenter(r, v) } else { mx - 1 - recenter(mx - 1 - r, v) }
    }

    /// Partizione di un quadrato di lato `1 << bl` quadretti.
    fn partition(&mut self, r: usize, c: usize, bl: usize) -> Result<()> {
        if r >= self.h.mi_rows || c >= self.h.mi_cols {
            return Ok(());
        }
        let bs = bl * 3;
        let half = 1 << bl >> 1;
        let (rows, cols) = (r + half < self.h.mi_rows, c + half < self.h.mi_cols);
        let at = r * self.mst + c;
        let up = r > self.t.r0 && (BW[self.mi[at - self.mst].bs as usize] as usize) < bl;
        let left = c > self.t.c0 && (BH[self.mi[at - 1].bs as usize] as usize) < bl;
        let ctx = left as usize * 2 + up as usize;
        let m = &mut self.cdf.m;
        let p = if rows && cols {
            match bl {
                1 => self.sy.sym(&mut m.part8[ctx]),
                5 => self.sy.sym(&mut m.part128[ctx]),
                _ => self.sy.sym(&mut m.part[bl - 2][ctx]),
            }
        } else if rows || cols {
            let row: &[u16] = match bl {
                1 => &m.part8[ctx],
                5 => &m.part128[ctx],
                _ => &m.part[bl - 2][ctx],
            };
            let list: &[usize] = if cols { &[2, 3, 4, 6, 7, 9] } else { &[1, 3, 4, 5, 6, 8] };
            let n = row.len() - 1;
            let sum: u16 = list.iter().filter(|&&i| i < n).map(|&i| row[i - 1] - row[i]).sum();
            if self.sy.chance(sum) {
                3
            } else if cols {
                1
            } else {
                2
            }
        } else {
            3
        };
        let sub = PART_SIZE[p][bs] as usize;
        let split = PART_SIZE[3][bs] as usize;
        if sub > 21 || (self.s.ssx > self.s.ssy && !self.s.mono && BH[sub] > BW[sub]) {
            return Err(Error::Corrupt);
        }
        let q = half / 2;
        match p {
            0 => self.block(r, c, sub),
            1 => {
                self.block(r, c, sub)?;
                if rows {
                    self.block(r + half, c, sub)?;
                }
                Ok(())
            }
            2 => {
                self.block(r, c, sub)?;
                if cols {
                    self.block(r, c + half, sub)?;
                }
                Ok(())
            }
            3 if bl == 1 => {
                for (y, x) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    self.block(r + y, c + x, sub)?;
                }
                Ok(())
            }
            3 => {
                self.partition(r, c, bl - 1)?;
                self.partition(r, c + half, bl - 1)?;
                self.partition(r + half, c, bl - 1)?;
                self.partition(r + half, c + half, bl - 1)
            }
            4 => {
                self.block(r, c, split)?;
                self.block(r, c + half, split)?;
                self.block(r + half, c, sub)
            }
            5 => {
                self.block(r, c, sub)?;
                self.block(r + half, c, split)?;
                self.block(r + half, c + half, split)
            }
            6 => {
                self.block(r, c, split)?;
                self.block(r + half, c, split)?;
                self.block(r, c + half, sub)
            }
            7 => {
                self.block(r, c, sub)?;
                self.block(r, c + half, split)?;
                self.block(r + half, c + half, split)
            }
            _ => {
                for i in 0..4 {
                    let (y, x) = if p == 8 { (r + q * i, c) } else { (r, c + q * i) };
                    if y < self.h.mi_rows && x < self.h.mi_cols {
                        self.block(y, x, sub)?;
                    }
                }
                Ok(())
            }
        }
    }

    fn block(&mut self, r: usize, c: usize, bs: usize) -> Result<()> {
        let (bw, bh) = (1usize << BW[bs], 1usize << BH[bs]);
        let (sx, sy) = (self.s.ssx != 0, self.s.ssy != 0);
        let has_uv = !(self.s.mono || (bh == 1 && sy && r & 1 == 0) || (bw == 1 && sx && c & 1 == 0));
        let (up, left) = (r > self.t.r0, c > self.t.c0);
        let at = r * self.mst + c;
        self.at = (r, c);
        let b = &mut self.b;
        b.m = Mi { bs: bs as u8, refs: [0, -1], idx: 1, ..NO_MI };
        b.has_uv = has_uv;
        b.up = up;
        b.left = left;
        b.up_uv = has_uv && if sy && bh == 1 { r > self.t.r0 + 1 } else { up };
        b.left_uv = has_uv && if sx && bw == 1 { c > self.t.c0 + 1 } else { left };
        b.ibc = false;
        b.angle = [0; 2];
        b.fi = None;
        b.tree = false;
        b.motion = 0;
        b.comp = 2;
        b.ii = None;
        let a = if up { self.mi[at - self.mst] } else { Mi { refs: [0, -1], ..NO_MI } };
        let l = if left { self.mi[at - 1] } else { Mi { refs: [0, -1], ..NO_MI } };
        if self.h.intra {
            self.intra_frame_info(r, c, &a, &l)?;
        } else {
            self.inter_frame_info(r, c, &a, &l)?;
        }
        if self.b.m.pal != [0; 2] {
            self.palette_tokens(r, c);
        }
        self.block_tx_size(r, c, &a, &l);
        let (skip, inter) = (self.b.m.skip, self.b.m.inter);
        let (rows, cols) = (bh.min(self.h.mi_rows - r), bw.min(self.h.mi_cols - c));
        if skip {
            for p in 0..if has_uv { 3 } else { 1 } {
                let (sx, sy) = self.ss(p);
                self.above.lvl[p][c >> sx..=(c + bw - 1) >> sx].fill(0);
                self.side.lvl[p][(r & 31) >> sy..=((r & 31) + bh - 1) >> sy].fill(0);
            }
            if inter {
                self.above.tx[c..c + bw].fill(4 * bw as u8);
                self.side.tx[r & 31..(r & 31) + bh].fill(4 * bh as u8);
            }
        }
        if self.h.sct {
            for p in 0..2 {
                let v = self.b.pal[p];
                self.above.pal[p][c..c + bw].fill(v);
                self.side.pal[p][r & 31..(r & 31) + bh].fill(v);
            }
        }
        self.b.m.lvl = self.levels();
        let m = self.b.m;
        for y in 0..rows {
            self.mi[at + y * self.mst..][..cols].fill(m);
        }
        if inter {
            self.predict_blocks(r, c, bs)?;
        }
        if !skip {
            let q = seg_q(self.h, m.seg as usize, if self.h.delta_q.is_some() { self.q } else { self.h.q_idx });
            if q != self.dq_for {
                self.dq_for = q;
                let i = (self.s.bd as usize - 8) / 2;
                let g = |t: &[u16; 256], d: i32| t[(q + d).clamp(0, 255) as usize] as u32;
                let d = &self.h.dq;
                self.dq = [[g(&DC_Q[i], d[0]), g(&AC_Q[i], 0)], [g(&DC_Q[i], d[1]), g(&AC_Q[i], d[2])], [g(&DC_Q[i], d[3]), g(&AC_Q[i], d[4])]];
            }
        }
        self.residual(r, c, bs)
    }

    /// Livelli del filtro antiblocchi per il blocco in corso.
    fn levels(&self) -> [u8; 4] {
        let (h, m) = (self.h, &self.b.m);
        if h.lf[0] | h.lf[1] == 0 {
            return [0; 4];
        }
        core::array::from_fn(|i| {
            let d = match h.delta_lf {
                None => 0,
                Some((_, multi)) => self.dlf[if multi { i } else { 0 }],
            };
            let mut v = (d + h.lf[i] as i32).clamp(0, 63);
            if let (true, Some(f)) = (h.seg.on, h.seg.data[m.seg as usize][1 + i]) {
                v = (v + f as i32).clamp(0, 63);
            }
            if h.lf_delta {
                let sh = v >> 5;
                v += (h.ref_delta[m.refs[0] as usize] as i32) << sh;
                if m.refs[0] > 0 {
                    let moving = m.mode >= NEARESTMV && m.mode != GLOBALMV && m.mode != GLOBAL2;
                    v += (h.mode_delta[moving as usize] as i32) << sh;
                }
                v = v.clamp(0, 63);
            }
            v as u8
        })
    }

    fn feature(&self, f: usize) -> Option<i16> {
        if self.h.seg.on {
            self.h.seg.data[self.b.m.seg as usize][f]
        } else {
            None
        }
    }

    fn read_segment_id(&mut self, r: usize, c: usize) {
        let g = |ok: bool, dr: usize, dc: usize| if ok { self.mi[(r - dr) * self.mst + c - dc].seg as i32 } else { -1 };
        let (up, left) = (self.b.up, self.b.left);
        let (ul, u, l) = (g(up && left, 1, 1), g(up, 1, 0), g(left, 0, 1));
        let pred = if u < 0 {
            l.max(0)
        } else if l < 0 || ul == u {
            u
        } else {
            l
        };
        if self.b.m.skip {
            self.b.m.seg = pred as u8;
            return;
        }
        let ctx = if ul < 0 {
            0
        } else if ul == u && ul == l {
            2
        } else {
            (ul == u || ul == l || u == l) as usize
        };
        let d = self.sy.sym(&mut self.cdf.m.seg[ctx]) as i32;
        let max = self.h.seg.last as i32 + 1;
        let near = |d: i32| if d & 1 != 0 { pred + ((d + 1) >> 1) } else { pred - (d >> 1) };
        let v = if pred == 0 {
            d
        } else if pred >= max - 1 {
            max - d - 1
        } else if 2 * pred < max {
            if d <= 2 * pred {
                near(d)
            } else {
                d
            }
        } else if d <= 2 * (max - pred - 1) {
            near(d)
        } else {
            max - (d + 1)
        };
        self.b.m.seg = v.clamp(0, self.h.seg.last as i32) as u8;
    }

    fn inter_segment_id(&mut self, r: usize, c: usize, pre: bool) {
        let g = &self.h.seg;
        if !g.on {
            return;
        }
        let (bw, bh) = (1 << BW[self.b.m.bs as usize], 1 << BH[self.b.m.bs as usize]);
        let old = self.prev_seg.map_or(0, |s| {
            let (w, h) = (self.h.mi_cols, self.h.mi_rows);
            (r..(r + bh).min(h)).flat_map(|y| &s[y * w + c..y * w + (c + bw).min(w)]).copied().min().unwrap_or(0)
        });
        if !g.update_map {
            self.b.m.seg = old;
            return;
        }
        if pre && !g.pre_skip {
            return;
        }
        let mut pred = false;
        if !pre && self.b.m.skip {
            self.read_segment_id(r, c);
        } else if g.temporal {
            let ctx = self.side.seg[r & 31] as usize + self.above.seg[c] as usize;
            pred = self.sy.flag(&mut self.cdf.m.seg_pred[ctx]);
            if pred {
                self.b.m.seg = old;
            } else {
                self.read_segment_id(r, c);
            }
        } else {
            self.read_segment_id(r, c);
            return;
        }
        self.above.seg[c..c + bw].fill(pred);
        self.side.seg[r & 31..(r & 31) + bh].fill(pred);
    }

    fn read_skip(&mut self, a: &Mi, l: &Mi) {
        self.b.m.skip = if self.h.seg.pre_skip && self.feature(6).is_some() { true } else { self.sy.flag(&mut self.cdf.m.skip[a.skip as usize + l.skip as usize]) };
    }

    fn read_cdef(&mut self, r: usize, c: usize) {
        if self.b.m.skip || !self.h.cdef_on {
            return;
        }
        let st = self.h.mi_cols.div_ceil(16).next_multiple_of(2);
        let i = (r >> 4) * st + (c >> 4);
        if self.cdef[i] == -1 {
            let v = self.sy.lit(self.h.cdef_bits) as i8;
            let bs = self.b.m.bs as usize;
            for y in 0..(1usize << BH[bs]).div_ceil(16) {
                for x in 0..(1usize << BW[bs]).div_ceil(16) {
                    if let Some(p) = self.cdef.get_mut(i + y * st + x) {
                        *p = v;
                    }
                }
            }
        }
    }

    /// Valore con coda di bit usato dalle differenze di quantizzatore e filtro.
    fn delta(sy: &mut Sym, v: usize) -> i32 {
        let mut v = v as i32;
        if v == 3 {
            let n = sy.lit(3) + 1;
            v = sy.lit(n) as i32 + (1 << n) + 1;
        }
        if v != 0 && sy.bit() != 0 {
            -v
        } else {
            v
        }
    }

    fn read_delta_q_lf(&mut self) {
        let whole = if self.s.sb128 { 15 } else { 12 };
        if self.read_deltas && !(self.b.m.bs == whole && self.b.m.skip) {
            let v = self.sy.sym(&mut self.cdf.m.delta_q);
            let d = Self::delta(&mut self.sy, v);
            if d != 0 {
                self.q = (self.q + (d << self.h.delta_q.unwrap_or(0))).clamp(1, 255);
            }
            if let Some((res, multi)) = self.h.delta_lf {
                for i in 0..if !multi {
                    1
                } else if self.s.mono {
                    2
                } else {
                    4
                } {
                    let v = self.sy.sym(&mut self.cdf.m.delta_lf[if multi { i + 1 } else { 0 }]);
                    let d = Self::delta(&mut self.sy, v);
                    self.dlf[i] = (self.dlf[i] + (d << res)).clamp(-63, 63);
                }
            }
        }
        self.read_deltas = false;
    }

    fn intra_frame_info(&mut self, r: usize, c: usize, a: &Mi, l: &Mi) -> Result<()> {
        let g = &self.h.seg;
        if g.on && g.pre_skip {
            self.read_segment_id(r, c);
        }
        self.read_skip(a, l);
        if g.on && !g.pre_skip {
            self.read_segment_id(r, c);
        }
        self.b.lossless = self.h.lossless[self.b.m.seg as usize];
        self.read_cdef(r, c);
        self.read_delta_q_lf();
        if self.h.intrabc && self.sy.flag(&mut self.cdf.m.intrabc) {
            self.b.ibc = true;
            self.b.m.inter = true;
            self.b.m.uv = 0;
            self.b.m.filt = [3; 2];
            self.find_stack(r, c, &self.b.m.clone());
            let sb = if self.s.sb128 { 32 } else { 16 };
            let mut p = self.stack.mv[0][0];
            if p == [0; 2] {
                p = self.stack.mv[1][0];
            }
            if p == [0; 2] {
                p = if r < self.t.r0 + sb { [0, -((sb as i16 * 4 + 256) * 8)] } else { [-(sb as i16 * 32), 0] };
            }
            self.b.m.mv[0] = self.read_mv(1, p)?;
            return Ok(());
        }
        const CTX: [usize; 13] = [0, 1, 2, 3, 4, 4, 4, 4, 3, 0, 1, 2, 0];
        let m = self.sy.sym(&mut self.cdf.m.intra_y[CTX[a.mode as usize % 13]][CTX[l.mode as usize % 13]]);
        self.intra_info(r, c, m as u8, a, l);
        Ok(())
    }

    /// Il resto dei modi interni, letto il modo della luma.
    fn intra_info(&mut self, r: usize, c: usize, mode: u8, a: &Mi, l: &Mi) {
        let bs = self.b.m.bs as usize;
        let (lw, lh) = (BW[bs] as usize, BH[bs] as usize);
        let big = lw.min(lh) > 0 || bs >= 16;
        self.b.m.mode = mode;
        let m = &mut self.cdf.m;
        if big && directional(mode) {
            self.b.angle[0] = self.sy.sym(&mut m.angle[mode as usize - 1]) as i32 - 3;
        }
        if self.b.has_uv {
            let cfl = if self.b.lossless { lw.saturating_sub(self.s.ssx) + lh.saturating_sub(self.s.ssy) == 0 } else { lw.max(lh) <= 3 };
            let uv = if cfl { self.sy.sym(&mut m.uv_cfl[mode as usize]) } else { self.sy.sym(&mut m.uv_mode[mode as usize]) } as u8;
            self.b.m.uv = uv;
            if uv == CFL {
                let s = self.sy.sym(&mut m.cfl_sign) + 1;
                let (u, v) = (s / 3, s % 3);
                let mut alpha = |x: usize, y: usize| {
                    if x == 0 {
                        return 0;
                    }
                    let a = self.sy.sym(&mut m.cfl_alpha[(x - 1) * 3 + y]) as i32 + 1;
                    if x == 1 {
                        -a
                    } else {
                        a
                    }
                };
                self.b.alpha = [alpha(u, v), alpha(v, u)];
            }
            if big && directional(uv) {
                self.b.angle[1] = self.sy.sym(&mut m.angle[uv as usize - 1]) as i32 - 3;
            }
        }
        if big && lw.max(lh) <= 4 && self.h.sct {
            self.palette_info(r, c, a, l);
        }
        if self.s.filter_intra && mode == 0 && self.b.m.pal[0] == 0 && lw.max(lh) <= 3 {
            let m = &mut self.cdf.m;
            if self.sy.flag(&mut m.fi[bs]) {
                self.b.fi = Some(self.sy.sym(&mut m.fi_mode));
            }
        }
    }

    /// Colori dei vicini senza doppioni, in ordine.
    fn palette_cache(&self, r: usize, c: usize, p: usize, a: &Mi, l: &Mi) -> Vec<u16> {
        let mut v = Vec::new();
        if r & 15 != 0 && self.b.up {
            v.extend(&self.above.pal[p][c][..a.pal[p] as usize]);
        }
        if self.b.left {
            v.extend(&self.side.pal[p][r & 31][..l.pal[p] as usize]);
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    fn palette_colors(&mut self, n: usize, cache: &[u16], step: u32) -> [u16; 8] {
        let (bd, max) = (self.s.bd, (1u32 << self.s.bd) - 1);
        let mut v = [0u16; 8];
        let mut i = 0;
        for &c in cache {
            if i == n {
                break;
            }
            if self.sy.bit() != 0 {
                v[i] = c;
                i += 1;
            }
        }
        if i < n {
            v[i] = self.sy.lit(bd) as u16;
            i += 1;
            if i < n {
                let mut bits = bd - 3 + self.sy.lit(2);
                while i < n {
                    let d = self.sy.lit(bits) + step;
                    let x = (v[i - 1] as u32 + d).min(max);
                    v[i] = x as u16;
                    let range = max + 1 - x - step;
                    bits = bits.min(if range < 2 { 0 } else { 32 - (range - 1).leading_zeros() });
                    i += 1;
                }
            }
        }
        v[..n].sort_unstable();
        v
    }

    fn palette_info(&mut self, r: usize, c: usize, a: &Mi, l: &Mi) {
        let bs = self.b.m.bs as usize;
        let size = (BW[bs] + BH[bs]) as usize - 2;
        let bd = self.s.bd;
        if self.b.m.mode == 0 {
            let ctx = (a.pal[0] > 0) as usize + (l.pal[0] > 0) as usize;
            if self.sy.flag(&mut self.cdf.m.pal_y[size][ctx]) {
                let n = self.sy.sym(&mut self.cdf.m.pal_n[0][size]) + 2;
                self.b.m.pal[0] = n as u8;
                let cache = self.palette_cache(r, c, 0, a, l);
                self.b.pal[0] = self.palette_colors(n, &cache, 1);
            }
        }
        if self.b.has_uv && self.b.m.uv == 0 && self.sy.flag(&mut self.cdf.m.pal_uv[(self.b.m.pal[0] > 0) as usize]) {
            let n = self.sy.sym(&mut self.cdf.m.pal_n[1][size]) + 2;
            self.b.m.pal[1] = n as u8;
            let cache = self.palette_cache(r, c, 1, a, l);
            self.b.pal[1] = self.palette_colors(n, &cache, 0);
            let mut v = [0u16; 8];
            if self.sy.bit() != 0 {
                let bits = bd - 4 + self.sy.lit(2);
                v[0] = self.sy.lit(bd) as u16;
                for i in 1..n {
                    let mut d = self.sy.lit(bits) as i32;
                    if d != 0 && self.sy.bit() != 0 {
                        d = -d;
                    }
                    v[i] = ((v[i - 1] as i32 + d) & ((1 << bd) - 1)) as u16;
                }
            } else {
                for v in &mut v[..n] {
                    *v = self.sy.lit(bd) as u16;
                }
            }
            self.b.pal[2] = v;
        }
    }

    /// Mappe degli indici di colore.
    fn palette_tokens(&mut self, r: usize, c: usize) {
        let (bw, bh) = dims(self.b.m.bs as usize);
        for p in 0..2 {
            let n = self.b.m.pal[p] as usize;
            if n == 0 {
                continue;
            }
            let (sx, sy) = self.ss(p);
            let side = |full: usize, left: usize, s: usize| {
                let (f, v) = (full >> s, full.min(left * 4) >> s);
                if f < 4 {
                    (f + 2, v + 2)
                } else {
                    (f, v)
                }
            };
            let (w, vw) = side(bw, self.h.mi_cols - c, sx);
            let (h, vh) = side(bh, self.h.mi_rows - r, sy);
            let map = &mut self.k.map[p];
            map[0] = self.sy.ns(n as u32) as u8;
            let cdf = &mut self.cdf.m.pal_color[p][n - 2];
            for i in 1..vw + vh - 1 {
                for x in ((i + 1).saturating_sub(vh)..=i.min(vw - 1)).rev() {
                    let y = i - x;
                    let at = y * 64 + x;
                    let (ctx, order) = color_context(map, at, y > 0, x > 0);
                    map[at] = order[self.sy.symn(&mut cdf[ctx], n)];
                }
            }
            for y in 0..vh {
                let v = map[y * 64 + vw - 1];
                map[y * 64 + vw..y * 64 + w].fill(v);
            }
            for y in vh..h {
                map.copy_within((vh - 1) * 64..(vh - 1) * 64 + w, y * 64);
            }
        }
    }

    fn block_tx_size(&mut self, r: usize, c: usize, a: &Mi, l: &Mi) {
        let bs = self.b.m.bs as usize;
        let (bw, bh) = (1usize << BW[bs], 1usize << BH[bs]);
        let (skip, inter) = (self.b.m.skip, self.b.m.inter);
        let max = MAX_TX[bs] as usize;
        let sel = self.h.tx_select && bs > 0 && !self.b.lossless;
        if sel && inter && !skip {
            self.b.tree = true;
            let (tw, th) = (1 << W2[max] >> 2, 1 << H2[max] >> 2);
            for y in (0..bh).step_by(th) {
                for x in (0..bw).step_by(tw) {
                    self.var_tx(r + y, c + x, max, 0, (r, c));
                }
            }
            return;
        }
        let mut tx = if self.b.lossless { 0 } else { max };
        if sel && !(skip && inter) {
            const DEPTH: [u8; 22] = [0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4, 4, 4, 4, 2, 2, 3, 3, 4, 4];
            let (tw, th) = (1usize << W2[max], 1usize << H2[max]);
            let up = if !self.b.up {
                0
            } else if a.inter {
                4 << BW[a.bs as usize]
            } else {
                self.above.tx[c] as usize
            };
            let left = if !self.b.left {
                0
            } else if l.inter {
                4 << BH[l.bs as usize]
            } else {
                self.side.tx[r & 31] as usize
            };
            let ctx = (up >= tw) as usize + (left >= th) as usize;
            let m = &mut self.cdf.m;
            let d = match DEPTH[bs] {
                n @ 2..=4 => self.sy.sym(&mut m.tx[n as usize - 2][ctx]),
                _ => self.sy.sym(&mut m.tx8[ctx]),
            };
            for _ in 0..d {
                tx = TX_SPLIT[tx] as usize;
            }
        }
        self.b.tx = tx;
        self.above.tx[c..c + bw].fill(1 << W2[tx]);
        self.side.tx[r & 31..(r & 31) + bh].fill(1 << H2[tx]);
    }

    fn var_tx(&mut self, r: usize, c: usize, tx: usize, depth: usize, org: (usize, usize)) {
        if r >= self.h.mi_rows || c >= self.h.mi_cols {
            return;
        }
        let (tw, th) = (1usize << W2[tx], 1usize << H2[tx]);
        let mut split = false;
        if tx != 0 && depth < 2 {
            let up = if r == org.0 && !self.b.up { 64 } else { self.above.tx[c] as usize };
            let left = if c == org.1 && !self.b.left { 64 } else { self.side.tx[r & 31] as usize };
            let bs = self.b.m.bs as usize;
            // dal lato maggiore del blocco: 1 = 8 ... 4 = 64
            let max = BW[bs].max(BH[bs]).min(4) as usize;
            let ctx = (TX_SQR_UP[tx] as usize != max) as usize * 3 + (4 - max) * 6 + (up < tw) as usize + (left < th) as usize;
            split = self.sy.flag(&mut self.cdf.m.tx_split[ctx]);
        }
        let (w4, h4) = (tw / 4, th / 4);
        if split {
            let sub = TX_SPLIT[tx] as usize;
            for y in (0..h4).step_by(1 << H2[sub] >> 2) {
                for x in (0..w4).step_by(1 << W2[sub] >> 2) {
                    self.var_tx(r + y, c + x, sub, depth + 1, org);
                }
            }
        } else {
            for y in 0..h4 {
                self.itx[((r + y) & 31) * 32 + (c & 31)..][..w4].fill(tx as u8);
            }
            self.above.tx[c..c + w4].fill(tw as u8);
            self.side.tx[r & 31..(r & 31) + h4].fill(th as u8);
        }
    }

    fn inter_frame_info(&mut self, r: usize, c: usize, a: &Mi, l: &Mi) -> Result<()> {
        let bs = self.b.m.bs as usize;
        let (lw, lh) = (BW[bs], BH[bs]);
        self.inter_segment_id(r, c, true);
        let free = self.feature(6).is_none() && self.feature(5).is_none() && self.feature(7).is_none();
        if self.h.skip_mode.is_some() && free && lw.min(lh) > 0 {
            self.b.m.skip_mode = self.sy.flag(&mut self.cdf.m.skip_mode[a.skip_mode as usize + l.skip_mode as usize]);
        }
        if self.b.m.skip_mode {
            self.b.m.skip = true;
        } else {
            self.read_skip(a, l);
        }
        if !self.h.seg.pre_skip {
            self.inter_segment_id(r, c, false);
        }
        self.b.lossless = self.h.lossless[self.b.m.seg as usize];
        self.read_cdef(r, c);
        self.read_delta_q_lf();
        let (up, left) = (self.b.up, self.b.left);
        let (ai, li) = (a.refs[0] <= 0, l.refs[0] <= 0);
        let inter = if self.b.m.skip_mode {
            true
        } else if let Some(f) = self.feature(5) {
            f != 0
        } else if self.feature(7).is_some() {
            true
        } else {
            let ctx = match (up, left) {
                (true, true) if ai && li => 3,
                (true, true) => (ai || li) as usize,
                (true, false) => 2 * ai as usize,
                (false, true) => 2 * li as usize,
                _ => 0,
            };
            self.sy.flag(&mut self.cdf.m.is_inter[ctx])
        };
        if inter {
            self.b.m.inter = true;
            return self.inter_info(r, c, a, l);
        }
        const GROUP: [u8; 22] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 0, 0, 1, 1, 2, 2];
        let m = self.sy.sym(&mut self.cdf.m.y_mode[GROUP[bs] as usize]);
        self.intra_info(r, c, m as u8, a, l);
        Ok(())
    }

    fn read_refs(&mut self, a: &Mi, l: &Mi) -> [i8; 2] {
        let (up, left) = (self.b.up, self.b.left);
        if self.b.m.skip_mode {
            return self.h.skip_mode.unwrap_or([1, -1]);
        }
        if let Some(f) = self.feature(5) {
            return [f as i8, -1];
        }
        if self.feature(6).is_some() || self.feature(7).is_some() {
            return [1, -1];
        }
        let mut n = [0i32; 8];
        for (ok, m) in [(up, a), (left, l)] {
            for &r in &m.refs {
                if ok && r > 0 {
                    n[r as usize] += 1;
                }
            }
        }
        // contesti condivisi fra riferimento singolo e composto
        let fwd = versus(n[1] + n[2] + n[3] + n[4], n[5] + n[6] + n[7]);
        let last = versus(n[1] + n[2], n[3] + n[4]);
        let (l12, l3g) = (versus(n[1], n[2]), versus(n[3], n[4]));
        let alt = versus(n[5] + n[6], n[7]);
        let bwd = versus(n[5], n[6]);
        let bs = self.b.m.bs as usize;
        let (ai, li) = (a.refs[0] <= 0, l.refs[0] <= 0);
        let (a1, l1) = (a.refs[1] <= 0, l.refs[1] <= 0);
        let back = |r: i8| r >= 5;
        let m = &mut self.cdf.m;
        let sy = &mut self.sy;
        if self.h.ref_select && BW[bs].min(BH[bs]) > 0 {
            let ctx = match (up, left) {
                (true, true) => match (a1, l1) {
                    (true, true) => (back(a.refs[0]) ^ back(l.refs[0])) as usize,
                    (true, false) => 2 + (back(a.refs[0]) || ai) as usize,
                    (false, true) => 2 + (back(l.refs[0]) || li) as usize,
                    _ => 4,
                },
                (true, false) => {
                    if a1 {
                        back(a.refs[0]) as usize
                    } else {
                        3
                    }
                }
                (false, true) => {
                    if l1 {
                        back(l.refs[0]) as usize
                    } else {
                        3
                    }
                }
                _ => 1,
            };
            if sy.flag(&mut m.comp[ctx]) {
                let same = |x: i8, y: i8| back(x) == back(y);
                let (ac, lc) = (up && !ai && !a1, left && !li && !l1);
                let (au, lu) = (ac && same(a.refs[0], a.refs[1]), lc && same(l.refs[0], l.refs[1]));
                let ctx = if up && !ai && left && !li {
                    let sd = same(a.refs[0], l.refs[0]) as usize;
                    match (ac, lc) {
                        (false, false) => 1 + 2 * sd,
                        (false, true) => {
                            if lu {
                                3 + sd
                            } else {
                                1
                            }
                        }
                        (true, false) => {
                            if au {
                                3 + sd
                            } else {
                                1
                            }
                        }
                        _ => match (au, lu) {
                            (false, false) => 0,
                            (true, true) => 3 + ((a.refs[0] == 5) == (l.refs[0] == 5)) as usize,
                            _ => 2,
                        },
                    }
                } else if up && left {
                    if ac {
                        1 + 2 * au as usize
                    } else if lc {
                        1 + 2 * lu as usize
                    } else {
                        2
                    }
                } else if ac {
                    4 * au as usize
                } else if lc {
                    4 * lu as usize
                } else {
                    2
                };
                if !sy.flag(&mut m.ref_type[ctx]) {
                    if sy.flag(&mut m.uni_ref[fwd][0]) {
                        return [5, 7];
                    }
                    let c = versus(n[2], n[3] + n[4]);
                    if !sy.flag(&mut m.uni_ref[c][1]) {
                        return [1, 2];
                    }
                    return [1, if sy.flag(&mut m.uni_ref[l3g][2]) { 4 } else { 3 }];
                }
                let r0 = if !sy.flag(&mut m.comp_ref[last][0]) { 1 + sy.sym(&mut m.comp_ref[l12][1]) } else { 3 + sy.sym(&mut m.comp_ref[l3g][2]) };
                let r1 = if !sy.flag(&mut m.comp_bwd[alt][0]) { 5 + sy.sym(&mut m.comp_bwd[bwd][1]) } else { 7 };
                return [r0 as i8, r1 as i8];
            }
        }
        let r = if sy.flag(&mut m.single_ref[fwd][0]) {
            if sy.flag(&mut m.single_ref[alt][1]) {
                7
            } else {
                5 + sy.sym(&mut m.single_ref[bwd][5])
            }
        } else if sy.flag(&mut m.single_ref[last][2]) {
            3 + sy.sym(&mut m.single_ref[l3g][4])
        } else {
            1 + sy.sym(&mut m.single_ref[l12][3])
        };
        [r as i8, -1]
    }

    fn inter_info(&mut self, r: usize, c: usize, a: &Mi, l: &Mi) -> Result<()> {
        let bs = self.b.m.bs as usize;
        let (lw, lh) = (BW[bs] as usize, BH[bs] as usize);
        let refs = self.read_refs(a, l);
        self.b.m.refs = refs;
        let comp = refs[1] > 0;
        let m = self.b.m;
        self.find_stack(r, c, &m);
        let still = self.feature(6).is_some() || self.feature(7).is_some();
        let (cdf, sy, st) = (&mut self.cdf.m, &mut self.sy, &self.stack);
        let mode = if m.skip_mode {
            18
        } else if still {
            GLOBALMV
        } else if comp {
            const MAP: [[u8; 5]; 3] = [[0, 1, 1, 1, 1], [1, 2, 3, 4, 4], [4, 4, 5, 6, 7]];
            18 + sy.sym(&mut cdf.comp_mode[MAP[st.ref_ctx >> 1][st.new_ctx.min(4)] as usize]) as u8
        } else if !sy.flag(&mut cdf.new_mv[st.new_ctx]) {
            NEWMV
        } else if !sy.flag(&mut cdf.zero_mv[st.zero_ctx]) {
            GLOBALMV
        } else {
            NEARESTMV + sy.sym(&mut cdf.ref_mv[st.ref_ctx]) as u8
        };
        self.b.m.mode = mode;
        let mut pick = 0;
        let first = match mode {
            NEWMV | NEW2 => Some(0),
            NEARMV | 19 | 22 | 23 => {
                pick = 1;
                Some(1)
            }
            _ => None,
        };
        if let Some(f) = first {
            for i in f..f + 2 {
                if st.n > i + 1 {
                    if !sy.flag(&mut cdf.drl[st.drl[i]]) {
                        pick = i;
                        break;
                    }
                    pick = i + 1;
                }
            }
        }
        // per lista: 0 vicinissimo, 1 vicino, 2 globale, 3 nuovo
        let kinds = match mode {
            NEARESTMV => [0, 0],
            NEARMV => [1, 0],
            GLOBALMV => [2, 0],
            NEWMV => [3, 0],
            18 => [0, 0],
            19 => [1, 1],
            20 => [0, 3],
            21 => [3, 0],
            22 => [1, 3],
            23 => [3, 1],
            24 => [2, 2],
            _ => [3, 3],
        };
        for i in 0..1 + comp as usize {
            let p = match kinds[i] {
                2 => self.stack.global[i],
                0 => self.stack.mv[0][i],
                3 if self.stack.n <= 1 => self.stack.mv[0][i],
                _ => self.stack.mv[pick][i],
            };
            self.b.m.mv[i] = if kinds[i] == 3 { self.read_mv(0, p)? } else { p };
        }
        // Predizione mista.
        if !m.skip_mode && self.s.interintra && !comp && (3..=9).contains(&bs) {
            let cdf = &mut self.cdf.m;
            let g = lw.min(lh).min(3) - 1;
            if self.sy.flag(&mut cdf.ii[g]) {
                self.b.ii = Some(self.sy.sym(&mut cdf.ii_mode[g]) as u8);
                self.b.m.refs[1] = 0;
                self.b.comp = 3;
                if self.sy.flag(&mut cdf.ii_wedge[bs]) {
                    self.b.comp = 0;
                    self.b.wedge = (0, self.sy.sym(&mut cdf.wedge[bs]));
                }
            }
        }
        // Moto sovrapposto o deformato.
        let gm = self.h.gm_type[refs[0] as usize];
        let fixed = !self.h.int_mv && (mode == GLOBALMV || mode == GLOBAL2) && gm > 1;
        if !m.skip_mode && self.h.motion_switch && lw.min(lh) > 0 && !fixed && !comp && self.b.ii.is_none() && self.overlappable(r, c, bs) {
            let mv = self.b.m.mv[0];
            self.find_samples(r, c, bs, refs[0], mv);
            let scaled = self.refs[refs[0] as usize].as_ref().is_some_and(|r| r.scaled());
            let cdf = &mut self.cdf.m;
            self.b.motion = if self.h.int_mv || self.stack.samples == 0 || !self.h.warped || scaled { self.sy.sym(&mut cdf.obmc[bs]) } else { self.sy.sym(&mut cdf.motion[bs]) } as u8;
        }
        if comp && !m.skip_mode {
            self.compound_info(a, l, refs, bs);
        }
        // Filtri d'interpolazione.
        if self.h.filter < 4 {
            self.b.m.filt = [self.h.filter; 2];
            return Ok(());
        }
        let large = lw.min(lh) > 0;
        let gt = |i: usize| self.h.gm_type[refs[i].max(0) as usize] == 1;
        let needed = !(m.skip_mode || self.b.motion == 2)
            && match mode {
                GLOBALMV if large => gt(0),
                GLOBAL2 if large => gt(0) || gt(1),
                _ => true,
            };
        if needed {
            let r1 = self.b.m.refs[1];
            for d in 0..1 + self.s.dual_filter as usize {
                let f = |ok: bool, m: &Mi| if ok && (m.refs[0] == refs[0] || m.refs[1] == refs[0]) { m.filt[d] as usize } else { 3 };
                let (x, y) = (f(self.b.left, l), f(self.b.up, a));
                let k = if x == y || y == 3 {
                    x
                } else if x == 3 {
                    y
                } else {
                    3
                };
                self.b.m.filt[d] = self.sy.sym(&mut self.cdf.m.interp[(d * 2 + (r1 > 0) as usize) * 4 + k]) as u8;
            }
            if !self.s.dual_filter {
                self.b.m.filt[1] = self.b.m.filt[0];
            }
        }
        Ok(())
    }

    fn compound_info(&mut self, a: &Mi, l: &Mi, refs: [i8; 2], bs: usize) {
        let (cdf, sy) = (&mut self.cdf.m, &mut self.sy);
        let near = [(self.b.up, a), (self.b.left, l)];
        let sum = |own: fn(&Mi) -> u8, alt: usize| {
            let one = |&(ok, m): &(bool, &Mi)| {
                if !ok {
                    0
                } else if m.refs[1] > 0 {
                    own(m) as usize
                } else if m.refs[0] == 7 {
                    alt
                } else {
                    0
                }
            };
            near.iter().map(one).sum::<usize>()
        };
        if self.s.masked {
            self.b.m.grp = sy.sym(&mut cdf.comp_group[sum(|m| m.grp, 3).min(5)]) as u8;
        }
        if self.b.m.grp == 0 {
            if self.s.jnt {
                let d = |i: usize| self.s.dist(self.h.hints[refs[i] as usize], self.h.hint).abs();
                let ctx = if d(0) == d(1) { 3 } else { 0 } + sum(|m| m.idx, 1);
                self.b.m.idx = sy.sym(&mut cdf.comp_idx[ctx]) as u8;
                self.b.comp = if self.b.m.idx != 0 { 2 } else { 4 };
            }
        } else {
            self.b.comp = if inter::has_wedge(bs) { sy.sym(&mut cdf.comp_type[bs]) as u8 } else { 1 };
        }
        match self.b.comp {
            0 => {
                let i = sy.sym(&mut cdf.wedge[bs]);
                self.b.wedge = (sy.bit() as usize, i);
            }
            1 => self.b.mask_inv = sy.bit() != 0,
            _ => {}
        }
    }

    fn read_mv(&mut self, ctx: usize, p: Mv) -> Result<Mv> {
        let j = self.sy.sym(&mut self.cdf.m.mv_joint[ctx]);
        let mut v = p.map(|x| x as i32);
        if j >= 2 {
            v[0] += self.mv_part(ctx, 0);
        }
        if j & 1 != 0 {
            v[1] += self.mv_part(ctx, 1);
        }
        if v.iter().any(|x| x.abs() >= 1 << 14) {
            return Err(Error::Corrupt);
        }
        Ok(v.map(|x| x as i16))
    }

    fn mv_part(&mut self, ctx: usize, k: usize) -> i32 {
        let (m, sy) = (&mut self.cdf.m, &mut self.sy);
        let sign = sy.flag(&mut m.mv_sign[ctx][k]);
        let class = sy.sym(&mut m.mv_class[ctx][k]);
        let mut d = 0;
        let base = if class == 0 {
            d = sy.sym(&mut m.mv_class0[ctx][k]);
            0
        } else {
            for i in 0..class {
                d |= sy.sym(&mut m.mv_bit[ctx][k][i]) << i;
            }
            2 << (class + 2)
        };
        let fr = if self.h.int_mv {
            3
        } else if class == 0 {
            sy.sym(&mut m.mv_fr0[ctx][k][d])
        } else {
            sy.sym(&mut m.mv_fr[ctx][k])
        };
        let hp = if !self.h.hp {
            1
        } else if class == 0 {
            sy.sym(&mut m.mv_hp0[ctx][k])
        } else {
            sy.sym(&mut m.mv_hp[ctx][k])
        };
        let mag = (base + (d << 3 | fr << 1 | hp) + 1) as i32;
        if sign {
            -mag
        } else {
            mag
        }
    }

    /// Predice tutti i piani di un blocco fra fotogrammi.
    fn predict_blocks(&mut self, r: usize, c: usize, bs: usize) -> Result<()> {
        let (bw, bh) = dims(bs);
        let b = self.b;
        let local = if b.motion == 2 { self.local_warp(r, c, bs, b.m.mv[0]) } else { None };
        for p in 0..if b.has_uv { 3 } else { 1 } {
            let (sx, sy) = self.ss(p);
            let (w, h) = ((bw >> sx).max(4), (bh >> sy).max(4));
            let (x, y) = ((c >> sx) * 4, (r >> sy) * 4);
            if let Some(m) = b.ii {
                let mode = [0, 1, 2, SMOOTH][m as usize];
                self.intra(p, x, y, (r, c), w, h, if p == 0 { (b.left, b.up) } else { (b.left_uv, b.up_uv) }, mode, 0, None);
            }
            let split = (bw >> sx) < 4 || (bh >> sy) < 4;
            if split {
                let (r0, c0) = (r >> sy << sy, c >> sx << sx);
                let mut all = true;
                for i in 0..(h / 4) << sy {
                    for j in 0..(w / 4) << sx {
                        let y = (r0 + i).min(self.h.mi_rows - 1);
                        let x = (c0 + j).min(self.h.mi_cols - 1);
                        all &= self.mi[y * self.mst + x].refs[0] != 0;
                    }
                }
                if all {
                    let (pw, ph) = (bw >> sx, bh >> sy);
                    for (i, dy) in (0..h).step_by(ph).enumerate() {
                        for (j, dx) in (0..w).step_by(pw).enumerate() {
                            let m = self.mi[(r0 + i) * self.mst + c0 + j];
                            self.predict(p, x + dx, y + dy, pw, ph, &m, &None)?;
                        }
                    }
                    continue;
                }
            }
            self.predict(p, x, y, w, h, &b.m, &local)?;
            if b.motion == 1 {
                self.overlap(p, r, c, w, h)?;
            }
        }
        Ok(())
    }

    /// Porta in `pred[slot]` la predizione da un riferimento.
    #[allow(clippy::too_many_arguments)]
    fn fetch(&mut self, slot: usize, p: usize, x: usize, y: usize, w: usize, h: usize, m: &Mi, list: usize, rnd: Rnd, ibc: bool) -> Result<()> {
        let (sx, sy) = self.ss(p);
        let mv = m.mv[list];
        let (src, xs, ys);
        if ibc {
            let end = |n: usize, s: usize| ((n * 4 + s) >> s) as i32 - 1;
            src = Src { p: &self.pic.p[p], st: self.pic.st[p], lx: end(self.h.mi_cols, sx), ly: end(self.h.mi_rows, sy) };
            (xs, ys) = (1 << 14, 1 << 14);
        } else {
            let r = self.refs[m.refs[list] as usize].as_ref().ok_or(Error::Corrupt)?;
            let (rw, rh) = r.pic.dims(p);
            src = Src { p: &r.pic.p[p], st: r.pic.st[p], lx: rw as i32 - 1, ly: rh as i32 - 1 };
            (xs, ys) = (r.xs, r.ys);
        }
        let start = |v: usize, mv: i16, ss: usize, k: i64| {
            let o = (v as i64 * 16 + ((2 * mv as i64) >> ss) + 8) * k - (8 << 14);
            let o = if o < 0 { -((128 - o) >> 8) } else { (o + 128) >> 8 };
            o as i32 + 32
        };
        let pos = Pos { x: start(x, mv[1], sx, xs), y: start(y, mv[0], sy, ys), xs: ((xs + 8) >> 4) as i32, ys: ((ys + 8) >> 4) as i32 };
        inter::block(&mut self.k.sc, src, pos, w, h, m.filt, rnd, self.s.bd, &mut self.k.pred[slot][..]);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn predict(&mut self, p: usize, x: usize, y: usize, w: usize, h: usize, m: &Mi, local: &Option<(super::obu::Gm, [i32; 4])>) -> Result<()> {
        let (sx, sy) = self.ss(p);
        let b = self.b;
        let bd = self.s.bd;
        let comp = m.refs[1] > 0;
        let rnd = Rnd::new(bd, comp);
        let global = b.m.mode == GLOBALMV || b.m.mode == GLOBAL2;
        for list in 0..1 + comp as usize {
            let rf = m.refs[list] as usize;
            let mut warp = None;
            if w >= 8 && h >= 8 && !self.h.int_mv {
                if let Some(l) = local {
                    warp = Some(*l);
                } else if global && self.h.gm_type[rf] > 1 && self.refs[rf].as_ref().is_some_and(|r| !r.scaled()) {
                    warp = self.shear[rf].map(|s| (self.h.gm[rf], s));
                }
            }
            if let Some((g, s)) = warp {
                let r = self.refs[rf].as_ref().ok_or(Error::Corrupt)?;
                let (rw, rh) = r.pic.dims(p);
                let src = Src { p: &r.pic.p[p], st: r.pic.st[p], lx: rw as i32 - 1, ly: rh as i32 - 1 };
                for i in (0..h).step_by(8) {
                    for j in (0..w).step_by(8) {
                        inter::warp(src, &g, &s, x + j + 4, y + i + 4, (sx, sy), rnd, &mut self.k.pred[list][i * PST + j..]);
                    }
                }
            } else {
                self.fetch(list, p, x, y, w, h, m, list, rnd, b.ibc)?;
            }
        }
        let k = &mut *self.k;
        let st = self.pic.st[p];
        let dst = &mut self.pic.p[p][y * st + x..];
        let bs = b.m.bs as usize;
        if let Some(mode) = b.ii {
            let ss = if b.comp == 0 {
                if p == 0 {
                    k.wedge.get(bs, b.wedge.0, b.wedge.1, &mut k.mask[..]);
                }
                (sx, sy)
            } else {
                inter::intra_mask(mode, w, h, &mut k.mask[..]);
                (0, 0)
            };
            inter::blend_intra(&k.mask[..], ss, &k.pred[0], dst, st, w, h, bd);
            return Ok(());
        }
        let [p0, p1] = &*k.pred;
        let how = match b.comp {
            _ if !comp => Blend::One,
            2 => Blend::Avg,
            4 => {
                let d = |i: usize| self.s.dist(self.h.hints[m.refs[i] as usize], self.h.hint).abs().min(31);
                let (d0, d1) = (d(1), d(0));
                let o = (d0 <= d1) as usize;
                const W: [[i32; 2]; 3] = [[2, 3], [2, 5], [2, 7]];
                const L: [[i32; 2]; 4] = [[9, 7], [11, 5], [12, 4], [13, 3]];
                let i = if d0 == 0 || d1 == 0 {
                    3
                } else {
                    let far = |w: &[i32; 2]| {
                        let (x, y) = (d0 * w[o], d1 * w[1 - o]);
                        if o == 1 {
                            x > y
                        } else {
                            x < y
                        }
                    };
                    W.iter().position(far).unwrap_or(3)
                };
                Blend::Dist(L[i][o], L[i][1 - o])
            }
            t => {
                if p == 0 {
                    if t == 0 {
                        k.wedge.get(bs, b.wedge.0, b.wedge.1, &mut k.mask[..]);
                    } else {
                        inter::diff_mask(p0, p1, w, h, b.mask_inv, rnd.post, bd, &mut k.mask[..]);
                    }
                }
                Blend::Mask(&k.mask[..], (sx, sy))
            }
        };
        inter::blend(how, p0, p1, dst, st, w, h, rnd.post, bd);
        Ok(())
    }

    /// Sfuma con le predizioni fatte coi vettori dei vicini.
    fn overlap(&mut self, p: usize, r: usize, c: usize, w: usize, h: usize) -> Result<()> {
        let (sx, sy) = self.ss(p);
        let bs = self.b.m.bs as usize;
        let rnd = Rnd::new(self.s.bd, false);
        for left in [false, true] {
            if if left { !self.b.left } else { !self.b.up || w * h <= 32 } {
                continue;
            }
            let (from, len, end, lim) = if left { (r, 1usize << BH[bs], self.h.mi_rows, BH[bs]) } else { (c, 1usize << BW[bs], self.h.mi_cols, BW[bs]) };
            let (mut n, mut i) = (0, from);
            while n < lim.min(4) && i < end.min(from + len) {
                let m = self.mi[if left { (i | 1).min(self.h.mi_rows - 1) * self.mst + c - 1 } else { (r - 1) * self.mst + (i | 1).min(self.h.mi_cols - 1) }];
                let step = (1usize << if left { BH[m.bs as usize] } else { BW[m.bs as usize] }).clamp(2, 16);
                if m.refs[0] > 0 {
                    n += 1;
                    let (x, y, pw, ph) = if left { (c * 4 >> sx, i * 4 >> sy, (w >> 1).min(32 >> sx), h.min(step * 4 >> sy)) } else { (i * 4 >> sx, r * 4 >> sy, w.min(step * 4 >> sx), (h >> 1).min(32 >> sy)) };
                    self.fetch(1, p, x, y, pw, ph, &m, 0, rnd, false)?;
                    let st = self.pic.st[p];
                    inter::overlap(&self.k.pred[1], &mut self.pic.p[p][y * st + x..], st, pw, ph, left, self.s.bd);
                }
                i += step;
            }
        }
        Ok(())
    }

    /// Predizione interna di un riquadro; `rc`: quadretto (in luma) dell'angolo.
    #[allow(clippy::too_many_arguments)]
    fn intra(&mut self, p: usize, x: usize, y: usize, rc: (usize, usize), w: usize, h: usize, (left, above): (bool, bool), mode: u8, angle: i32, fi: Option<usize>) {
        let (sx, sy) = self.ss(p);
        let n = if self.s.sb128 { 31 } else { 15 };
        let (r, c) = ((rc.0 & n) >> sy, (rc.1 & n) >> sx);
        let d = &self.done[p];
        let right = d[r] >> (c + w / 4 + 1) & 1 != 0;
        let below = d[r + h / 4 + 1] >> c & 1 != 0;
        let at = At { x, y, w, h, left, above, right, below, max_x: (self.h.mi_cols * 4 >> sx) - 1, max_y: (self.h.mi_rows * 4 >> sy) - 1 };
        let mode = match mode {
            _ if fi.is_some() => intra::Mode::Filter(fi.unwrap_or(0)),
            0 | CFL => intra::Mode::Dc,
            1..=8 => intra::Mode::Dir(ANGLE[mode as usize] + 3 * angle, self.s.intra_edge.then(|| self.near_smooth(p))),
            9..=11 => intra::Mode::Smooth(mode - SMOOTH),
            _ => intra::Mode::Paeth,
        };
        self.k.edge.predict(&mut self.pic.p[p], self.pic.st[p], &at, &mode, self.s.bd);
    }

    /// Un vicino usa una predizione morbida.
    fn near_smooth(&self, p: usize) -> bool {
        let (r, c) = self.at;
        let b = &self.b;
        let smooth = |r: usize, c: usize| {
            let m = &self.mi[r * self.mst + c];
            let v = if p == 0 {
                m.mode
            } else if m.refs[0] > 0 {
                return false;
            } else {
                m.uv
            };
            (SMOOTH..=SMOOTH + 2).contains(&v)
        };
        let (sx, sy) = self.ss(p);
        let (up, left) = if p == 0 { (b.up, b.left) } else { (b.up_uv, b.left_uv) };
        (up && smooth(r - 1 - (sy & r), c + (sx & !c & 1))) || (left && smooth(r + (sy & !r & 1), c - 1 - (sx & c)))
    }

    fn residual(&mut self, r: usize, c: usize, bs: usize) -> Result<()> {
        let (bw, bh) = dims(bs);
        let (inter, lossless) = (self.b.m.inter, self.b.lossless);
        for cy in (0..bh).step_by(64) {
            for cx in (0..bw).step_by(64) {
                let (cw, ch) = ((bw - cx).min(64), (bh - cy).min(64));
                for p in 0..if self.b.has_uv { 3 } else { 1 } {
                    let (sx, sy) = self.ss(p);
                    let (w, h) = ((cw >> sx).max(4), (ch >> sy).max(4));
                    let (x0, y0) = ((c >> sx) * 4, (r >> sy) * 4);
                    let (x, y) = (x0 + (cx >> sx), y0 + (cy >> sy));
                    if p == 0 && inter && !lossless {
                        self.tree(x, y, w, h)?;
                        continue;
                    }
                    let tx = if lossless {
                        0
                    } else if p == 0 {
                        self.b.tx
                    } else {
                        let l = |v: usize| (v.trailing_zeros() as usize - 2).min(3);
                        // il blocco di croma intero, non il pezzo da 64
                        TXF[l((bw >> sx).max(4))][l((bh >> sy).max(4))] as usize
                    };
                    let (tw, th) = (1usize << W2[tx], 1usize << H2[tx]);
                    for ty in (0..h).step_by(th) {
                        for tx0 in (0..w).step_by(tw) {
                            self.txb(p, x + tx0, y + ty, tx, (x + tx0 > x0, y + ty > y0))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn tree(&mut self, x: usize, y: usize, w: usize, h: usize) -> Result<()> {
        if x >= self.h.mi_cols * 4 || y >= self.h.mi_rows * 4 {
            return Ok(());
        }
        let tx = if self.b.tree { self.itx[((y >> 2) & 31) * 32 + ((x >> 2) & 31)] as usize } else { self.b.tx };
        if w <= 1 << W2[tx] && h <= 1 << H2[tx] {
            let t = TXF[w.trailing_zeros() as usize - 2][h.trailing_zeros() as usize - 2] as usize;
            return self.txb(0, x, y, t, (false, false));
        }
        let (dw, dh) = (if w >= h { w / 2 } else { w }, if h >= w { h / 2 } else { h });
        for v in (0..h).step_by(dh) {
            for u in (0..w).step_by(dw) {
                self.tree(x + u, y + v, dw, dh)?;
            }
        }
        Ok(())
    }

    /// Un blocco di trasformata: predizione interna, coefficienti, somma.
    fn txb(&mut self, p: usize, x: usize, y: usize, tx: usize, inner: (bool, bool)) -> Result<()> {
        let (sx, sy) = self.ss(p);
        if x >= self.h.mi_cols * 4 >> sx || y >= self.h.mi_rows * 4 >> sy {
            return Ok(());
        }
        let (w, h) = (1usize << W2[tx], 1usize << H2[tx]);
        let (r, c) = ((y << sy) >> 2, (x << sx) >> 2);
        let st = self.pic.st[p];
        let b = self.b;
        if !b.m.inter {
            if b.m.pal[(p > 0) as usize] > 0 {
                let (r0, c0) = self.at;
                let map = &self.k.map[(p > 0) as usize];
                let (mx, my) = (x - (c0 >> sx) * 4, y - (r0 >> sy) * 4);
                for i in 0..h {
                    let row = &map[(my + i) * 64 + mx..][..w];
                    for (o, &k) in self.pic.p[p][(y + i) * st + x..][..w].iter_mut().zip(row) {
                        *o = b.pal[p][k as usize & 7];
                    }
                }
            } else {
                let (mode, near, angle) = if p == 0 { (b.m.mode, (b.left, b.up), b.angle[0]) } else { (b.m.uv, (b.left_uv, b.up_uv), b.angle[1]) };
                self.intra(p, x, y, (r, c), w, h, (near.0 || inner.0, near.1 || inner.1), mode, angle, if p == 0 { b.fi } else { None });
                if p > 0 && mode == CFL {
                    let (l, q) = self.pic.p.split_at_mut(1);
                    intra::cfl(&l[0], self.pic.st[0], b.luma_end, (sx, sy), &mut q[p - 1], st, x, y, w, h, b.alpha[p - 1], self.s.bd);
                }
            }
            if p == 0 {
                self.b.luma_end = (x + w, y + h);
            }
        }
        if !b.m.skip {
            self.coeffs(p, x, y, tx)?;
        }
        let (w4, h4) = (w / 4, h / 4);
        if p < 2 {
            let at = (y >> 2) * self.mst + (x >> 2);
            for row in self.txs[p][at..].chunks_mut(self.mst).take(h4) {
                row[..w4].fill(tx as u8);
            }
        }
        let n = if self.s.sb128 { 31 } else { 15 };
        let m = ((1u64 << w4) - 1) << (((c & n) >> sx) + 1);
        for d in &mut self.done[p][((r & n) >> sy) + 1..][..h4] {
            *d |= m;
        }
        Ok(())
    }

    /// Legge il tipo di trasformata della luma.
    fn tx_type(&mut self, tx: usize) -> u8 {
        let (sq, up) = (TX_SQR[tx] as usize, TX_SQR_UP[tx]);
        let b = &self.b;
        if up > 3 || (up == 3 && !b.m.inter) || seg_q(self.h, b.m.seg as usize, self.h.q_idx) == 0 {
            return 0;
        }
        let m = &mut self.cdf.m;
        if b.m.inter {
            return if self.h.reduced_tx || up == 3 {
                9 * (1 - self.sy.sym(&mut m.inter_tx3[sq]) as u8)
            } else if sq == 2 {
                INTER2[self.sy.sym(&mut m.inter_tx2)]
            } else {
                INTER1[self.sy.sym(&mut m.inter_tx1[sq])]
            };
        }
        let dir = b.fi.map_or(b.m.mode as usize, |f| [0, 1, 2, 6, 0][f]);
        if self.h.reduced_tx || sq == 2 {
            INTRA2[self.sy.sym(&mut m.intra_tx2[sq][dir])]
        } else {
            INTRA1[self.sy.sym(&mut m.intra_tx1[sq][dir])]
        }
    }

    /// Tipo di trasformata della croma, ricavato dalla luma o dal modo.
    fn uv_type(&self, tx: usize, x4: usize, y4: usize) -> u8 {
        let (sq, up) = (TX_SQR[tx], TX_SQR_UP[tx]);
        if self.b.lossless || up > 3 {
            return 0;
        }
        if self.b.m.inter {
            let (r, c) = (self.at.0.max(y4 << self.s.ssy), self.at.1.max(x4 << self.s.ssx));
            let t = self.txt[(r & 31) * 32 + (c & 31)];
            let ok = if self.h.reduced_tx || up == 3 { t == 0 || t == 9 } else { sq < 2 || t < 12 };
            return if ok { t } else { 0 };
        }
        let t = MODE_TX[self.b.m.uv as usize];
        if up == 3 {
            0
        } else {
            t
        }
    }

    fn coeffs(&mut self, p: usize, x: usize, y: usize, tx: usize) -> Result<()> {
        let (x4, y4) = (x >> 2, y >> 2);
        let (sx, sy) = self.ss(p);
        let (w4, h4) = (1usize << W2[tx] >> 2, 1usize << H2[tx] >> 2);
        let sc = (TX_SQR[tx] + TX_SQR_UP[tx] + 1) as usize >> 1;
        let pt = (p > 0) as usize;
        let ly = y4 & (31 >> sy);
        // Contesti: livello nei sei bit bassi, segno della continua nei due alti.
        let (mut al, mut ll, mut dc) = (0u8, 0u8, 0i32);
        let (above, side) = (&self.above.lvl[p][x4..x4 + w4], &self.side.lvl[p][ly..ly + h4]);
        let sign = |v: u8| [0, -1, 1, 0][(v >> 6) as usize];
        let zctx = if p == 0 {
            for &v in above {
                al = al.max(v & 63);
                dc += sign(v);
            }
            for &v in side {
                ll = ll.max(v & 63);
                dc += sign(v);
            }
            let bs = self.b.m.bs as usize;
            let (lo, hi) = (al.min(ll), al.max(ll));
            if 1 << BW[bs] == w4 && 1 << BH[bs] == h4 {
                0
            } else if hi == 0 {
                1
            } else if lo == 0 {
                2 + (hi > 3) as usize
            } else if hi <= 3 {
                4
            } else {
                5 + (lo > 3) as usize
            }
        } else {
            for &v in above {
                al |= v;
                dc += sign(v);
            }
            for &v in side {
                ll |= v;
                dc += sign(v);
            }
            let (bw, bh) = dims(self.b.m.bs as usize);
            let more = (bw >> sx).max(4) * (bh >> sy).max(4) > w4 * h4 * 16;
            7 + (al != 0) as usize + (ll != 0) as usize + 3 * more as usize
        };
        if self.sy.flag(&mut self.cdf.c.zero[sc][zctx]) {
            if p == 0 && self.b.m.inter {
                for r in 0..h4 {
                    self.txt[((y4 + r) & 31) * 32 + (x4 & 31)..][..w4].fill(0);
                }
            }
            self.above.lvl[p][x4..x4 + w4].fill(0);
            self.side.lvl[p][ly..ly + h4].fill(0);
            return Ok(());
        }
        let ty = if p == 0 {
            let t = self.tx_type(tx);
            if self.b.m.inter {
                for r in 0..h4 {
                    self.txt[((y4 + r) & 31) * 32 + (x4 & 31)..][..w4].fill(t);
                }
            }
            t
        } else {
            self.uv_type(tx, x4, y4)
        } as usize;
        let k = &mut *self.k;
        let (sym, cdf) = (&mut self.sy, &mut self.cdf.c);
        // 0 due dimensioni, 1 orizzontale, 2 verticale
        let class = if ty < 10 { 0 } else { 2 - (ty & 1) };
        let (bwl, bhl) = (W2[tx].min(5) as usize, H2[tx].min(5) as usize);
        let sz = bwl + bhl - 4;
        let ept = sym.symn(&mut cdf.eob[pt][sz][if sz < 5 { (class > 0) as usize } else { 0 }], 5 + sz) + 1;
        let mut eob = if ept < 2 { ept } else { (1 << (ept - 2)) + 1 };
        if ept >= 3 {
            let sh = ept - 3;
            if sym.flag(&mut cdf.eob_extra[sc][pt][ept - 3]) {
                eob += 1 << sh;
            }
            eob += sym.lit(sh as u32) as usize;
        }
        let area = 1usize << (bwl + bhl);
        if eob > area {
            return Err(Error::Corrupt);
        }
        let scan: Option<&[u16]> = match class {
            0 => Some(&k.scan[tx]),
            1 => Some(&k.mcol[tx]),
            _ => None,
        };
        let at = |c: usize| scan.map_or(c, |s| s[c] as usize);
        let tw = 1usize << bwl;
        let lev = &mut k.lev;
        let (base, br) = (&mut cdf.base[sc][pt], &mut cdf.br[sc.min(3)][pt]);
        let off = &CTX_OFF[tx];
        let mut last = (0, 0);
        for c in (0..eob).rev() {
            let pos = at(c);
            let (row, col) = (pos >> bwl, pos & (tw - 1));
            let i = row * LS + col;
            let Some(n) = lev[i..].first_chunk::<{ 4 * LS + 1 }>() else { break };
            let (a, b) = (n[1], n[LS]);
            let (far, br3) = match class {
                0 => (n[LS + 1].min(3) + n[2].min(3) + n[2 * LS].min(3), n[LS + 1]),
                1 => (n[2].min(3) + n[3].min(3) + n[4].min(3), n[2]),
                _ => (n[2 * LS].min(3) + n[3 * LS].min(3) + n[4 * LS].min(3), n[2 * LS]),
            };
            let mut v = if c == eob - 1 {
                let ctx = if c == 0 { 0 } else { 1 + (c > area / 8) as usize + (c > area / 4) as usize };
                last = (row, col);
                sym.sym(&mut cdf.base_eob[sc][pt][ctx]) + 1
            } else {
                let mag = ((a.min(3) + b.min(3) + far + 1) >> 1).min(4) as usize;
                let ctx = match class {
                    0 if pos == 0 => 0,
                    0 => mag + off[row.min(4)][col.min(4)] as usize,
                    1 => mag + 26 + 5 * col.min(2),
                    _ => mag + 26 + 5 * row.min(2),
                };
                sym.sym(&mut base[ctx])
            };
            if v > 2 {
                let mag = ((a + b + br3 + 1) >> 1).min(6) as usize;
                let near = match class {
                    0 => row < 2 && col < 2,
                    1 => col == 0,
                    _ => row == 0,
                };
                let ctx = if pos == 0 {
                    mag
                } else if near {
                    mag + 7
                } else {
                    mag + 14
                };
                for _ in 0..4 {
                    let d = sym.sym(&mut br[ctx]);
                    v += d;
                    if d < 3 {
                        break;
                    }
                }
            }
            if v != 0 {
                lev[i] = v as u8;
                last = (last.0.max(row), last.1.max(col));
            }
        }
        // Segni, code e dequantizzazione.
        let dq = self.dq[p];
        let qm = match self.h.qm {
            Some(q) if q[p] < 15 && ty < 9 && !self.b.lossless => Some(&QM[(q[p] as usize * 2 + pt) * 3344 + QM_OFFSET[tx] as usize..][..area]),
            _ => None,
        };
        let sh = match tx {
            3 | 9 | 10 | 17 | 18 => 1,
            4 | 11 | 12 => 2,
            _ => 0,
        };
        let top = 1i32 << (7 + self.s.bd);
        let (mut cul, mut cat) = (0u32, 0u8);
        for c in 0..eob {
            let pos = at(c);
            let v = lev[(pos >> bwl) * LS + (pos & (tw - 1))] as u32;
            if v == 0 {
                continue;
            }
            let neg = if c == 0 {
                let ctx = if dc < 0 { 1 } else { 2 * (dc > 0) as usize };
                sym.flag(&mut cdf.dc_sign[pt][ctx])
            } else {
                sym.bit() != 0
            };
            let mut v = v;
            if v > 14 {
                let mut n = 0;
                while sym.bit() == 0 {
                    n += 1;
                    if n > 20 {
                        return Err(Error::Corrupt);
                    }
                }
                v = ((1 << n | sym.lit(n)) + 14) & 0xfffff;
            }
            if pos == 0 && v > 0 {
                cat = if neg { 1 } else { 2 };
            }
            cul = (cul + v).min(63);
            let mut q = dq[(pos > 0) as usize];
            if let Some(m) = qm {
                q = (q * m[pos] as u32 + 16) >> 5;
            }
            let d = ((v.wrapping_mul(q) & 0xffffff) >> sh) as i32;
            k.coef[pos] = if neg { -d.min(top) } else { d.min(top - 1) };
        }
        for r in 0..=last.0 {
            lev[r * LS..r * LS + 32].fill(0);
        }
        let v = cul as u8 | cat << 6;
        // oltre il bordo del fotogramma il contesto resta nullo
        let set = |a: &mut [u8], room: usize| {
            let n = a.len().min(room);
            a[..n].fill(v);
            a[n..].fill(0);
        };
        set(&mut self.above.lvl[p][x4..x4 + w4], (self.h.mi_cols >> sx) - x4);
        set(&mut self.side.lvl[p][ly..ly + h4], (self.h.mi_rows >> sy) - y4);
        let st = self.pic.st[p];
        let dst = &mut self.pic.p[p][y * st + x..];
        if self.b.lossless {
            k.tx.wht(&mut k.coef[..], self.s.bd, dst, st);
        } else {
            k.tx.add(&mut k.coef[..], tx, ty, last, self.s.bd, dst, st);
        }
        Ok(())
    }
}

static QM: &[u8] = include_bytes!("../../../data/av1_qm.bin");

/// Contesto e ordine dei colori dai tre vicini della mappa.
fn color_context(map: &[u8; 4096], at: usize, up: bool, left: bool) -> (usize, [u8; 8]) {
    let mut order = [0, 1, 2, 3, 4, 5, 6, 7];
    let mut score = [0u8; 8];
    if left {
        score[map[at - 1] as usize & 7] += 2;
    }
    if left && up {
        score[map[at - 65] as usize & 7] += 1;
    }
    if up {
        score[map[at - 64] as usize & 7] += 2;
    }
    for i in 0..3 {
        let mut best = i;
        for j in i + 1..8 {
            if score[j] > score[best] {
                best = j;
            }
        }
        score[i..=best].rotate_right(1);
        order[i..=best].rotate_right(1);
    }
    let hash = score[0] + 2 * score[1] + 2 * score[2];
    ([0, 0, 0, 0, 0, 4, 3, 2, 1][hash.min(8) as usize], order)
}
