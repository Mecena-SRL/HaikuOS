//! Dalle lettere ai segni messi in fila: sostituzioni (`GSUB`: legature, varianti) e posizioni
//! (`GPOS` o `kern`: coppie di lettere vicine, accenti).

use super::open::{search, within, Font, B, T};
use super::vary;
use alloc::vec::Vec;

/// Segno da disegnare. Le misure sono in 1/65536 di em.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glyph {
    pub gid: u16,
    /// Quale carattere della lista lo disegna.
    pub cut: u8,
    /// Spazio (per `word-spacing`).
    pub space: bool,
    /// Accento sopra il segno prima: non avanza e non prende la spaziatura.
    pub mark: bool,
    /// Serve solo a scegliere una legatura.
    pub(super) ghost: bool,
    pub adv: i32,
    pub dx: i32,
    /// Verso l'alto.
    pub dy: i32,
}

/// Regola attiva: posizione, segni da cui può partire (i loro 8 bit bassi).
struct Lookup {
    at: usize,
    seen: [u64; 4],
    /// Legature e varianti facoltative: spente quando le lettere sono spaziate.
    extra: bool,
}

/// Regole di un carattere per le funzioni volute.
#[derive(Default)]
pub(super) struct Rules {
    subst: Vec<Lookup>,
    any: [u64; 4],
    kern: Vec<Lookup>,
    marks: Vec<Lookup>,
}

impl Rules {
    /// Il carattere dice da sé dove vanno gli accenti.
    pub fn attaches(&self) -> bool {
        !self.marks.is_empty()
    }
}

fn has(s: &[u64; 4], g: u16) -> bool {
    s[(g >> 6 & 3) as usize] >> (g & 63) & 1 != 0
}

/// Posto di un segno in una tabella di copertura.
fn cover(t: B, g: u16) -> Option<usize> {
    let n = t.u16(2)? as usize;
    if t.u16(0)? == 1 {
        return search(n, |i| Some(g.cmp(&t.u16(4 + 2 * i)?)));
    }
    let i = search(n, |i| Some(within(g, t.u16(4 + 6 * i)?, t.u16(6 + 6 * i)?)))?;
    Some(t.u16(8 + 6 * i)? as usize + (g - t.u16(4 + 6 * i)?) as usize)
}

/// Classe di un segno (0 se non ne ha).
fn class(t: B, g: u16) -> u16 {
    let find = || {
        if t.u16(0)? == 1 {
            let i = g.checked_sub(t.u16(2)?)?;
            return if i < t.u16(4)? { t.u16(6 + 2 * i as usize) } else { None };
        }
        let i = search(t.u16(2)? as usize, |i| Some(within(g, t.u16(4 + 6 * i)?, t.u16(6 + 6 * i)?)))?;
        t.u16(8 + 6 * i)
    };
    find().unwrap_or(0)
}

/// Tipo e tabella della parte `i` di una regola; `ext` è il tipo che rimanda altrove.
fn part(l: B, i: usize, ext: u16) -> Option<(u16, B)> {
    let (kind, s) = (l.u16(0)?, l.sub(6 + 2 * i)?);
    if kind == ext { Some((s.u16(2)?, s.sub32(4)?)) } else { Some((kind, s)) }
}

fn parts(l: B, ext: u16) -> impl Iterator<Item = (u16, B)> {
    (0..l.u16(4).unwrap_or(0) as usize).filter_map(move |i| part(l, i, ext))
}

/// Tabella dei segni da cui una parte può cominciare.
fn first(kind: u16, s: B, gsub: bool) -> Option<B> {
    match (s.u16(0)?, kind, gsub) {
        (3, 5, true) | (3, 7, false) => s.sub(6),
        (3, 6, true) | (3, 8, false) => s.sub(4 + 2 * s.u16(2)? as usize + 2),
        _ => s.sub(2),
    }
}

/// Le funzioni che con gli assi in `at` hanno un'altra tabella (il dollaro dei pesi forti).
fn swaps<'a>(t: B<'a>, at: &[i16]) -> Option<B<'a>> {
    let v = t.u16(2).filter(|minor| *minor > 0).and_then(|_| t.sub32(10))?;
    let holds = |c: B| {
        let a = at.get(c.u16(2)? as usize).copied().unwrap_or(0);
        Some(c.u16(0)? == 1 && (c.i16(4)?..=c.i16(6)?).contains(&a))
    };
    let all = |s: B| (0..s.u16(0).unwrap_or(0) as usize).all(|k| s.sub32(2 + 4 * k).and_then(holds) == Some(true));
    let i = (0..v.u32(4)?.min(256) as usize).find(|i| v.sub32(8 + 8 * i).map_or(true, all))?;
    v.sub32(12 + 8 * i)
}

