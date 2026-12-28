//! File di carattere OpenType: aperto una volta, dà segni, misure e contorni alla posizione voluta
//! degli assi. Ogni lettura passa da [`B`]: un file rovinato dà `None`, mai un panico.

use super::cff::Cff;
use super::vary::{self, Axis};
use crate::css::values::Color;
use crate::svg::path::{Path, Seg, P};
use alloc::borrow::Cow;
use alloc::vec::Vec;

/// Byte di una tabella (numeri big-endian).
#[derive(Clone, Copy, Default)]
pub(super) struct B<'a>(pub &'a [u8]);

impl<'a> B<'a> {
    pub fn u8(self, o: usize) -> Option<u8> {
        self.0.get(o).copied()
    }
    pub fn u16(self, o: usize) -> Option<u16> {
        Some(u16::from_be_bytes(self.0.get(o..)?.get(..2)?.try_into().ok()?))
    }
    pub fn i16(self, o: usize) -> Option<i16> {
        self.u16(o).map(|v| v as i16)
    }
    pub fn u32(self, o: usize) -> Option<u32> {
        Some(u32::from_be_bytes(self.0.get(o..)?.get(..4)?.try_into().ok()?))
    }
    pub fn from(self, o: usize) -> Option<B<'a>> {
        self.0.get(o..).map(B)
    }
    /// Sottotabella a cui puntano i 16 bit in `o`; 0 = non c'è.
    pub fn sub(self, o: usize) -> Option<B<'a>> {
        self.u16(o).filter(|v| *v != 0).and_then(|v| self.from(v as usize))
    }
    pub fn sub32(self, o: usize) -> Option<B<'a>> {
        self.u32(o).filter(|v| *v != 0).and_then(|v| self.from(v as usize))
    }
}

/// Ricerca binaria su `n` voci in ordine: `f` dice dove sta quella cercata rispetto alla voce `i`.
pub(super) fn search(n: usize, f: impl Fn(usize) -> Option<core::cmp::Ordering>) -> Option<usize> {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let m = (lo + hi) / 2;
        match f(m)? {
            core::cmp::Ordering::Less => hi = m,
            core::cmp::Ordering::Greater => lo = m + 1,
            core::cmp::Ordering::Equal => return Some(m),
        }
    }
    None
}

/// `v` rispetto a un intervallo.
pub(super) fn within<N: PartialOrd>(v: N, a: N, b: N) -> core::cmp::Ordering {
    if v < a {
        core::cmp::Ordering::Less
    } else if v > b {
        core::cmp::Ordering::Greater
    } else {
        core::cmp::Ordering::Equal
    }
}

macro_rules! tables {
    ($($id:ident $tag:literal)*) => {
        #[derive(Clone, Copy)]
        pub(super) enum T { $($id),* }
        const TAGS: &[&[u8; 4]] = &[$($tag),*];
    };
}
tables! {
    Head b"head" Hhea b"hhea" Hmtx b"hmtx" Cmap b"cmap" Os2 b"OS/2" Loca b"loca" Glyf b"glyf" Cff1 b"CFF " Cff2 b"CFF2"
    Fvar b"fvar" Avar b"avar" Gvar b"gvar" Hvar b"HVAR" Gsub b"GSUB" Gpos b"GPOS" Gdef b"GDEF" Kern b"kern"
    Colr b"COLR" Cpal b"CPAL"
}

pub struct Font {
    d: Cow<'static, [u8]>,
    /// Dove sta ogni tabella di `TAGS` (inizio, lunghezza).
    tab: [(usize, usize); TAGS.len()],
    /// Impronta dell'indice delle tabelle, somme di controllo comprese: distingue un file dall'altro.
    pub id: u32,
    /// Unità per em.
    pub upem: i32,
    /// Sopra la linea di base, sotto, spazio in più fra due righe (unità del carattere).
    pub line: (i32, i32, i32),
    /// Larghezza media di un segno e della scatola che li contiene tutti.
    pub room: (i32, i32),
    /// Tavola dei segni: inizio, formato, codici dei simboli (0xF000 e oltre).
    cmap: (usize, u16, bool),
    pub(super) axes: Vec<Axis>,
    cff: Option<Cff>,
}

impl core::fmt::Debug for Font {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Font({:08x})", self.id)
    }
}

/// Contorni TrueType di un glifo mentre si compone: punti (x, y, sulla curva) e ultimo di ognuno.
#[derive(Default)]
struct Outline {
    p: Vec<(f32, f32, bool)>,
    ends: Vec<usize>,
}

