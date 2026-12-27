//! Decodificatore VP8 (RFC 6386), anche per le immagini WebP: stessi bit di libvpx. Un macroblocco alla volta, modi,
//! coefficienti, predizione e residuo; il filtro segue di una riga, perché le predizioni intra vogliono pixel non filtrati.

use crate::bits::Bool;
use crate::edge::{horz, vert, Lim, MACRO};
use crate::mc::{self, Dst, Taps, Work};
use crate::simd::V;
use crate::vp8tab::*;
use crate::{Error::*, Frame, Planes, Pool, R};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

/// Riga e colonna, in quarti di pixel.
type Mv = [i16; 2];

// Modi 16×16: media, verticale, orizzontale, piano, a blocchi; poi quelli inter. Modi 4×4: DC, TM, VE, HE, LD, RD, VR, VL,
// HD, HU.
const DC: u8 = 0;
const VERT: u8 = 1;
const HORZ: u8 = 2;
const BLOCKS: u8 = 4;
const ZERO: u8 = 5;
const NEAREST: u8 = 6;
const NEAR: u8 = 7;
const NEW: u8 = 8;
const SPLIT: u8 = 9;

const KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, 0, -1, -2, -3];
const YMODE_TREE: [i8; 8] = [0, 2, 4, 6, -1, -2, -3, -4];
const UV_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
const BMODE_TREE: [i8; 18] = [0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -5, -6, -4, 14, -7, 16, -8, -9];
const SPLIT_TREE: [i8; 6] = [-3, 2, -2, 4, 0, -1];
const SMALL_MV_TREE: [i8; 14] = [2, 8, 4, 6, 0, -1, -2, -3, 10, 12, -4, -5, -6, -7];
const BMODE_PROBS: [u8; 9] = [120, 90, 79, 133, 87, 85, 80, 111, 151];
const BANDS: [u8; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CATS: [&[u8]; 4] = [&[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]];

/// Zig-zag di un blocco 4×4 dentro un quadrato 8×8, e nel blocco Y2, che sta da solo.
const ZZ: [[u8; 16]; 2] = [[0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 25, 18, 11, 19, 26, 27], [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15]];

/// Primo coefficiente del blocco 4×4 `k`: i 16 di luma stanno in quattro quadrati 8×8, quelli di croma nei due dopo.
fn place(k: usize) -> usize {
    let (q, x, y) = if k < 16 { ((k >> 3) * 2 + (k >> 1 & 1), k & 1, k >> 2 & 1) } else { (k >> 2, k & 1, k >> 1 & 1) };
    q * 64 + y * 32 + x * 4
}

type Coef = [[[[u8; 11]; 3]; 8]; 4];

/// Probabilità che restano da un fotogramma all'altro.
#[derive(Clone)]
struct Probs {
    coef: Coef,
    ym: [u8; 4],
    uv: [u8; 3],
    mv: [[u8; 19]; 2],
}

/// Quello che un macroblocco dice ai vicini di sotto e di destra.
#[derive(Clone, Copy, Default)]
struct Near {
    /// Riferimento: 0 intra, 1 ultimo, 2 dorato, 3 alternativo.
    rf: u8,
    split: bool,
    mv: Mv,
    /// Vettori e modi dei quattro blocchi sul bordo.
    mvs: [Mv; 4],
    modes: [u8; 4],
}

#[derive(Default)]
struct Mb {
    mode: u8,
    uv: u8,
    rf: u8,
    mvs: [Mv; 16],
    modes: [u8; 16],
}

/// Memoria di lavoro di un macroblocco.
struct Room {
    /// Coefficienti già moltiplicati: sei quadrati 8×8 (quattro di luma, U, V) e il blocco Y2.
    co: [i16; 400],
    /// Contesti dei coefficienti: 4 colonne di luma, 2 di U, 2 di V, Y2.
    left: [u8; 9],
    wk: Work,
}

/// Decodificatore di un flusso VP8: un fotogramma per chiamata, in ordine.
pub struct Decoder {
    max: usize,
    w: usize,
    h: usize,
    pub(crate) pool: Pool,
    /// Ultimo, dorato, alternativo.
    refs: Option<[Arc<Frame>; 3]>,
    pr: Box<Probs>,
    room: Box<Room>,
    seg_on: bool,
    seg_abs: bool,
    seg_q: [i32; 4],
    seg_lf: [i32; 4],
    segmap: Vec<u8>,
    lf_ref: [i32; 4],
    lf_mode: [i32; 4],
    bias: [bool; 4],
}

impl Decoder {
    /// Rifiuta i fotogrammi con più di `max` pixel.
    pub fn new(max: usize) -> Self {
        let pr = Box::new(Probs { coef: DEFAULT_COEFF_PROBS, ym: [112, 86, 140, 37], uv: [162, 101, 204], mv: MV_PROBS });
        let room = Box::new(Room { co: [0; 400], left: [0; 9], wk: Work::default() });
        let (z, segmap) = ([0; 4], Vec::new());
        Decoder { max, w: 0, h: 0, pool: Pool::default(), refs: None, pr, room, seg_on: false, seg_abs: false, seg_q: z, seg_lf: z, segmap, lf_ref: z, lf_mode: z, bias: [false; 4] }
    }

    /// Decodifica un fotogramma; `None` se è nascosto (serve solo ai prossimi).
    pub fn decode(&mut self, d: &[u8]) -> R<Option<Arc<Frame>>> {
        let le = |i: usize, n: usize| d.get(i..i + n).map(|s| s.iter().rev().fold(0, |v, &b| v << 8 | b as usize)).ok_or(Truncated);
        let tag = le(0, 3)?;
        let (key, ver, show, p0) = (tag & 1 == 0, tag >> 1 & 7, tag >> 4 & 1 == 1, tag >> 5);
        if ver > 3 {
            return Err(Unsupported);
        }
        let mut hd = 3;
        if key {
            if d.get(3..6) != Some(&[0x9d, 0x01, 0x2a][..]) {
                return Err(Corrupt);
            }
            let (w, h) = (le(6, 2)? & 0x3fff, le(8, 2)? & 0x3fff);
            if w == 0 || h == 0 {
                return Err(Corrupt);
            }
            if w * h > self.max {
                return Err(TooLarge);
            }
            // Un fotogramma chiave azzera tutto lo stato.
            let pool = core::mem::take(&mut self.pool);
            *self = Decoder { w, h, pool, segmap: vec![0; w.div_ceil(16) * h.div_ceil(16)], ..Decoder::new(self.max) };
            hd = 10;
        } else if self.refs.is_none() {
            return Err(Corrupt);
        }
        let mut b = Bool::new(d.get(hd..hd + p0).ok_or(Truncated)?);
        if key {
            b.lit(2); // spazio colore e saturazione: si satura sempre
        }
        self.seg_on = b.bit();
        let (mut seg_map, mut tree) = (false, [255u8; 3]);
        if self.seg_on {
            seg_map = b.bit();
            if b.bit() {
                self.seg_abs = b.bit();
                self.seg_q = [0; 4].map(|_| b.opt(7));
                self.seg_lf = [0; 4].map(|_| b.opt(6));
            }
            if seg_map {
                tree = tree.map(|_| if b.bit() { b.lit(8) as u8 } else { 255 });
            }
        }
        let (simple, level, sharp) = (b.bit(), b.lit(6) as i32, b.lit(3) as i16);
        let delta = b.bit();
        if delta && b.bit() {
            for v in self.lf_ref.iter_mut().chain(&mut self.lf_mode) {
                if b.bit() {
                    let x = b.lit(6) as i32;
                    *v = if b.bit() { -x } else { x };
                }
            }
        }
        let nparts = 1usize << b.lit(2);
        let q = b.lit(7) as i32;
        let dd = [0; 5].map(|_| b.opt(4));
        // Passi DC e AC di luma, Y2 e croma per ogni segmento.
        let dq: [[[i32; 2]; 3]; 4] = core::array::from_fn(|k| {
            let q = match (self.seg_on, self.seg_abs) {
                (false, _) => q,
                (true, true) => self.seg_q[k],
                (true, false) => q + self.seg_q[k],
            };
            let i = |x: i32| (q.clamp(0, 127) + x).clamp(0, 127) as usize;
            [
                [DC_QUANT[i(dd[0])] as i32, AC_QUANT[i(0)] as i32],
                [DC_QUANT[i(dd[1])] as i32 * 2, (AC_QUANT[i(dd[2])] as i32 * 155 / 100).max(8)],
                [(DC_QUANT[i(dd[3])] as i32).min(132), AC_QUANT[i(dd[4])] as i32],
            ]
        });
        // Riferimenti: dorato e alternativo nuovi, o copiati (1 dall'ultimo, 2 l'uno dall'altro).
        let (mut new, mut copy) = ([true; 3], [0; 3]);
        if !key {
            (new[1], new[2]) = (b.bit(), b.bit());
            copy[1] = if new[1] { 0 } else { b.lit(2) };
            copy[2] = if new[2] { 0 } else { b.lit(2) };
            self.bias[2] = b.bit();
            self.bias[3] = b.bit();
        }
        let saved = if b.bit() { None } else { Some(self.pr.clone()) };
        if !key {
            new[0] = b.bit();
        }
        for (p, &u) in self.pr.coef.iter_mut().flatten().flatten().flatten().zip(COEFF_UPDATE_PROBS.iter().flatten().flatten().flatten()) {
            if b.read(u) {
                *p = b.lit(8) as u8;
            }
        }
        let skip_prob = if b.bit() { Some(b.lit(8) as u8) } else { None };
        let mut pi = [0; 3];
        if !key {
            pi = pi.map(|_| b.lit(8) as u8);
            if b.bit() {
                self.pr.ym = [0; 4].map(|_| b.lit(8) as u8);
            }
            if b.bit() {
                self.pr.uv = [0; 3].map(|_| b.lit(8) as u8);
            }
            for (p, &u) in self.pr.mv.iter_mut().flatten().zip(MV_UPDATE_PROBS.iter().flatten()) {
                if b.read(u) {
                    *p = ((b.lit(7) << 1) as u8).max(1);
                }
            }
        }

        // Partizioni dei coefficienti: le righe di macroblocchi le usano a turno.
        let rest = d.get(hd + p0..).ok_or(Truncated)?;
        let mut pos = (3 * (nparts - 1)).min(rest.len());
        let mut parts = Vec::with_capacity(nparts);
        for k in 0..nparts {
            let len = if k + 1 < nparts { le(hd + p0 + 3 * k, 3).unwrap_or(0) } else { rest.len() };
            let end = (pos + len).min(rest.len());
            parts.push(Bool::new(&rest[pos..end]));
            pos = end;
        }

        let (w, h) = (self.w, self.h);
        let (cols, rows) = (w.div_ceil(16), h.div_ceil(16));
        let mut cur = self.pool.take(w, h, 16)?;
        let f = Planes::new(Arc::get_mut(&mut cur).ok_or(Corrupt)?);
        let refs = self.refs.take();
        let room = &mut *self.room;
        let mut up = vec![(Near::default(), [0u8; 9]); cols];
        // Per il filtro: livello, e se i bordi interni contano.
        let mut lvls = vec![(0u8, false); cols * rows];
        let filter = |r: usize, lvls: &[(u8, bool)]| {
            if level > 0 {
                lvls[r * cols..][..cols].iter().enumerate().for_each(|(c, &(l, inner))| edges(&f, c, r, l as i16, sharp, inner, simple, key));
            }
        };
        for r in 0..rows {
            let mut bt = parts[r % nparts];
            let (mut left, mut corner) = (Near::default(), Near::default());
            room.left = [0; 9];
            for c in 0..cols {
                let cell = &mut self.segmap[r * cols + c];
                if seg_map {
                    *cell = if b.read(tree[0]) { 2 + b.read(tree[2]) as u8 } else { b.read(tree[1]) as u8 };
                }
                let seg = if self.seg_on { *cell as usize & 3 } else { 0 };
                let skip = skip_prob.is_some_and(|p| b.read(p));
                let (above, nz) = &mut up[c];
                let mut m = Mb::default();
                if key {
                    m.mode = b.tree(&KF_YMODE_TREE, &[145, 156, 163, 128]);
                    if m.mode == BLOCKS {
                        for k in 0..16 {
                            let a = if k < 4 { above.modes[k] } else { m.modes[k - 4] };
                            let l = if k & 3 == 0 { left.modes[k >> 2] } else { m.modes[k - 1] };
                            m.modes[k] = b.tree(&BMODE_TREE, &KF_BMODE_PROBS[a as usize][l as usize]);
                        }
                    } else {
                        m.modes = [[0, 2, 3, 1][m.mode as usize & 3]; 16]; // il modo 4×4 che gli somiglia, per i vicini
                    }
                    m.uv = b.tree(&UV_TREE, &[142, 114, 183]);
                } else if !b.read(pi[0]) {
                    m.mode = b.tree(&YMODE_TREE, &self.pr.ym);
                    if m.mode == BLOCKS {
                        m.modes = m.modes.map(|_| b.tree(&BMODE_TREE, &BMODE_PROBS));
                    }
                    m.uv = b.tree(&UV_TREE, &self.pr.uv);
                } else {
                    m.rf = if b.read(pi[1]) { 2 + b.read(pi[2]) as u8 } else { 1 };
                    let lim = |i: usize, n: usize| (-(i as i32 + 1) * 64, (n - i) as i32 * 64);
                    motion(&mut b, &mut m, above, &left, &corner, &self.bias, [lim(r, rows), lim(c, cols)], &self.pr.mv);
                }
                let has_y2 = m.mode != BLOCKS && m.mode != SPLIT;
                let kinds;
                if skip {
                    let n = 8 + has_y2 as usize;
                    nz[..n].fill(0);
                    room.left[..n].fill(0);
                    kinds = [0; 6];
                } else {
                    (bt, kinds) = tokens(bt, &self.pr.coef, nz, &mut room.left, has_y2, &dq[seg], &mut room.co);
                }
                let coded = kinds != [0; 6];

                // SAFETY: `area` controlla che il macroblocco stia nei piani, che sono larghi e alti multipli di 16.
                unsafe {
                    let y = Dst { p: f.area(0, c * 16, r * 16, 16, 16), s: f.stride(0) };
                    let uv = [1, 2].map(|k| Dst { p: f.area(k, c * 8, r * 8, 8, 8), s: f.stride(k) });
                    if let (Some(rs), true) = (&refs, m.rf > 0) {
                        inter(&mut room.wk, &rs[m.rf as usize - 1], &m, c, r, ver as u32, y, uv);
                    } else {
                        uv.iter().for_each(|d| flat(*d, 8, m.uv, r > 0, c > 0));
                        if m.mode == BLOCKS {
                            blocks(y, &m.modes, &room.co, &kinds, r > 0, c > 0, c + 1 < cols);
                        } else {
                            flat(y, 16, m.mode, r > 0, c > 0);
                        }
                    }
                    if coded {
                        for (q, &kind) in kinds.iter().enumerate().skip(if m.mode == BLOCKS { 4 } else { 0 }) {
                            if kind > 0 {
                                let d = if q < 4 { Dst { p: y.p.add((q >> 1) * 8 * y.s + (q & 1) * 8), s: y.s } } else { uv[q - 4] };
                                add(&residue(&room.co[q * 64..], kind), d);
                            }
                        }
                    }
                }
                if coded {
                    room.co.fill(0);
                }

                let mut lvl = level;
                if self.seg_on {
                    let s = self.seg_lf[seg];
                    lvl = if self.seg_abs { s } else { lvl + s }.clamp(0, 63);
                }
                if delta {
                    lvl += self.lf_ref[m.rf as usize];
                    lvl += match m.mode {
                        BLOCKS => self.lf_mode[0],
                        ZERO => self.lf_mode[1],
                        SPLIT => self.lf_mode[3],
                        _ if m.rf > 0 => self.lf_mode[2],
                        _ => 0,
                    };
                }
                lvls[r * cols + c] = (lvl.clamp(0, 63) as u8, coded || !has_y2);
                corner = *above;
                let near = |i: [usize; 4]| Near { rf: m.rf, split: m.mode == SPLIT, mv: m.mvs[15], mvs: i.map(|k| m.mvs[k]), modes: i.map(|k| m.modes[k]) };
                *above = near([12, 13, 14, 15]);
                left = near([3, 7, 11, 15]);
            }
            parts[r % nparts] = bt;
            if r > 0 {
                filter(r - 1, &lvls);
            }
        }
        filter(rows - 1, &lvls);

        self.pool.put(&cur);
        self.refs = Some(match refs {
            Some([l, g, a]) if !key => {
                // Come libvpx: prima l'alternativo, poi il dorato, che vede già il nuovo alternativo.
                let a = [a, l.clone(), g.clone()][copy[2] as usize % 3].clone();
                let g = [g, l.clone(), a.clone()][copy[1] as usize % 3].clone();
                let pick = |k: usize, old: Arc<Frame>| if new[k] { cur.clone() } else { old };
                [pick(0, l), pick(1, g), pick(2, a)]
            }
            _ => [cur.clone(), cur.clone(), cur.clone()],
        });
        if let Some(p) = saved {
            self.pr = p;
        }
        Ok(show.then_some(cur))
    }
}

/// Modo inter e vettori, coi tre vicini (RFC 6386, 5 e 17). `lim`: fin dove può andare un vettore predetto.
#[allow(clippy::too_many_arguments)]
fn motion(b: &mut Bool, m: &mut Mb, up: &Near, left: &Near, corner: &Near, bias: &[bool; 4], lim: [(i32, i32); 2], pr: &[[u8; 19]; 2]) {
    let nb = [(up, 2), (left, 2), (corner, 1)];
    // Vettori diversi trovati (dal primo in poi) e quanto pesano; il posto 0 conta quelli nulli.
    let (mut near, mut cnt, mut n) = ([[0i16; 2]; 4], [0u8; 4], 0);
    for (e, w) in nb {
        if e.rf == 0 {
            continue;
        }
        let mut v = e.mv;
        if v == [0, 0] {
            cnt[0] += w;
            continue;
        }
        if bias[e.rf as usize] != bias[m.rf as usize] {
            v = v.map(i16::wrapping_neg);
        }
        if v != near[n] {
            n += 1;
            near[n] = v;
        }
        cnt[n] += w;
    }
    if cnt[3] > 0 && near[3] == near[1] {
        cnt[1] += 1;
    }
    cnt[3] = nb.iter().map(|&(e, w)| if e.split { w } else { 0 }).sum();
    if cnt[2] > cnt[1] {
        cnt.swap(1, 2);
        near.swap(1, 2);
    }
    if cnt[1] >= cnt[0] {
        near[0] = near[1];
    }
    let cl = |v: Mv| [0, 1].map(|i| (v[i] as i32).clamp(lim[i].0, lim[i].1) as i16);
    let best = cl(near[0]);
    let p: [u8; 4] = core::array::from_fn(|k| MODE_CONTEXTS[cnt[k] as usize][k]);
    let mv;
    (m.mode, mv) = if !b.read(p[0]) {
        (ZERO, [0, 0])
    } else if !b.read(p[1]) {
        (NEAREST, cl(near[1]))
    } else if !b.read(p[2]) {
        (NEAR, cl(near[2]))
    } else if !b.read(p[3]) {
        (NEW, read_mv(b, pr, best))
    } else {
        m.mode = SPLIT;
        let map = &SPLITS[b.tree(&SPLIT_TREE, &[110, 111, 150]) as usize & 3];
        let mut next = 0;
        for k in 0..16 {
            if map[k] != next {
                continue;
            }
            let l = if k & 3 > 0 { m.mvs[k - 1] } else { left.mvs[k >> 2] };
            let a = if k > 3 { m.mvs[k - 4] } else { up.mvs[k] };
            let z = [0, 0];
            let pr4 = &SUBMV_PROBS[if l == a { 3 + (a == z) as usize } else if a == z { 2 } else { (l == z) as usize }];
            let v = if !b.read(pr4[0]) {
                l
            } else if !b.read(pr4[1]) {
                a
            } else if !b.read(pr4[2]) {
                z
            } else {
                read_mv(b, pr, best)
            };
            m.mvs.iter_mut().zip(map).filter(|x| *x.1 == next).for_each(|x| *x.0 = v);
            next += 1;
        }
        return;
    };
    m.mvs = [mv; 16];
}

/// Vettore scritto come differenza da `base`.
fn read_mv(b: &mut Bool, p: &[[u8; 19]; 2], base: Mv) -> Mv {
    [0, 1].map(|i| {
        let p = &p[i];
        let x = if b.read(p[0]) {
            let mut x = (0..3).chain((4..10).rev()).fold(0, |x, i| x + ((b.read(p[9 + i]) as i16) << i));
            if x & !15 == 0 || b.read(p[12]) {
                x += 8; // il bit 3 è sottinteso se mancano quelli alti
            }
            x
        } else {
            b.tree(&SMALL_MV_TREE, &p[2..9]) as i16
        };
        base[i].wrapping_add(if x != 0 && b.read(p[1]) { -x } else { x })
    })
}

/// Coefficienti di un macroblocco. Restituisce per ogni quadrato 8×8 che cosa c'è: 0 niente, 1 solo le medie, 2 tutto.
fn tokens<'a>(b: Bool<'a>, p: &Coef, up: &mut [u8; 9], left: &mut [u8; 9], y2: bool, dq: &[[i32; 2]; 3], co: &mut [i16; 400]) -> (Bool<'a>, [u8; 6]) {
    let mut b = b;
    let mut kinds = [0u8; 6];
    // Ci sono le medie dei blocchi di luma nel blocco Y2.
    let mut means = false;
    for k in if y2 { 0 } else { 1 }..25 {
        // Prima Y2 (24), poi luma e croma. Contesti `x` e `y`, tipo di probabilità, passi, primo coefficiente.
        let (k, x, y, ty, dq, first) = match k {
            0 => (24, 8, 8, 1, &dq[1], 0),
            1..=16 => (k - 1, (k - 1) & 3, (k - 1) >> 2, if y2 { 0 } else { 3 }, &dq[0], y2 as usize),
            _ => {
                let k = k - 1;
                (k, 4 + (k & 1) + (k >> 2 & 1) * 2, 4 + (k >> 1 & 1) + (k >> 2 & 1) * 2, 2, &dq[2], 0)
            }
        };
        let (p, zz) = (&p[ty], &ZZ[(k == 24) as usize]);
        let at = if k == 24 { 384 } else { place(k) };
        let mut n = first;
        let mut pr = &p[BANDS[n] as usize & 7][(up[x] + left[y]) as usize % 3];
        'end: while n < 16 && b.read(pr[0]) {
            while !b.read(pr[1]) {
                n += 1;
                if n == 16 {
                    break 'end;
                }
                pr = &p[BANDS[n] as usize & 7][0];
            }
            let (v, c) = if !b.read(pr[2]) {
                (1, 1)
            } else if !b.read(pr[3]) {
                (if !b.read(pr[4]) { 2 } else { 3 + b.read(pr[5]) as i32 }, 2)
            } else if !b.read(pr[6]) {
                (if !b.read(pr[7]) { 5 + b.read(159) as i32 } else { 7 + 2 * b.read(165) as i32 + b.read(145) as i32 }, 2)
            } else {
                let hi = b.read(pr[8]) as usize;
                let cat = 2 * hi + b.read(pr[9 + hi]) as usize;
                (CATS[cat].iter().fold(0, |v, &q| 2 * v + b.read(q) as i32) + 3 + (8 << cat), 2)
            };
            let v = if b.bit() { -v } else { v };
            co[at + zz[n & 15] as usize] = (v * dq[(n > 0) as usize]) as i16;
            n += 1;
            pr = &p[BANDS[n] as usize & 7][c];
        }
        let some = n > first;
        (up[x], left[y]) = (some as u8, some as u8);
        match kinds.get_mut(at >> 6) {
            Some(q) if some => *q = (*q).max(1 + (n > 1) as u8),
            Some(_) => {}
            None => means = some,
        }
    }
    if means {
        spread(co);
        kinds[..4].iter_mut().for_each(|k| *k = (*k).max(1));
    }
    (b, kinds)
}

