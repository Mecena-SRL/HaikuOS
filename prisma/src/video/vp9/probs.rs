//! VP9: decoder booleano, probabilità, conteggi e loro adattamento.
use super::tab;
use crate::{Error, Result};

// ------------------------------------------------------------ decoder booleano

/// Bit finti aggiunti quando i dati sono finiti.
const MANY: i32 = 1 << 30;

pub struct Bool<'a> {
    d: &'a [u8],
    val: u64,
    cnt: i32,
    rng: u32,
}

impl<'a> Bool<'a> {
    /// Il primo bit letto è il marcatore e deve valere zero.
    pub fn new(d: &'a [u8]) -> Result<Self> {
        if d.is_empty() {
            return Err(Error::Corrupt);
        }
        let mut b = Bool { d, val: 0, cnt: -8, rng: 255 };
        b.fill();
        if b.read(128) {
            return Err(Error::Corrupt);
        }
        Ok(b)
    }

    /// Si è letto oltre la fine dei dati: il flusso è troncato o rovinato.
    pub fn overrun(&self) -> bool {
        self.d.is_empty() && self.cnt > 64 && self.cnt < MANY
    }

    /// Carica byte nella finestra; finiti i dati entrano zeri (e `cnt` parte da `MANY`).
    #[inline(never)]
    fn fill(&mut self) {
        let mut sh = 48 - self.cnt;
        while sh >= 0 {
            let Some((&x, r)) = self.d.split_first() else {
                self.cnt += MANY;
                return;
            };
            self.d = r;
            self.val |= (x as u64) << sh;
            self.cnt += 8;
            sh -= 8;
        }
    }

    #[inline(always)]
    pub fn read(&mut self, p: u8) -> bool {
        let split = 1 + (((self.rng - 1) * p as u32) >> 8);
        if self.cnt < 0 {
            self.fill();
        }
        let big = (split as u64) << 56;
        let bit = self.val >= big;
        if bit {
            self.rng -= split;
            self.val -= big;
        } else {
            self.rng = split;
        }
        let n = self.rng.leading_zeros() - 24;
        self.rng <<= n;
        self.val <<= n;
        self.cnt -= n as i32;
        bit
    }

    pub fn bit(&mut self) -> bool {
        self.read(128)
    }

    pub fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit() as u32)
    }

    /// Albero alla libvpx: valori > 0 = prossimo nodo, ≤ 0 = foglia cambiata di segno.
    #[inline]
    pub fn tree(&mut self, t: &[i8], p: &[u8]) -> usize {
        let mut i = 0usize;
        loop {
            let v = t[i + self.read(p[i >> 1]) as usize];
            if v <= 0 {
                return -v as usize;
            }
            i = v as usize;
        }
    }
}

// ------------------------------------------------------------ alberi

// Modi intra: V 0, H 1, DC 2, D45 3, D135 4, D117 5, D153 6, D63 7, D207 8, TM 9.
pub const DC: u8 = 2;
// Modi inter.
pub const NEAREST: u8 = 10;
pub const NEAR: u8 = 11;
pub const ZERO: u8 = 12;
pub const NEW: u8 = 13;

pub const INTRA_TREE: [i8; 18] = [-2, 2, -9, 4, 0, 6, 8, 12, -1, 10, -4, -5, -3, 14, -7, 16, -6, -8];
pub const INTER_TREE: [i8; 6] = [-2, 2, 0, 4, -1, -3];
pub const PARTITION_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
pub const FILTER_TREE: [i8; 4] = [0, 2, -1, -2];
pub const SEG_TREE: [i8; 14] = [2, 4, 6, 8, 10, 12, 0, -1, -2, -3, -4, -5, -6, -7];
pub const CLASS_TREE: [i8; 20] = [0, 2, -1, 4, 6, 8, -2, -3, 10, 12, -4, -5, -6, 14, 16, 18, -7, -8, -9, -10];

// ------------------------------------------------------------ probabilità

#[derive(Clone, Default)]
pub struct MvComp {
    pub sign: u8,
    pub classes: [u8; 10],
    pub class0: u8,
    pub bits: [u8; 10],
    pub class0_fp: [[u8; 3]; 2],
    pub fp: [u8; 3],
    pub class0_hp: u8,
    pub hp: u8,
}

pub type CoefProbs = [[[[[u8; 3]; 6]; 6]; 2]; 2];

