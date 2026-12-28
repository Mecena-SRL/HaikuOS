//! Decodificatore VP9, profilo 0 (8 bit, 4:2:0): stessi bit di libvpx. Le colonne di tile e le righe del filtro di anello
//! vanno in parallelo se [`Team`] ha più processori.

mod block;
mod intra;
mod itx;
mod lf;
mod tab;

use crate::bits::Bool;
use crate::{Error::*, Frame, Planes, Pool, Team, R};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use block::{Col, Mi};
use core::cell::UnsafeCell;
use core::sync::atomic::AtomicUsize;
use tab::*;

/// Lettore dell'intestazione non compressa, bit più significativo prima.
struct Bits<'a> {
    d: &'a [u8],
    p: usize,
}

impl Bits<'_> {
    fn f(&mut self, n: u32) -> R<u32> {
        let mut v = 0;
        for _ in 0..n {
            let b = *self.d.get(self.p >> 3).ok_or(Truncated)?;
            v = v << 1 | (b >> (7 - (self.p & 7)) & 1) as u32;
            self.p += 1;
        }
        Ok(v)
    }

    fn b(&mut self) -> R<bool> {
        Ok(self.f(1)? == 1)
    }

    fn s(&mut self, n: u32) -> R<i32> {
        let v = self.f(n)? as i32;
        Ok(if self.b()? { -v } else { v })
    }

    /// Valore con segno presente solo se il flag è 1.
    fn opt(&mut self, n: u32) -> R<i32> {
        Ok(if self.b()? { self.s(n)? } else { 0 })
    }

    fn size(&mut self) -> R<(usize, usize)> {
        Ok((self.f(16)? as usize + 1, self.f(16)? as usize + 1))
    }
}

#[derive(Clone, Default)]
struct Seg {
    on: bool,
    map: bool,
    temporal: bool,
    abs: bool,
    tree: [u8; 7],
    pred: [u8; 3],
    /// Per segmento: qindex, livello del filtro, riferimento, salto.
    feat: [[Option<i32>; 4]; 8],
}

/// Parametri del fotogramma usati dai tile.
struct Hdr {
    intra: bool,
    lossless: bool,
    tx_mode: u8,
    /// 0 regolare, 1 morbido, 2 netto, 3 bilineare, 4 scelto per blocco.
    interp: u8,
    hp: bool,
    /// 0 singolo, 1 composto, 2 scelto per blocco.
    ref_mode: u8,
    fix: u8,
    var: [u8; 2],
    bias: [bool; 4],
    mi_cols: usize,
    mi_rows: usize,
    seg: Seg,
    /// Per segmento e piano (luma, croma): passo DC e AC.
    dq: [[[i32; 2]; 2]; 8],
    use_prev: bool,
    /// Scala dei riferimenti in 1/16384.
    scale: [(i64, i64); 3],
}

#[derive(Clone, Copy)]
struct MvP {
    sign: u8,
    class: [u8; 10],
    c0: u8,
    bits: [u8; 10],
    c0fr: [[u8; 3]; 2],
    fr: [u8; 3],
    c0hp: u8,
    hp: u8,
}

/// Contesto di probabilità (uno dei quattro salvati).
#[derive(Clone)]
struct Probs {
    tx8: [[u8; 1]; 2],
    tx16: [[u8; 2]; 2],
    tx32: [[u8; 3]; 2],
    coef: Coef<u8, 3>,
    skip: [u8; 3],
    inter: [[u8; 3]; 7],
    interp: [[u8; 2]; 4],
    is_inter: [u8; 4],
    comp: [u8; 5],
    single: [[u8; 2]; 5],
    comp_ref: [u8; 5],
    ym: [[u8; 9]; 4],
    uvm: [[u8; 9]; 10],
    part: [[u8; 3]; 16],
    joint: [u8; 3],
    mv: [MvP; 2],
}

