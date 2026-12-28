//! AV1 (profili 0, 1 e 2: 8, 10 e 12 bit): unità OBU, riferimenti, piastrelle e filtri.
//! Il risultato è identico bit per bit a libaom; l'uscita è ridotta a 8 bit 4:2:0.
//! Tabelle e regole: vedi prisma/data/NOTICE-av1.txt.
mod cdf;
mod grain;
mod inter;
mod intra;
mod mv;
mod obu;
mod post;
mod tab;
mod tile;
mod txfm;

use super::yuv::{Colors, Matrix};
use super::{toll, WORK};
use crate::codec::VideoDecoder;
use crate::container::Track;
use crate::mem::Free;
use crate::{Error, Result};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use cdf::Cdfs;
use obu::{Bits, Grain, Hdr, Head, Seq};
use tile::{Bounds, Ref, Tile, Work};

/// Oltre questa superficie (8192×4096: ci sta l'8K) il flusso è rotto o fuori portata.
const MAX_AREA: usize = 1 << 25;

/// Vettore a misura fissa creato direttamente nello heap: i programmi possono avere pile piccole.
fn heap<T: Clone, const N: usize>(v: T) -> Box<[T; N]> {
    let b: core::result::Result<Box<[T; N]>, _> = vec![v; N].into_boxed_slice().try_into();
    b.unwrap_or_else(|_| unreachable!())
}

/// Immagine a piani con campioni da 8 a 12 bit.
#[derive(Clone)]
pub struct Pic {
    p: [Vec<u16>; 3],
    st: [usize; 3],
    w: usize,
    h: usize,
    bd: u32,
    ss: (usize, usize),
    mono: bool,
}

impl Pic {
    /// Righe e colonne di luma e di croma in memoria.
    fn sides(w: usize, h: usize, s: &Seq) -> [usize; 4] {
        // i blocchi possono uscire dal bordo fino a riempire un superblocco
        let (aw, ah) = (w.next_multiple_of(128) + 32, h.next_multiple_of(128));
        if s.mono { [aw, ah, 0, 0] } else { [aw, ah, aw >> s.ssx, ah >> s.ssy] }
    }

    /// Quanti byte prende.
    fn bytes(w: usize, h: usize, s: &Seq) -> usize {
        let [aw, ah, cw, ch] = Pic::sides(w, h, s);
        2 * aw * ah + 4 * cw * ch
    }

    fn new(w: usize, h: usize, s: &Seq) -> Pic {
        let [aw, ah, cw, ch] = Pic::sides(w, h, s);
        Pic { p: [vec![0; aw * ah], vec![0; cw * ch], vec![0; cw * ch]], st: [aw, cw, cw], w, h, bd: s.bd, ss: (s.ssx, s.ssy), mono: s.mono }
    }

    fn empty() -> Pic {
        Pic { p: Default::default(), st: [0; 3], w: 0, h: 0, bd: 8, ss: (0, 0), mono: true }
    }

    /// Divide le prime `h` righe in fasce, abbastanza per tenere occupati i processori. I tagli cadono `off` righe
    /// prima di un multiplo di 64; l'ultima fascia si prende anche il margine.
    fn bands(&mut self, h: usize, off: usize) -> Vec<Band<'_>> {
        let cores = hvideo::team().cores();
        let step = if cores < 2 { usize::MAX } else { h.div_ceil(64).div_ceil(3 * cores).max(1) * 64 };
        let (st, ss) = (self.st, self.ss.1);
        let mut left = self.p.each_mut().map(|p| &mut p[..]);
        let (mut y, mut v) = (0, Vec::new());
        loop {
            let end = if y == 0 { step.saturating_sub(off) } else { y + step };
            let last = end >= h;
            let mut p = left;
            left = Default::default();
            if !last {
                for i in 0..3 {
                    let sy = if i > 0 { ss } else { 0 };
                    (p[i], left[i]) = core::mem::take(&mut p[i]).split_at_mut(((end >> sy) - (y >> sy)) * st[i]);
                }
            }
            v.push(Band { y, end, last, p, st });
            if last {
                return v;
            }
            y = end;
        }
    }

    /// Misure visibili di un piano.
    fn dims(&self, p: usize) -> (usize, usize) {
        let (sx, sy) = if p > 0 { self.ss } else { (0, 0) };
        ((self.w + sx) >> sx, (self.h + sy) >> sy)
    }
}

/// Righe consecutive di un'immagine, affidate a un processore: da `y` a `end`, contate in luma.
pub struct Band<'a> {
    y: usize,
    end: usize,
    last: bool,
    p: [&'a mut [u16]; 3],
    st: [usize; 3],
}