#[derive(Clone)]
pub struct Probs {
    pub y_mode: [[u8; 9]; 4],
    pub uv_mode: [[u8; 9]; 10],
    pub filter: [[u8; 2]; 4],
    pub inter_mode: [[u8; 3]; 7],
    pub is_inter: [u8; 4],
    pub comp: [u8; 5],
    pub single_ref: [[u8; 2]; 5],
    pub comp_ref: [u8; 5],
    pub tx32: [[u8; 3]; 2],
    pub tx16: [[u8; 2]; 2],
    pub tx8: [[u8; 1]; 2],
    pub skip: [u8; 3],
    pub joint: [u8; 3],
    pub mv: [MvComp; 2],
    /// `[(0 = 64×64 … 3 = 8×8)·4 + sinistra·2 + sopra]`
    pub partition: [[u8; 3]; 16],
    pub coef: [CoefProbs; 4],
}

struct Cur(usize);
impl Cur {
    fn a<const N: usize>(&mut self) -> [u8; N] {
        let r = core::array::from_fn(|i| tab::DEFAULT_PROBS[self.0 + i]);
        self.0 += N;
        r
    }
    fn b(&mut self) -> u8 {
        self.a::<1>()[0]
    }
    fn t<const N: usize, const M: usize>(&mut self) -> [[u8; N]; M] {
        core::array::from_fn(|_| self.a())
    }
}

impl Default for Probs {
    fn default() -> Self {
        let mut c = Cur(0);
        let y_mode = c.t();
        let uv_mode = c.t();
        let filter = c.t();
        let inter_mode = c.t();
        let is_inter = c.a();
        let comp = c.a();
        let single_ref = c.t();
        let comp_ref = c.a();
        let tx32 = c.t();
        let tx16 = c.t();
        let tx8 = c.t();
        let skip = c.a();
        let joint = c.a();
        let mv = core::array::from_fn(|_| MvComp { sign: c.b(), classes: c.a(), class0: c.b(), bits: c.a(), class0_fp: c.t(), fp: c.a(), class0_hp: c.b(), hp: c.b() });
        let partition = c.t();
        let mut coef = [[[[[[0u8; 3]; 6]; 6]; 2]; 2]; 4];
        let mut it = tab::DEFAULT_COEF_PROBS.iter();
        for (k, l) in (0..4 * 2 * 2 * 6).flat_map(|k| (0..if k % 6 == 0 { 3 } else { 6 }).map(move |l| (k, l))) {
            for m in 0..3 {
                coef[k / 24][k / 12 % 2][k / 6 % 2][k % 6][l][m] = *it.next().unwrap_or(&128);
            }
        }
        Probs { y_mode, uv_mode, filter, inter_mode, is_inter, comp, single_ref, comp_ref, tx32, tx16, tx8, skip, joint, mv, partition, coef }
    }
}

// ------------------------------------------------------------ aggiornamenti nell'intestazione compressa

fn term_subexp(r: &mut Bool) -> usize {
    if !r.bit() {
        return r.lit(4) as usize;
    }
    if !r.bit() {
        return r.lit(4) as usize + 16;
    }
    if !r.bit() {
        return r.lit(5) as usize + 32;
    }
    let v = r.lit(7) as usize;
    if v < 65 {
        v + 64
    } else {
        (v << 1) - 1 + r.bit() as usize
    }
}

/// Prima i 20 valori 7 + 13·i, poi tutti gli altri in ordine.
fn inv_map(d: usize) -> i32 {
    if d < 20 {
        return 7 + 13 * d as i32;
    }
    let mut left = d - 20;
    let mut v = 1i32;
    loop {
        if v < 7 || (v - 7) % 13 != 0 {
            if left == 0 {
                return v.min(253);
            }
            left -= 1;
        }
        v += 1;
    }
}

fn recenter(v: i32, m: i32) -> i32 {
    if v > 2 * m {
        v
    } else if v & 1 != 0 {
        m - ((v + 1) >> 1)
    } else {
        m + (v >> 1)
    }
}

pub fn diff_update(r: &mut Bool, p: &mut u8) {
    if r.read(252) {
        let v = inv_map(term_subexp(r));
        let m = *p as i32 - 1;
        let n = if m << 1 <= 254 { 1 + recenter(v, m) } else { 255 - recenter(v, 254 - m) };
        *p = n.clamp(1, 255) as u8;
    }
}

fn diff_all(r: &mut Bool, p: &mut [u8]) {
    p.iter_mut().for_each(|x| diff_update(r, x));
}