impl Default for Probs {
    fn default() -> Self {
        let mv = |class, c0| MvP {
            sign: 128,
            class,
            c0,
            bits: [136, 140, 148, 160, 176, 192, 224, 234, 234, 240],
            c0fr: [[128, 128, 64], [96, 112, 64]],
            fr: [64, 96, 64],
            c0hp: 160,
            hp: 128,
        };
        Probs {
            tx8: [[100], [66]],
            tx16: [[20, 152], [15, 101]],
            tx32: [[3, 136, 37], [5, 52, 13]],
            coef: COEF,
            skip: [192, 128, 64],
            inter: [[2, 173, 34], [7, 145, 85], [7, 166, 63], [7, 94, 66], [8, 64, 46], [17, 81, 31], [25, 29, 30]],
            interp: [[235, 162], [36, 255], [34, 3], [149, 144]],
            is_inter: [9, 102, 187, 225],
            comp: [239, 183, 119, 96, 41],
            single: [[33, 16], [77, 74], [142, 142], [172, 170], [238, 247]],
            comp_ref: [50, 126, 123, 221, 226],
            ym: IF_Y,
            uvm: IF_UV,
            part: PART,
            joint: [32, 64, 96],
            mv: [mv([224, 144, 192, 168, 192, 176, 192, 198, 198, 245], 216), mv([216, 128, 176, 160, 176, 176, 192, 198, 198, 208], 208)],
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct MvC {
    sign: [u32; 2],
    class: [u32; 11],
    c0: [u32; 2],
    bits: [[u32; 2]; 10],
    c0fr: [[u32; 4]; 2],
    fr: [u32; 4],
    c0hp: [u32; 2],
    hp: [u32; 2],
}

/// Conteggi dei simboli per l'adattamento all'indietro: solo `u32`, così due si sommano come elenchi.
#[repr(C)]
#[derive(Default)]
struct Counts {
    part: [[u32; 4]; 16],
    skip: [[u32; 2]; 3],
    is_inter: [[u32; 2]; 4],
    tx8: [[u32; 2]; 2],
    tx16: [[u32; 3]; 2],
    tx32: [[u32; 4]; 2],
    ym: [[u32; 10]; 4],
    uvm: [[u32; 10]; 10],
    comp: [[u32; 2]; 5],
    comp_ref: [[u32; 2]; 5],
    single: [[[u32; 2]; 2]; 5],
    interp: [[u32; 3]; 4],
    inter: [[u32; 4]; 7],
    joint: [u32; 4],
    mv: [MvC; 2],
    coef: Coef<u32, 4>,
    eob: [[[[[u32; 6]; 6]; 2]; 2]; 4],
}

impl Counts {
    fn all(&mut self) -> &mut [u32] {
        // SAFETY: `repr(C)` di soli `u32`: nessun buco.
        unsafe { core::slice::from_raw_parts_mut((self as *mut Self).cast(), size_of::<Self>() / 4) }
    }
}

/// Elenco scritto da più processori insieme, ognuno nella sua parte (la sua colonna di tile).
struct Shared<'a, T>(&'a [UnsafeCell<T>]);

// SAFETY: chi scrive promette (`put`, `of`) di essere il solo a toccare quell'elemento in quel momento.
unsafe impl<T: Send + Sync> Sync for Shared<'_, T> {}

impl<'a, T> Shared<'a, T> {
    fn new(v: &'a mut [T]) -> Self {
        // SAFETY: `UnsafeCell<T>` ha la stessa forma di `T` e il prestito è esclusivo.
        Shared(unsafe { &*(v as *mut [T] as *const [UnsafeCell<T>]) })
    }

    /// Elemento già scritto, che nessuno cambia più finché si guarda.
    #[inline(always)]
    fn at(&self, i: usize) -> &'a T {
        // SAFETY: un tile legge solo celle della sua colonna, già finite; il filtro solo a tile finiti.
        unsafe { &*self.0[i].get() }
    }

    /// Un tratto da scrivere.
    ///
    /// # Safety
    /// Nessun altro lo deve leggere o scrivere finché si usa.
    #[inline(always)]
    #[allow(clippy::mut_from_ref)]
    unsafe fn of(&self, r: core::ops::Range<usize>) -> &'a mut [T] {
        let s = &self.0[r];
        core::slice::from_raw_parts_mut(s.as_ptr() as *mut T, s.len())
    }
}