/// Regole delle funzioni volute, nell'ordine del carattere.
fn collect(t: B, gsub: bool, axes: &[i16], want: &dyn Fn(&[u8; 4]) -> Option<bool>) -> Option<Vec<Lookup>> {
    let (scripts, features, lookups) = (t.sub(4)?, t.sub(6)?, t.sub(8)?);
    let n = scripts.u16(0)? as usize;
    let named = |tag: &[u8]| (0..n).find(|i| scripts.0.get(2 + 6 * i..6 + 6 * i) == Some(tag));
    let script = scripts.sub(6 + 6 * named(b"latn").or_else(|| named(b"DFLT")).unwrap_or(0))?;
    let lang = script.sub(0).or_else(|| script.sub(8))?;
    // Le varianti obbligate dagli assi vengono prima di tutto il resto.
    let mut on: Vec<(bool, u16, bool)> = Vec::new();
    let own = (0..lang.u16(4)? as usize).filter_map(|i| lang.u16(6 + 2 * i));
    let swaps = swaps(t, axes);
    let other = |f: u16| swaps.and_then(|s| (0..s.u16(4)? as usize).find(|i| s.u16(6 + 6 * i) == Some(f)).and_then(|i| s.sub32(8 + 6 * i)));
    for f in own.chain(lang.u16(2).filter(|r| *r != 0xffff)) {
        let at = 2 + 6 * f as usize;
        let Some(tag) = features.0.get(at..at + 4).and_then(|t| <&[u8; 4]>::try_from(t).ok()) else { continue };
        let Some(extra) = want(tag) else { continue };
        let f = other(f).or_else(|| features.sub(at + 4))?;
        on.extend((0..f.u16(2)? as usize).filter_map(|i| f.u16(4 + 2 * i)).map(|l| (tag != b"rvrn", l, extra)));
    }
    on.sort_unstable();
    on.dedup_by_key(|l| l.1);
    Some(on.into_iter().filter_map(|(_, l, extra)| {
        let at = lookups.u16(2 + 2 * l as usize)? as usize;
        let mut seen = [0u64; 4];
        for (kind, s) in parts(lookups.from(at)?, if gsub { 7 } else { 9 }) {
            let c = first(kind, s, gsub)?;
            for i in 0..c.u16(2)? as usize {
                let (a, b) = if c.u16(0)? == 1 { (c.u16(4 + 2 * i)?, c.u16(4 + 2 * i)?) } else { (c.u16(4 + 6 * i)?, c.u16(6 + 6 * i)?) };
                for g in a..=b.min(a.saturating_add(255)) {
                    seen[(g >> 6 & 3) as usize] |= 1 << (g & 63);
                }
            }
        }
        Some(Lookup { at, seen, extra })
    }).collect())
}

impl Rules {
    /// `want`: per ogni funzione, spenta (`None`) o accesa (`true` = solo se non c'è spaziatura).
    pub fn new(f: &Font, axes: &[i16], subst: &dyn Fn(&[u8; 4]) -> Option<bool>, kern: bool) -> Rules {
        let mut r = Rules { subst: collect(f.t(T::Gsub), true, axes, subst).unwrap_or_default(), ..Rules::default() };
        for l in &r.subst {
            (0..4).for_each(|i| r.any[i] |= l.seen[i]);
        }
        let pos = |tags: &'static [&'static [u8; 4]]| collect(f.t(T::Gpos), false, axes, &move |t| tags.contains(&t).then_some(false)).unwrap_or_default();
        r.marks = pos(&[b"mark", b"mkmk"]);
        if kern {
            r.kern = pos(&[b"kern"]);
        }
        r
    }

    /// Qualche sostituzione può partire da questo segno?
    pub fn starts(&self, g: u16) -> bool {
        has(&self.any, g)
    }
}

/// Quante sostituzioni al massimo per parola: ferma i caratteri fatti male.
const BUDGET: u32 = 4096;
/// Segni riconosciuti al massimo da una regola.
const LONG: usize = 64;

struct Subst<'a, 'b> {
    lookups: B<'a>,
    gdef: Option<B<'a>>,
    buf: &'b mut Vec<Glyph>,
    left: u32,
}