impl Band<'_> {
    /// Le stesse righe da un'immagine uguale.
    fn copy(&mut self, src: &Pic) {
        for i in 0..3 {
            let from = (self.y >> if i > 0 { src.ss.1 } else { 0 }) * self.st[i];
            let n = self.p[i].len();
            self.p[i].copy_from_slice(&src.p[i][from..from + n]);
        }
    }
}

/// Quel che resta di un fotogramma usabile come riferimento.
#[derive(Clone)]
struct Slot {
    hdr: Arc<Hdr>,
    pic: Arc<Pic>,
    mvs: Arc<Vec<mv::MfMv>>,
    seg: Option<Arc<Vec<u8>>>,
    cdfs: Arc<Cdfs>,
}

struct Shown {
    pic: Arc<Pic>,
    grain: Option<Grain>,
    key: bool,
}

/// Un fotogramma in attesa delle sue piastrelle.
struct Pending<'a> {
    hdr: Hdr,
    tiles: Vec<&'a [u8]>,
}

#[derive(Default)]
pub struct Av1Decoder {
    seq: Option<Arc<Seq>>,
    slots: [Option<Slot>; 8],
    /// Spazi di lavoro, uno per processore.
    works: Vec<Box<Work>>,
    pool: Pool,
    /// Pixel che questo pacchetto può ancora far decodificare.
    left: usize,
}

/// Le piastrelle decodificate da un processore.
struct Hand<'a> {
    t: Tile<'a>,
    did: Vec<usize>,
    last: Option<Box<Cdfs>>,
    bad: Option<Error>,
}

/// Immagini già usate, pronte per la prossima: niente memoria nuova da azzerare a ogni fotogramma.
#[derive(Default)]
struct Pool {
    all: Vec<Arc<Pic>>,
    free: Free,
}

impl Pool {
    /// Un'immagine che nessun altro tiene; dentro ci sono campioni vecchi.
    fn take(&mut self, w: usize, h: usize, s: &Seq) -> Result<Pic> {
        let fits = |p: &Pic| (p.w, p.h, p.bd, p.ss, p.mono) == (w, h, s.bd, (s.ssx, s.ssy), s.mono);
        self.all.retain(|p| Arc::strong_count(p) > 1 || fits(p));
        let old = self.all.iter().position(|p| Arc::strong_count(p) == 1 && fits(p));
        if let Some(p) = old.and_then(|i| Arc::try_unwrap(self.all.swap_remove(i)).ok()) {
            return Ok(p);
        }
        self.free.need(Pic::bytes(w, h, s))?;
        Ok(Pic::new(w, h, s))
    }

    /// Torna libera quando chi la usa la lascia.
    fn put(&mut self, p: Arc<Pic>) {
        self.all.push(p);
    }
}