/// Walsh-Hadamard inversa del blocco Y2: le medie dei 16 blocchi di luma.
fn spread(co: &mut [i16; 400]) {
    let i: [i32; 16] = core::array::from_fn(|k| co[384 + k] as i32);
    let f = |a: i32, b: i32, c: i32, d: i32| {
        let (s, t, u, v) = (a + d, b + c, b - c, a - d);
        [s + t, u + v, s - t, v - u]
    };
    let t = [0, 1, 2, 3].map(|c| f(i[c], i[4 + c], i[8 + c], i[12 + c]));
    for r in 0..4 {
        for (c, v) in f(t[0][r], t[1][r], t[2][r], t[3][r]).into_iter().enumerate() {
            co[place(r * 4 + c)] = ((v + 3) >> 3) as i16;
        }
    }
}

/// Un passaggio della trasformata 4×4 su due blocchi affiancati.
#[inline(always)]
fn idct(x: [V; 4]) -> [V; 4] {
    // √2·cos(π/8) e √2·sin(π/8), meno uno, in 1/65536.
    let (c, s) = (|v: V| v.add(v.mulh(20091)), |v: V| v.add(v.mulh(35468u16 as i16)));
    let (a, b) = (x[0].add(x[2]), x[0].sub(x[2]));
    let (d, e) = (s(x[1]).sub(c(x[3])), c(x[1]).add(s(x[3])));
    [a.add(e), b.add(d), b.sub(d), a.sub(e)]
}

