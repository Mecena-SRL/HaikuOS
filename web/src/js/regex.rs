//! Espressioni regolari di ECMAScript: il modello diventa un programma, eseguito con ritorno indietro su una
//! pila esplicita (nessuna ricorsione) e con un tetto di passi e di memoria.
use super::value::{points, Text};
use crate::mem::{Free, Limit};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

type R<X> = Result<X, String>;
const INF: u32 = u32::MAX;
/// Passi per ricerca: oltre, il modello esplode e si ferma.
pub const MAX_STEPS: usize = 60_000_000;
/// Ritorni da ricordare, al massimo.
const MAX_STACK: usize = 1 << 22;
/// Byte degli insiemi di caratteri di un modello, e lavoro per farli.
const LOAD: usize = 16 << 20;
const LARGE: &str = "Regular expression too large";

/// Altri `n` passi, se ce ne sono.
#[inline]
fn spend(steps: &mut usize, n: usize) -> Result<(), ()> {
    *steps = steps.checked_sub(n).ok_or(())?;
    Ok(())
}

/// Insieme di caratteri: intervalli ordinati, più una mappa per i primi 128.
#[derive(Clone, Default, Debug)]
pub struct Set {
    r: Vec<(u32, u32)>,
    low: u128,
    neg: bool,
    ic: bool,
    uni: bool,
    /// Pezzi più lunghi di un carattere (`\q{…}` con `v`), e se secondo lo standard ce ne possono essere.
    strs: Vec<Vec<u32>>,
    may: bool,
}

