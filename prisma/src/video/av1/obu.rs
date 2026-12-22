//! OBU: intestazioni di sequenza e di fotogramma (sezioni 5.5, 5.9 e 7.8 della specifica).
use super::Slot;
use crate::{Error, Result};
use alloc::vec::Vec;

pub const KEY: u8 = 0;
pub const INTER: u8 = 1;
pub const INTRA_ONLY: u8 = 2;
pub const SWITCH: u8 = 3;

/// Lettore di bit dell'intestazione in chiaro.
pub struct Bits<'a> {
    pub d: &'a [u8],
    pub pos: usize,
}

impl Bits<'_> {
    pub fn u(&mut self, n: u32) -> Result<u32> {
        let mut v = 0;
        for _ in 0..n {
            let b = *self.d.get(self.pos >> 3).ok_or(Error::Eof)?;
            v = v << 1 | (b >> (7 - (self.pos & 7)) & 1) as u32;
            self.pos += 1;
        }
        Ok(v)
    }
    pub fn bit(&mut self) -> Result<bool> {
        Ok(self.u(1)? != 0)
    }
    /// Intero con segno di `n` bit in complemento a due.
    fn su(&mut self, n: u32) -> Result<i32> {
        let v = self.u(n)? as i32;
        Ok(if v >> (n - 1) & 1 != 0 { v - (1 << n) } else { v })
    }
    /// Valore uniforme in `0..n`.
    fn ns(&mut self, n: u32) -> Result<u32> {
        let w = 32 - n.leading_zeros();
        let m = (1u32 << w) - n;
        let v = self.u(w - 1)?;
        Ok(if v < m { v } else { (v << 1) - m + self.u(1)? })
    }
    fn uvlc(&mut self) -> Result<()> {
        let mut z = 0;
        while !self.bit()? {
            z += 1;
        }
        if z < 32 {
            self.u(z)?;
        }
        Ok(())
    }
    pub fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

#[derive(Clone, PartialEq)]
pub struct Seq {
    pub profile: u8,
    reduced: bool,
    pub op_idc: u32,
    size_bits: (u32, u32),
    pub max: (usize, usize),
    /// Lunghezza della differenza e del numero di fotogramma.
    ids: Option<(u32, u32)>,
    pub sb128: bool,
    pub filter_intra: bool,
    pub intra_edge: bool,
    pub interintra: bool,
    pub masked: bool,
    warped: bool,
    pub dual_filter: bool,
    /// Zero: niente ordine d'uscita.
    pub hint_bits: u32,
    pub jnt: bool,
    ref_mvs: bool,
    force_sct: u32,
    force_imv: u32,
    superres: bool,
    cdef: bool,
    restoration: bool,
    pub bd: u32,
    pub mono: bool,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full: bool,
    pub ssx: usize,
    pub ssy: usize,
    sep_uv: bool,
    grain: bool,
    /// Modello del decoder: bit di presentazione (se l'intervallo non è fisso) e di rimozione.
    present_bits: Option<u32>,
    removal_bits: Option<u32>,
    ops: Vec<(u32, bool)>,
}