/// Residuo di un quadrato 8×8, quattro blocchi insieme.
#[inline(always)]
fn residue(co: &[i16], kind: u8) -> [V; 8] {
    if kind == 1 {
        let row = |o: usize| {
            let [a, b] = [co[o], co[o + 4]].map(|v| (v.wrapping_add(4)) >> 3);
            V::load(&[a, a, a, a, b, b, b, b])
        };
        let (t, u) = (row(0), row(32));
        return [t, t, t, t, u, u, u, u];
    }
    let v: [V; 8] = core::array::from_fn(|i| V::load(co[i * 8..].first_chunk().unwrap()));
    let join = |a: [V; 4], b: [V; 4]| V::turn([a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]);
    let t = join(idct([v[0], v[1], v[2], v[3]]), idct([v[4], v[5], v[6], v[7]]));
    let end = |x: [V; 4]| idct([x[0].add(V::all(4)), x[1], x[2], x[3]]).map(|v| v.shr::<3>());
    join(end([t[0], t[1], t[2], t[3]]), end([t[4], t[5], t[6], t[7]]))
}

/// Somma il residuo ai pixel di un quadrato 8×8.
#[inline(always)]
unsafe fn add(v: &[V; 8], d: Dst) {
    for (y, v) in v.iter().enumerate() {
        let p = d.p.add(y * d.s);
        V::load8(p).add(*v).store8(p);
    }
}