/// Quello che i tile di un fotogramma leggono, e le griglie e i piani che scrivono.
struct Pic<'a> {
    h: Hdr,
    p: &'a Probs,
    f: Planes<'a>,
    refs: [Option<&'a Frame>; 3],
    /// Per ogni cella 8×8 l'indice della prima cella del suo blocco; lì in `mi` c'è la descrizione del blocco.
    own: Shared<'a, u32>,
    mi: Shared<'a, Mi>,
    seg: Shared<'a, u8>,
    /// Lo stesso, del fotogramma prima.
    pown: &'a [u32],
    pmi: &'a [Mi],
    pseg: &'a [u8],
    /// Dati dei tile, riga per riga; per ogni riga di superblocchi dove comincia una riga di tile, il numero del suo primo tile.
    tiles: Vec<&'a [u8]>,
    start: Vec<Option<usize>>,
}

/// Decodificatore di un flusso VP9: un pacchetto (anche superframe) per chiamata, in ordine.
pub struct Decoder {
    max: usize,
    pub(crate) pool: Pool,
    refs: [Option<Arc<Frame>>; 8],
    ctx: Box<[Probs; 4]>,
    seg: Seg,
    lf_ref: [i32; 4],
    lf_mode: [i32; 2],
    own: [Vec<u32>; 2],
    mi: [Vec<Mi>; 2],
    segs: [Vec<u8>; 2],
    w: usize,
    h: usize,
    bt709: bool,
    full: bool,
    last_show: bool,
    last_intra_only: bool,
    last_key: bool,
}

fn merge(pre: u8, c: [u32; 2], sat: u32, upd: u32) -> u8 {
    let den = c[0] + c[1];
    if den == 0 {
        return pre;
    }
    let p = ((c[0] as u64 * 256 + (den as u64 >> 1)) / den as u64).clamp(1, 255) as u32;
    let f = upd * den.min(sat) / sat;
    ((pre as u32 * (256 - f) + p * f + 128) >> 8) as u8
}

fn mrg(pre: u8, c: [u32; 2]) -> u8 {
    merge(pre, c, 20, 128)
}

/// Adatta le probabilità di un albero dai conteggi delle foglie; ritorna il totale.
fn tree(t: &[i8], i: usize, pre: &[u8], c: &[u32], out: &mut [u8]) -> u32 {
    let mut side = |k: i8| if k <= 0 { c[-k as usize] } else { tree(t, k as usize, pre, c, out) };
    let (l, r) = (side(t[i]), side(t[i + 1]));
    out[i >> 1] = mrg(pre[i >> 1], [l, r]);
    l + r
}

/// Aggiornamento differenziale di una probabilità (diff_update_prob).
fn upd(b: &mut Bool, p: &mut u8) {
    if !b.read(252) {
        return;
    }
    let v = if !b.bit() {
        b.lit(4)
    } else if !b.bit() {
        b.lit(4) + 16
    } else if !b.bit() {
        b.lit(5) + 32
    } else {
        let v = b.lit(7);
        (if v < 65 { v } else { (v << 1) - 65 + b.bit() as u32 }) + 64
    };
    let v = INV_MAP[(v as usize).min(254)] as i32;
    let m = *p as i32 - 1;
    let rc = |v: i32, m: i32| {
        if v > 2 * m {
            v
        } else if v & 1 == 1 {
            m - ((v + 1) >> 1)
        } else {
            m + (v >> 1)
        }
    };
    *p = (if m << 1 <= 255 { 1 + rc(v, m) } else { 255 - rc(v, 254 - m) }) as u8;
}

fn upd_all(b: &mut Bool, p: &mut [u8]) {
    p.iter_mut().for_each(|p| upd(b, p));
}

fn upd_mv(b: &mut Bool, p: &mut [u8]) {
    for p in p {
        if b.read(252) {
            *p = (b.lit(7) << 1 | 1) as u8;
        }
    }
}