impl Set {
    fn add(&mut self, a: u32, b: u32) {
        self.r.push((a, b));
    }
    fn tidy(&mut self) {
        self.r.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(self.r.len());
        for (a, b) in self.r.drain(..) {
            match out.last_mut() {
                Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        self.r = out;
        self.strs.sort_unstable();
        self.strs.dedup();
    }
    /// Un pezzo: se è di un carattere solo va con gli altri caratteri.
    fn put(&mut self, w: Vec<u32>) {
        match w[..] {
            [c] => self.add(c, c),
            _ => self.strs.push(w),
        }
    }
    /// Con `v` e `i`: toglie le lettere che hanno una forma più semplice; con `add` ci mette quella.
    fn fold(&mut self, add: bool) {
        self.tidy();
        let (mut gone, mut more) = (Set::default(), Vec::new());
        for (a, b) in &self.r {
            for (p, q) in CASED.iter().filter(|x| x.0 <= *b && x.1 >= *a) {
                for c in *a.max(p)..=*b.min(q) {
                    let k = canon(c, true);
                    if k != c {
                        gone.add(c, c);
                        more.push((k, k));
                    }
                }
            }
        }
        self.r = self.both(&gone, false).r;
        if add {
            self.r.extend(more);
            self.strs.iter_mut().flatten().for_each(|c| *c = canon(*c, true));
        }
        self.tidy();
    }
    fn invert(&mut self) {
        self.tidy();
        let (mut out, mut at) = (Vec::new(), 0);
        for (a, b) in &self.r {
            if *a > at {
                out.push((at, a - 1));
            }
            at = b + 1;
        }
        if at <= 0x10_ffff {
            out.push((at, 0x10_ffff));
        }
        self.r = out;
    }
    fn raw(&self, c: u32) -> bool {
        let i = self.r.partition_point(|x| x.1 < c);
        self.r.get(i).is_some_and(|x| x.0 <= c)
    }
    fn slow(&self, c: u32) -> bool {
        (self.raw(c) || (self.ic && variants(c).into_iter().chain([canon(c, self.uni)]).any(|x| self.raw(x) && canon(x, self.uni) == canon(c, self.uni)))) != self.neg
    }
    /// Prepara la mappa dei caratteri bassi.
    fn seal(mut self, uni: bool) -> Set {
        self.uni = uni;
        self.tidy();
        if self.ic && self.r.last().is_some_and(|x| x.1 >= ODD[0].0) {
            let more: Vec<u32> = ODD.iter().flat_map(|x| x.0..=x.1).filter(|c| self.raw(*c)).map(|c| canon(c, uni)).collect();
            more.into_iter().for_each(|c| self.add(c, c));
            self.tidy();
        }
        self.low = if self.ic {
            (0..128).filter(|c| self.slow(*c)).fold(0, |m, c| m | 1 << c)
        } else {
            let low = self.r.iter().take_while(|r| r.0 < 128).fold(0, |m, r| m | (!0u128 << r.0 & !0u128 >> (127 - r.1.min(127))));
            if self.neg { !low } else { low }
        };
        self
    }
    #[inline]
    fn has(&self, c: u32) -> bool {
        if c < 128 { self.low >> c & 1 != 0 } else { self.slow(c) }
    }
    fn both(&self, o: &Set, keep: bool) -> Set {
        // `&&` e `--`: a pezzi, sui confini dei due insiemi
        let (mut a, mut b) = (self.clone(), o.clone());
        a.tidy();
        b.tidy();
        if !keep {
            b.invert();
        }
        let mut out = Set::default();
        for (x, y) in &a.r {
            let i = b.r.partition_point(|r| r.1 < *x);
            for (p, q) in b.r[i..].iter().take_while(|r| r.0 <= *y) {
                out.add(*p.max(x), *q.min(y));
            }
        }
        out.strs = a.strs.into_iter().filter(|s| b.strs.binary_search(s).is_ok() == keep).collect();
        out.may = a.may && (b.may || !keep);
        out
    }
}

/// Dove stanno le lettere con più di due forme (`ſ`, `ς`, il segno Kelvin…): `variants` da sola non le trova.
const ODD: [(u32, u32); 17] = [
    (0xb5, 0xb5), (0x17f, 0x17f), (0x1c5, 0x1cb), (0x1f2, 0x1f2), (0x345, 0x345), (0x3c2, 0x3c2), (0x3d0, 0x3d6), (0x3f0, 0x3f5), (0x1c80, 0x1c88), (0x1e9b, 0x1e9e), (0x1f88, 0x1faf), (0x1fbc, 0x1fcc), (0x1fd3, 0x1fd3),
    (0x1fe3, 0x1fe3), (0x1ffc, 0x1ffc), (0x2126, 0x212b), (0xfb05, 0xfb05),
];
/// Dove stanno tutte le lettere con una forma più semplice.
const CASED: [(u32, u32); 19] = [
    (0x41, 0x24e), (0x345, 0x556), (0x10a0, 0x10cd), (0x13a0, 0x13f5), (0x1c80, 0x1cbf), (0x1e00, 0x1ffc), (0x2126, 0x2183), (0x24b6, 0x24cf), (0x2c00, 0x2cf2), (0xa640, 0xa7f5), (0xfb05, 0xfb05), (0xff21, 0xff3a),
    (0x10400, 0x104d3), (0x10570, 0x10595), (0x10c80, 0x10cb2), (0x10d50, 0x10d65), (0x118a0, 0x118bf), (0x16e40, 0x16eb8), (0x1e900, 0x1e921),
];
/// Le altre forme maiuscole e minuscole di un carattere.
fn variants(c: u32) -> [u32; 4] {
    let (l, u) = (lower(c), upper(c));
    [l, u, lower(u), upper(l)]
}
fn lower(c: u32) -> u32 {
    one(char::from_u32(c).map(|c| c.to_lowercase()), c)
}
fn upper(c: u32) -> u32 {
    one(char::from_u32(c).map(|c| c.to_uppercase()), c)
}
fn one(i: Option<impl Iterator<Item = char>>, c: u32) -> u32 {
    let Some(mut i) = i else { return c };
    match (i.next(), i.next()) {
        (Some(x), None) => x as u32,
        _ => c,
    }
}
/// Forma unica per il confronto senza maiuscole.
fn canon(c: u32, uni: bool) -> u32 {
    if c < 128 {
        return if (65..=90).contains(&c) { c + 32 } else { c };
    }
    if uni {
        return match c {
            // la `ı` turca resta sé stessa
            0x131 => c,
            0x1fd3 => 0x390,
            0x1fe3 => 0x3b0,
            0xfb05 => 0xfb06,
            _ => lower(upper(c)),
        };
    }
    // senza `u` un carattere non ASCII non diventa mai ASCII
    let u = upper(c);
    if u < 128 { c } else { u }
}

enum N {
    Empty,
    Char(u32, bool),
    Any(bool),
    Set(usize),
    Seq(Vec<N>),
    Alt(Vec<N>),
    Cap(Box<N>, usize),
    /// corpo, minimo, massimo, avido, gruppi dentro
    Rep(Box<N>, u32, u32, bool, usize, usize),
    Look(Box<N>, bool, bool),
    Back(Vec<usize>, bool),
    Named(String, bool),
    Bol(bool),
    Eol(bool),
    Word(bool, bool),
}

#[derive(Clone, Copy, Debug)]
enum I {
    /// Un carattere; `b` = si legge all'indietro.
    Char(u32, bool),
    CharI(u32, bool),
    Any(bool, bool),
    Set(u32, bool),
    /// Ripete l'istruzione dopo, che consuma un carattere: minimo, massimo, avido.
    Many(u32, u32, bool),
    /// Prova di seguito, poi là. I due insiemi dicono con che carattere può cominciare ognuno (`NO` = non si sa):
    /// se uno dei due non può riuscire, non c'è niente da ricordare.
    Split(u32, u32, u32),
    Jmp(u32),
    Save(u32),
    Clear(u32, u32),
    /// Contatore a zero.
    Zero(u32),
    /// contatore, minimo, massimo; avido, uscita nell'istruzione dopo
    Loop(u32, u32, u32),
    LoopTo(u32, bool),
    /// Fine di un giro: contatore, inizio, minimo.
    Again(u32, u32, u32),
    /// Uno sguardo: dove si continua, se è al contrario, se ha dei gruppi dentro.
    Look(u32, bool, bool),
    LookEnd,
    Back(u32, bool, bool),
    Bol(bool),
    Eol(bool),
    Word(bool, bool),
    Match,
}

pub struct Regex {
    pub source: String,
    pub flags: String,
    pub global: bool,
    pub sticky: bool,
    pub unicode: bool,
    /// Gruppi, compreso lo 0 (tutto).
    pub ncaps: usize,
    pub names: Vec<(String, Vec<usize>)>,
    prog: Vec<I>,
    sets: Vec<Set>,
    backs: Vec<Vec<usize>>,
    counters: usize,
    /// Con che caratteri può cominciare.
    first: Option<Set>,
    /// Comincia solo in testa al testo.
    anchored: bool,
    buf: RefCell<Vec<Bt>>,
    /// La memoria di chi l'ha scritta.
    free: Free,
}

/// Un ritorno, in 16 byte: `NO` = nessun posto.
#[derive(Clone, Copy)]
enum Bt {
    /// Riprende da qui.
    At(u32, u32),
    Cap(u32, u32),
    Count(u32, u32, u32),
    /// Ripetizione avida: istruzione dopo, dove può tornare al minimo, posizione.
    Give(u32, u32, u32),
    /// Ripetizione pigra: istruzione dopo, posizione, quante ancora.
    Take(u32, u32, u32),
}
/// Un insieme o un posto che non c'è.
const NO: u32 = u32::MAX;

struct P {
    s: Vec<u32>,
    i: usize,
    u: bool,
    v: bool,
    ic: bool,
    multi: bool,
    dot: bool,
    caps: usize,
    names: Vec<(String, Vec<usize>)>,
    /// Nomi nei rami aperti: lo stesso nome è permesso solo in rami diversi.
    here: Vec<String>,
    named: bool,
    total: usize,
    sets: Vec<Set>,
    depth: u32,
    lim: Limit,
    /// Quanto è già costato (vedi `LOAD`).
    load: usize,
}

/// Il testo da cercare: byte ASCII, unità UTF-16 o caratteri interi.
trait Src {
    /// Posti che occupa un carattere oltre i primi 65536.
    const FAR: usize = 2;
    fn len(&self) -> usize;
    fn at(&self, i: usize) -> u32;
}
impl Src for &[u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }
    #[inline]
    fn at(&self, i: usize) -> u32 {
        self[i] as u32
    }
}
impl Src for &[u16] {
    fn len(&self) -> usize {
        <[u16]>::len(self)
    }
    #[inline]
    fn at(&self, i: usize) -> u32 {
        self[i] as u32
    }
}
impl Src for &[char] {
    const FAR: usize = 1;
    fn len(&self) -> usize {
        <[char]>::len(self)
    }
    #[inline]
    fn at(&self, i: usize) -> u32 {
        self[i] as u32
    }
}

fn hi(c: u32) -> bool {
    c & 0xffff_fc00 == 0xd800
}
fn lo(c: u32) -> bool {
    c & 0xffff_fc00 == 0xdc00
}
fn nl(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}
fn word(c: u32) -> bool {
    c < 128 && (c as u8 == b'_' || (c as u8).is_ascii_alphanumeric())
}

impl Regex {
    pub fn new(src: &str, flags: &str, lim: Limit) -> R<Regex> {
        let bad = |m: &str| format!("Invalid regular expression: /{src}/{flags}: {m}");
        for (i, c) in flags.char_indices() {
            if !"dgimsuvy".contains(c) || flags[i + 1..].contains(c) {
                return Err(format!("Invalid flags supplied to RegExp constructor '{flags}'"));
            }
        }
        // ogni carattere può diventare un nodo e un'istruzione
        if !lim.room(src.len() * 200) {
            return Err(LARGE.into());
        }
        let has = |c| flags.contains(c);
        let (u, v) = (has('u') || has('v'), has('v'));
        if has('u') && v {
            return Err(format!("Invalid flags supplied to RegExp constructor '{flags}'"));
        }
        let mut s = Vec::with_capacity(src.len());
        for c in points(src) {
            if c > 0xffff && !u {
                s.extend([0xd800 + ((c - 0x10000) >> 10), 0xdc00 + (c & 0x3ff)]);
            } else {
                s.push(c);
            }
        }
        let mut p = P {
            s, i: 0, u, v, ic: has('i'), multi: has('m'), dot: has('s'), caps: 1, names: Vec::new(), here: Vec::new(), named: false, total: 0, sets: Vec::new(), depth: 0, lim, load: 0,
        };
        p.scan();
        let mut n = p.alt().map_err(|e| bad(&e))?;
        if p.i < p.s.len() {
            return Err(bad(if p.s[p.i] == 41 { "Unmatched ')'" } else { "Unexpected character" }));
        }
        p.resolve(&mut n).map_err(|e| bad(&e))?;
        let mut c = Comp { prog: Vec::new(), backs: Vec::new(), sets: p.sets.into_iter().map(|s| s.seal(u)).collect(), counters: 0, u };
        c.node(&n, false, NO);
        c.prog.push(I::Match);
        let mut f = Set::default();
        let first = first(&n, &c.sets, &mut f, u).then(|| f.seal(u));
        let anchored = match &n {
            N::Bol(false) => true,
            N::Seq(v) => matches!(v.first(), Some(N::Bol(false))),
            _ => false,
        };
        Ok(Regex {
            source: src.to_string(), flags: flags.into(), global: has('g'), sticky: has('y'), unicode: u, ncaps: p.caps, names: p.names, prog: c.prog, sets: c.sets, backs: c.backs, counters: c.counters, first, anchored,
            buf: RefCell::new(Vec::new()), free: lim.free,
        })
    }