/// Predizione 16×16 o 8×8 dai pixel attorno; fuori dal fotogramma valgono 127 sopra e 129 a sinistra.
unsafe fn flat(d: Dst, n: usize, mode: u8, up: bool, left: bool) {
    let mut a = [127u8; 16];
    if up {
        a[..n].copy_from_slice(core::slice::from_raw_parts(d.p.sub(d.s), n));
    }
    let l = |y: usize| if left { *d.p.add(y * d.s).sub(1) } else { 129 };
    let row = |y: usize| core::slice::from_raw_parts_mut(d.p.add(y * d.s), n);
    match mode {
        DC => {
            let sum = |on: bool, f: &dyn Fn(usize) -> u8| if on { (0..n).map(|i| f(i) as u32).sum() } else { 0u32 };
            let sh = n.trailing_zeros() - 1 + up as u32 + left as u32;
            let v = if up || left { ((sum(up, &|i| a[i]) + sum(left, &l) + (1 << (sh - 1))) >> sh) as u8 } else { 128 };
            (0..n).for_each(|y| row(y).fill(v));
        }
        VERT => (0..n).for_each(|y| row(y).copy_from_slice(&a[..n])),
        HORZ => (0..n).for_each(|y| row(y).fill(l(y))),
        _ => {
            let c = match (up, left) {
                (false, _) => 127,
                (true, false) => 129,
                _ => *d.p.sub(d.s + 1),
            };
            let a = [V::load8(a.as_ptr()), V::load8(a.as_ptr().add(8))];
            for y in 0..n {
                let k = V::all(l(y) as i16 - c as i16);
                for (x, a) in a.iter().enumerate().take(n / 8) {
                    a.add(k).store8(d.p.add(y * d.s + x * 8));
                }
            }
        }
    }
}