/// Divide un superframe nei suoi fotogrammi (indice in coda).
fn frames(d: &[u8]) -> R<Vec<&[u8]>> {
    let m = *d.last().ok_or(Truncated)?;
    let (n, sz) = ((m & 7) as usize + 1, ((m >> 3) & 3) as usize + 1);
    let ix = 2 + sz * n;
    if m & 0xe0 != 0xc0 || d.len() < ix || d[d.len() - ix] != m {
        return Ok(vec![d]);
    }
    let (mut o, mut v) = (0, Vec::new());
    for i in 0..n {
        let s = d[d.len() - ix + 1 + i * sz..][..sz].iter().rev().fold(0, |v, &b| v << 8 | b as usize);
        v.push(d.get(o..o + s).filter(|_| o + s <= d.len() - ix).ok_or(Corrupt)?);
        o += s;
    }
    Ok(v)
}

impl Decoder {
    /// Fotogrammi fino a `max` pixel.
    pub fn new(max: usize) -> Self {
        Decoder {
            max,
            pool: Pool::default(),
            refs: Default::default(),
            ctx: Box::new(core::array::from_fn(|_| Probs::default())),
            seg: Seg::default(),
            lf_ref: [1, 0, -1, -1],
            lf_mode: [0, 0],
            own: Default::default(),
            mi: Default::default(),
            segs: Default::default(),
            w: 0,
            h: 0,
            bt709: false,
            full: false,
            last_show: false,
            last_intra_only: false,
            last_key: false,
        }
    }

    /// Decodifica un pacchetto; l'ultimo fotogramma da mostrare, se ce n'è uno.
    pub fn decode(&mut self, d: &[u8], team: &dyn Team) -> R<Option<Arc<Frame>>> {
        let mut out = None;
        for f in frames(d)?.into_iter().filter(|f| !f.is_empty()) {
            out = self.frame(f, team)?.or(out);
        }
        Ok(out)
    }