impl Seq {
    pub fn parse(d: &[u8]) -> Result<Seq> {
        let b = &mut Bits { d, pos: 0 };
        let profile = b.u(3)? as u8;
        if profile > 2 {
            return Err(Error::Unsupported);
        }
        b.bit()?;
        let reduced = b.bit()?;
        let mut ops = Vec::new();
        let (mut present_bits, mut removal_bits) = (None, None);
        if reduced {
            b.u(5)?;
            ops.push((0, false));
        } else {
            let mut delay = None;
            if b.bit()? {
                b.u(32)?;
                b.u(32)?;
                let equal = b.bit()?;
                if equal {
                    b.uvlc()?;
                }
                if b.bit()? {
                    delay = Some(b.u(5)? + 1);
                    b.u(32)?;
                    removal_bits = Some(b.u(5)? + 1);
                    let p = b.u(5)? + 1;
                    if !equal {
                        present_bits = Some(p);
                    }
                }
            }
            let display = b.bit()?;
            for _ in 0..=b.u(5)? {
                let idc = b.u(12)?;
                if b.u(5)? > 7 {
                    b.bit()?;
                }
                let mut model = false;
                if let Some(n) = delay {
                    model = b.bit()?;
                    if model {
                        b.u(n)?;
                        b.u(n)?;
                        b.bit()?;
                    }
                }
                if display && b.bit()? {
                    b.u(4)?;
                }
                ops.push((idc, model));
            }
        }
        let size_bits = (b.u(4)? + 1, 0);
        let size_bits = (size_bits.0, b.u(4)? + 1);
        let max = (b.u(size_bits.0)? as usize + 1, b.u(size_bits.1)? as usize + 1);
        let mut ids = None;
        if !reduced && b.bit()? {
            let n = b.u(4)? + 2;
            ids = Some((n, n + b.u(3)? + 1));
        }
        let sb128 = b.bit()?;
        let filter_intra = b.bit()?;
        let intra_edge = b.bit()?;
        let mut s = Seq {
            profile,
            reduced,
            op_idc: ops[0].0,
            size_bits,
            max,
            ids,
            sb128,
            filter_intra,
            intra_edge,
            interintra: false,
            masked: false,
            warped: false,
            dual_filter: false,
            hint_bits: 0,
            jnt: false,
            ref_mvs: false,
            force_sct: 2,
            force_imv: 2,
            superres: false,
            cdef: false,
            restoration: false,
            bd: 8,
            mono: false,
            primaries: 2,
            transfer: 2,
            matrix: 2,
            full: false,
            ssx: 1,
            ssy: 1,
            sep_uv: false,
            grain: false,
            present_bits,
            removal_bits,
            ops,
        };
        if !reduced {
            s.interintra = b.bit()?;
            s.masked = b.bit()?;
            s.warped = b.bit()?;
            s.dual_filter = b.bit()?;
            let order = b.bit()?;
            if order {
                s.jnt = b.bit()?;
                s.ref_mvs = b.bit()?;
            }
            s.force_sct = if b.bit()? { 2 } else { b.u(1)? };
            if s.force_sct > 0 {
                s.force_imv = if b.bit()? { 2 } else { b.u(1)? };
            }
            if order {
                s.hint_bits = b.u(3)? + 1;
            }
        }
        s.superres = b.bit()?;
        s.cdef = b.bit()?;
        s.restoration = b.bit()?;
        // Colore.
        let high = b.bit()?;
        s.bd = if profile == 2 && high && b.bit()? { 12 } else { 8 + 2 * high as u32 };
        s.mono = profile != 1 && b.bit()?;
        if b.bit()? {
            s.primaries = b.u(8)? as u8;
            s.transfer = b.u(8)? as u8;
            s.matrix = b.u(8)? as u8;
        }
        if s.mono {
            s.full = b.bit()?;
        } else {
            if (s.primaries, s.transfer, s.matrix) == (1, 13, 0) {
                s.full = true;
                (s.ssx, s.ssy) = (0, 0);
            } else {
                s.full = b.bit()?;
                match profile {
                    0 => {}
                    1 => (s.ssx, s.ssy) = (0, 0),
                    _ if s.bd == 12 => {
                        s.ssx = b.u(1)? as usize;
                        s.ssy = if s.ssx != 0 { b.u(1)? as usize } else { 0 };
                    }
                    _ => s.ssy = 0,
                }
                if s.ssx & s.ssy != 0 {
                    b.u(2)?;
                }
            }
            s.sep_uv = b.bit()?;
        }
        s.grain = b.bit()?;
        Ok(s)
    }