/// Luma a blocchi 4×4: ognuno si predice dai pixel già finiti di quelli prima.
unsafe fn blocks(d: Dst, modes: &[u8; 16], co: &[i16; 400], kinds: &[u8; 6], up: bool, left: bool, right: bool) {
    const S: usize = 32;
    // Copia di lavoro: riga 0 il bordo sopra, colonna 7 quello a sinistra.
    let mut t = [0u8; S * 17];
    t[7..28].fill(127);
    if up {
        let n = if right { 20 } else { 16 };
        t[8..8 + n].copy_from_slice(core::slice::from_raw_parts(d.p.sub(d.s), n));
        t[7] = if left { *d.p.sub(d.s + 1) } else { 129 };
        if !right {
            let last = t[23];
            t[24..28].fill(last);
        }
    }
    for y in 0..16 {
        t[(y + 1) * S + 7] = if left { *d.p.add(y * d.s).sub(1) } else { 129 };
    }
    // I quattro pixel sopra a destra valgono anche per i blocchi più in basso della colonna di destra.
    for y in [4, 8, 12] {
        t.copy_within(24..28, y * S + 24);
    }
    let mut res = [[0i16; 8]; 32];
    for q in 0..4 {
        if kinds[q] > 0 {
            for (y, v) in residue(&co[q * 64..], kinds[q]).iter().enumerate() {
                v.save(&mut res[q * 8 + y]);
            }
        }
    }
    for (k, &mode) in modes.iter().enumerate() {
        let (x, y) = ((k & 3) * 4, (k >> 2) * 4);
        let o = (y + 1) * S + 8 + x;
        let a: &[u8; 8] = t[o - S..].first_chunk().unwrap();
        let l = [0, 1, 2, 3].map(|i| t[o + i * S - 1]);
        let c = t[o - S - 1];
        let p: [u8; 16] = match mode {
            0 => [((a[..4].iter().chain(&l).map(|&v| v as u32).sum::<u32>() + 4) >> 3) as u8; 16],
            1 => core::array::from_fn(|i| (l[i >> 2] as i32 + a[i & 3] as i32 - c as i32).clamp(0, 255) as u8),
            _ => {
                let e = [l[3], l[3], l[2], l[1], l[0], c, a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[7]].map(|v| v as u16);
                let mut m = [0u8; 32];
                for i in 0..14 {
                    m[i] = ((e[i] + e[i + 1] + 1) >> 1) as u8;
                    if i > 0 {
                        m[16 + i] = ((e[i - 1] + 2 * e[i] + e[i + 1] + 2) >> 2) as u8;
                    }
                }
                FROM[mode as usize - 2 & 7].map(|i| m[i as usize & 31])
            }
        };
        let q = (y >> 3) * 2 + (x >> 3);
        for i in 0..4 {
            let r = &res[q * 8 + (y & 4) + i][x & 4..][..4];
            for (j, r) in r.iter().enumerate() {
                t[o + i * S + j] = (p[i * 4 + j] as i32 + *r as i32).clamp(0, 255) as u8;
            }
        }
    }
    for y in 0..16 {
        d.p.add(y * d.s).cast::<[u8; 16]>().write_unaligned(*t[(y + 1) * S + 8..].first_chunk().unwrap());
    }
}