const MAX_POINTS: usize = 20_000;

impl Font {
    /// Apre un file sfnt. `None` se non ha contorni che sappiamo disegnare.
    pub fn open(d: impl Into<Cow<'static, [u8]>>) -> Option<Font> {
        let d = d.into();
        let b = B(&d);
        let n = b.u16(4)? as usize;
        let mut tab = [(0, 0); TAGS.len()];
        for r in (0..n).map(|i| 12 + 16 * i) {
            let (tag, at, len) = (b.0.get(r..r + 4)?, b.u32(r + 8)? as usize, b.u32(r + 12)? as usize);
            if let Some(i) = TAGS.iter().position(|t| *t == tag) {
                if at < d.len() {
                    tab[i] = (at, len.min(d.len() - at));
                }
            }
        }
        let id = b.0.iter().take(12 + 16 * n).fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193));
        let mut f = Font { d, tab, id, upem: 0, line: (0, 0, 0), room: (0, 0), cmap: (0, 0, false), axes: Vec::new(), cff: None };
        f.upem = f.t(T::Head).u16(18).filter(|u| (16..=16384).contains(u))? as i32;
        f.line = f.metrics()?;
        let edge = |at: usize| f.t(T::Head).i16(at).map_or(0, |v| v as i32);
        f.room = (f.t(T::Os2).i16(2).map_or(0, |v| v as i32), edge(40) - edge(36));
        f.cmap = f.chars().unwrap_or_default();
        f.axes = vary::axes(f.t(T::Fvar)).unwrap_or_default();
        f.cff = Cff::open(f.t(T::Cff1), f.t(T::Cff2));
        ((f.has(T::Glyf) && f.has(T::Loca)) || f.cff.is_some()).then_some(f)
    }

    pub(super) fn t(&self, t: T) -> B<'_> {
        let (at, len) = self.tab[t as usize];
        B(&self.d[at..at + len])
    }

    fn has(&self, t: T) -> bool {
        self.tab[t as usize].1 > 0
    }

    /// Quale altezza di riga vale: OS/2 se il carattere lo chiede o `hhea` è vuota, altrimenti `hhea`.
    fn metrics(&self) -> Option<(i32, i32, i32)> {
        let (h, o) = (self.t(T::Hhea), self.t(T::Os2));
        let three = |b: B, at: usize| Some((b.i16(at)? as i32, -(b.i16(at + 2)? as i32), b.i16(at + 4)? as i32));
        let hhea = three(h, 4)?;
        let typo = three(o, 68).filter(|t| t.0 != 0 || t.1 != 0);
        let v = if o.u16(62).is_some_and(|s| s & 0x80 != 0) { typo.unwrap_or(hhea) } else if hhea.0 != 0 || hhea.1 != 0 { hhea } else { typo.unwrap_or(hhea) };
        Some((v.0, v.1, v.2.max(0)))
    }

    /// Le misure di OS/2 sopra e sotto la linea di base, se ci sono.
    pub(super) fn typo(&self) -> Option<(i32, i32)> {
        let o = self.t(T::Os2);
        Some((o.i16(68)? as i32, -(o.i16(70)? as i32))).filter(|t| t.0 > 0 && t.0 + t.1 >= t.0)
    }

    /// Migliore tavola dei segni: Unicode intera, poi quella a 16 bit, poi simboli e la vecchia Mac.
    fn chars(&self) -> Option<(usize, u16, bool)> {
        let t = self.t(T::Cmap);
        let mut best = (0, (0, 0, false));
        for r in (0..t.u16(2)? as usize).map(|i| 4 + 8 * i) {
            let at = t.u32(r + 4)? as usize;
            let (who, Some(f)) = ((t.u16(r)?, t.u16(r + 2)?), t.u16(at)) else { continue };
            let score = match (who, f) {
                (_, 12) => 4,
                ((3, 1) | (0, _), 4 | 6) => 3,
                ((3, 0), 4 | 6) => 2,
                (_, 0 | 4 | 6) => 1,
                _ => 0,
            };
            if score > best.0 {
                best = (score, (at, f, who == (3, 0)));
            }
        }
        (best.0 > 0).then_some(best.1)
    }

    /// Segno di un carattere; 0 = manca.
    pub fn gid(&self, c: char) -> u16 {
        let c = c as u32;
        let g = self.look(c).unwrap_or(0);
        if g == 0 && self.cmap.2 && c < 0x100 { self.look(0xf000 + c).unwrap_or(0) } else { g }
    }

    fn look(&self, c: u32) -> Option<u16> {
        let t = self.t(T::Cmap).from(self.cmap.0)?;
        match self.cmap.1 {
            12 => {
                let i = search(t.u32(12)? as usize, |i| Some(within(c, t.u32(16 + 12 * i)?, t.u32(20 + 12 * i)?)))?;
                u16::try_from(t.u32(24 + 12 * i)?.wrapping_add(c - t.u32(16 + 12 * i)?)).ok()
            }
            4 => {
                let (c, n) = (u16::try_from(c).ok()?, t.u16(6)? as usize / 2);
                let i = search(n, |i| Some(within(c, t.u16(16 + 2 * n + 2 * i)?, t.u16(14 + 2 * i)?)))?;
                let (first, delta, r) = (t.u16(16 + 2 * n + 2 * i)?, t.u16(16 + 4 * n + 2 * i)?, 16 + 6 * n + 2 * i);
                match t.u16(r)? {
                    0 => Some(c.wrapping_add(delta)),
                    o => t.u16(r + o as usize + 2 * (c - first) as usize).filter(|g| *g != 0).map(|g| g.wrapping_add(delta)),
                }
            }
            6 => c.checked_sub(t.u16(6)? as u32).filter(|i| *i < t.u16(8).unwrap_or(0) as u32).and_then(|i| t.u16(10 + 2 * i as usize)),
            _ => (c < 256).then(|| t.u8(6 + c as usize)).flatten().map(|g| g as u16),
        }
    }

    /// Posizione degli assi chiesta, per le altre funzioni; vuota = i disegni di partenza.
    pub fn place(&self, want: impl Fn(&[u8; 4]) -> Option<f32>) -> Vec<i16> {
        vary::place(&self.axes, self.t(T::Avar), want)
    }

    /// Estremi di un asse.
    pub fn axis(&self, tag: &[u8; 4]) -> Option<(f32, f32)> {
        self.axes.iter().find(|a| a.tag == *tag).map(|a| (a.min, a.max))
    }

    /// Avanzamento in unità del carattere.
    pub fn advance(&self, gid: u16, at: &[i16]) -> i32 {
        let n = self.t(T::Hhea).u16(34).unwrap_or(0) as usize;
        let base = self.t(T::Hmtx).u16(4 * (gid as usize).min(n.max(1) - 1)).unwrap_or(0) as i32;
        if at.is_empty() {
            return base;
        }
        let d = vary::advance(self.t(T::Hvar), gid, at).or_else(|| {
            // Senza `HVAR` l'avanzamento è negli ultimi quattro punti finti del glifo.
            let n = self.simple_points(gid).unwrap_or(0);
            let d = vary::deltas(self.t(T::Gvar), gid, at, &alloc::vec![(0.0, 0.0); n + 4], &[])?;
            Some(d[n + 1].0 - d[n].0)
        });
        base + crate::math::floor(d.unwrap_or(0.0) + 0.5) as i32
    }

    /// Contorno in em, con la penna nell'origine e y verso il basso.
    pub fn outline(&self, gid: u16, at: &[i16]) -> Path {
        let k = 1.0 / self.upem as f32;
        let mut path = Path::default();
        if let Some(c) = &self.cff {
            let t = if self.has(T::Cff1) { self.t(T::Cff1) } else { self.t(T::Cff2) };
            c.outline(t, gid, at, k, &mut path.0);
            return path;
        }
        let mut o = Outline::default();
        if self.glyph(gid, at, &mut o, 0).is_none() {
            return path;
        }
        // Il disegno comincia dove dicono le metriche, anche se i suoi punti stanno altrove.
        let (n, g, h) = (self.t(T::Hhea).u16(34).unwrap_or(0) as usize, gid as usize, self.t(T::Hmtx));
        let left = if g < n { h.i16(4 * g + 2) } else { h.i16(2 * n + 2 * g) };
        let dx = self.raw(gid).and_then(|b| Some((left? as i32 - b.i16(2)? as i32) as f32)).unwrap_or(0.0);
        let pt = |p: &(f32, f32, bool)| ((p.0 + dx) * k, -p.1 * k);
        let mid = |a: P, b: P| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let mut s = 0;
        for &e in &o.ends {
            let c = &o.p[s..=e];
            s = e + 1;
            let n = c.len();
            if n < 2 {
                continue;
            }
            // Si parte da un punto sulla curva o, se non ce n'è, a metà fra due fuori curva.
            let (start, i0) = c.iter().position(|p| p.2).map_or_else(|| (mid(pt(&c[n - 1]), pt(&c[0])), 0), |i| (pt(&c[i]), i + 1));
            path.0.push(Seg::Move(start));
            let mut ctl = None;
            for i in i0..i0 + n {
                let (q, on) = (pt(&c[i % n]), c[i % n].2);
                match (on, ctl) {
                    (true, Some(a)) => path.0.push(Seg::Quad(a, q)),
                    (true, None) => path.0.push(Seg::Line(q)),
                    (false, Some(a)) => path.0.push(Seg::Quad(a, mid(a, q))),
                    (false, None) => {}
                }
                ctl = (!on).then_some(q);
            }
            path.0.push(ctl.map_or(Seg::Close, |a| Seg::Quad(a, start)));
        }
        path
    }

    /// Byte di un glifo `glyf`; `None` se vuoto.
    fn raw(&self, gid: u16) -> Option<B<'_>> {
        let (l, g) = (self.t(T::Loca), gid as usize);
        let (s, e) = if self.t(T::Head).i16(50)? != 0 {
            (l.u32(4 * g)? as usize, l.u32(4 * g + 4)? as usize)
        } else {
            (2 * l.u16(2 * g)? as usize, 2 * l.u16(2 * g + 2)? as usize)
        };
        self.t(T::Glyf).0.get(s..e).filter(|d| !d.is_empty()).map(B)
    }

    /// Quanti punti (o componenti) ha un glifo, per i punti finti che li seguono.
    fn simple_points(&self, gid: u16) -> Option<usize> {
        let g = self.raw(gid)?;
        match g.i16(0)? {
            n if n > 0 => Some(g.u16(8 + 2 * n as usize)? as usize + 1),
            0 => Some(0),
            _ => {
                let (mut p, mut n) = (10, 1);
                while let Some(f) = g.u16(p).filter(|f| f & 0x20 != 0) {
                    p += part_len(f);
                    n += 1;
                }
                Some(n)
            }
        }
    }

    fn glyph(&self, gid: u16, at: &[i16], o: &mut Outline, depth: u8) -> Option<()> {
        let Some(g) = self.raw(gid) else { return Some(()) };
        let nc = g.i16(0)?;
        if nc < 0 {
            return self.composite(g, gid, at, o, depth);
        }
        let (nc, base) = (nc as usize, o.p.len());
        if nc == 0 {
            return Some(());
        }
        let n = g.u16(8 + 2 * nc)? as usize + 1;
        if base + n > MAX_POINTS {
            return None;
        }
        let mut last = base;
        for i in 0..nc {
            let e = base + g.u16(10 + 2 * i)? as usize;
            if e < last || e >= base + n {
                return None;
            }
            last = e + 1;
            o.ends.push(e);
        }
        let mut p = 12 + 2 * nc + g.u16(10 + 2 * nc)? as usize;
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n {
            let f = g.u8(p)?;
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let r = (g.u8(p)? as usize).min(n - flags.len());
                p += 1;
                flags.resize(flags.len() + r, f);
            }
        }
        // Coordinate: bit 1 (x) / 2 (y) = byte corto; bit 4 (x) / 5 (y) = segno o valore uguale.
        let mut read = |short: u8, same: u8| {
            let mut v = 0i32;
            flags.iter().map(|f| {
                if f & short != 0 {
                    let d = g.u8(p)? as i32;
                    p += 1;
                    v += if f & same != 0 { d } else { -d };
                } else if f & same == 0 {
                    v += g.i16(p)? as i32;
                    p += 2;
                }
                Some(v as f32)
            }).collect::<Option<Vec<f32>>>()
        };
        let (xs, ys) = (read(2, 16)?, read(4, 32)?);
        let mut pts: Vec<P> = xs.into_iter().zip(ys).collect();
        if !at.is_empty() {
            let ends: Vec<usize> = o.ends[o.ends.len() - nc..].iter().map(|e| e - base).collect();
            pts.extend([(0.0, 0.0); 4]);
            if let Some(d) = vary::deltas(self.t(T::Gvar), gid, at, &pts, &ends) {
                for (p, d) in pts.iter_mut().zip(d) {
                    *p = (p.0 + d.0, p.1 + d.1);
                }
            }
        }
        o.p.extend(pts.iter().zip(&flags).map(|(p, f)| (p.0, p.1, f & 1 != 0)));
        Some(())
    }

    /// Glifo fatto di altri glifi, ognuno spostato, girato o ingrandito.
    fn composite(&self, g: B, gid: u16, at: &[i16], o: &mut Outline, depth: u8) -> Option<()> {
        if depth > 5 {
            return None;
        }
        let base = o.p.len();
        let shift = if at.is_empty() { None } else {
            let n = self.simple_points(gid)?;
            vary::deltas(self.t(T::Gvar), gid, at, &alloc::vec![(0.0, 0.0); n + 4], &[])
        };
        let (mut p, mut k) = (10, 0);
        loop {
            let (f, part) = (g.u16(p)?, g.u16(p + 2)?);
            let (a, b) = if f & 1 != 0 { (g.u16(p + 4)?, g.u16(p + 6)?) } else { (g.u8(p + 4)? as u16, g.u8(p + 5)? as u16) };
            let s = |i: usize| Some(g.i16(p + if f & 1 != 0 { 8 } else { 6 } + 2 * i)? as f32 / 16384.0);
            let m = match f & 0xc8 {
                0 => [1.0, 0.0, 0.0, 1.0],
                0x08 => [s(0)?, 0.0, 0.0, s(0)?],
                0x40 => [s(0)?, 0.0, 0.0, s(1)?],
                _ => [s(0)?, s(1)?, s(2)?, s(3)?],
            };
            let from = o.p.len();
            self.glyph(part, at, o, depth + 1)?;
            for q in &mut o.p[from..] {
                (q.0, q.1) = (m[0] * q.0 + m[2] * q.1, m[1] * q.0 + m[3] * q.1);
            }
            let (dx, dy) = if f & 2 != 0 {
                let (x, y) = if f & 1 != 0 { (a as i16 as f32, b as i16 as f32) } else { (a as u8 as i8 as f32, b as u8 as i8 as f32) };
                let d = shift.as_ref().and_then(|d| d.get(k)).copied().unwrap_or_default();
                let (x, y) = (x + d.0, y + d.1);
                // SCALED_COMPONENT_OFFSET: lo spostamento segue la scala del pezzo.
                if f & 0x800 != 0 { (x * crate::math::hypot(m[0], m[1]), y * crate::math::hypot(m[2], m[3])) } else { (x, y) }
            } else {
                // Aggancio: il punto `b` del pezzo va sul punto `a` di quello che c'è già.
                let (u, v) = (o.p.get(base + a as usize)?, o.p.get(from + b as usize)?);
                (u.0 - v.0, u.1 - v.1)
            };
            for q in &mut o.p[from..] {
                (q.0, q.1) = (q.0 + dx, q.1 + dy);
            }
            if f & 0x20 == 0 {
                return Some(());
            }
            p += part_len(f);
            k += 1;
        }
    }

    /// Strati colorati di un glifo (`COLR` 0): glifo e colore, `None` = quello del testo.
    pub fn layers(&self, gid: u16) -> Option<Vec<(u16, Option<Color>)>> {
        let (c, p) = (self.t(T::Colr), self.t(T::Cpal));
        let (at, list) = (c.u32(4)? as usize, c.u32(8)? as usize);
        let i = search(c.u16(2)? as usize, |i| Some(gid.cmp(&c.u16(at + 6 * i)?)))?;
        // Un'emoji ha qualche decina di strati.
        let (first, n) = (c.u16(at + 6 * i + 2)? as usize, c.u16(at + 6 * i + 4)?.min(1024) as usize);
        let colors = p.u32(8)? as usize + 4 * p.u16(12)? as usize;
        (first..first + n).map(|l| {
            let k = c.u16(list + 4 * l + 2)?;
            let ink = p.from(colors + 4 * k as usize).filter(|_| k != 0xffff);
            Some((c.u16(list + 4 * l)?, match ink {
                Some(b) => Some(Color { b: b.u8(0)?, g: b.u8(1)?, r: b.u8(2)?, a: b.u8(3)? }),
                None => None,
            }))
        }).collect()
    }

    /// Ha glifi a colori (emoji)?
    pub fn colored(&self) -> bool {
        self.has(T::Colr) && self.has(T::Cpal)
    }
}

/// Byte di un componente, intestazione compresa.
fn part_len(f: u16) -> usize {
    let scale = match f & 0xc8 {
        0 => 0,
        0x08 => 2,
        0x40 => 4,
        _ => 8,
    };
    4 + if f & 1 != 0 { 4 } else { 2 } + scale
}