    /// Distanza con segno fra due posizioni d'uscita.
    pub fn dist(&self, a: u32, b: u32) -> i32 {
        if self.hint_bits == 0 {
            return 0;
        }
        let d = a as i32 - b as i32;
        let m = 1 << (self.hint_bits - 1);
        (d & (m - 1)) - (d & m)
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Seg {
    pub on: bool,
    pub update_map: bool,
    pub temporal: bool,
    /// Per segmento: quantizzatore, 4 livelli di filtro, riferimento, salto, moto globale.
    pub data: [[Option<i16>; 8]; 8],
    pub pre_skip: bool,
    pub last: u8,
}

#[derive(Clone, Default)]
pub struct Grain {
    pub seed: u16,
    pub y: Vec<(u8, u8)>,
    pub cfl: bool,
    pub uv: [Vec<(u8, u8)>; 2],
    pub scaling: u32,
    pub lag: usize,
    pub ar_y: [i8; 24],
    pub ar_uv: [[i8; 25]; 2],
    pub ar_shift: u32,
    pub scale_shift: u32,
    /// Per croma: peso proprio, peso della luma, scarto.
    pub mult: [[i32; 3]; 2],
    pub overlap: bool,
    pub clip: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lr {
    None,
    Switchable,
    Wiener,
    Sgr,
}

pub type Gm = [i32; 6];
pub const GM_ID: Gm = [0, 0, 1 << 16, 0, 0, 1 << 16];

#[derive(Clone)]
pub struct Hdr {
    pub kind: u8,
    pub intra: bool,
    pub show: bool,
    pub showable: bool,
    pub error_res: bool,
    pub no_cdf_update: bool,
    pub sct: bool,
    pub int_mv: bool,
    pub id: u32,
    pub hint: u32,
    pub primary: u8,
    pub refresh: u8,
    /// Riferimenti da ricreare grigi perché perduti (modo resistente agli errori).
    pub lost: [Option<u32>; 8],
    pub up_w: usize,
    pub w: usize,
    pub h: usize,
    pub denom: usize,
    pub render: (usize, usize),
    pub mi_cols: usize,
    pub mi_rows: usize,
    pub intrabc: bool,
    pub refs: [u8; 7],
    pub hp: bool,
    /// 4: scelto per blocco.
    pub filter: u8,
    pub motion_switch: bool,
    pub ref_mvs: bool,
    /// Ordine d'uscita dei riferimenti 1..=7.
    pub hints: [u32; 8],
    pub sign_bias: [bool; 8],
    pub no_end_update: bool,
    pub cols: Vec<usize>,
    pub rows: Vec<usize>,
    pub tile_bits: u32,
    pub ctx_tile: usize,
    pub tile_size_bytes: usize,
    pub q_idx: i32,
    /// Y DC, U DC, U AC, V DC, V AC.
    pub dq: [i32; 5],
    pub qm: Option<[u8; 3]>,
    pub seg: Seg,
    pub delta_q: Option<u32>,
    pub delta_lf: Option<(u32, bool)>,
    pub lossless: [bool; 8],
    pub coded_lossless: bool,
    pub lf: [u8; 4],
    pub sharp: u8,
    pub lf_delta: bool,
    pub ref_delta: [i8; 8],
    pub mode_delta: [i8; 2],
    pub cdef_on: bool,
    pub cdef_damping: i32,
    pub cdef_bits: u32,
    /// Per indice: primaria e secondaria, luma e croma.
    pub cdef: [[u8; 4]; 8],
    pub lr: [Lr; 3],
    /// Lato (log2) dell'unità di ripristino per piano.
    pub lr_size: [u32; 3],
    pub tx_select: bool,
    pub ref_select: bool,
    pub skip_mode: Option<[i8; 2]>,
    pub warped: bool,
    pub reduced_tx: bool,
    pub gm_type: [u8; 8],
    pub gm: [Gm; 8],
    pub grain: Option<Grain>,
}

pub const REF_DELTA: [i8; 8] = [1, 0, 0, 0, -1, 0, -1, -1];

fn tile_log2(blk: usize, target: usize) -> u32 {
    let mut k = 0;
    while blk << k < target {
        k += 1;
    }
    k
}

fn subexp(b: &mut Bits, n: i32) -> Result<i32> {
    let (mut i, mut mk) = (0, 0);
    loop {
        let b2 = if i > 0 { 2 + i } else { 3 };
        let a = 1 << b2;
        if n <= mk + 3 * a {
            return Ok(b.ns((n - mk) as u32)? as i32 + mk);
        }
        if !b.bit()? {
            return Ok(b.u(b2)? as i32 + mk);
        }
        i += 1;
        mk += a;
    }
}

pub fn recenter(r: i32, v: i32) -> i32 {
    if v > 2 * r {
        v
    } else if v & 1 != 0 {
        r - ((v + 1) >> 1)
    } else {
        r + (v >> 1)
    }
}

fn subexp_ref(b: &mut Bits, low: i32, high: i32, r: i32) -> Result<i32> {
    let (mx, r) = (high - low, r - low);
    let v = subexp(b, mx)?;
    Ok(low + if r << 1 <= mx { recenter(r, v) } else { mx - 1 - recenter(mx - 1 - r, v) })
}

/// Cosa chiede un'intestazione.
pub enum Head {
    /// Mostra un riferimento già pronto.
    Existing(usize),
    Frame(Hdr),
}

struct P<'a, 'b> {
    b: &'a mut Bits<'b>,
    s: &'a Seq,
    slots: &'a [Option<Slot>; 8],
}

impl P<'_, '_> {
    fn slot(&self, i: u32) -> Result<&Hdr> {
        self.slots[i as usize & 7].as_ref().map(|s| &*s.hdr).ok_or(Error::Corrupt)
    }

    fn superres(&mut self, h: &mut Hdr, w: usize) -> Result<()> {
        h.denom = if self.s.superres && self.b.bit()? { self.b.u(3)? as usize + 9 } else { 8 };
        h.up_w = w;
        h.w = (w * 8 + h.denom / 2) / h.denom;
        h.mi_cols = 2 * ((h.w + 7) >> 3);
        h.mi_rows = 2 * ((h.h + 7) >> 3);
        Ok(())
    }

    fn size(&mut self, h: &mut Hdr, over: bool) -> Result<()> {
        let (w, hh) = if over { (self.b.u(self.s.size_bits.0)? as usize + 1, self.b.u(self.s.size_bits.1)? as usize + 1) } else { self.s.max };
        h.h = hh;
        self.superres(h, w)?;
        h.render = if self.b.bit()? { (self.b.u(16)? as usize + 1, self.b.u(16)? as usize + 1) } else { (h.up_w, h.h) };
        Ok(())
    }

    fn delta_q(&mut self) -> Result<i32> {
        if self.b.bit()? {
            self.b.su(7)
        } else {
            Ok(0)
        }
    }

    fn tiles(&mut self, h: &mut Hdr) -> Result<()> {
        let sh = if self.s.sb128 { 5 } else { 4 };
        let sb = |m: usize| (m + (1 << sh) - 1) >> sh;
        let (sc, sr) = (sb(h.mi_cols), sb(h.mi_rows));
        let max_w = 4096 >> (sh + 2);
        let max_area = (4096 * 2304) >> (2 * (sh + 2));
        let min_cols = tile_log2(max_w, sc);
        let min_log = min_cols.max(tile_log2(max_area, sr * sc));
        let (cl, rl);
        if self.b.bit()? {
            let mut grow = |mut k: u32, max: u32| -> Result<u32> {
                while k < max && self.b.bit()? {
                    k += 1;
                }
                Ok(k)
            };
            cl = grow(min_cols, tile_log2(1, sc.min(64)))?;
            rl = grow(min_log.saturating_sub(cl), tile_log2(1, sr.min(64)))?;
            let split = |n: usize, l: u32| (0..n).step_by((n + (1 << l) - 1) >> l).map(|s| s << sh).collect::<Vec<_>>();
            h.cols = split(sc, cl);
            h.rows = split(sr, rl);
        } else {
            let (mut start, mut widest) = (0, 0);
            while start < sc {
                h.cols.push(start << sh);
                let n = self.b.ns((sc - start).min(max_w) as u32)? as usize + 1;
                widest = widest.max(n);
                start += n;
            }
            let area = if min_log > 0 { (sr * sc) >> (min_log + 1) } else { sr * sc };
            let max_h = (area / widest).max(1);
            start = 0;
            while start < sr {
                h.rows.push(start << sh);
                start += self.b.ns((sr - start).min(max_h) as u32)? as usize + 1;
            }
            if h.cols.len() > 64 || h.rows.len() > 64 {
                return Err(Error::Corrupt);
            }
            cl = tile_log2(1, h.cols.len());
            rl = tile_log2(1, h.rows.len());
        }
        h.cols.push(h.mi_cols);
        h.rows.push(h.mi_rows);
        h.tile_bits = cl + rl;
        if h.tile_bits > 0 {
            h.ctx_tile = self.b.u(h.tile_bits)? as usize;
            h.tile_size_bytes = self.b.u(2)? as usize + 1;
        }
        Ok(())
    }

    fn segments(&mut self, h: &mut Hdr) -> Result<()> {
        let b = &mut *self.b;
        let g = &mut h.seg;
        g.on = b.bit()?;
        (g.update_map, g.temporal) = (false, false);
        if g.on {
            let mut data = true;
            if h.primary == 7 {
                g.update_map = true;
            } else {
                g.update_map = b.bit()?;
                g.temporal = g.update_map && b.bit()?;
                data = b.bit()?;
            }
            if data {
                for s in g.data.iter_mut() {
                    for (j, f) in s.iter_mut().enumerate() {
                        *f = None;
                        if b.bit()? {
                            const N: [u32; 8] = [8, 6, 6, 6, 6, 3, 0, 0];
                            const M: [i32; 8] = [255, 63, 63, 63, 63, 7, 0, 0];
                            let v = if j < 5 { b.su(1 + N[j])? } else { b.u(N[j])? as i32 };
                            *f = Some(v.clamp(-M[j], M[j]) as i16);
                        }
                    }
                }
            }
        } else {
            g.data = Default::default();
        }
        g.pre_skip = g.data.iter().any(|s| s[5..].iter().any(|f| f.is_some()));
        g.last = g.data.iter().rposition(|s| s.iter().any(|f| f.is_some())).unwrap_or(0) as u8;
        Ok(())
    }

    fn filters(&mut self, h: &mut Hdr) -> Result<()> {
        let b = &mut *self.b;
        if h.coded_lossless || h.intrabc {
            h.ref_delta = REF_DELTA;
            h.mode_delta = [0; 2];
        } else {
            h.lf[0] = b.u(6)? as u8;
            h.lf[1] = b.u(6)? as u8;
            if !self.s.mono && (h.lf[0] | h.lf[1]) != 0 {
                h.lf[2] = b.u(6)? as u8;
                h.lf[3] = b.u(6)? as u8;
            }
            h.sharp = b.u(3)? as u8;
            h.lf_delta = b.bit()?;
            if h.lf_delta && b.bit()? {
                for d in h.ref_delta.iter_mut().chain(&mut h.mode_delta) {
                    if b.bit()? {
                        *d = b.su(7)? as i8;
                    }
                }
            }
        }
        h.cdef_on = !(h.coded_lossless || h.intrabc || !self.s.cdef);
        if h.cdef_on {
            h.cdef_damping = b.u(2)? as i32 + 3;
            h.cdef_bits = b.u(2)?;
            for c in h.cdef.iter_mut().take(1 << h.cdef_bits) {
                for p in 0..if self.s.mono { 1 } else { 2 } {
                    c[2 * p] = b.u(4)? as u8;
                    let s = b.u(2)? as u8;
                    c[2 * p + 1] = s + (s == 3) as u8;
                }
            }
        }
        if (h.coded_lossless && h.w == h.up_w) || h.intrabc || !self.s.restoration {
            return Ok(());
        }
        let planes = if self.s.mono { 1 } else { 3 };
        for l in h.lr.iter_mut().take(planes) {
            *l = [Lr::None, Lr::Switchable, Lr::Wiener, Lr::Sgr][b.u(2)? as usize];
        }
        if h.lr != [Lr::None; 3] {
            let mut sh = b.u(1)?;
            if self.s.sb128 {
                sh += 1;
            } else if sh != 0 {
                sh += b.u(1)?;
            }
            let uv = if self.s.ssx & self.s.ssy != 0 && h.lr[1..] != [Lr::None; 2] { b.u(1)? } else { 0 };
            h.lr_size = [6 + sh, 6 + sh - uv, 6 + sh - uv];
        }
        Ok(())
    }

    fn skip_mode(&self, h: &Hdr, order: &[u32; 8]) -> Option<[i8; 2]> {
        if h.intra || !h.ref_select || self.s.hint_bits == 0 {
            return None;
        }
        let d = |a, b| self.s.dist(a, b);
        let hint = |i: usize| order[h.refs[i] as usize];
        let (mut fwd, mut bwd): (Option<usize>, Option<usize>) = (None, None);
        for i in 0..7 {
            let r = d(hint(i), h.hint);
            if r < 0 && fwd.map_or(true, |f| d(hint(i), hint(f)) > 0) {
                fwd = Some(i);
            } else if r > 0 && bwd.map_or(true, |f| d(hint(i), hint(f)) < 0) {
                bwd = Some(i);
            }
        }
        let f = fwd?;
        let o = bwd.or_else(|| {
            let mut second: Option<usize> = None;
            for i in 0..7 {
                if d(hint(i), hint(f)) < 0 && second.map_or(true, |s| d(hint(i), hint(s)) > 0) {
                    second = Some(i);
                }
            }
            second
        })?;
        Some([1 + f.min(o) as i8, 1 + f.max(o) as i8])
    }

    fn global(&mut self, h: &mut Hdr, prev: &[Gm; 8]) -> Result<()> {
        if h.intra {
            return Ok(());
        }
        let hp = h.hp as u32;
        for r in 1..8 {
            let b = &mut *self.b;
            let t = if !b.bit()? {
                0
            } else if b.bit()? {
                2
            } else if b.bit()? {
                1
            } else {
                3
            };
            h.gm_type[r] = t;
            let mut param = |i: usize| -> Result<i32> {
                let (abs, prec) = match (i < 2, t == 1) {
                    (true, true) => (8 + hp, 2 + hp),
                    (true, false) => (12, 6),
                    _ => (12, 15),
                };
                let diag = i % 3 == 2;
                let sh = 16 - prec;
                let sub = if diag { 1 << prec } else { 0 };
                let mx = 1 << abs;
                Ok((subexp_ref(b, -mx, mx + 1, (prev[r][i] >> sh) - sub)? << sh) + if diag { 1 << 16 } else { 0 })
            };
            let g = &mut h.gm[r];
            if t >= 2 {
                g[2] = param(2)?;
                g[3] = param(3)?;
                if t == 3 {
                    g[4] = param(4)?;
                    g[5] = param(5)?;
                } else {
                    g[4] = -g[3];
                    g[5] = g[2];
                }
            }
            if t >= 1 {
                g[0] = param(0)?;
                g[1] = param(1)?;
            }
        }
        Ok(())
    }

    fn grain(&mut self, h: &mut Hdr) -> Result<()> {
        if !self.s.grain || !(h.show || h.showable) || !self.b.bit()? {
            return Ok(());
        }
        let seed = self.b.u(16)? as u16;
        if h.kind == INTER && !self.b.bit()? {
            let i = self.b.u(3)?;
            h.grain = self.slot(i)?.grain.clone().map(|g| Grain { seed, ..g });
            return Ok(());
        }
        let b = &mut *self.b;
        let mut g = Grain { seed, ..Default::default() };
        let points = |b: &mut Bits, max: u32| -> Result<Vec<(u8, u8)>> {
            let n = b.u(4)?;
            if n > max {
                return Err(Error::Corrupt);
            }
            let v = (0..n).map(|_| Ok((b.u(8)? as u8, b.u(8)? as u8))).collect::<Result<Vec<_>>>()?;
            if v.windows(2).any(|p| p[0].0 >= p[1].0) {
                return Err(Error::Corrupt);
            }
            Ok(v)
        };
        g.y = points(b, 14)?;
        g.cfl = !self.s.mono && b.bit()?;
        if !(self.s.mono || g.cfl || (self.s.ssx & self.s.ssy != 0 && g.y.is_empty())) {
            g.uv = [points(b, 10)?, points(b, 10)?];
        }
        g.scaling = b.u(2)? + 8;
        g.lag = b.u(2)? as usize;
        let n = 2 * g.lag * (g.lag + 1);
        let luma = !g.y.is_empty();
        if luma {
            for c in &mut g.ar_y[..n] {
                *c = (b.u(8)? as i32 - 128) as i8;
            }
        }
        for p in 0..2 {
            if g.cfl || !g.uv[p].is_empty() {
                for c in &mut g.ar_uv[p][..n + luma as usize] {
                    *c = (b.u(8)? as i32 - 128) as i8;
                }
            }
        }
        g.ar_shift = b.u(2)? + 6;
        g.scale_shift = b.u(2)?;
        for p in 0..2 {
            if !g.uv[p].is_empty() {
                g.mult[p] = [b.u(8)? as i32 - 128, b.u(8)? as i32 - 128, b.u(9)? as i32 - 256];
            }
        }
        g.overlap = b.bit()?;
        g.clip = b.bit()?;
        h.grain = Some(g);
        Ok(())
    }

    /// Riferimenti ricavati dall'ordine d'uscita (sezione 7.8).
    fn short_refs(&self, order: &[u32; 8], hint: u32, last: u8, gold: u8) -> [u8; 7] {
        let cur = 1 << (self.s.hint_bits - 1);
        let sh: [i32; 8] = core::array::from_fn(|i| cur + self.s.dist(order[i], hint));
        let mut out = [None; 7];
        let mut used = [false; 8];
        out[0] = Some(last);
        out[3] = Some(gold);
        used[last as usize] = true;
        used[gold as usize] = true;
        // `late`: a parità vince l'ultimo; altrimenti il primo.
        let find = |used: &[bool; 8], back: bool, late: bool| {
            let mut r: Option<usize> = None;
            for i in 0..8 {
                if !used[i] && (sh[i] >= cur) == back && r.map_or(true, |r| if late { sh[i] >= sh[r] } else { sh[i] < sh[r] }) {
                    r = Some(i);
                }
            }
            r
        };
        for (slot, late) in [(6, true), (4, false), (5, false)] {
            if let Some(r) = find(&used, true, late) {
                out[slot] = Some(r as u8);
                used[r] = true;
            }
        }
        for slot in [1, 2, 4, 5, 6] {
            if out[slot].is_none() {
                if let Some(r) = find(&used, false, true) {
                    out[slot] = Some(r as u8);
                    used[r] = true;
                }
            }
        }
        let first = find(&[false; 8], false, false).or_else(|| find(&[false; 8], true, false)).unwrap_or(0) as u8;
        out.map(|o| o.unwrap_or(first))
    }
}

/// `layer`: strato temporale e spaziale dell'OBU.
pub fn frame_header(b: &mut Bits, s: &Seq, slots: &[Option<Slot>; 8], layer: (u32, u32)) -> Result<Head> {
    let p = &mut P { b, s, slots };
    let mut h = Hdr {
        kind: KEY,
        intra: true,
        show: true,
        showable: false,
        error_res: true,
        no_cdf_update: false,
        sct: false,
        int_mv: false,
        id: 0,
        hint: 0,
        primary: 7,
        refresh: 255,
        lost: [None; 8],
        up_w: 0,
        w: 0,
        h: 0,
        denom: 8,
        render: (0, 0),
        mi_cols: 0,
        mi_rows: 0,
        intrabc: false,
        refs: [0; 7],
        hp: false,
        filter: 0,
        motion_switch: false,
        ref_mvs: false,
        hints: [0; 8],
        sign_bias: [false; 8],
        no_end_update: true,
        cols: Vec::new(),
        rows: Vec::new(),
        tile_bits: 0,
        ctx_tile: 0,
        tile_size_bytes: 0,
        q_idx: 0,
        dq: [0; 5],
        qm: None,
        seg: Seg::default(),
        delta_q: None,
        delta_lf: None,
        lossless: [false; 8],
        coded_lossless: false,
        lf: [0; 4],
        sharp: 0,
        lf_delta: false,
        ref_delta: REF_DELTA,
        mode_delta: [0; 2],
        cdef_on: false,
        cdef_damping: 3,
        cdef_bits: 0,
        cdef: [[0; 4]; 8],
        lr: [Lr::None; 3],
        lr_size: [0; 3],
        tx_select: false,
        ref_select: false,
        skip_mode: None,
        warped: false,
        reduced_tx: false,
        gm_type: [0; 8],
        gm: [GM_ID; 8],
        grain: None,
    };
    if !s.reduced {
        if p.b.bit()? {
            let i = p.b.u(3)?;
            if let Some(n) = s.present_bits {
                p.b.u(n)?;
            }
            if let Some((_, n)) = s.ids {
                p.b.u(n)?;
            }
            p.slot(i)?;
            return Ok(Head::Existing(i as usize));
        }
        h.kind = p.b.u(2)? as u8;
        h.intra = h.kind == KEY || h.kind == INTRA_ONLY;
        h.show = p.b.bit()?;
        if h.show {
            if let Some(n) = s.present_bits {
                p.b.u(n)?;
            }
        }
        h.showable = if h.show { h.kind != KEY } else { p.b.bit()? };
        h.error_res = h.kind == SWITCH || (h.kind == KEY && h.show) || p.b.bit()?;
    }
    let mut order: [u32; 8] = core::array::from_fn(|i| slots[i].as_ref().map_or(0, |s| s.hdr.hint));
    let fresh = h.kind == KEY && h.show;
    if fresh {
        order = [0; 8];
    }
    h.no_cdf_update = p.b.bit()?;
    h.sct = if s.force_sct == 2 { p.b.bit()? } else { s.force_sct != 0 };
    if h.sct {
        h.int_mv = if s.force_imv == 2 { p.b.bit()? } else { s.force_imv != 0 };
    }
    h.int_mv |= h.intra;
    if let Some((_, n)) = s.ids {
        h.id = p.b.u(n)?;
    }
    let over = h.kind == SWITCH || (!s.reduced && p.b.bit()?);
    h.hint = p.b.u(s.hint_bits)?;
    if !(h.intra || h.error_res) {
        h.primary = p.b.u(3)? as u8;
    }
    if let Some(n) = s.removal_bits {
        if p.b.bit()? {
            for &(idc, model) in &s.ops {
                if model && (idc == 0 || (idc >> layer.0 & 1 != 0 && idc >> (layer.1 + 8) & 1 != 0)) {
                    p.b.u(n)?;
                }
            }
        }
    }
    if h.kind != SWITCH && !fresh {
        h.refresh = p.b.u(8)? as u8;
    }
    if (!h.intra || h.refresh != 255) && h.error_res && s.hint_bits > 0 {
        for i in 0..8 {
            let v = p.b.u(s.hint_bits)?;
            if v != order[i] || slots[i].is_none() {
                h.lost[i] = Some(v);
                order[i] = v;
            }
        }
    }
    if h.intra {
        p.size(&mut h, over)?;
        h.intrabc = h.sct && h.up_w == h.w && p.b.bit()?;
    } else {
        let short = s.hint_bits > 0 && p.b.bit()?;
        if short {
            let (l, g) = (p.b.u(3)? as u8, p.b.u(3)? as u8);
            h.refs = p.short_refs(&order, h.hint, l, g);
        }
        for r in h.refs.iter_mut() {
            if !short {
                *r = p.b.u(3)? as u8;
            }
            if let Some((n, _)) = s.ids {
                p.b.u(n)?;
            }
        }
        let mut found = false;
        if over && !h.error_res {
            for i in 0..7 {
                if p.b.bit()? {
                    let r = p.slot(h.refs[i] as u32)?;
                    h.h = r.h;
                    h.render = r.render;
                    let w = r.up_w;
                    p.superres(&mut h, w)?;
                    found = true;
                    break;
                }
            }
        }
        if !found {
            p.size(&mut h, over)?;
        }
        h.hp = !h.int_mv && p.b.bit()?;
        h.filter = if p.b.bit()? { 4 } else { p.b.u(2)? as u8 };
        h.motion_switch = p.b.bit()?;
        h.ref_mvs = !h.error_res && s.ref_mvs && p.b.bit()?;
        for i in 0..7 {
            let v = order[h.refs[i] as usize];
            h.hints[i + 1] = v;
            h.sign_bias[i + 1] = s.dist(v, h.hint) > 0;
        }
    }
    if h.up_w * h.h > super::MAX_AREA || h.w < 1 {
        return Err(Error::Corrupt);
    }
    h.no_end_update = s.reduced || h.no_cdf_update || p.b.bit()?;
    let mut prev_gm = [GM_ID; 8];
    if h.primary != 7 {
        let r = p.slot(h.refs[h.primary as usize] as u32)?;
        prev_gm = r.gm;
        h.ref_delta = r.ref_delta;
        h.mode_delta = r.mode_delta;
        h.seg = r.seg.clone();
    }
    p.tiles(&mut h)?;
    // Quantizzazione.
    h.q_idx = p.b.u(8)? as i32;
    h.dq[0] = p.delta_q()?;
    if !s.mono {
        let diff = s.sep_uv && p.b.bit()?;
        h.dq[1] = p.delta_q()?;
        h.dq[2] = p.delta_q()?;
        (h.dq[3], h.dq[4]) = if diff { (p.delta_q()?, p.delta_q()?) } else { (h.dq[1], h.dq[2]) };
    }
    if p.b.bit()? {
        let (y, u) = (p.b.u(4)? as u8, p.b.u(4)? as u8);
        h.qm = Some([y, u, if s.sep_uv { p.b.u(4)? as u8 } else { u }]);
    }
    p.segments(&mut h)?;
    if h.q_idx > 0 && p.b.bit()? {
        h.delta_q = Some(p.b.u(2)?);
        if !h.intrabc && p.b.bit()? {
            h.delta_lf = Some((p.b.u(2)?, p.b.bit()?));
        }
    }
    for i in 0..8 {
        h.lossless[i] = seg_q(&h, i, h.q_idx) == 0 && h.dq == [0; 5];
    }
    h.coded_lossless = h.lossless == [true; 8];
    p.filters(&mut h)?;
    h.tx_select = !h.coded_lossless && p.b.bit()?;
    h.ref_select = !h.intra && p.b.bit()?;
    if let Some(m) = p.skip_mode(&h, &order) {
        if p.b.bit()? {
            h.skip_mode = Some(m);
        }
    }
    h.warped = !(h.intra || h.error_res || !s.warped) && p.b.bit()?;
    h.reduced_tx = p.b.bit()?;
    p.global(&mut h, &prev_gm)?;
    p.grain(&mut h)?;
    Ok(Head::Frame(h))
}

/// Quantizzatore del segmento a partire da `base`.
pub fn seg_q(h: &Hdr, seg: usize, base: i32) -> i32 {
    match h.seg.data[seg][0] {
        Some(d) => (base + d as i32).clamp(0, 255),
        None => base,
    }
}