/// Predizione dal riferimento `rf`; in croma vale la media dei quattro vettori di ogni quadrato 8×8 di luma.
#[allow(clippy::too_many_arguments)]
unsafe fn inter(wk: &mut Work, rf: &Frame, m: &Mb, c: usize, r: usize, ver: u32, y: Dst, uv: [Dst; 2]) {
    let f = if ver == 0 { &SIXTAP } else { &BILINEAR };
    let full = |v: i32| if ver == 3 { v & !7 } else { v };
    let t = |k: i32| Some(&f[k as usize & 7]).filter(|_| k & 7 != 0) as Option<&Taps>;
    // `v` in ottavi di pixel del piano.
    let mut go = |k: usize, n: usize, x: usize, yy: usize, v: [i32; 2], d: Dst| {
        let (s, px) = (&rf.p[k], if k == 0 { 16 } else { 8 });
        let (lx, ly) = (rf.w.div_ceil(16) * px - 1, rf.h.div_ceil(16) * px - 1);
        let (sx, sy) = ((c * px + x) as isize + (v[1] >> 3) as isize, (r * px + yy) as isize + (v[0] >> 3) as isize);
        mc::block(wk, s, lx, ly, sx, sy, n, n, t(v[1]), t(v[0]), Dst { p: d.p.add(yy * d.s + x), s: d.s }, false);
    };
    let luma = |v: Mv| v.map(|v| v as i32 * 2);
    if m.mode != SPLIT {
        go(0, 16, 0, 0, luma(m.mvs[0]), y);
        (0..2).for_each(|k| go(k + 1, 8, 0, 0, m.mvs[0].map(|v| full(v as i32)), uv[k]));
        return;
    }
    for q in 0..4 {
        let (x, yy) = ((q & 1) * 2, q >> 1 << 1);
        let v = [0, 1, 4, 5].map(|i| m.mvs[yy * 4 + x + i]);
        if v == [v[0]; 4] {
            go(0, 8, x * 4, yy * 4, luma(v[0]), y);
        } else {
            (0..4).for_each(|i| go(0, 4, (x + (i & 1)) * 4, (yy + (i >> 1)) * 4, luma(v[i]), y));
        }
        let mean = [0, 1].map(|i| {
            let s: i32 = v.iter().map(|v| v[i] as i32).sum();
            full((s + 2 - (s < 0) as i32) >> 2)
        });
        (0..2).for_each(|k| go(k + 1, 4, x * 2, yy * 2, mean, uv[k]));
    }
}