    fn frame(&mut self, d: &[u8], team: &dyn Team) -> R<Option<Arc<Frame>>> {
        let mut b = Bits { d, p: 0 };
        if b.f(2)? != 2 {
            return Err(Corrupt);
        }
        let profile = b.f(1)? | b.f(1)? << 1;
        if profile != 0 {
            return Err(Unsupported);
        }
        if b.b()? {
            return Ok(Some(self.refs[b.f(3)? as usize].clone().ok_or(Corrupt)?));
        }
        let key = !b.b()?;
        let show = b.b()?;
        let er = b.b()?;
        let sync = |b: &mut Bits| if b.f(24)? == 0x49_83_42 { Ok(()) } else { Err(Corrupt) };
        let (mut intra_only, mut reset, mut hp, mut interp) = (false, 0, false, 0);
        let (mut ri, mut bias) = ([0usize; 3], [false; 4]);
        let mut cs = None;
        let (refresh, (w, h)) = if key {
            sync(&mut b)?;
            cs = Some((b.f(3)?, b.b()?));
            (0xff, b.size()?)
        } else {
            intra_only = !show && b.b()?;
            if !er {
                reset = b.f(2)?;
            }
            if intra_only {
                sync(&mut b)?;
                (b.f(8)?, b.size()?)
            } else {
                let refresh = b.f(8)?;
                for i in 0..3 {
                    ri[i] = b.f(3)? as usize;
                    bias[i + 1] = b.b()?;
                }
                let mut s = None;
                for &i in &ri {
                    if b.b()? {
                        let f = self.refs[i].as_ref().ok_or(Corrupt)?;
                        s = Some((f.w, f.h));
                        break;
                    }
                }
                (refresh, s.map_or_else(|| b.size(), Ok)?)
            }
        };
        if let Some((cs, full)) = cs {
            // 7 = RGB, che il profilo 0 non ha; 0 = non detto: alta definizione BT.709, il resto BT.601.
            if cs == 7 {
                return Err(Unsupported);
            }
            (self.bt709, self.full) = (cs == 2 || cs == 0 && h >= 720, full);
        }
        if b.b()? {
            b.f(32)?;
        }
        if !key && !intra_only {
            hp = b.b()?;
            interp = if b.b()? { 4 } else { [1, 0, 2, 3][b.f(2)? as usize] };
        }
        if w * h > self.max {
            return Err(TooLarge);
        }
        let (mi_cols, mi_rows) = (w.div_ceil(8), h.div_ceil(8));
        let n = mi_cols * mi_rows;
        let same = (w, h) == (self.w, self.h);
        if !same {
            self.pool.ask(n * (2 * size_of::<Mi>() + 10))?;
            self.own = [vec![0; n], vec![0; n]];
            self.mi = [vec![Mi::default(); n], vec![Mi::default(); n]];
            self.segs = [vec![0; n], vec![0; n]];
            (self.w, self.h) = (w, h);
        }
        let (refresh_ctx, parallel) = if er { (false, true) } else { (b.b()?, b.b()?) };
        let mut ci = b.f(2)? as usize;
        let intra = key || intra_only;
        if intra || er {
            self.seg.feat = Default::default();
            self.seg.abs = false;
            self.segs[0].fill(0);
            (self.lf_ref, self.lf_mode) = ([1, 0, -1, -1], [0, 0]);
            if key || er || reset == 3 {
                *self.ctx = core::array::from_fn(|_| Probs::default());
            } else if reset == 2 {
                self.ctx[ci] = Probs::default();
            }
            bias = [false; 4];
            ci = 0;
        }
        // filtro di anello
        let lvl = b.f(6)? as i32;
        let sharp = b.f(3)? as i32;
        let delta = b.b()?;
        if delta && b.b()? {
            for v in self.lf_ref.iter_mut().chain(self.lf_mode.iter_mut()) {
                if b.b()? {
                    *v = b.s(6)?;
                }
            }
        }
        // quantizzatori
        let q = b.f(8)? as i32;
        let (ydc, uvdc, uvac) = (b.opt(4)?, b.opt(4)?, b.opt(4)?);
        let lossless = q == 0 && ydc == 0 && uvdc == 0 && uvac == 0;
        // segmentazione
        let s = &mut self.seg;
        (s.on, s.map) = (b.b()?, false);
        if s.on {
            s.map = b.b()?;
            let p8 = |b: &mut Bits| -> R<u8> { Ok(if b.b()? { b.f(8)? as u8 } else { 255 }) };
            if s.map {
                for p in &mut s.tree {
                    *p = p8(&mut b)?;
                }
                s.temporal = b.b()?;
                for p in &mut s.pred {
                    *p = if s.temporal { p8(&mut b)? } else { 255 };
                }
            }
            if b.b()? {
                s.abs = b.b()?;
                for f in &mut s.feat {
                    for (k, f) in f.iter_mut().enumerate() {
                        *f = None;
                        if b.b()? {
                            let v = b.f([8, 6, 2, 0][k])? as i32;
                            *f = Some(if k < 2 && b.b()? { -v } else { v });
                        }
                    }
                }
            }
        }
        let seg = s.clone();
        // tile
        let sb = mi_cols.div_ceil(8);
        let (mut lo, mut hi) = (0, 1);
        while (64 << lo) < sb {
            lo += 1;
        }
        while (sb >> hi) >= 4 {
            hi += 1;
        }
        let mut tcl = lo;
        while tcl < hi - 1 && b.b()? {
            tcl += 1;
        }
        let trl = if b.b()? { 1 + b.f(1)? } else { 0 };
        let hs = b.f(16)? as usize;
        if hs == 0 {
            return Err(Corrupt);
        }
        let start = b.p.div_ceil(8);
        let ch = d.get(start..start + hs).ok_or(Truncated)?;

        // intestazione compressa
        let mut p = self.ctx[ci].clone();
        let mut bd = Bool::new(ch);
        if bd.bit() {
            return Err(Corrupt);
        }
        let tx_mode = match lossless {
            true => 0,
            _ => match bd.lit(2) as u8 {
                3 => 3 + bd.bit() as u8,
                t => t,
            },
        };
        if tx_mode == 4 {
            p.tx8.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.tx16.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.tx32.iter_mut().for_each(|p| upd_all(&mut bd, p));
        }
        for t in &mut p.coef[..=(tx_mode.min(3) as usize)] {
            if bd.bit() {
                for (k, c) in t.iter_mut().flatten().flatten().enumerate() {
                    let nc = if k % 6 == 0 { 3 } else { 6 };
                    c[..nc].iter_mut().for_each(|p| upd_all(&mut bd, p));
                }
            }
        }
        upd_all(&mut bd, &mut p.skip);
        let (mut ref_mode, mut fix, mut var) = (0, 0, [0, 0]);
        if !intra {
            p.inter.iter_mut().for_each(|p| upd_all(&mut bd, p));
            if interp == 4 {
                p.interp.iter_mut().for_each(|p| upd_all(&mut bd, p));
            }
            upd_all(&mut bd, &mut p.is_inter);
            if bias[2] != bias[1] || bias[3] != bias[1] {
                ref_mode = if !bd.bit() { 0 } else { 1 + bd.bit() as u8 };
                (fix, var) = if bias[1] == bias[2] {
                    (3, [1, 2])
                } else if bias[1] == bias[3] {
                    (2, [1, 3])
                } else {
                    (1, [2, 3])
                };
            }
            if ref_mode == 2 {
                upd_all(&mut bd, &mut p.comp);
            }
            if ref_mode != 1 {
                p.single.iter_mut().for_each(|p| upd_all(&mut bd, p));
            }
            if ref_mode != 0 {
                upd_all(&mut bd, &mut p.comp_ref);
            }
            p.ym.iter_mut().for_each(|p| upd_all(&mut bd, p));
            p.part.iter_mut().for_each(|p| upd_all(&mut bd, p));
            upd_mv(&mut bd, &mut p.joint);
            for m in &mut p.mv {
                upd_mv(&mut bd, core::slice::from_mut(&mut m.sign));
                upd_mv(&mut bd, &mut m.class);
                upd_mv(&mut bd, core::slice::from_mut(&mut m.c0));
                upd_mv(&mut bd, &mut m.bits);
            }
            for m in &mut p.mv {
                m.c0fr.iter_mut().for_each(|p| upd_mv(&mut bd, p));
                upd_mv(&mut bd, &mut m.fr);
            }
            if hp {
                for m in &mut p.mv {
                    upd_mv(&mut bd, core::slice::from_mut(&mut m.c0hp));
                    upd_mv(&mut bd, core::slice::from_mut(&mut m.hp));
                }
            }
        }

        // riferimenti e scale
        let mut refs: [Option<&Frame>; 3] = [None; 3];
        let mut scale = [(0, 0); 3];
        if !intra {
            for i in 0..3 {
                let f = self.refs[ri[i]].as_deref().ok_or(Corrupt)?;
                if 2 * w >= f.w && 2 * h >= f.h && w <= 16 * f.w && h <= 16 * f.h {
                    refs[i] = Some(f);
                    scale[i] = (((f.w as i64) << 14) / w as i64, ((f.h as i64) << 14) / h as i64);
                }
            }
            if refs.iter().all(|r| r.is_none()) {
                return Err(Corrupt);
            }
        }
        let dq = core::array::from_fn(|i| {
            let qi = match seg.feat[i][0].filter(|_| seg.on) {
                Some(v) => if seg.abs { v } else { q + v }.clamp(0, 255),
                None => q,
            };
            let g = |t: &[i16; 256], dl: i32| t[(qi + dl).clamp(0, 255) as usize] as i32;
            [[g(&DC_Q, ydc), g(&AC_Q, 0)], [g(&DC_Q, uvdc), g(&AC_Q, uvac)]]
        });
        let lv = (lvl > 0).then(|| lf::Levels::new(lvl, sharp, delta.then_some((self.lf_ref, self.lf_mode)), &seg));
        let use_prev = !er && same && !self.last_intra_only && self.last_show && !self.last_key;
        let hdr = Hdr { intra, lossless, tx_mode, interp, hp, ref_mode, fix, var, bias, mi_cols, mi_rows, seg, dq, use_prev, scale };

        // dati dei tile
        let off = |i: usize, l: u32, n: usize| (((i * n.div_ceil(8)) >> l) << 3).min(n);
        let (nc, nr) = (1usize << tcl, 1usize << trl);
        let mut data = &d[start + hs..];
        let mut tiles = Vec::with_capacity(nc * nr);
        for i in 1..=nc * nr {
            let mut n = data.len();
            if i < nc * nr {
                let (s, r) = data.split_first_chunk::<4>().ok_or(Truncated)?;
                (n, data) = (u32::from_be_bytes(*s) as usize, r);
            }
            let (t, r) = data.split_at_checked(n).ok_or(Truncated)?;
            tiles.push(t);
            data = r;
        }
        let rows = mi_rows.div_ceil(8);
        let mut start = vec![None; rows];
        for t in 0..nr {
            if off(t, trl, mi_rows) < off(t + 1, trl, mi_rows) {
                start[off(t, trl, mi_rows) / 8] = Some(t * nc);
            }
        }

        let mut cur = self.pool.take(w, h, 64)?;
        let mut cnt;
        {
            let f = Arc::get_mut(&mut cur).ok_or(Corrupt)?;
            (f.bt709, f.full) = (self.bt709, self.full);
            let ([own, pown], [mi, pmi]) = (&mut self.own, &mut self.mi);
            let [pseg, seg] = &mut self.segs;
            let pic = Pic { h: hdr, p: &p, f: Planes::new(f), refs, own: Shared::new(own), mi: Shared::new(mi), seg: Shared::new(seg), pown, pmi, pseg, tiles, start };
            let mut cols: Vec<Box<Col>> = (0..nc).map(|c| Col::new(c, off(c, tcl, mi_cols), off(c + 1, tcl, mi_cols))).collect();
            if team.cores() > 1 {
                let all = Shared::new(&mut cols);
                team.each(nc, &|i| {
                    // SAFETY: ogni colonna di tile va a un lavoro solo.
                    let c = unsafe { &mut all.of(i..i + 1)[0] };
                    (0..rows).for_each(|r| c.row(&pic, r));
                });
                if let Some(lv) = &lv {
                    let done: Vec<AtomicUsize> = (0..rows).map(|_| AtomicUsize::new(0)).collect();
                    team.each(rows, &|r| lf::row(&pic, lv, r, &done));
                }
            } else {
                // Il filtro segue di una riga: ai tile servono i pixel sopra non ancora filtrati.
                let done: Vec<AtomicUsize> = (0..rows).map(|_| AtomicUsize::new(0)).collect();
                for r in 0..=rows {
                    if r < rows {
                        cols.iter_mut().for_each(|c| c.row(&pic, r));
                    }
                    if let Some(lv) = lv.as_ref().filter(|_| r > 0) {
                        lf::row(&pic, lv, r - 1, &done);
                    }
                }
            }
            if cols.iter().any(|c| c.bad) {
                return Err(Corrupt);
            }
            let mut it = cols.into_iter().map(|c| c.cnt);
            cnt = it.next().ok_or(Corrupt)?;
            for mut c in it {
                cnt.all().iter_mut().zip(c.all()).for_each(|(a, b)| *a += *b);
            }
            if pic.h.seg.on && pic.h.seg.map {
                self.segs.swap(0, 1);
            }
        }

        if !er && !parallel {
            let sat = if !intra && self.last_key { 128 } else { 112 };
            adapt(&mut p, &self.ctx[ci], &cnt, sat, intra, interp == 4, tx_mode == 4, hp);
        }
        if refresh_ctx {
            self.ctx[ci] = p;
        }
        self.pool.put(&cur);
        for (i, r) in self.refs.iter_mut().enumerate() {
            if refresh >> i & 1 == 1 {
                *r = Some(cur.clone());
            }
        }
        self.own.swap(0, 1);
        self.mi.swap(0, 1);
        (self.last_show, self.last_intra_only, self.last_key) = (show, intra_only, key);
        Ok(show.then_some(cur))
    }
}