/// Applica le sostituzioni ai segni di una parola, tutti dello stesso carattere.
pub(super) fn substitute(f: &Font, r: &Rules, spaced: bool, buf: &mut Vec<Glyph>) {
    let Some(lookups) = f.t(T::Gsub).sub(8) else { return };
    let mut s = Subst { lookups, gdef: f.t(T::Gdef).sub(4), buf, left: BUDGET };
    for l in &r.subst {
        if l.extra && spaced {
            continue;
        }
        let mut i = 0;
        while i < s.buf.len() {
            i = if has(&l.seen, s.buf[i].gid) { s.apply(l.at, i, 0) } else { None }.unwrap_or(i + 1);
        }
    }
}

impl<'a> Subst<'a, '_> {
    /// Segno da saltare per questa regola (accenti, basi o legature).
    fn skip(&self, flag: u16, i: usize) -> bool {
        // Il bit k della regola salta la classe k: 1 basi, 2 legature, 3 accenti.
        flag & 0xe != 0 && self.gdef.is_some_and(|c| matches!(class(c, self.buf[i].gid), k @ 1..=3 if flag >> k & 1 != 0))
    }

    fn after(&self, flag: u16, mut i: usize) -> Option<usize> {
        loop {
            i += 1;
            if i >= self.buf.len() {
                return None;
            }
            if !self.skip(flag, i) {
                return Some(i);
            }
        }
    }

    fn before(&self, flag: u16, mut i: usize) -> Option<usize> {
        loop {
            i = i.checked_sub(1)?;
            if !self.skip(flag, i) {
                return Some(i);
            }
        }
    }

    /// Prova la regola in `at` sul segno `i`; se vale, dice da dove continuare.
    fn apply(&mut self, at: usize, i: usize, depth: u8) -> Option<usize> {
        self.left = self.left.checked_sub(1)?;
        let l = self.lookups.from(at)?;
        let flag = l.u16(2)?;
        if self.skip(flag, i) {
            return None;
        }
        parts(l, 7).find_map(|(kind, s)| self.one(kind, s, flag, i, depth))
    }

    fn one(&mut self, kind: u16, s: B<'a>, flag: u16, i: usize, depth: u8) -> Option<usize> {
        let g = self.buf[i].gid;
        let fmt = s.u16(0)?;
        if kind == 5 || kind == 6 {
            return self.context(kind == 6, fmt, s, flag, i, depth);
        }
        let c = cover(s.sub(2)?, g)?;
        match kind {
            1 => self.buf[i].gid = if fmt == 1 { g.wrapping_add(s.u16(4)?) } else { s.u16(6 + 2 * c)? },
            2 => {
                let q = s.sub(6 + 2 * c)?;
                let n = q.u16(0)? as usize;
                if n == 0 || self.buf.len() + n > 8192 {
                    return None;
                }
                let base = self.buf[i];
                self.buf.splice(i..=i, (0..n).map(|k| Glyph { gid: q.u16(2 + 2 * k).unwrap_or(0), ..base }));
                return Some(i + n);
            }
            3 => self.buf[i].gid = s.sub(6 + 2 * c)?.u16(2)?,
            4 => {
                let set = s.sub(6 + 2 * c)?;
                return (0..set.u16(0)? as usize).find_map(|k| {
                    let lig = set.sub(2 + 2 * k)?;
                    let n = (lig.u16(2)? as usize).checked_sub(1)?;
                    let (mut at, mut to) = ([0; LONG], i);
                    for (j, a) in at.get_mut(..n)?.iter_mut().enumerate() {
                        to = self.after(flag, to).filter(|&t| Some(self.buf[t].gid) == lig.u16(4 + 2 * j))?;
                        *a = to;
                    }
                    self.buf[i].gid = lig.u16(0)?;
                    at[..n].iter().rev().for_each(|&a| {
                        self.buf.remove(a);
                    });
                    Some(i + 1)
                });
            }
            _ => return None,
        }
        Some(i + 1)
    }

    /// Regole che guardano i segni vicini (tipi 5 e 6): prima, dentro, dopo; poi altre regole nei
    /// posti riconosciuti.
    fn context(&mut self, chain: bool, fmt: u16, s: B<'a>, flag: u16, i: usize, depth: u8) -> Option<usize> {
        if depth > 4 {
            return None;
        }
        let g = self.buf[i].gid;
        if fmt == 3 {
            return self.matches(chain, s, 2, fmt, [None; 3], flag, i, depth);
        }
        let c = cover(s.sub(2)?, g)?;
        // Classi di quello che precede, del centro e di quello che segue.
        let kinds = match (fmt, chain) {
            (2, true) => [s.sub(4), s.sub(6), s.sub(8)],
            (2, false) => [None, s.sub(4), None],
            _ => [None; 3],
        };
        let (set, sets) = match (fmt, chain) {
            (1, _) => (c, 4),
            (_, true) => (class(kinds[1]?, g) as usize, 10),
            _ => (class(kinds[1]?, g) as usize, 6),
        };
        if set >= s.u16(sets)? as usize {
            return None;
        }
        let rules = s.sub(sets + 2 + 2 * set)?;
        (0..rules.u16(0)? as usize).find_map(|k| self.matches(chain, rules.sub(2 + 2 * k)?, 0, fmt, kinds, flag, i, depth))
    }

    #[allow(clippy::too_many_arguments)]
    fn matches(&mut self, chain: bool, r: B<'a>, mut o: usize, fmt: u16, kinds: [Option<B<'a>>; 3], flag: u16, i: usize, depth: u8) -> Option<usize> {
        let test = |o: usize, side: usize, g: u16| {
            r.u16(o).is_some_and(|v| match fmt {
                1 => v == g,
                2 => v == kinds[side].map_or(0, |k| class(k, g)),
                _ => r.from(v as usize).and_then(|c| cover(c, g)).is_some(),
            })
        };
        if chain {
            let (n, mut at) = (r.u16(o)? as usize, i);
            for k in 0..n {
                at = self.before(flag, at).filter(|&a| test(o + 2 + 2 * k, 0, self.buf[a].gid))?;
            }
            o += 2 + 2 * n;
        }
        // Nei formati 1 e 2 il primo segno del centro è già riconosciuto e non è scritto.
        let n = r.u16(o)? as usize;
        let (records, skip) = if chain { (None, 0) } else { (Some(r.u16(o + 2)? as usize), 2) };
        o += 2 + skip;
        let known = (fmt != 3) as usize;
        let mut at = [0; LONG];
        if n == 0 || n > LONG {
            return None;
        }
        at[0] = i;
        if known == 0 && !test(o, 1, self.buf[i].gid) {
            return None;
        }
        for k in 1..n {
            at[k] = self.after(flag, at[k - 1]).filter(|&a| test(o + 2 * (k - known), 1, self.buf[a].gid))?;
        }
        o += 2 * (n - known);
        let records = match records {
            Some(r) => r,
            None => {
                let (n, mut a) = (r.u16(o)? as usize, at[n - 1]);
                for k in 0..n {
                    a = self.after(flag, a).filter(|&a| test(o + 2 + 2 * k, 2, self.buf[a].gid))?;
                }
                o += 4 + 2 * n;
                r.u16(o - 2)? as usize
            }
        };
        let mut end = at[n - 1] + 1;
        for k in 0..records {
            let (seq, l) = (r.u16(o + 4 * k)? as usize, r.u16(o + 4 * k + 2)? as usize);
            let (Some(&p), Some(l)) = (at[..n].get(seq), self.lookups.u16(2 + 2 * l)) else { continue };
            let len = self.buf.len();
            if p < len {
                self.apply(l as usize, p, depth + 1);
            }
            // Una regola interna può accorciare o allungare: i posti dopo si spostano.
            let by = self.buf.len() as isize - len as isize;
            at[..n].iter_mut().filter(|a| **a > p).for_each(|a| *a = a.saturating_add_signed(by));
            end = end.saturating_add_signed(by).max(p + 1);
        }
        Some(end.max(i + 1))
    }
}