/// Filtro di anello di un macroblocco: bordo sinistro, bordi interni verticali, bordo alto, interni orizzontali.
#[allow(clippy::too_many_arguments)]
fn edges(f: &Planes, c: usize, r: usize, lvl: i16, sharp: i16, inner: bool, simple: bool, key: bool) {
    if lvl == 0 {
        return;
    }
    let hev = (lvl >= 15) as i16 + (lvl >= 40) as i16 + (!key && lvl >= 20) as i16;
    let lim = |more: i16| {
        let l = Lim::new(lvl, sharp, more, hev);
        if simple { l.simple() } else { l }
    };
    let (mb, sub) = (lim(2), lim(0));
    for k in 0..if simple { 1 } else { 3 } {
        let n = if k == 0 { 16 } else { 8 };
        let (x, y, s) = (c * n, r * n, f.stride(k));
        for v in [true, false] {
            for j in (0..n).step_by(4) {
                let (l, w) = if j == 0 { (&mb, if simple { 1 } else { MACRO }) } else { (&sub, 1) };
                if if j == 0 { if v { c > 0 } else { r > 0 } } else { inner } {
                    for i in (0..n).step_by(8) {
                        // SAFETY: `area` controlla i quattro campioni per parte e le otto linee.
                        unsafe {
                            if v {
                                vert(f.area(k, x + j - 4, y + i, 8, 8).add(4), s, l, w);
                            } else {
                                horz(f.area(k, x + i, y + j - 4, 8, 8).add(4 * s), s, l, w);
                            }
                        }
                    }
                }
            }
        }
    }
}