fn mv_all(r: &mut Bool, p: &mut [u8]) {
    for x in p {
        if r.read(252) {
            *x = (r.lit(7) << 1 | 1) as u8;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum RefMode {
    #[default]
    Single,
    Compound,
    Select,
}

/// Quel che l'intestazione compressa dice oltre alle probabilità.
pub struct Compressed {
    /// 0..=3 dimensione massima, 4 = scelta per blocco.
    pub tx_mode: u8,
    pub ref_mode: RefMode,
}

pub struct HdrArgs {
    pub lossless: bool,
    pub intra: bool,
    pub switchable: bool,
    pub compound_ok: bool,
    pub hp: bool,
}

pub fn compressed_header(d: &[u8], p: &mut Probs, a: &HdrArgs) -> Result<Compressed> {
    let r = &mut Bool::new(d)?;
    let mut tx_mode = 0;
    if !a.lossless {
        tx_mode = r.lit(2) as u8;
        if tx_mode == 3 {
            tx_mode += r.lit(1) as u8;
        }
    }
    if tx_mode == 4 {
        p.tx8.iter_mut().for_each(|x| diff_all(r, x));
        p.tx16.iter_mut().for_each(|x| diff_all(r, x));
        p.tx32.iter_mut().for_each(|x| diff_all(r, x));
    }
    for t in 0..=tx_mode.min(3) as usize {
        if r.bit() {
            for k in 0..24 {
                for l in 0..if k % 6 == 0 { 3 } else { 6 } {
                    diff_all(r, &mut p.coef[t][k / 12][k / 6 % 2][k % 6][l]);
                }
            }
        }
    }
    diff_all(r, &mut p.skip);
    let mut ref_mode = RefMode::Single;
    if !a.intra {
        p.inter_mode.iter_mut().for_each(|x| diff_all(r, x));
        if a.switchable {
            p.filter.iter_mut().for_each(|x| diff_all(r, x));
        }
        diff_all(r, &mut p.is_inter);
        if a.compound_ok && r.bit() {
            ref_mode = if r.bit() { RefMode::Select } else { RefMode::Compound };
        }
        if ref_mode == RefMode::Select {
            diff_all(r, &mut p.comp);
        }
        if ref_mode != RefMode::Compound {
            p.single_ref.iter_mut().for_each(|x| diff_all(r, x));
        }
        if ref_mode != RefMode::Single {
            diff_all(r, &mut p.comp_ref);
        }
        p.y_mode.iter_mut().for_each(|x| diff_all(r, x));
        // nel flusso vengono prima i contesti degli 8×8: le tabelle qui partono dai 64×64
        for lev in (0..4).rev() {
            for c in 0..4 {
                diff_all(r, &mut p.partition[lev * 4 + c]);
            }
        }
        mv_all(r, &mut p.joint);
        for c in &mut p.mv {
            mv_all(r, core::slice::from_mut(&mut c.sign));
            mv_all(r, &mut c.classes);
            mv_all(r, core::slice::from_mut(&mut c.class0));
            mv_all(r, &mut c.bits);
        }
        for c in &mut p.mv {
            c.class0_fp.iter_mut().for_each(|x| mv_all(r, x));
            mv_all(r, &mut c.fp);
        }
        if a.hp {
            for c in &mut p.mv {
                mv_all(r, core::slice::from_mut(&mut c.class0_hp));
                mv_all(r, core::slice::from_mut(&mut c.hp));
            }
        }
    }
    Ok(Compressed { tx_mode, ref_mode })
}

// ------------------------------------------------------------ conteggi e adattamento

#[derive(Clone, Default)]
pub struct MvCount {
    pub sign: [u32; 2],
    pub classes: [u32; 11],
    pub class0: [u32; 2],
    pub bits: [[u32; 2]; 10],
    pub class0_fp: [[u32; 4]; 2],
    pub fp: [u32; 4],
    pub class0_hp: [u32; 2],
    pub hp: [u32; 2],
}

#[derive(Clone, Default)]
pub struct Counts {
    pub y_mode: [[u32; 10]; 4],
    pub uv_mode: [[u32; 10]; 10],
    pub filter: [[u32; 3]; 4],
    pub inter_mode: [[u32; 4]; 7],
    pub is_inter: [[u32; 2]; 4],
    pub comp: [[u32; 2]; 5],
    pub single_ref: [[[u32; 2]; 2]; 5],
    pub comp_ref: [[u32; 2]; 5],
    /// `[dimensione massima - 1][contesto][scelta]`
    pub tx: [[[u32; 4]; 2]; 3],
    pub skip: [[u32; 2]; 3],
    pub joint: [u32; 4],
    pub mv: [MvCount; 2],
    pub partition: [[u32; 4]; 16],
    /// ZERO, UNO, DUE O PIÙ, FINE
    pub coef: [[[[[[u32; 4]; 6]; 6]; 2]; 2]; 4],
    pub eob: [[[[[u32; 6]; 6]; 2]; 2]; 4],
}

fn get_prob(n: u32, den: u32) -> u32 {
    (((n as u64 * 256 + (den as u64 >> 1)) / den as u64) as u32).clamp(1, 255)
}

fn weighted(a: u32, b: u32, f: u32) -> u8 {
    ((a * (256 - f) + b * f + 128) >> 8) as u8
}

fn merge(pre: u8, c: [u32; 2]) -> u8 {
    let den = c[0] + c[1];
    if den == 0 {
        return pre;
    }
    weighted(pre as u32, get_prob(c[0], den), 128 * den.min(20) / 20)
}

fn merge_tree(t: &[i8], pre: &[u8], c: &[u32], out: &mut [u8]) {
    fn rec(t: &[i8], i: usize, pre: &[u8], c: &[u32], out: &mut [u8]) -> u32 {
        let mut side = |v: i8| if v <= 0 { c[-v as usize] } else { rec(t, v as usize, pre, c, out) };
        let (l, r) = (side(t[i]), side(t[i + 1]));
        out[i >> 1] = merge(pre[i >> 1], [l, r]);
        l + r
    }
    rec(t, 0, pre, c, out);
}

pub fn adapt_coef(p: &mut Probs, pre: &Probs, c: &Counts, after_key: bool) {
    let max = if after_key { 128 } else { 112 };
    for t in 0..4 {
        for k in 0..24 {
            let (i, j, b) = (k / 12, k / 6 % 2, k % 6);
            for l in 0..if b == 0 { 3 } else { 6 } {
                let n = c.coef[t][i][j][b][l];
                let br = [[n[3], c.eob[t][i][j][b][l].wrapping_sub(n[3])], [n[0], n[1] + n[2]], [n[1], n[2]]];
                for m in 0..3 {
                    let den = br[m][0] + br[m][1];
                    let q = if den == 0 { 128 } else { get_prob(br[m][0], den) };
                    p.coef[t][i][j][b][l][m] = weighted(pre.coef[t][i][j][b][l][m] as u32, q, max * den.min(24) / 24);
                }
            }
        }
    }
}

pub fn adapt_modes(p: &mut Probs, pre: &Probs, c: &Counts, switchable: bool, tx_select: bool, hp: bool) {
    for i in 0..4 {
        p.is_inter[i] = merge(pre.is_inter[i], c.is_inter[i]);
        merge_tree(&INTRA_TREE, &pre.y_mode[i], &c.y_mode[i], &mut p.y_mode[i]);
        if switchable {
            merge_tree(&FILTER_TREE, &pre.filter[i], &c.filter[i], &mut p.filter[i]);
        }
    }
    for i in 0..5 {
        p.comp[i] = merge(pre.comp[i], c.comp[i]);
        p.comp_ref[i] = merge(pre.comp_ref[i], c.comp_ref[i]);
        for j in 0..2 {
            p.single_ref[i][j] = merge(pre.single_ref[i][j], c.single_ref[i][j]);
        }
    }
    for i in 0..7 {
        merge_tree(&INTER_TREE, &pre.inter_mode[i], &c.inter_mode[i], &mut p.inter_mode[i]);
    }
    for i in 0..10 {
        merge_tree(&INTRA_TREE, &pre.uv_mode[i], &c.uv_mode[i], &mut p.uv_mode[i]);
    }
    for i in 0..16 {
        merge_tree(&PARTITION_TREE, &pre.partition[i], &c.partition[i], &mut p.partition[i]);
    }
    if tx_select {
        for i in 0..2 {
            let (a, b, d) = (c.tx[0][i], c.tx[1][i], c.tx[2][i]);
            p.tx8[i][0] = merge(pre.tx8[i][0], [a[0], a[1]]);
            p.tx16[i][0] = merge(pre.tx16[i][0], [b[0], b[1] + b[2]]);
            p.tx16[i][1] = merge(pre.tx16[i][1], [b[1], b[2]]);
            p.tx32[i][0] = merge(pre.tx32[i][0], [d[0], d[1] + d[2] + d[3]]);
            p.tx32[i][1] = merge(pre.tx32[i][1], [d[1], d[2] + d[3]]);
            p.tx32[i][2] = merge(pre.tx32[i][2], [d[2], d[3]]);
        }
    }
    for i in 0..3 {
        p.skip[i] = merge(pre.skip[i], c.skip[i]);
    }
    // vettori di moto
    merge_tree(&PARTITION_TREE, &pre.joint, &c.joint, &mut p.joint);
    for k in 0..2 {
        let (o, a, n) = (&mut p.mv[k], &pre.mv[k], &c.mv[k]);
        o.sign = merge(a.sign, n.sign);
        merge_tree(&CLASS_TREE, &a.classes, &n.classes, &mut o.classes);
        o.class0 = merge(a.class0, n.class0);
        for i in 0..10 {
            o.bits[i] = merge(a.bits[i], n.bits[i]);
        }
        for i in 0..2 {
            merge_tree(&PARTITION_TREE, &a.class0_fp[i], &n.class0_fp[i], &mut o.class0_fp[i]);
        }
        merge_tree(&PARTITION_TREE, &a.fp, &n.fp, &mut o.fp);
        if hp {
            o.class0_hp = merge(a.class0_hp, n.class0_hp);
            o.hp = merge(a.hp, n.hp);
        }
    }
}