/// Numero con le sue variazioni (`VariationIndex`) in una tabella di posizioni.
fn vary_by(f: &Font, at: &[i16], base: B, o: usize) -> f32 {
    let find = || {
        let d = base.sub(o).filter(|_| !at.is_empty())?;
        let g = f.t(T::Gdef);
        // Formato 0x8000 = indice nel deposito delle variazioni; gli altri sono per i pixel interi.
        if d.u16(4)? != 0x8000 { None } else { vary::item(g.sub32(14)?, d.u16(0)? as usize, d.u16(2)? as usize, at) }
    };
    find().unwrap_or(0.0)
}

/// Spazio in più fra due segni vicini, in unità del carattere.
pub(super) fn kern(f: &Font, r: &Rules, at: &[i16], a: u16, b: u16) -> i32 {
    let Some(lookups) = f.t(T::Gpos).sub(8).filter(|_| !r.kern.is_empty()) else { return old_kern(f.t(T::Kern), a, b).unwrap_or(0) };
    r.kern.iter().filter(|l| has(&l.seen, a)).filter_map(|l| parts(lookups.from(l.at)?, 9).find_map(|(kind, s)| pair(f, kind, s, at, a, b))).sum()
}

/// Prima parte di una regola che riconosce la coppia.
fn pair(f: &Font, kind: u16, s: B, at: &[i16], a: u16, b: u16) -> Option<i32> {
    if kind != 2 {
        return None;
    }
    let i = cover(s.sub(2)?, a)?;
    let (v1, v2) = (s.u16(4)?, s.u16(6)?);
    let size = 2 * (v1.count_ones() + v2.count_ones()) as usize;
    let (base, o) = if s.u16(0)? == 1 {
        let set = s.sub(10 + 2 * i)?;
        let k = search(set.u16(0)? as usize, |k| Some(b.cmp(&set.u16(2 + k * (2 + size))?)))?;
        (set, 4 + k * (2 + size))
    } else {
        let (x, y) = (class(s.sub(8)?, a) as usize, class(s.sub(10)?, b) as usize);
        let (n1, n2) = (s.u16(12)? as usize, s.u16(14)? as usize);
        if x >= n1 || y >= n2 {
            return None;
        }
        (s, 16 + (x * n2 + y) * size)
    };
    if v1 & 4 == 0 {
        return Some(0);
    }
    let adv = base.i16(o + 2 * (v1 & 3).count_ones() as usize)? as f32;
    let var = if v1 & 0x40 != 0 { vary_by(f, at, base, o + 2 * (v1 & 0x3f).count_ones() as usize) } else { 0.0 };
    Some(crate::math::floor(adv + var + 0.5) as i32)
}