    /// Cerca da `start` (solo lì, con `sticky`). `Err` = i passi non bastano, o troppi ritorni.
    pub fn exec(&self, s: &Text, start: usize, steps: &mut usize) -> Result<Option<Vec<Option<(usize, usize)>>>, ()> {
        if s.ascii() { self.find(s.as_str().as_bytes(), start, steps) } else { self.find(s.wide(), start, steps) }
    }

    /// Come `exec`, su caratteri interi e fuori dal JavaScript (`grep` e `sed` della scrivania).
    pub fn search(&self, s: &[char], start: usize) -> Option<Vec<Option<(usize, usize)>>> {
        self.find(s, start, &mut MAX_STEPS.clone()).ok().flatten()
    }

    fn find<S: Src + Copy>(&self, s: S, start: usize, steps: &mut usize) -> Result<Option<Vec<Option<(usize, usize)>>>, ()> {
        let n = s.len();
        spend(steps, self.counters / 16)?;
        let mut caps = alloc::vec![usize::MAX; self.ncaps * 2];
        let mut counts = alloc::vec![(0, NO); self.counters];
        let mut bt = self.buf.take();
        let mut i = start;
        let mut found = false;
        // in mezzo a una coppia si parte dal suo inizio
        if self.unicode && i > 0 && i < n && lo(s.at(i)) && hi(s.at(i - 1)) {
            i -= 1;
        }
        while i <= n {
            if let (Some(f), false) = (&self.first, self.sticky) {
                // solo dove può cominciare
                let from = i;
                while i < n {
                    let c = self.peek(s, i);
                    if f.has(c) {
                        break;
                    }
                    i += if c > 0xffff { S::FAR } else { 1 };
                }
                spend(steps, (i - from) / 16)?;
                if i >= n {
                    break;
                }
            }
            bt.clear();
            spend(steps, self.ncaps / 8)?;
            if self.run(s, 0, i, &mut caps, &mut counts, &mut bt, steps)? {
                found = true;
                break;
            }
            if self.sticky || (self.anchored && i >= start) {
                break;
            }
            caps.iter_mut().for_each(|c| *c = usize::MAX);
            i += if self.unicode && i + 1 < n && hi(s.at(i)) && lo(s.at(i + 1)) { 2 } else { 1 };
        }
        bt.clear();
        if bt.capacity() < 65536 {
            self.buf.replace(bt);
        }
        if !found {
            return Ok(None);
        }
        caps[0] = i;
        Ok(Some(caps.chunks_exact(2).map(|c| if c[0] == usize::MAX || c[1] == usize::MAX { None } else { Some((c[0], c[1])) }).collect()))
    }
    /// Posto per altri `n` ritorni.
    #[cold]
    fn grow(&self, bt: &mut Vec<Bt>, n: usize) -> Result<(), ()> {
        let more = bt.capacity().max(128) * 2 + n;
        if more > MAX_STACK || !self.free.room((bt.capacity() + more) * size_of::<Bt>()) {
            return Err(());
        }
        bt.reserve_exact(more - bt.len());
        Ok(())
    }
    #[inline]
    fn peek<S: Src>(&self, s: S, i: usize) -> u32 {
        let c = s.at(i);
        if self.unicode && hi(c) && i + 1 < s.len() && lo(s.at(i + 1)) { 0x10000 + ((c - 0xd800) << 10) + (s.at(i + 1) - 0xdc00) } else { c }
    }
    /// Legge un carattere in una delle due direzioni.
    #[inline]
    fn read<S: Src>(&self, s: S, i: usize, back: bool) -> Option<(u32, usize)> {
        if back {
            let c = s.at(i.checked_sub(1)?);
            if self.unicode && lo(c) && i > 1 && hi(s.at(i - 2)) {
                return Some((0x10000 + ((s.at(i - 2) - 0xd800) << 10) + (c - 0xdc00), i - 2));
            }
            return Some((c, i - 1));
        }
        if i >= s.len() {
            return None;
        }
        let c = self.peek(s, i);
        Some((c, i + if c > 0xffff { S::FAR } else { 1 }))
    }
    /// Un'istruzione che consuma un carattere.
    #[inline]
    fn one<S: Src>(&self, op: I, s: S, i: usize) -> Option<usize> {
        let (back, ok): (bool, &dyn Fn(u32) -> bool) = match op {
            I::Char(x, b) => return self.read(s, i, b).filter(|r| r.0 == x).map(|r| r.1),
            I::Set(x, b) => {
                let set = &self.sets[x as usize];
                return self.read(s, i, b).filter(|r| set.has(r.0)).map(|r| r.1);
            }
            I::Any(all, b) => (b, if all { &|_| true } else { &|c| !nl(c) }),
            I::CharI(x, b) => return self.read(s, i, b).filter(|r| canon(r.0, self.unicode) == x).map(|r| r.1),
            _ => return None,
        };
        self.read(s, i, back).filter(|r| ok(r.0)).map(|r| r.1)
    }
    fn is_word<S: Src>(&self, s: S, i: usize, ic: bool) -> bool {
        // con `iu` contano anche ſ e K (Kelvin)
        i < s.len() && (word(s.at(i)) || (ic && self.unicode && matches!(s.at(i), 0x17f | 0x212a)))
    }