impl Av1Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tutte le OBU di un pacchetto; conta l'ultimo fotogramma mostrato.
    fn packet(&mut self, d: &[u8]) -> Result<Option<Shown>> {
        self.left = WORK;
        let mut d = d;
        let mut out = None;
        let mut wait: Option<Pending> = None;
        while let Some(o) = next_obu(&mut d)? {
            if let (Some(l), Some(s)) = (o.layer, &self.seq) {
                let idc = s.op_idc;
                if o.kind != 1 && o.kind != 2 && idc != 0 && (idc >> l.0 & 1 == 0 || idc >> (l.1 + 8) & 1 == 0) {
                    continue;
                }
            }
            let layer = o.layer.unwrap_or((0, 0));
            match o.kind {
                1 => {
                    let s = Seq::parse(o.data)?;
                    if self.seq.as_deref() != Some(&s) {
                        self.seq = Some(Arc::new(s));
                    }
                }
                3 | 6 | 7 => {
                    if wait.is_some() {
                        // copia ridondante dell'intestazione
                        continue;
                    }
                    let s = self.seq.clone().ok_or(Error::Corrupt)?;
                    let b = &mut Bits { d: o.data, pos: 0 };
                    match obu::frame_header(b, &s, &self.slots, layer)? {
                        Head::Existing(i) => out = Some(self.existing(i)?),
                        Head::Frame(hdr) => {
                            self.recover(&hdr, &s);
                            let p = wait.insert(Pending { hdr, tiles: Vec::new() });
                            if o.kind == 6 {
                                b.align();
                                p.group(&o.data[b.pos >> 3..])?;
                            }
                        }
                    }
                }
                4 => {
                    if let Some(p) = &mut wait {
                        p.group(o.data)?;
                    }
                }
                _ => {}
            }
            if let Some(p) = wait.take_if(|p| p.tiles.len() == (p.hdr.cols.len() - 1) * (p.hdr.rows.len() - 1)) {
                if let Some(f) = self.frame(p)? {
                    out = Some(f);
                }
            }
        }
        if wait.is_some() {
            return Err(Error::Corrupt);
        }
        Ok(out)
    }

    /// Mostra un riferimento; se è una chiave ricomincia da lì.
    fn existing(&mut self, i: usize) -> Result<Shown> {
        let s = self.slots[i].clone().ok_or(Error::Corrupt)?;
        let key = s.hdr.kind == obu::KEY;
        let out = Shown { pic: s.pic.clone(), grain: s.hdr.grain.clone(), key };
        if key {
            self.slots = core::array::from_fn(|_| Some(s.clone()));
        }
        Ok(out)
    }

    /// Sostituisce i riferimenti perduti con immagini grigie.
    fn recover(&mut self, h: &Hdr, s: &Seq) {
        let (w, hh) = s.max;
        if h.lost == [None; 8] || w * hh > MAX_AREA || toll(&mut self.left, w * hh).is_err() || !self.pool.free.room(Pic::bytes(w, hh, s)) {
            return;
        }
        let mut pic = Pic::new(s.max.0, s.max.1, s);
        pic.p.iter_mut().for_each(|p| p.fill(1 << (s.bd - 1)));
        let (pic, cdfs) = (Arc::new(pic), Arc::from(Cdfs::new(0)));
        for i in 0..8 {
            let Some(hint) = h.lost[i] else { continue };
            let hdr = Hdr { kind: obu::INTER, hint, grain: None, up_w: s.max.0, w: s.max.0, h: s.max.1, mi_cols: 0, mi_rows: 0, hints: [0; 8], seg: Default::default(), ..h.clone() };
            self.slots[i] = Some(Slot { hdr: Arc::new(hdr), pic: pic.clone(), mvs: Arc::default(), seg: None, cdfs: Arc::clone(&cdfs) });
        }
    }

    fn frame(&mut self, f: Pending) -> Result<Option<Shown>> {
        let s = self.seq.clone().ok_or(Error::Corrupt)?;
        let h = f.hdr;
        toll(&mut self.left, h.up_w * h.h)?;
        let prev = if h.primary < 7 { self.slots[h.refs[h.primary as usize] as usize].clone() } else { None };
        if h.primary < 7 && prev.is_none() {
            return Err(Error::Corrupt);
        }
        let mut refs: [Option<Ref>; 8] = Default::default();
        if !h.intra {
            for i in 0..7 {
                let r = &self.slots[h.refs[i] as usize].as_ref().ok_or(Error::Corrupt)?.pic;
                let ok = 2 * h.w >= r.w && 2 * h.h >= r.h && h.w <= 16 * r.w && h.h <= 16 * r.h;
                if !ok || r.bd != s.bd || r.mono != s.mono || (!s.mono && r.ss != (s.ssx, s.ssy)) {
                    return Err(Error::Corrupt);
                }
                let k = |a: usize, b: usize| (((a << 14) + b / 2) / b) as i64;
                refs[i + 1] = Some(Ref { pic: r.clone(), xs: k(r.w, h.w), ys: k(r.h, h.h) });
            }
        }
        let field = if h.ref_mvs { mv::field(&h, &s, &self.slots) } else { Vec::new() };
        let first = match &prev {
            Some(p) => p.cdfs.clone(),
            None => Arc::from(Cdfs::new(h.q_idx)),
        };
        let same = |p: &&Slot| p.hdr.mi_cols == h.mi_cols && p.hdr.mi_rows == h.mi_rows;
        let old_seg = prev.as_ref().filter(same).and_then(|p| p.seg.clone());
        // Le piastrelle si dividono fra i processori: ognuno ha la sua immagine, che poi si ricuce nella prima.
        let mut works = core::mem::take(&mut self.works);
        let (free, cells) = (self.pool.free, (h.mi_cols + 32) * (h.mi_rows + 32));
        let each = Pic::bytes(h.w, h.h, &s) + cells * Work::CELL + (1 << 20);
        // con poca memoria lavorano in meno
        let n = hvideo::team().cores().min(works.len() + free.share(2) / each).clamp(1, f.tiles.len().max(1));
        while works.len() < n {
            free.need(1 << 20)?;
            works.push(Work::new());
        }
        let cols = h.cols.len() - 1;
        let bounds = |i: usize| Bounds { r0: h.rows[i / cols], r1: h.rows[i / cols + 1], c0: h.cols[i % cols], c1: h.cols[i % cols + 1] };
        let seg = old_seg.as_ref().map(|v| &v[..]);
        let hands = works.iter_mut().take(n).map(|k| {
            free.need(k.lacks(cells))?;
            Ok(Hand { t: Tile::new(&h, &s, &refs, &field, seg, k, self.pool.take(h.w, h.h, &s)?), did: Vec::new(), last: None, bad: None })
        });
        let mut hands: Vec<Hand> = hands.collect::<Result<_>>()?;
        let next = AtomicUsize::new(0);
        hvideo::share(&mut hands, |k| {
            loop {
                let i = next.fetch_add(1, Relaxed);
                let Some(d) = f.tiles.get(i) else { break };
                k.did.push(i);
                if let Err(e) = k.t.run(d, bounds(i), &first) {
                    k.bad = Some(e);
                    break;
                }
                if i == h.ctx_tile && !h.no_end_update {
                    k.last = Some(core::mem::replace(&mut k.t.cdf, Cdfs::new(0)));
                }
            }
        });
        if let Some(e) = hands.iter().find_map(|k| k.bad) {
            drop(hands);
            self.works = works;
            return Err(e);
        }
        let last = hands.iter_mut().find_map(|k| k.last.take());
        let mut it = hands.into_iter();
        let Some(Hand { mut t, .. }) = it.next() else { return Err(Error::Corrupt) };
        let others: Vec<(Tile, Vec<Bounds>)> = it.map(|k| (k.t, k.did.into_iter().map(bounds).collect())).collect();
        t.join(&others);
        for (o, _) in others {
            self.pool.put(Arc::new(o.give_back()));
        }
        let (mi, mst) = (&t.mi, t.mst);
        let mut pic = core::mem::replace(&mut t.pic, Pic::empty());
        post::deblock(&h, &s, &mut pic, mi, mst, &t.txs);
        let restore = h.lr != [obu::Lr::None; 3];
        let mut db = None;
        if h.cdef_on && h.cdef[..1 << h.cdef_bits] != [[0; 4]; 8][..1 << h.cdef_bits] {
            let mut out = self.pool.take(h.w, h.h, &s)?;
            post::cdef(&h, &s, &pic, &mut out, mi, mst, &t.cdef);
            db = Some(core::mem::replace(&mut pic, out));
        }
        if h.w != h.up_w {
            for p in [Some(&mut pic), db.as_mut().filter(|_| restore)].into_iter().flatten() {
                let mut out = self.pool.take(h.up_w, h.h, &s)?;
                post::upscale(&h, &s, p, &mut out);
                *p = out;
            }
        }
        if restore {
            let mut out = self.pool.take(h.up_w, h.h, &s)?;
            post::restore(&h, &s, db.as_ref().unwrap_or(&pic), &pic, &t.lr, &mut out);
            self.pool.put(Arc::new(core::mem::replace(&mut pic, out)));
        }
        if let Some(d) = db {
            self.pool.put(Arc::new(d));
        }
        let pic = Arc::new(pic);
        self.pool.put(pic.clone());
        let shown = h.show.then(|| Shown { pic: pic.clone(), grain: h.grain.clone(), key: h.kind == obu::KEY });
        // quel che serve ai fotogrammi seguenti
        let keep = (h.refresh != 0).then(|| {
            let seg = (h.seg.on && h.seg.update_map).then(|| Arc::new((0..h.mi_rows).flat_map(|r| mi[r * mst..][..h.mi_cols].iter().map(|m| m.seg)).collect()));
            (seg, Arc::new(if h.intra { Vec::new() } else { mv::keep(&h, &s, mi, mst) }))
        });
        t.give_back();
        self.works = works;
        if let Some((seg, mvs)) = keep {
            let seg = seg.or(old_seg.filter(|_| h.seg.on && !h.seg.update_map));
            let cdfs = last.map_or(first, |mut c| {
                c.rest();
                Arc::from(c)
            });
            let refresh = h.refresh;
            let slot = Slot { hdr: Arc::new(h), pic, mvs, seg, cdfs };
            for (i, r) in self.slots.iter_mut().enumerate() {
                if refresh >> i & 1 != 0 {
                    *r = Some(slot.clone());
                }
            }
        }
        Ok(shown)
    }

    fn show(&self, f: Shown) -> Result<super::Frame> {
        let Some(s) = &self.seq else { return Ok(super::Frame::default()) };
        let (free, p) = (self.pool.free, &f.pic);
        // i piani a 8 bit: tre interi, prima di ridurre quelli che non sono 4:2:0
        free.need(p.w * p.h * if p.mono || p.ss == (1, 1) { 2 } else { 6 })?;
        Ok(match &f.grain {
            Some(g) => {
                // una copia, e le strisce di grana
                free.need(Pic::bytes(p.w, p.h, s) + (p.w * p.h * 2) + (p.w << 10))?;
                let mut p = (**p).clone();
                grain::apply(g, s, &mut p);
                to_frame(&p, s, f.key)
            }
            None => to_frame(p, s, f.key),
        })
    }
}