/// Tabella `kern` dei caratteri vecchi (formato 0).
fn old_kern(t: B, a: u16, b: u16) -> Option<i32> {
    let mut at = 4;
    for _ in 0..t.u16(2)? {
        let (len, cov) = (t.u16(at + 2)? as usize, t.u16(at + 4)?);
        if cov >> 8 == 0 && cov & 7 == 1 {
            let key = (a as u32) << 16 | b as u32;
            let s = t.from(at + 6)?;
            if let Some(i) = search(s.u16(0)? as usize, |i| Some(key.cmp(&s.u32(8 + 6 * i)?))) {
                return s.i16(12 + 6 * i).map(|v| v as i32);
            }
        }
        at += len;
    }
    None
}

/// Il segno è un accento secondo il carattere?
pub(super) fn is_mark(f: &Font, g: u16) -> bool {
    f.t(T::Gdef).sub(4).is_some_and(|c| class(c, g) == 3)
}

/// Dove va l'accento `m` rispetto all'origine del segno `base` (unità del carattere, y in alto).
pub(super) fn attach(f: &Font, r: &Rules, at: &[i16], base: u16, m: u16) -> Option<(i32, i32)> {
    let lookups = f.t(T::Gpos).sub(8)?;
    let point = |t: B, o: usize| -> Option<(f32, f32)> {
        let a = t.sub(o)?;
        let var = |o| if a.u16(0) == Some(3) { vary_by(f, at, a, o) } else { 0.0 };
        Some((a.i16(2)? as f32 + var(6), a.i16(4)? as f32 + var(8)))
    };
    r.marks.iter().filter(|l| has(&l.seen, m)).find_map(|l| {
        parts(lookups.from(l.at)?, 9).filter(|(kind, _)| matches!(kind, 4 | 6)).find_map(|(_, s)| {
            let (i, j) = (cover(s.sub(2)?, m)?, cover(s.sub(4)?, base)?);
            let (classes, marks, bases) = (s.u16(6)? as usize, s.sub(8)?, s.sub(10)?);
            let c = marks.u16(2 + 4 * i)? as usize;
            let (u, v) = (point(bases, 2 + 2 * (j * classes + c))?, point(marks, 4 + 4 * i)?);
            Some((crate::math::floor(u.0 - v.0 + 0.5) as i32, crate::math::floor(u.1 - v.1 + 0.5) as i32))
        })
    })
}

/// Il carattere ha una sostituzione con questo nome?
pub(super) fn offers(f: &Font, tag: &[u8; 4]) -> bool {
    f.t(T::Gsub).sub(6).is_some_and(|l| (0..l.u16(0).unwrap_or(0) as usize).any(|i| l.0.get(2 + 6 * i..6 + 6 * i) == Some(tag)))
}