    /// Esegue da `pc`: riesce a `Match` o alla fine di uno sguardo.
    fn run<S: Src + Copy>(&self, s: S, mut pc: usize, mut i: usize, caps: &mut [usize], counts: &mut [(u32, u32)], bt: &mut Vec<Bt>, steps: &mut usize) -> Result<bool, ()> {
        // un'istruzione non ne ricorda di più; quelli sotto `base` sono di chi ha chiamato
        let (most, base) = (self.ncaps * 2 + 2, bt.len());
        loop {
            spend(steps, 1)?;
            if bt.capacity() - bt.len() < most {
                self.grow(bt, most)?;
            }
            let op = self.prog[pc];
            pc += 1;
            let ok = match op {
                I::Char(..) | I::CharI(..) | I::Any(..) | I::Set(..) => match self.one(op, s, i) {
                    Some(j) => {
                        i = j;
                        true
                    }
                    None => false,
                },
                I::Many(min, max, greedy) => {
                    let x = self.prog[pc];
                    pc += 1;
                    let mut n = 0;
                    while n < min {
                        match self.one(x, s, i) {
                            Some(j) => i = j,
                            None => break,
                        }
                        n += 1;
                    }
                    spend(steps, n as usize / 8)?;
                    if n < min {
                        false
                    } else if greedy {
                        let low = i;
                        while n < max {
                            match self.one(x, s, i) {
                                Some(j) => i = j,
                                None => break,
                            }
                            n += 1;
                        }
                        spend(steps, (n - min) as usize / 8)?;
                        if i != low {
                            bt.push(Bt::Give(pc as u32, low as u32, i as u32));
                        }
                        true
                    } else {
                        if n < max {
                            bt.push(Bt::Take(pc as u32, i as u32, max - n));
                        }
                        true
                    }
                }
                I::Split(a, b, to) => {
                    let c = if i < s.len() { self.peek(s, i) } else { NO };
                    let can = |x: u32| x == NO || (c != NO && self.sets[x as usize].has(c));
                    if !can(a) {
                        pc = to as usize;
                    } else if can(b) {
                        bt.push(Bt::At(to, i as u32));
                    }
                    true
                }
                I::Jmp(to) => {
                    pc = to as usize;
                    true
                }
                I::Save(n) => {
                    bt.push(Bt::Cap(n, caps[n as usize] as u32));
                    caps[n as usize] = i;
                    true
                }
                I::Clear(a, b) => {
                    spend(steps, (b - a) as usize / 8)?;
                    for n in a..b {
                        if caps[n as usize] != usize::MAX {
                            bt.push(Bt::Cap(n, caps[n as usize] as u32));
                            caps[n as usize] = usize::MAX;
                        }
                    }
                    true
                }
                I::Zero(c) => {
                    let o = counts[c as usize];
                    bt.push(Bt::Count(c, o.0, o.1));
                    counts[c as usize] = (0, NO);
                    true
                }
                I::Loop(c, min, max) => {
                    let I::LoopTo(out, greedy) = self.prog[pc] else { return Ok(false) };
                    pc += 1;
                    let o = counts[c as usize];
                    if o.0 >= max {
                        pc = out as usize;
                    } else {
                        if o.0 >= min {
                            if greedy {
                                bt.push(Bt::At(out, i as u32));
                            } else {
                                // prima si prova a uscire; il giro in più resta per dopo
                                bt.push(Bt::At(pc as u32 - 1, i as u32));
                                pc = out as usize;
                                continue;
                            }
                        }
                        bt.push(Bt::Count(c, o.0, o.1));
                        counts[c as usize].1 = i as u32;
                    }
                    true
                }
                // si arriva qui solo tornando indietro da un ciclo pigro: si fa un altro giro
                I::LoopTo(..) => {
                    let I::Loop(c, ..) = self.prog[pc - 2] else { return Ok(false) };
                    let o = counts[c as usize];
                    bt.push(Bt::Count(c, o.0, o.1));
                    counts[c as usize].1 = i as u32;
                    true
                }
                I::Again(c, to, min) => {
                    let o = counts[c as usize];
                    // un giro che non consuma niente non vale (oltre il minimo)
                    if o.1 == i as u32 && o.0 >= min {
                        false
                    } else {
                        bt.push(Bt::Count(c, o.0, o.1));
                        counts[c as usize].0 = o.0 + 1;
                        pc = to as usize;
                        true
                    }
                }
                I::Look(out, neg, groups) => {
                    // un tentativo a sé: da fuori non ci si torna dentro
                    let (old, here) = (if groups { caps.to_vec() } else { Vec::new() }, bt.len());
                    spend(steps, old.len() / 8)?;
                    let r = self.run(s, pc, i, caps, counts, bt, steps)?;
                    bt.truncate(here);
                    if r && !neg {
                        // i gruppi trovati restano; tornando indietro si annullano
                        for (n, o) in old.iter().enumerate() {
                            if caps[n] != *o {
                                bt.push(Bt::Cap(n as u32, *o as u32));
                            }
                        }
                    } else if groups {
                        caps.copy_from_slice(&old);
                    }
                    pc = out as usize;
                    r != neg
                }
                I::LookEnd | I::Match => {
                    if let I::Match = op {
                        caps[1] = i;
                    }
                    return Ok(true);
                }
                I::Back(n, ic, back) => {
                    let mut ok = true;
                    for g in &self.backs[n as usize] {
                        let (a, b) = (caps[g * 2], caps[g * 2 + 1]);
                        if a == usize::MAX || b == usize::MAX {
                            continue;
                        }
                        let len = b - a;
                        spend(steps, len / 8)?;
                        let from = if back { i.checked_sub(len) } else { Some(i).filter(|i| i + len <= s.len()) };
                        let half = |j: usize| self.unicode && j > 0 && j < s.len() && lo(s.at(j)) && hi(s.at(j - 1));
                        ok = from.is_some_and(|f| (0..len).all(|k| s.at(f + k) == s.at(a + k) || (ic && canon(s.at(f + k), self.unicode) == canon(s.at(a + k), self.unicode))) && !half(f) && !half(f + len));
                        if ok {
                            i = if back { i - len } else { i + len };
                        }
                        break;
                    }
                    ok
                }
                I::Bol(m) => i == 0 || (m && nl(s.at(i - 1))),
                I::Eol(m) => i == s.len() || (m && nl(s.at(i))),
                I::Word(neg, ic) => (i > 0 && self.is_word(s, i - 1, ic)) != self.is_word(s, i, ic) && !neg || neg && (i > 0 && self.is_word(s, i - 1, ic)) == self.is_word(s, i, ic),
            };
            if ok {
                continue;
            }
            // si torna all'ultima scelta rimasta
            loop {
                if bt.len() == base {
                    return Ok(false);
                }
                match bt.pop() {
                    None => return Ok(false),
                    Some(Bt::At(p, j)) => {
                        (pc, i) = (p as usize, j as usize);
                        break;
                    }
                    Some(Bt::Cap(n, v)) => caps[n as usize] = if v == NO { usize::MAX } else { v as usize },
                    Some(Bt::Count(c, a, b)) => counts[c as usize] = (a, b),
                    Some(Bt::Give(p, low, at)) => {
                        // restituisce un carattere
                        let back = matches!(self.prog[p as usize - 1], I::Char(_, true) | I::CharI(_, true) | I::Any(_, true) | I::Set(_, true));
                        let Some((_, j)) = self.read(s, at as usize, !back) else { continue };
                        if j != low as usize {
                            bt.push(Bt::Give(p, low, j as u32));
                        }
                        (pc, i) = (p as usize, j);
                        break;
                    }
                    Some(Bt::Take(p, at, left)) => {
                        let Some(j) = self.one(self.prog[p as usize - 1], s, at as usize) else { continue };
                        if left > 1 {
                            bt.push(Bt::Take(p, j as u32, left - 1));
                        }
                        (pc, i) = (p as usize, j);
                        break;
                    }
                }
            }
        }
    }
}

struct Comp {
    prog: Vec<I>,
    backs: Vec<Vec<usize>>,
    sets: Vec<Set>,
    counters: usize,
    u: bool,
}

fn single(n: &N) -> bool {
    matches!(n, N::Char(..) | N::Any(_) | N::Set(_))
}
/// Può riuscire senza consumare niente?
fn empty(n: &N) -> bool {
    match n {
        N::Char(..) | N::Any(_) | N::Set(_) => false,
        N::Seq(v) => v.iter().all(empty),
        N::Alt(v) => v.iter().any(empty),
        N::Cap(n, _) => empty(n),
        N::Rep(n, min, ..) => *min == 0 || empty(n),
        _ => true,
    }
}

impl Comp {
    /// Con che caratteri comincia uno di questi pezzi (`NO` = non si sa).
    fn lead(&mut self, v: &[N]) -> u32 {
        if let [N::Set(i)] = v {
            return *i as u32;
        }
        let mut f = Set::default();
        if v.len() > 32 || !v.iter().all(|n| !empty(n) && first(n, &self.sets, &mut f, self.u)) {
            return NO;
        }
        self.sets.push(f.seal(self.u));
        self.sets.len() as u32 - 1
    }
    /// `next`: i caratteri che possono venire dopo.
    fn node(&mut self, n: &N, back: bool, next: u32) {
        match n {
            N::Empty => {}
            N::Char(c, ic) => {
                let c = *c;
                // con `u` anche una lettera senza maiuscole può essere la forma ridotta di un'altra (ß di ẞ)
                let cased = *ic && (variants(c).iter().any(|v| *v != c) || (self.u && c > 127));
                self.prog.push(if cased { I::CharI(canon(c, self.u), back) } else { I::Char(c, back) });
            }
            N::Any(d) => self.prog.push(I::Any(*d, back)),
            N::Set(i) => self.prog.push(I::Set(*i as u32, back)),
            N::Seq(v) => {
                if back {
                    v.iter().rev().for_each(|n| self.node(n, back, NO));
                    return;
                }
                for (i, n) in v.iter().enumerate() {
                    // serve solo a chi deve scegliere
                    let after = match n {
                        N::Rep(..) | N::Alt(_) | N::Cap(..) | N::Seq(_) if !single(n) => if let Some(x) = v.get(i + 1) { self.lead(core::slice::from_ref(x)) } else { next },
                        _ => NO,
                    };
                    self.node(n, back, after);
                }
            }
            N::Alt(v) => {
                let mut ends = Vec::new();
                for (i, n) in v.iter().enumerate() {
                    let at = self.prog.len();
                    let (a, b) = if back || i + 1 == v.len() { (NO, NO) } else { (self.lead(&v[i..=i]), self.lead(&v[i + 1..])) };
                    if i + 1 < v.len() {
                        self.prog.push(I::Jmp(0));
                    }
                    self.node(n, back, next);
                    if i + 1 < v.len() {
                        ends.push(self.prog.len());
                        self.prog.push(I::Jmp(0));
                        self.prog[at] = I::Split(a, b, self.prog.len() as u32);
                    }
                }
                let end = self.prog.len() as u32;
                ends.into_iter().for_each(|e| self.prog[e] = I::Jmp(end));
            }
            N::Cap(n, i) => {
                let (a, b) = if back { (*i * 2 + 1, *i * 2) } else { (*i * 2, *i * 2 + 1) };
                self.prog.push(I::Save(a as u32));
                self.node(n, back, next);
                self.prog.push(I::Save(b as u32));
            }
            N::Rep(n, min, max, greedy, c0, c1) => {
                if *max == 0 {
                    return;
                }
                if single(n) {
                    self.prog.push(I::Many(*min, *max, *greedy));
                    self.node(n, back, NO);
                    return;
                }
                if *min <= 1 && matches!(*max, 1 | INF) && !empty(n) {
                    // un pezzo che c'è o non c'è, o quante volte si vuole: senza contare
                    let (own, next) = if back { (NO, NO) } else { (self.lead(core::slice::from_ref(n)), next) };
                    let start = self.prog.len();
                    if *min == 1 {
                        self.prog.push(I::Jmp(0));
                    }
                    let at = self.prog.len();
                    self.prog.push(I::Jmp(0));
                    if !greedy {
                        self.prog.push(I::Jmp(0));
                    }
                    let body = self.prog.len() as u32;
                    if *max == INF && c1 > c0 {
                        self.prog.push(I::Clear(*c0 as u32 * 2, *c1 as u32 * 2));
                    }
                    self.node(n, back, NO);
                    if *max == INF {
                        self.prog.push(I::Jmp(at as u32));
                    }
                    let end = self.prog.len() as u32;
                    // pigra: prima si prova a uscire
                    if *greedy {
                        self.prog[at] = I::Split(own, next, end);
                    } else {
                        self.prog[at] = I::Split(next, own, body);
                        self.prog[at + 1] = I::Jmp(end);
                    }
                    if *min == 1 {
                        self.prog[start] = I::Jmp(body);
                    }
                    return;
                }
                let c = self.counters as u32;
                self.counters += 1;
                self.prog.push(I::Zero(c));
                let top = self.prog.len();
                self.prog.push(I::Loop(c, *min, *max));
                self.prog.push(I::LoopTo(0, *greedy));
                if c1 > c0 {
                    self.prog.push(I::Clear(*c0 as u32 * 2, *c1 as u32 * 2));
                }
                self.node(n, back, NO);
                self.prog.push(I::Again(c, top as u32, *min));
                self.prog[top + 1] = I::LoopTo(self.prog.len() as u32, *greedy);
            }
            N::Look(n, neg, behind) => {
                let at = self.prog.len();
                self.prog.push(I::Look(0, *neg, false));
                self.node(n, *behind, NO);
                self.prog.push(I::LookEnd);
                let groups = self.prog[at..].iter().any(|i| matches!(i, I::Save(_)));
                self.prog[at] = I::Look(self.prog.len() as u32, *neg, groups);
            }
            N::Back(v, ic) => {
                self.backs.push(v.clone());
                self.prog.push(I::Back(self.backs.len() as u32 - 1, *ic, back));
            }
            N::Named(..) => {}
            N::Bol(m) => self.prog.push(I::Bol(*m)),
            N::Eol(m) => self.prog.push(I::Eol(*m)),
            N::Word(neg, ic) => self.prog.push(I::Word(*neg, *ic)),
        }
    }
}

/// I caratteri con cui può cominciare; false = non si sa (o può essere vuoto).
fn first(n: &N, sets: &[Set], out: &mut Set, u: bool) -> bool {
    match n {
        N::Char(c, ic) => {
            out.add(*c, *c);
            if *ic {
                variants(*c).into_iter().chain([canon(*c, u)]).for_each(|v| out.add(v, v));
                // lettere con più di due forme: meglio non filtrare
                return *c < 128 && !matches!(*c | 32, 0x73 | 0x6b);
            }
            true
        }
        N::Set(i) => {
            let s = &sets[*i];
            if s.ic || s.r.len() > 64 {
                return false;
            }
            if s.neg {
                let mut x = Set { r: s.r.clone(), ..Set::default() };
                x.invert();
                out.r.extend(x.r);
            } else {
                out.r.extend(&s.r);
            }
            true
        }
        N::Any(all) => {
            out.r.extend(if *all { &[(0, 0x10_ffff)][..] } else { &[(0, 9), (11, 12), (14, 0x2027), (0x202a, 0x10_ffff)] });
            true
        }
        N::Seq(v) => {
            for n in v {
                match n {
                    N::Bol(_) | N::Word(..) | N::Look(..) | N::Empty => continue,
                    n if empty(n) => return false,
                    n => return first(n, sets, out, u),
                }
            }
            false
        }
        N::Alt(v) => v.iter().all(|n| !empty(n) && first(n, sets, out, u)),
        N::Cap(n, _) => !empty(n) && first(n, sets, out, u),
        N::Rep(n, min, ..) => *min > 0 && !empty(n) && first(n, sets, out, u),
        _ => false,
    }
}

/// Un modello che prova dei pezzi in ordine: a pari inizio il più lungo per primo. Gli inizi in comune si scrivono una
/// volta sola, fino a `deep` livelli.
fn tree(s: &[Vec<u32>], at: usize, ic: bool, deep: u32) -> Vec<N> {
    let run = |w: &[u32]| w.iter().map(|c| N::Char(*c, ic)).collect::<Vec<_>>();
    if deep == 0 {
        return s.iter().rev().map(|w| N::Seq(run(&w[at..]))).collect();
    }
    let mut out = Vec::new();
    for g in s.chunk_by(|a, b| a[at] == b[at]) {
        let (a, z) = (&g[0], &g[g.len() - 1]);
        let n = a.iter().zip(z).take_while(|x| x.0 == x.1).count();
        let mut v = run(&a[at..n]);
        if g.len() > 1 {
            // in ordine alfabetico chi finisce qui è il primo
            let end = a.len() == n;
            let mut more = tree(&g[end as usize..], n, ic, deep - 1);
            if end {
                more.push(N::Empty);
            }
            v.push(N::Alt(more));
        }
        out.push(N::Seq(v));
    }
    out
}

impl P {
    /// Altri `n` byte di insiemi, o altrettanto lavoro.
    fn pay(&mut self, n: usize) -> R<()> {
        self.load += n;
        if self.load > LOAD || !self.lim.room(n) { self.err(LARGE) } else { Ok(()) }
    }
    /// I riferimenti per nome diventano numeri.
    fn resolve(&mut self, n: &mut N) -> R<()> {
        match n {
            N::Named(s, ic) => {
                self.pay(self.names.len())?;
                let g = self.names.iter().find(|x| x.0 == *s).ok_or("Invalid named capture referenced")?.1.clone();
                self.pay(g.len() * 16)?;
                *n = N::Back(g, *ic);
            }
            N::Seq(v) | N::Alt(v) => {
                for n in v {
                    self.resolve(n)?;
                }
            }
            N::Cap(n, _) | N::Rep(n, ..) | N::Look(n, ..) => self.resolve(n)?,
            _ => {}
        }
        Ok(())
    }
    fn at(&self, k: usize) -> u32 {
        self.s.get(self.i + k).copied().unwrap_or(u32::MAX)
    }
    fn is(&self, s: &str) -> bool {
        s.bytes().enumerate().all(|(k, b)| self.at(k) == b as u32)
    }
    fn eat(&mut self, s: &str) -> bool {
        let y = self.is(s);
        if y {
            self.i += s.len();
        }
        y
    }
    fn err<X>(&self, m: &str) -> R<X> {
        Err(m.into())
    }
    /// Conta i gruppi e vede se ce ne sono con un nome: cambia il senso di `\k` e `\2`.
    fn scan(&mut self) {
        let (mut i, mut cls) = (0, false);
        while i < self.s.len() {
            let c = |k: usize| self.s.get(i + k).copied().unwrap_or(0);
            match c(0) {
                0x5c => i += 1,
                0x5b => cls = true,
                0x5d => cls = false,
                0x28 if !cls => {
                    let name = c(1) == 0x3f && c(2) == 0x3c && c(3) != 0x3d && c(3) != 0x21;
                    self.named |= name;
                    self.total += (c(1) != 0x3f || name) as usize;
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn alt(&mut self) -> R<N> {
        self.depth += 1;
        if self.depth > 256 {
            return self.err(LARGE);
        }
        let mut v = Vec::new();
        let base = self.here.len();
        let mut seen: Vec<String> = Vec::new();
        loop {
            v.push(self.seq()?);
            seen.extend(self.here.drain(base..));
            if !self.eat("|") {
                break;
            }
        }
        self.here.append(&mut seen);
        self.depth -= 1;
        Ok(if v.len() == 1 { v.pop().unwrap_or(N::Empty) } else { N::Alt(v) })
    }
    fn seq(&mut self) -> R<N> {
        let mut v = Vec::new();
        while self.i < self.s.len() && !self.is("|") && !self.is(")") {
            let c0 = self.caps;
            let Some((n, quant)) = self.term()? else { continue };
            v.push(self.quant(n, quant, c0)?);
        }
        Ok(if v.len() == 1 { v.pop().unwrap_or(N::Empty) } else { N::Seq(v) })
    }
    fn quant(&mut self, n: N, ok: bool, c0: usize) -> R<N> {
        let from = self.i;
        let (min, max) = if self.eat("*") {
            (0, INF)
        } else if self.eat("+") {
            (1, INF)
        } else if self.eat("?") {
            (0, 1)
        } else if self.is("{") {
            match self.braces() {
                Some(x) => x,
                None if self.u => return self.err("Incomplete quantifier"),
                None => {
                    self.i = from;
                    return Ok(n);
                }
            }
        } else {
            return Ok(n);
        };
        if !ok {
            return self.err("Nothing to repeat");
        }
        if min > max {
            return self.err("numbers out of order in {} quantifier");
        }
        let greedy = !self.eat("?");
        Ok(N::Rep(Box::new(n), min, max, greedy, c0, self.caps))
    }
    fn braces(&mut self) -> Option<(u32, u32)> {
        self.i += 1;
        let min = self.int()?;
        let max = if self.eat(",") { if self.is("}") { INF } else { self.int()? } } else { min };
        self.eat("}").then_some((min, max))
    }
    fn int(&mut self) -> Option<u32> {
        let from = self.i;
        let mut n = 0u32;
        while let Some(d) = char::from_u32(self.at(0)).and_then(|c| c.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(d);
            self.i += 1;
        }
        (self.i > from).then_some(n)
    }

    /// Un pezzo e se si può ripetere.
    fn term(&mut self) -> R<Option<(N, bool)>> {
        let c = self.at(0);
        self.i += 1;
        let ch = |p: &Self, c: u32| Ok(Some((N::Char(c, p.ic), true)));
        match char::from_u32(c).unwrap_or('\0') {
            '^' => Ok(Some((N::Bol(self.multi), false))),
            '$' => Ok(Some((N::Eol(self.multi), false))),
            '.' => Ok(Some((N::Any(self.dot), true))),
            '(' => self.group().map(Some),
            '[' => {
                let s = self.class()?;
                Ok(Some((self.set(s), true)))
            }
            '\\' => self.escape().map(|(n, q)| Some((n, q))),
            '*' | '+' | '?' => self.err("Nothing to repeat"),
            '{' => {
                self.i -= 1;
                let from = self.i;
                let q = self.braces().is_some();
                self.i = from + 1;
                if q || self.u { self.err("Nothing to repeat") } else { ch(self, c) }
            }
            '}' | ']' if self.u => self.err("Lone quantifier brackets"),
            _ => ch(self, c),
        }
    }
    /// Il nodo di un insieme: i pezzi lunghi prima, poi i caratteri singoli, poi il pezzo vuoto.
    fn set(&mut self, mut s: Set) -> N {
        s.tidy();
        let strs = core::mem::take(&mut s.strs);
        self.sets.push(s);
        let set = N::Set(self.sets.len() - 1);
        if strs.is_empty() {
            return set;
        }
        let none = strs[0].is_empty();
        let mut v = tree(&strs[none as usize..], 0, self.ic, 50);
        v.push(set);
        if none {
            v.push(N::Empty);
        }
        N::Alt(v)
    }
    fn group(&mut self) -> R<(N, bool)> {
        let old = (self.ic, self.multi, self.dot);
        let mut look = None;
        let mut cap = None;
        if self.eat("?") {
            if self.eat(":") {
            } else if self.eat("=") {
                look = Some((false, false));
            } else if self.eat("!") {
                look = Some((true, false));
            } else if self.eat("<=") {
                look = Some((false, true));
            } else if self.eat("<!") {
                look = Some((true, true));
            } else if self.eat("<") {
                let n = self.name()?;
                self.pay(self.here.len() + self.names.len())?;
                if self.here.contains(&n) {
                    return self.err("Duplicate capture group name");
                }
                self.here.push(n.clone());
                let i = self.caps;
                match self.names.iter_mut().find(|x| x.0 == n) {
                    Some(x) => x.1.push(i),
                    None => self.names.push((n, alloc::vec![i])),
                }
                cap = Some(i);
            } else {
                self.modifiers()?;
            }
        } else {
            cap = Some(self.caps);
        }
        self.caps += cap.is_some() as usize;
        let n = self.alt()?;
        if !self.eat(")") {
            return self.err("Unterminated group");
        }
        (self.ic, self.multi, self.dot) = old;
        Ok(match (look, cap) {
            (Some((neg, behind)), _) => (N::Look(Box::new(n), neg, behind), !self.u && !behind),
            (_, Some(i)) => (N::Cap(Box::new(n), i), true),
            // un gruppo senza numero non serve più, ma la sequenza dentro va ripetuta intera
            _ => (N::Seq(alloc::vec![n]), true),
        })
    }
    /// `(?i-s:…)`
    fn modifiers(&mut self) -> R<()> {
        let (mut on, mut any, mut seen) = (true, false, Vec::new());
        loop {
            let c = char::from_u32(self.at(0)).unwrap_or('\0');
            self.i += 1;
            match c {
                'i' | 'm' | 's' if !seen.contains(&c) => {
                    seen.push(c);
                    any = true;
                    *match c {
                        'i' => &mut self.ic,
                        'm' => &mut self.multi,
                        _ => &mut self.dot,
                    } = on;
                }
                '-' if on => on = false,
                ':' if any => return Ok(()),
                _ => return self.err("Invalid group"),
            }
        }
    }
    fn name(&mut self) -> R<String> {
        let mut s = String::new();
        loop {
            let mut c = self.at(0);
            if c == u32::MAX {
                return self.err("Invalid capture group name");
            }
            self.i += 1;
            if c == 0x3e {
                break;
            }
            if c == 0x5c {
                if !self.eat("u") {
                    return self.err("Invalid Unicode escape");
                }
                c = self.unicode(true).ok_or("Invalid Unicode escape")?;
            }
            if hi(c) && lo(self.at(0)) {
                c = 0x10000 + ((c - 0xd800) << 10) + (self.at(0) - 0xdc00);
                self.i += 1;
            }
            let ok = char::from_u32(c).filter(|c| if s.is_empty() { super::lex::id_start(*c) } else { super::lex::id_part(*c) });
            s.push(ok.ok_or("Invalid capture group name")?);
        }
        if s.is_empty() { self.err("Invalid capture group name") } else { Ok(s) }
    }
    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for k in 0..n {
            v = v * 16 + char::from_u32(self.at(k))?.to_digit(16)?;
        }
        self.i += n;
        Some(v)
    }
    /// Dopo `\u`: `XXXX`, `{X…}` (con `u`), una coppia di surrogati.
    fn unicode(&mut self, u: bool) -> Option<u32> {
        if u && self.eat("{") {
            let (mut v, from) = (0u32, self.i);
            while let Some(d) = char::from_u32(self.at(0)).and_then(|c| c.to_digit(16)) {
                v = v.checked_mul(16)? + d;
                if v > 0x10_ffff {
                    return None;
                }
                self.i += 1;
            }
            return (self.i > from && self.eat("}")).then_some(v);
        }
        let a = self.hex(4)?;
        if u && hi(a) && self.is("\\u") {
            let from = self.i;
            self.i += 2;
            match self.hex(4) {
                Some(b) if lo(b) => return Some(0x10000 + ((a - 0xd800) << 10) + (b - 0xdc00)),
                _ => self.i = from,
            }
        }
        Some(a)
    }
    /// `\d \w \s \p{…}` e i loro contrari.
    fn shorthand(&mut self, c: char) -> R<Option<Set>> {
        let mut s = Set::default();
        match c {
            'd' | 'D' => s.add(48, 57),
            'w' | 'W' => {
                [(48, 57), (65, 90), (95, 95), (97, 122)].iter().for_each(|r| s.add(r.0, r.1));
                if self.u && self.ic {
                    s.add(0x17f, 0x17f);
                    s.add(0x212a, 0x212a);
                }
            }
            's' | 'S' => [(9, 13), (32, 32), (160, 160), (0x1680, 0x1680), (0x2000, 0x200a), (0x2028, 0x2029), (0x202f, 0x202f), (0x205f, 0x205f), (0x3000, 0x3000), (0xfeff, 0xfeff)].iter().for_each(|r| s.add(r.0, r.1)),
            'p' | 'P' if self.u => {
                if !self.eat("{") {
                    return self.err("Invalid property name");
                }
                let mut n = String::new();
                while !self.is("}") {
                    n.push(char::from_u32(self.at(0)).filter(char::is_ascii).ok_or("Invalid property name")?);
                    self.i += 1;
                }
                self.i += 1;
                match super::uni::property(&n) {
                    Some(r) => s.r = r,
                    None => {
                        let v = if self.v && c == 'p' { super::uni::sequences(&n) } else { None };
                        v.ok_or("Invalid property name")?.into_iter().for_each(|w| s.put(w));
                        s.may = true;
                    }
                }
            }
            _ => return Ok(None),
        }
        // gli intervalli si copiano, ogni lettera di un pezzo diventa un nodo, una tabella va cercata
        self.pay(s.r.len() * 24 + s.strs.iter().map(|w| w.len() + 2).sum::<usize>() * 128 + if matches!(c, 'p' | 'P') { 2048 } else { 0 })?;
        if self.v && self.ic {
            self.pay(4096)?;
            s.fold(true);
        }
        if c.is_ascii_uppercase() {
            self.not(&mut s);
        }
        Ok(Some(s))
    }
    /// Il contrario di un insieme; con `v` e `i` le lettere contano nella forma più semplice.
    fn not(&self, s: &mut Set) {
        s.invert();
        if self.v && self.ic {
            s.fold(false);
        }
    }
    fn escape(&mut self) -> R<(N, bool)> {
        let c = self.at(0);
        if c == u32::MAX {
            return self.err("\\ at end of pattern");
        }
        let k = char::from_u32(c).unwrap_or('\0');
        self.i += 1;
        match k {
            'b' | 'B' => return Ok((N::Word(k == 'B', self.ic), false)),
            'k' if self.u || self.named => {
                if !self.eat("<") {
                    return self.err("Invalid named reference");
                }
                return Ok((N::Named(self.name()?, self.ic), true));
            }
            '1'..='9' => {
                self.i -= 1;
                let from = self.i;
                let n = self.int().unwrap_or(0) as usize;
                if n <= self.total {
                    return Ok((N::Back(alloc::vec![n], self.ic), true));
                }
                if self.u {
                    return self.err("Invalid escape");
                }
                self.i = from + 1;
            }
            _ => {}
        }
        if let Some(mut s) = self.shorthand(k)? {
            s.ic = self.ic && (self.v || matches!(k, 'p' | 'P'));
            return Ok((self.set(s), true));
        }
        self.i -= 1;
        let c = self.char_escape(false)?;
        Ok((N::Char(c, self.ic), true))
    }
    /// Un carattere scritto con `\`; il cursore è sul carattere dopo la barra.
    fn char_escape(&mut self, cls: bool) -> R<u32> {
        let c = self.at(0);
        self.i += 1;
        let k = char::from_u32(c).unwrap_or('\0');
        Ok(match k {
            'n' => 10,
            't' => 9,
            'r' => 13,
            'v' => 11,
            'f' => 12,
            'b' if cls => 8,
            '-' if cls && self.u => c,
            'c' => {
                let l = char::from_u32(self.at(0)).unwrap_or('\0');
                if l.is_ascii_alphabetic() || (cls && !self.u && (l.is_ascii_digit() || l == '_')) {
                    self.i += 1;
                    l as u32 % 32
                } else if self.u {
                    return self.err("Invalid unicode escape");
                } else {
                    self.i -= 1;
                    0x5c
                }
            }
            '0' if !char::from_u32(self.at(0)).is_some_and(|c| c.is_ascii_digit()) => 0,
            '0'..='7' if !self.u => {
                let mut n = c - 48;
                for _ in 0..2 {
                    match char::from_u32(self.at(0)).and_then(|c| c.to_digit(8)) {
                        Some(d) if n * 8 + d < 256 => {
                            n = n * 8 + d;
                            self.i += 1;
                        }
                        _ => break,
                    }
                }
                n
            }
            'x' => match self.hex(2) {
                Some(v) => v,
                None if self.u => return self.err("Invalid escape"),
                None => c,
            },
            'u' => match self.unicode(self.u) {
                Some(v) => v,
                None if self.u => return self.err("Invalid Unicode escape"),
                None => c,
            },
            _ if self.u && !"^$\\.*+?()[]{}|/".contains(k) && !(self.v && cls && "&-!#%,:;<=>@`~".contains(k)) => return self.err("Invalid escape"),
            _ => c,
        })
    }

    /// Dopo la `[`.
    fn class(&mut self) -> R<Set> {
        self.depth += 1;
        if self.depth > 256 {
            return self.err(LARGE);
        }
        let neg = self.eat("^");
        let mut s = if self.v { self.class_v()? } else { self.class_ranges()? };
        if neg {
            if s.may {
                return self.err("Negated character class may contain strings");
            }
            if self.v {
                self.not(&mut s);
            } else {
                s.neg = true;
            }
        }
        s.ic = self.ic;
        self.depth -= 1;
        Ok(s)
    }
    fn class_ranges(&mut self) -> R<Set> {
        let mut s = Set::default();
        loop {
            if self.eat("]") {
                return Ok(s);
            }
            if self.i >= self.s.len() {
                return self.err("Unterminated character class");
            }
            let a = self.atom(&mut s)?;
            if self.is("-") && self.at(1) != 0x5d && self.at(1) != u32::MAX {
                self.i += 1;
                let b = self.atom(&mut s)?;
                match (a, b) {
                    (Some(a), Some(b)) if a <= b => s.add(a, b),
                    (Some(_), Some(_)) => return self.err("Range out of order in character class"),
                    _ if self.u => return self.err("Invalid character class"),
                    (a, b) => a.into_iter().chain(b).chain([45]).for_each(|c| s.add(c, c)),
                }
            } else if let Some(a) = a {
                s.add(a, a);
            }
        }
    }
    /// Un carattere di una classe, o `None` se era una scorciatoia (già aggiunta).
    fn atom(&mut self, s: &mut Set) -> R<Option<u32>> {
        let c = self.at(0);
        self.i += 1;
        if c != 0x5c {
            return Ok(Some(c));
        }
        let k = char::from_u32(self.at(0)).unwrap_or('\0');
        self.i += 1;
        if let Some(x) = self.shorthand(k)? {
            s.r.extend(x.r);
            s.strs.extend(x.strs);
            s.may |= x.may;
            return Ok(None);
        }
        self.i -= 1;
        self.char_escape(true).map(Some)
    }
    /// Classe con `v`: insiemi annidati, `--`, `&&`, `\q{…}`.
    fn class_v(&mut self) -> R<Set> {
        let mut s = Set::default();
        let mut op = "";
        let mut n = 0;
        loop {
            if self.eat("]") {
                return Ok(s);
            }
            if self.i >= self.s.len() {
                return self.err("Unterminated character class");
            }
            if n > 0 {
                for o in ["--", "&&"] {
                    if self.is(o) {
                        if n > 1 && op != o {
                            return self.err("Invalid set operation in character class");
                        }
                        op = o;
                        self.i += 2;
                    }
                }
            }
            let (mut x, one) = self.operand()?;
            if self.ic {
                self.pay(1024)?;
                x.fold(true);
            }
            n += 1;
            if op.is_empty() {
                if let (Some(a), true) = (one, self.is("-") && self.at(1) != 0x2d) {
                    self.i += 1;
                    let (_, Some(b)) = self.operand()? else { return self.err("Invalid character class") };
                    if a > b {
                        return self.err("Range out of order in character class");
                    }
                    x = Set::default();
                    x.add(a, b);
                    if self.ic {
                        x.fold(true);
                    }
                }
                s.r.extend(x.r);
                s.strs.extend(x.strs);
                s.may |= x.may;
            } else {
                self.pay((s.r.len() + x.r.len()) * 8 + (s.strs.len() + x.strs.len()) * 32)?;
                s = s.both(&x, op == "&&");
                if !self.is(op) && !self.is("]") {
                    return self.err("Invalid set operation in character class");
                }
            }
        }
    }
    fn operand(&mut self) -> R<(Set, Option<u32>)> {
        let mut s = Set::default();
        if self.eat("[") {
            return Ok((self.class()?, None));
        }
        if self.eat("\\q{") {
            let mut cur = Vec::new();
            loop {
                let c = self.at(0);
                self.i += 1;
                match char::from_u32(c).unwrap_or('\u{ffff}') {
                    x @ ('|' | '}') => {
                        s.may |= cur.len() != 1;
                        s.put(core::mem::take(&mut cur));
                        if x == '}' {
                            return Ok((s, None));
                        }
                    }
                    '\\' => cur.push(self.char_escape(true)?),
                    '\u{ffff}' => return self.err("Invalid escape"),
                    _ => cur.push(c),
                }
            }
        }
        let c = self.at(0);
        let k = char::from_u32(c).unwrap_or('\0');
        let twin = c == self.at(1) && "&!#$%*+,.:;<=>?@^`~".contains(k);
        if twin || "()[]{}/-|".contains(k) {
            return self.err("Invalid character in character class");
        }
        match self.atom(&mut s)? {
            Some(c) => {
                s.add(c, c);
                Ok((s, Some(c)))
            }
            None => Ok((s, None)),
        }
    }
}