impl<'a> Pending<'a> {
    /// Aggiunge le piastrelle di un gruppo.
    fn group(&mut self, d: &'a [u8]) -> Result<()> {
        let h = &self.hdr;
        let n = (h.cols.len() - 1) * (h.rows.len() - 1);
        let b = &mut Bits { d, pos: 0 };
        let (mut from, mut to) = (0, n - 1);
        if n > 1 && b.bit()? {
            from = b.u(h.tile_bits)? as usize;
            to = b.u(h.tile_bits)? as usize;
        }
        b.align();
        if from != self.tiles.len() || to < from || to >= n {
            return Err(Error::Corrupt);
        }
        let mut d = d.get(b.pos >> 3..).ok_or(Error::Eof)?;
        for i in from..=to {
            let mut len = d.len();
            if i < to {
                let sz = d.split_off(..h.tile_size_bytes).ok_or(Error::Eof)?;
                len = sz.iter().rev().fold(0, |v, &b| v << 8 | b as usize) + 1;
            }
            self.tiles.push(d.split_off(..len).ok_or(Error::Eof)?);
        }
        Ok(())
    }
}

struct Obu<'a> {
    kind: u8,
    /// Strato temporale e spaziale, se scritti.
    layer: Option<(u32, u32)>,
    data: &'a [u8],
}