/// Adattamento delle probabilità dai simboli contati nel fotogramma.
#[allow(clippy::too_many_arguments)]
fn adapt(p: &mut Probs, pre: &Probs, cnt: &Counts, up: u32, intra: bool, interp: bool, tx: bool, hp: bool) {
    let pc = p.coef.as_flattened_mut().as_flattened_mut().as_flattened_mut().as_flattened_mut();
    let qc = pre.coef.as_flattened().as_flattened().as_flattened().as_flattened();
    let cc = cnt.coef.as_flattened().as_flattened().as_flattened().as_flattened();
    let ec = cnt.eob.as_flattened().as_flattened().as_flattened().as_flattened();
    for (((p, q), c), &e) in pc.iter_mut().zip(qc).zip(cc).zip(ec) {
        for (m, br) in [[c[3], e.wrapping_sub(c[3])], [c[0], c[1] + c[2]], [c[1], c[2]]].into_iter().enumerate() {
            p[m] = merge(q[m], br, 24, up);
        }
    }
    if intra {
        return;
    }
    for i in 0..4 {
        p.is_inter[i] = mrg(pre.is_inter[i], cnt.is_inter[i]);
        tree(&INTRA_TREE, 0, &pre.ym[i], &cnt.ym[i], &mut p.ym[i]);
        if interp {
            tree(&INTERP_TREE, 0, &pre.interp[i], &cnt.interp[i], &mut p.interp[i]);
        }
    }
    for i in 0..5 {
        p.comp[i] = mrg(pre.comp[i], cnt.comp[i]);
        p.comp_ref[i] = mrg(pre.comp_ref[i], cnt.comp_ref[i]);
        for j in 0..2 {
            p.single[i][j] = mrg(pre.single[i][j], cnt.single[i][j]);
        }
    }
    for i in 0..7 {
        tree(&INTER_TREE, 0, &pre.inter[i], &cnt.inter[i], &mut p.inter[i]);
    }
    for i in 0..10 {
        tree(&INTRA_TREE, 0, &pre.uvm[i], &cnt.uvm[i], &mut p.uvm[i]);
    }
    for i in 0..16 {
        tree(&PART_TREE, 0, &pre.part[i], &cnt.part[i], &mut p.part[i]);
    }
    if tx {
        for i in 0..2 {
            tree(TX_TREE[1], 0, &pre.tx8[i], &cnt.tx8[i], &mut p.tx8[i]);
            tree(TX_TREE[2], 0, &pre.tx16[i], &cnt.tx16[i], &mut p.tx16[i]);
            tree(TX_TREE[3], 0, &pre.tx32[i], &cnt.tx32[i], &mut p.tx32[i]);
        }
    }
    for i in 0..3 {
        p.skip[i] = mrg(pre.skip[i], cnt.skip[i]);
    }
    tree(&JOINT_TREE, 0, &pre.joint, &cnt.joint, &mut p.joint);
    for ((m, q), c) in p.mv.iter_mut().zip(&pre.mv).zip(&cnt.mv) {
        m.sign = mrg(q.sign, c.sign);
        tree(&CLASS_TREE, 0, &q.class, &c.class, &mut m.class);
        m.c0 = mrg(q.c0, c.c0);
        for j in 0..10 {
            m.bits[j] = mrg(q.bits[j], c.bits[j]);
        }
        for j in 0..2 {
            tree(&FR_TREE, 0, &q.c0fr[j], &c.c0fr[j], &mut m.c0fr[j]);
        }
        tree(&FR_TREE, 0, &q.fr, &c.fr, &mut m.fr);
        if hp {
            m.c0hp = mrg(q.c0hp, c.c0hp);
            m.hp = mrg(q.hp, c.hp);
        }
    }
}