fn next_obu<'a>(d: &mut &'a [u8]) -> Result<Option<Obu<'a>>> {
    let Some((&h, rest)) = d.split_first() else { return Ok(None) };
    *d = rest;
    if h & 0x80 != 0 {
        return Err(Error::Corrupt);
    }
    let mut layer = None;
    if h & 4 != 0 {
        let e = *d.split_off_first().ok_or(Error::Eof)? as u32;
        layer = Some((e >> 5, e >> 3 & 3));
    }
    let mut len = d.len();
    if h & 2 != 0 {
        len = 0;
        for i in 0..8 {
            let b = *d.split_off_first().ok_or(Error::Eof)?;
            len |= ((b & 127) as usize) << (7 * i);
            if b & 128 == 0 {
                break;
            }
        }
    }
    let data = d.split_off(..len).ok_or(Error::Eof)?;
    Ok(Some(Obu { kind: h >> 3 & 15, layer, data }))
}

fn colors(s: &Seq, w: usize, h: usize) -> Colors {
    let matrix = match s.matrix {
        1 => Matrix::Bt709,
        5 | 6 => Matrix::Bt601,
        _ if w >= 1280 || h >= 720 => Matrix::Bt709,
        _ => Matrix::Bt601,
    };
    Colors { matrix, full: s.full }
}

/// Riduce a 8 bit 4:2:0.
fn to_frame(p: &Pic, s: &Seq, key: bool) -> super::Frame {
    let sh = p.bd - 8;
    let half = 1u16 << sh >> 1;
    let to8 = |v: u16| ((v + half) >> sh).min(255) as u8;
    let plane = |i: usize| -> Vec<u8> {
        let (w, h) = p.dims(i);
        let mut v = vec![0; w * h];
        let n = h.div_ceil(2 * hvideo::team().cores()).max(16);
        let mut parts: Vec<_> = v.chunks_mut(w * n).zip(p.p[i].chunks(p.st[i] * n)).collect();
        hvideo::share(&mut parts, |(o, r)| {
            for (o, r) in o.chunks_exact_mut(w).zip(r.chunks_exact(p.st[i])) {
                if sh == 0 {
                    o.iter_mut().zip(r).for_each(|(o, &v)| *o = v as u8);
                } else {
                    o.iter_mut().zip(r).for_each(|(o, &v)| *o = to8(v));
                }
            }
        });
        v
    };
    let (cw, ch) = (p.w.div_ceil(2), p.h.div_ceil(2));
    let chroma = |i: usize| -> Vec<u8> {
        if p.mono {
            return vec![128; cw * ch];
        }
        if p.ss == (1, 1) {
            return plane(i);
        }
        let (w, h) = p.dims(i);
        let (kx, ky) = (1 - p.ss.0, 1 - p.ss.1);
        let mut v = Vec::with_capacity(cw * ch);
        for y in 0..ch {
            let (a, b) = ((y << ky).min(h - 1), ((y << ky) + ky).min(h - 1));
            for x in 0..cw {
                let (c, d) = ((x << kx).min(w - 1), ((x << kx) + kx).min(w - 1));
                let g = |y: usize, x: usize| p.p[i][y * p.st[i] + x] as u32;
                v.push(to8(((g(a, c) + g(a, d) + g(b, c) + g(b, d) + 2) >> 2) as u16));
            }
        }
        v
    };
    if s.matrix == 0 && !p.mono && p.ss == (0, 0) {
        return from_gbr(&plane(0), &plane(1), &plane(2), s, p.w, p.h, key);
    }
    super::Frame { w: p.w as u32, h: p.h as u32, y: plane(0), u: chroma(1), v: chroma(2), colors: colors(s, p.w, p.h), key }
}

/// Matrice identità: i piani sono verde, blu e rosso. Li porta in YUV a gamma piena.
fn from_gbr(g: &[u8], b: &[u8], r: &[u8], s: &Seq, w: usize, h: usize, key: bool) -> super::Frame {
    let colors = Colors { full: true, ..colors(s, w, h) };
    // pesi in 1/65536 di rosso e blu; divisori della croma
    let (kr, kb) = if colors.matrix == Matrix::Bt709 { (13933i32, 4732i32) } else { (19595, 7471) };
    let kg = 65536 - kr - kb;
    // con la gamma ridotta il bianco sta a 235 e il nero a 16
    let wide = |v: u8| if s.full { v as i32 } else { ((v as i32 - 16) * 255 + 109) / 219 };
    let rgb = |i: usize| [wide(r[i]), wide(g[i]), wide(b[i])];
    let luma = |[r, g, b]: [i32; 3]| (kr * r + kg * g + kb * b + 32768) >> 16;
    let y = (0..w * h).map(|i| luma(rgb(i)).clamp(0, 255) as u8).collect();
    let (mut u, mut v) = (Vec::new(), Vec::new());
    for cy in 0..h.div_ceil(2) {
        for cx in 0..w.div_ceil(2) {
            let (y0, x0) = (2 * cy, 2 * cx);
            let mut m = [2; 3];
            for (y, x) in [(y0, x0), (y0, x0 + 1), (y0 + 1, x0), (y0 + 1, x0 + 1)] {
                let c = rgb(y.min(h - 1) * w + x.min(w - 1));
                (0..3).for_each(|k| m[k] += c[k]);
            }
            let m = m.map(|v| v >> 2);
            let l = luma(m);
            let c = |d: i32, k: i32| (128 + (d * 32768 + ((65536 - k) >> 1) * d.signum()) / (65536 - k)).clamp(0, 255) as u8;
            u.push(c(m[2] - l, kb));
            v.push(c(m[0] - l, kr));
        }
    }
    super::Frame { w: w as u32, h: h as u32, y, u, v, colors, key }
}

/// Misura scritta nel primo fotogramma, senza decodificarlo.
pub fn key_size(p: &[u8]) -> Option<(u32, u32)> {
    let mut d = p;
    let mut seq = None;
    while let Ok(Some(o)) = next_obu(&mut d) {
        match (o.kind, &seq) {
            (1, _) => seq = Seq::parse(o.data).ok(),
            (3 | 6, Some(s)) => {
                let Ok(Head::Frame(h)) = obu::frame_header(&mut Bits { d: o.data, pos: 0 }, s, &Default::default(), o.layer.unwrap_or((0, 0))) else { return None };
                return Some((h.up_w as u32, h.h as u32));
            }
            _ => {}
        }
    }
    None
}

impl VideoDecoder for Av1Decoder {
    fn decode(&mut self, p: &[u8]) -> Result<Option<super::Frame>> {
        self.packet(p)?.map(|f| self.show(f)).transpose()
    }

    fn skip(&mut self, p: &[u8]) {
        let _ = self.packet(p);
    }

    fn reset(&mut self) {
        let (seq, free) = (self.seq.take(), self.pool.free);
        *self = Self { seq, pool: Pool { free, ..Pool::default() }, ..Self::default() };
    }
}

pub fn make(t: &Track) -> Result<Box<dyn VideoDecoder>> {
    let mut dec = Av1Decoder::new();
    dec.pool.free = t.free;
    // `av1C`: quattro byte di riassunto e poi, se c'è, la sequenza.
    if let Some(mut d) = t.codec_private.get(4..).filter(|_| t.codec_private[0] == 0x81) {
        while let Ok(Some(o)) = next_obu(&mut d) {
            if o.kind == 1 {
                dec.seq = Seq::parse(o.data).ok().map(Arc::new);
            }
        }
    }
    Ok(Box::new(dec))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container;
    extern crate std;

    fn fnv(b: &[u8]) -> u64 {
        b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
    }

    fn decode_file(b: &[u8]) -> Vec<super::super::Frame> {
        let d = container::demux(b).unwrap();
        let t = d.tracks.iter().find(|t| t.video).unwrap();
        let mut dec = Av1Decoder::new();
        let mut v = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            match dec.decode(&p.data) {
                Ok(Some(f)) => v.push(f),
                r => std::eprintln!("pacchetto pts {} -> {:?} ({} byte)", p.pts, r.map(|x| x.is_some()), p.data.len()),
            }
        }
        v
    }

    /// Confronto bit a bit con dav1d: un hash FNV-1a 64 per fotogramma (Y, U, V di seguito).
    fn check(name: &str, file: &[u8], hashes: &str) {
        let fr = decode_file(file);
        let want: Vec<u64> = hashes.lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        assert_eq!(fr.len(), want.len(), "{name}: numero di fotogrammi");
        for (i, f) in fr.iter().enumerate() {
            let mut all = f.y.clone();
            all.extend_from_slice(&f.u);
            all.extend_from_slice(&f.v);
            assert_eq!(fnv(&all), want[i], "{name}: fotogramma {i} diverso");
        }
    }

    macro_rules! case {
        ($n:ident $e:literal) => {
            #[test]
            fn $n() {
                check(stringify!($n), include_bytes!(concat!("../../../tests/data/av1_", stringify!($n), ".", $e)), include_str!(concat!("../../../tests/data/av1_", stringify!($n), ".hash")));
            }
        };
    }
    case!(lossless "ivf");
    case!(noorder "ivf");
    case!(warp "ivf");
    case!(zoom "ivf");
    case!(grain "ivf");
    case!(grain422 "ivf");
    case!(grain10 "ivf");
    case!(p444_12 "ivf");
    case!(p422_10 "ivf");
    case!(p420_12 "ivf");
    case!(p444 "ivf");
    case!(screen "ivf");
    case!(screen444 "ivf");
    case!(intrabc "ivf");
    case!(superres "ivf");
    case!(superres444 "ivf");
    case!(resize "ivf");
    case!(tiles "ivf");
    case!(tiles10 "ivf");
    case!(switch "ivf");
    case!(segments "ivf");
    case!(deltaq "ivf");
    case!(qmatrix "ivf");
    case!(mono "ivf");
    case!(sb128 "ivf");
    case!(fwdkey "ivf");
    case!(sizeup "ivf");
    case!(svt "webm");
    case!(rav1e "mp4");

    /// Identità (GBR): il verde sta nel primo piano; il bianco e il nero restano tali.
    #[test]
    fn identity_matrix_becomes_yuv() {
        let mut s = sequence(include_bytes!("../../../tests/data/av1_p444.ivf"));
        (s.matrix, s.full) = (0, true);
        for (rgb, tol) in [([255u8, 255, 255], 0), ([0, 0, 0], 0), ([255, 0, 0], 2), ([0, 200, 30], 2), ([10, 20, 250], 2)] {
            let mut p = Pic::new(16, 16, &s);
            for (k, v) in [(0, rgb[1]), (1, rgb[2]), (2, rgb[0])] {
                p.p[k].fill(v as u16);
            }
            let px = to_frame(&p, &s, true).to_image().px[17];
            for (k, v) in rgb.iter().enumerate() {
                let got = (px >> (16 - 8 * k)) as u8;
                assert!(got.abs_diff(*v) <= tol, "{rgb:?} -> {px:08x}");
            }
        }
    }

    fn sequence(b: &[u8]) -> Seq {
        let d = container::demux(b).unwrap();
        let mut p = &d.packets[0].data[..];
        while let Some(o) = next_obu(&mut p).unwrap() {
            if o.kind == 1 {
                return Seq::parse(o.data).unwrap();
            }
        }
        panic!()
    }

    /// Riferimenti perduti in un flusso resistente agli errori: si prosegue senza panico.
    #[test]
    fn lost_packets_are_survived() {
        let d = container::demux(include_bytes!("../../../tests/data/av1_switch.ivf")).unwrap();
        for lost in 0..d.packets.len() {
            let mut dec = Av1Decoder::new();
            for (i, p) in d.packets.iter().enumerate() {
                if i != lost {
                    let _ = dec.decode(&p.data);
                }
            }
        }
    }

    #[test]
    fn movie_shows_frames_with_random_access() {
        use crate::video::Movie;
        let b = include_bytes!("../../../tests/data/av1_svt.webm");
        let want: Vec<_> = decode_file(b).iter().map(|f| f.to_image()).collect();
        let mut m = Movie::open(b).unwrap();
        assert_eq!(m.frames(), want.len());
        assert_eq!((m.w, m.h), (162, 98));
        for i in (0..want.len()).chain([3, 1, 4, 0, 2]) {
            let ms = m.frame_ms(i);
            assert!(m.frame(ms).unwrap() == &want[i], "fotogramma {i} diverso");
        }
    }

    /// Il flusso passa da 162×98 a 320×200: le app vedono sempre la prima misura.
    #[test]
    fn movie_keeps_its_size_when_the_stream_grows() {
        use crate::video::Movie;
        let mut m = Movie::open(include_bytes!("../../../tests/data/av1_sizeup.ivf")).unwrap();
        let ms = m.frame_ms(m.frames() - 1);
        let i = m.frame(ms).unwrap();
        assert_eq!((i.w, i.h), (162, 98));
    }

    use crate::video::tests::TEAMS;

    #[test]
    fn same_bits_on_many_cores() {
        for team in &TEAMS {
            hvideo::set_team(team);
            for n in ["tiles", "tiles10", "superres", "superres444", "resize", "switch", "grain422", "p422_10", "p444", "mono", "sb128", "lossless", "deltaq"] {
                let read = |e: &str| std::fs::read(std::format!("{}/tests/data/av1_{n}.{e}", env!("CARGO_MANIFEST_DIR"))).unwrap();
                check(n, &read("ivf"), core::str::from_utf8(&read("hash")).unwrap());
            }
        }
    }

    #[test]
    fn registry_finds_the_decoder() {
        assert!(crate::codec::can_decode(crate::container::Codec::Av1));
    }

    /// Flussi rovinati: nessun panico e nessun ciclo infinito, qualunque cosa arrivi.
    #[test]
    fn corrupted_streams_do_not_panic() {
        hvideo::set_team(&TEAMS[1]);
        let rounds: u32 = std::env::var("AV1_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let files: [&[u8]; 10] = [
            include_bytes!("../../../tests/data/av1_lossless.ivf"),
            include_bytes!("../../../tests/data/av1_grain422.ivf"),
            include_bytes!("../../../tests/data/av1_p444_12.ivf"),
            include_bytes!("../../../tests/data/av1_screen444.ivf"),
            include_bytes!("../../../tests/data/av1_superres444.ivf"),
            include_bytes!("../../../tests/data/av1_sizeup.ivf"),
            include_bytes!("../../../tests/data/av1_segments.ivf"),
            include_bytes!("../../../tests/data/av1_svt.webm"),
            include_bytes!("../../../tests/data/av1_switch.ivf"),
            include_bytes!("../../../tests/data/av1_tiles.ivf"),
        ];
        let mut seed = std::env::var("AV1_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x1234_5678_9abc_def0u64);
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for f in files {
            let d = container::demux(f).unwrap();
            let t = d.tracks.iter().find(|t| t.video).unwrap();
            for _ in 0..rounds {
                let mut dec = Av1Decoder::new();
                for p in d.packets.iter().filter(|p| p.track == t.id) {
                    let mut data = p.data.clone();
                    if rnd() % 3 != 0 {
                        for _ in 0..1 + rnd() % 4 {
                            let i = (rnd() as usize) % data.len();
                            match rnd() % 4 {
                                0 => data[i] ^= 1 << (rnd() % 8),
                                1 => data[i] = rnd() as u8,
                                2 => data.truncate(i.max(1)),
                                // l'intestazione, ma non i byte della misura: immagini enormi rallentano e basta
                                _ => {
                                    let k = 10 + i % 14;
                                    if k < data.len() {
                                        data[k] = rnd() as u8;
                                    }
                                }
                            }
                        }
                    }
                    let _ = dec.decode(&data);
                }
            }
        }
    }
}
