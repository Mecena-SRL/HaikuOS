//! Valori, testi, proprietà e mucchio degli oggetti del motore JavaScript.
//!
//! Gli oggetti stanno in un'arena e si indicano con un numero (`O`): copiarne uno non costa nulla, non ci
//! sono prestiti controllati a tempo di esecuzione e i cicli li libera `Interp::gc`. I testi invece sono
//! contati (`Rc`): non fanno cicli e si liberano subito.
use super::bigint::Big;
use super::coll::{Coll, Iter};
use super::promise::Prom;
use super::regex::Regex;
use super::typed::View;
use super::vm::{Fun, Gen};
use super::{Ex, Native};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::borrow::Borrow;
use core::cell::{Cell, OnceCell};
use core::num::NonZeroU32;
use core::ops::{Deref, Index, IndexMut};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Lunghezza massima di un testo, in unità UTF-16.
pub const MAX_STR: usize = 1 << 28;
/// Da qui in su un testo è grande: prima di farne altri si guarda se c'è posto.
pub const BIG: usize = 1 << 20;
/// Memoria che la lettura dei testi grandi può ancora chiedere: corde da unire e copie in UTF-16.
static DEBT: AtomicUsize = AtomicUsize::new(0);
pub fn debt() -> usize {
    DEBT.load(Relaxed)
}

/// Bit di `Text::kind`: chiave unica per contenuto, simbolo, nome privato (`#x`), simbolo senza descrizione,
/// nome che da qualche parte è una proprietà speciale (sola lettura, a funzione, creata tardi), nome di una
/// `let`, `const` o `class` globale.
pub const ATOM: u8 = 1;
pub const SYM: u8 = 2;
pub const PRIV: u8 = 4;
pub const NODESC: u8 = 8;
pub const ACC: u8 = 16;
pub const LEX: u8 = 32;
/// Il testo non è un indice di array.
pub const NO_IDX: u32 = u32::MAX;
/// UTF-8 non ammette surrogati spaiati: U+D800+n si tiene come U+10F800+n (fondo del piano privato 16).
/// I caratteri veri di quel fondo si tengono come due metà di fila: così non si confondono.
const LONE: u32 = 0x10_F800;

/// Testo immutabile. Le chiavi delle proprietà sono testi unici per contenuto (`Atoms`): si confrontano per indirizzo.
pub struct Text {
    s: OnceCell<Box<str>>,
    /// Concatenazione da unire alla prima lettura: `s += x` in un ciclo resta lineare.
    parts: Cell<Option<Box<(Str, Str)>>>,
    /// Unità UTF-16, fatte la prima volta che un testo non ASCII si legge per posizione.
    wide: OnceCell<Box<Vec<u16>>>,
    bytes: u32,
    units: u32,
    hash: Cell<u32>,
    idx: Cell<u32>,
    pub kind: Cell<u8>,
    /// Parola chiave del linguaggio (vedi `lex::KW`), 0 = nessuna.
    pub kw: Cell<u8>,
    /// Comincia con un surrogato basso spaiato (1), finisce con uno alto spaiato (2).
    edge: u8,
    /// Dove questa chiave si è trovata l'ultima volta: di solito è ancora lì.
    hint: Cell<u16>,
}

#[derive(Clone)]
pub struct Str(Rc<Text>);

impl Text {
    pub fn as_str(&self) -> &str {
        self.s.get_or_init(|| self.join())
    }
    /// Quanto chiederà la prima lettura.
    fn debt(&self) -> usize {
        let (rope, wide) = (self.s.get().is_none(), !self.ascii() && self.wide.get().is_none());
        if self.bytes < BIG as u32 { 0 } else { self.bytes as usize * rope as usize + self.units() * 2 * wide as usize }
    }
    #[cold]
    fn join(&self) -> Box<str> {
        if self.bytes >= BIG as u32 {
            DEBT.fetch_sub(self.bytes as usize, Relaxed);
        }
        let mut out = String::with_capacity(self.bytes as usize);
        let mut st: Vec<Str> = Vec::new();
        if let Some(p) = self.parts.take() {
            st.push(p.1);
            st.push(p.0);
        }
        while let Some(x) = st.pop() {
            match x.0.s.get() {
                Some(t) => out.push_str(t),
                None => {
                    if let Some(p) = x.0.parts.take() {
                        st.push(p.1.clone());
                        st.push(p.0.clone());
                        x.0.parts.set(Some(p));
                    }
                }
            }
        }
        out.into_boxed_str()
    }
    pub fn ascii(&self) -> bool {
        self.bytes == self.units
    }
    /// Non è più una corda da unire.
    #[inline]
    pub fn joined(&self) -> bool {
        self.s.get().is_some()
    }
    /// Si può leggere per posizione senza chiedere memoria.
    #[inline]
    pub fn flat(&self) -> bool {
        self.joined() && (self.ascii() || self.wide.get().is_some())
    }
    /// Lunghezza in unità UTF-16 (quella di `length`).
    pub fn units(&self) -> usize {
        self.units as usize
    }
    /// Lunghezza in memoria: un'unità ne occupa da uno a quattro.
    pub fn bytes(&self) -> usize {
        self.bytes as usize
    }
    pub fn wide(&self) -> &[u16] {
        self.wide.get_or_init(|| {
            let mut w = Vec::with_capacity(self.units as usize);
            for c in self.as_str().chars() {
                if c as u32 >= LONE {
                    w.push((c as u32 - LONE + 0xD800) as u16);
                } else {
                    w.extend_from_slice(c.encode_utf16(&mut [0; 2]));
                }
            }
            if self.bytes >= BIG as u32 && !self.ascii() {
                DEBT.fetch_sub(self.units() * 2, Relaxed);
            }
            Box::new(w)
        })
    }
    pub fn at(&self, i: usize) -> Option<u16> {
        if self.ascii() {
            self.as_str().as_bytes().get(i).map(|b| *b as u16)
        } else {
            self.wide().get(i).copied()
        }
    }
    pub fn hash(&self) -> u32 {
        if self.hash.get() == 0 {
            self.hash.set(hash(self.as_str()));
        }
        self.hash.get()
    }
    pub fn is(&self, k: u8) -> bool {
        self.kind.get() & k != 0
    }
    /// Indice di array della chiave (`NO_IDX` = non è un indice).
    pub fn idx(&self) -> u32 {
        self.idx.get()
    }
}

/// Un rope di mille pezzi non deve liberarsi per ricorsione.
impl Drop for Text {
    fn drop(&mut self) {
        if self.bytes >= BIG as u32 {
            DEBT.fetch_sub(self.debt(), Relaxed);
        }
        let Some(p) = self.parts.take() else { return };
        let mut st = alloc::vec![p.0, p.1];
        while let Some(x) = st.pop() {
            if let Ok(t) = Rc::try_unwrap(x.0) {
                if let Some(p) = t.parts.take() {
                    st.push(p.0);
                    st.push(p.1);
                }
            }
        }
    }
}

fn hash(s: &str) -> u32 {
    let mut h = s.len() as u64;
    let mut c = s.as_bytes().chunks_exact(8);
    for w in &mut c {
        h = (h ^ u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]])).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    let mut last = 0u64;
    for b in c.remainder() {
        last = last << 8 | *b as u64;
    }
    h = (h ^ last).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((h >> 32) as u32).max(1)
}

/// Indice di array scritto in forma canonica (`"0"`, `"42"`, non `"007"`).
fn parse_idx(s: &str) -> u32 {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 10 || (b[0] == b'0' && b.len() > 1) || !b.iter().all(u8::is_ascii_digit) {
        return NO_IDX;
    }
    s.parse().unwrap_or(NO_IDX)
}

impl Deref for Str {
    type Target = Text;
    #[inline]
    fn deref(&self) -> &Text {
        &self.0
    }
}

impl PartialEq for Str {
    #[inline]
    fn eq(&self, o: &Str) -> bool {
        Rc::ptr_eq(&self.0, &o.0) || (self.kind.get() & o.kind.get() & ATOM == 0 && !self.is(SYM) && !o.is(SYM) && self.bytes == o.bytes && self.units == o.units && self.as_str() == o.as_str())
    }
}

impl core::fmt::Display for Str {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl core::fmt::Debug for Str {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self.as_str(), f)
    }
}

impl From<String> for Str {
    fn from(s: String) -> Str {
        Str::boxed(s.into_boxed_str())
    }
}

impl Default for Str {
    fn default() -> Str {
        "".into()
    }
}
impl From<&str> for Str {
    fn from(s: &str) -> Str {
        Str::boxed(s.into())
    }
}

impl Str {
    fn raw(s: Option<Box<str>>, parts: Option<Box<(Str, Str)>>, bytes: usize, units: usize, edge: u8) -> Str {
        let t = Text { s: OnceCell::new(), parts: Cell::new(parts), wide: OnceCell::new(), bytes: bytes as u32, units: units as u32, hash: Cell::new(0), idx: Cell::new(NO_IDX), kind: Cell::new(0), kw: Cell::new(0), edge, hint: Cell::new(0) };
        if let Some(s) = s {
            let _ = t.s.set(s);
        }
        if bytes >= BIG {
            DEBT.fetch_add(t.debt(), Relaxed);
        }
        Str(Rc::new(t))
    }
    fn boxed(s: Box<str>) -> Str {
        let (mut units, mut edge) = (s.len(), 0);
        if !s.is_ascii() {
            units = 0;
            let mut last = 0;
            for c in s.chars() {
                last = c as u32;
                if units == 0 && last >= LONE + 0x400 {
                    edge |= 1;
                }
                units += if (0x10000..LONE).contains(&last) { 2 } else { 1 };
            }
            if (LONE..LONE + 0x400).contains(&last) {
                edge |= 2;
            }
        }
        let n = s.len();
        Str::raw(Some(s), None, n, units, edge)
    }
    pub fn symbol(desc: Option<&str>, kind: u8) -> Str {
        let s = Str::from(desc.unwrap_or(""));
        s.kind.set(SYM | kind | if desc.is_none() { NODESC } else { 0 });
        // il codice serve solo alle tabelle: due simboli con lo stesso testo possono finire vicini
        s
    }
    pub fn from_units(u: &[u16]) -> Str {
        let all = || char::decode_utf16(u.iter().copied()).map(|r| r.map_or_else(|e| e.unpaired_surrogate() as u32, |c| c as u32));
        // uno lungo si misura prima
        let n = if u.len() < 1000 { u.len() } else { all().map(|c| char::from_u32(c).map_or(4, char::len_utf8)).sum() };
        let mut s = String::with_capacity(n);
        all().for_each(|c| push_point(&mut s, c));
        s.into()
    }
    pub fn ptr(&self) -> *const Text {
        Rc::as_ptr(&self.0)
    }
    #[inline]
    pub fn same(&self, o: &Str) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
    /// Quanti lo tengono (1 = solo la tabella dei nomi).
    fn count(&self) -> usize {
        Rc::strong_count(&self.0)
    }
    /// Unità da `a` a `b`.
    pub fn sub(&self, a: usize, b: usize) -> Str {
        if a == 0 && b >= self.units() {
            self.clone()
        } else if self.ascii() {
            self.as_str()[a..b].into()
        } else {
            Str::from_units(&self.wide()[a..b])
        }
    }
    pub fn cat(&self, o: &Str) -> Str {
        if o.bytes == 0 {
            return self.clone();
        }
        if self.bytes == 0 {
            return o.clone();
        }
        if self.edge & 2 != 0 && o.edge & 1 != 0 {
            // le due metà di una coppia si ritrovano
            let (a, b) = (self.as_str(), o.as_str());
            let mut s = String::with_capacity(a.len() + b.len());
            s += &a[..a.len() - 4];
            points(&[&a[a.len() - 4..], &b[..4]].concat()).for_each(|c| push_point(&mut s, c));
            s += &b[4..];
            return s.into();
        }
        let (bytes, units, edge) = (self.bytes as usize + o.bytes as usize, self.units() + o.units(), self.edge & 1 | o.edge & 2);
        if bytes < 40 {
            let mut s = String::with_capacity(bytes);
            s.push_str(self.as_str());
            s.push_str(o.as_str());
            Str::raw(Some(s.into_boxed_str()), None, bytes, units, edge)
        } else {
            Str::raw(None, Some(Box::new((self.clone(), o.clone()))), bytes, units, edge)
        }
    }
    /// Senza surrogati spaiati.
    pub fn whole(&self) -> bool {
        self.ascii() || points(self.as_str()).all(|c| char::from_u32(c).is_some())
    }
    /// Con U+FFFD al posto dei surrogati spaiati: per uscire dal motore (rete, documento).
    pub fn well_formed(&self) -> String {
        outside(self.as_str().into())
    }
}

/// Punto di codice di un carattere di `as_str` (un surrogato torna se stesso).
pub fn code_point(c: char) -> u32 {
    if c as u32 >= LONE { c as u32 - LONE + 0xD800 } else { c as u32 }
}
/// I punti di codice di un testo del motore; quelli da D800 a DFFF sono surrogati spaiati.
pub fn points(s: &str) -> impl Iterator<Item = u32> + '_ {
    let mut c = s.chars().map(code_point).peekable();
    core::iter::from_fn(move || {
        let h = c.next()?;
        let low = if h & !0x3ff == 0xD800 { c.next_if(|l| l & !0x3ff == 0xDC00) } else { None };
        Some(low.map_or(h, |l| 0x10000 + ((h & 0x3ff) << 10) + (l & 0x3ff)))
    })
}
/// Aggiunge un punto di codice, anche un surrogato, nella forma del motore.
pub fn push_point(s: &mut String, c: u32) {
    let mut unit = |u: u32| s.extend(char::from_u32(u - 0xD800 + LONE));
    match c {
        0xD800..=0xDFFF => unit(c),
        LONE.. => {
            unit(0xD7C0 + (c >> 10));
            unit(0xDC00 + (c & 0x3ff));
        }
        _ => s.extend(char::from_u32(c)),
    }
}
/// Quante unità ha un testo nella forma del motore.
pub fn units(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().map(|c| 1 + (0x10000..LONE).contains(&(c as u32)) as usize).sum() }
}
/// Un testo che viene da fuori, nella forma del motore.
pub fn inside(s: impl Into<String>) -> String {
    let s = s.into();
    if !s.as_bytes().contains(&0xF4) {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| push_point(&mut out, c as u32));
    out
}
/// Un testo del motore da mandare fuori: U+FFFD al posto dei surrogati spaiati.
pub fn outside(s: String) -> String {
    if !s.as_bytes().contains(&0xF4) {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    out.extend(points(&s).map(|c| char::from_u32(c).unwrap_or('\u{fffd}')));
    out
}

/// L'inizio di un testo, al massimo `n` byte.
pub fn head(s: &str, n: usize) -> &str {
    &s[..s.floor_char_boundary(n)]
}
/// Un messaggio che si compone: vedi `brief!`.
#[derive(Default)]
pub struct Brief(pub String);
impl core::fmt::Write for Brief {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let part = head(s, 10_000);
        self.0 += part;
        if part.len() < s.len() {
            self.0.push('…');
        }
        Ok(())
    }
}

/// Tabella dei testi unici: due chiavi con lo stesso contenuto sono lo stesso `Str`.
pub struct Atoms {
    tab: Vec<Option<Str>>,
    n: usize,
}

impl Atoms {
    pub fn new() -> Atoms {
        Atoms { tab: alloc::vec![None; 4096], n: 0 }
    }
    fn slot(&self, h: u32, s: &str) -> usize {
        let m = self.tab.len() - 1;
        let mut i = h as usize & m;
        while let Some(x) = &self.tab[i] {
            if x.hash() == h && x.as_str() == s {
                break;
            }
            i = (i + 1) & m;
        }
        i
    }
    pub fn get(&mut self, s: &str) -> Str {
        let i = self.slot(hash(s), s);
        match &self.tab[i] {
            Some(x) => x.clone(),
            None => self.put(i, s.into()),
        }
    }
    pub fn of(&mut self, s: &Str) -> Str {
        if s.is(ATOM | SYM) {
            return s.clone();
        }
        let i = self.slot(s.hash(), s.as_str());
        match &self.tab[i] {
            Some(x) => x.clone(),
            None => self.put(i, s.clone()),
        }
    }
    /// La chiave di un testo, se esiste già.
    pub fn find(&self, s: &Str) -> Option<Str> {
        if s.is(ATOM | SYM) { Some(s.clone()) } else { self.tab[self.slot(s.hash(), s.as_str())].clone() }
    }
    fn put(&mut self, i: usize, s: Str) -> Str {
        s.kind.set(s.kind.get() | ATOM);
        s.idx.set(parse_idx(s.as_str()));
        self.tab[i] = Some(s.clone());
        self.n += 1;
        if self.n * 2 > self.tab.len() {
            self.rebuild(self.tab.len() * 2);
        }
        s
    }
    fn rebuild(&mut self, size: usize) {
        let old = core::mem::replace(&mut self.tab, alloc::vec![None; size]);
        for x in old.into_iter().flatten() {
            let mut i = x.hash() as usize & (size - 1);
            while self.tab[i].is_some() {
                i = (i + 1) & (size - 1);
            }
            self.tab[i] = Some(x);
        }
    }
    /// Toglie i nomi che nessuno usa più, senza chiedere altra memoria.
    pub fn purge(&mut self) {
        let old = self.n;
        for x in &mut self.tab {
            if x.as_ref().is_some_and(|s| s.count() == 1 && s.kw.get() == 0) {
                *x = None;
                self.n -= 1;
            }
        }
        let len = self.tab.len();
        if len > 4096 && self.n * 8 < len {
            self.rebuild((self.n * 4).next_power_of_two().max(4096));
        } else if self.n < old {
            // chi veniva dopo un posto liberato torna il più vicino possibile al suo
            let start = self.tab.iter().position(Option::is_none).unwrap_or(0);
            for i in start..start + len {
                if let Some(x) = self.tab[i & (len - 1)].take() {
                    let mut j = x.hash() as usize & (len - 1);
                    while self.tab[j].is_some() {
                        j = (j + 1) & (len - 1);
                    }
                    self.tab[j] = Some(x);
                }
            }
        }
    }
    /// Byte che la tabella chiederà fra poco per crescere.
    pub fn need(&self) -> usize {
        self.tab.len() * 16 * ((self.n + 8192) * 2 > self.tab.len()) as usize
    }
}

/// Un oggetto dell'arena.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct O(NonZeroU32);

/// `document.all`: il primo oggetto di tutti. Dice di essere `undefined`, come nei browser di sempre: gli script che
/// lo cercano credono di parlare con uno nuovo.
pub const ALL: O = O(NonZeroU32::MIN);

impl O {
    pub fn n(self) -> u32 {
        self.0.get()
    }
}

#[derive(Clone, Default)]
pub enum Value {
    #[default]
    Undef,
    Null,
    Bool(bool),
    /// Intero: stesso significato di `Num`, ma senza virgola mobile (nel kernel è lenta).
    Int(i32),
    Num(f64),
    Str(Str),
    Sym(Str),
    Big(Rc<Big>),
    Obj(O),
    /// Buco di un array o variabile non ancora inizializzata: non esce mai dal motore.
    Hole,
    /// Lettura e scrittura di una proprietà a funzione: sta solo dentro `Prop`.
    Acc(Option<O>, Option<O>),
}

impl Value {
    /// Il numero, intero se si può.
    pub fn num(n: f64) -> Value {
        let i = n as i32;
        if i as f64 == n && (i != 0 || n.to_bits() == 0) { Value::Int(i) } else { Value::Num(n) }
    }
    pub fn obj(&self) -> Option<O> {
        if let Value::Obj(o) = self { Some(*o) } else { None }
    }
    pub fn str(&self) -> Option<&Str> {
        if let Value::Str(s) = self { Some(s) } else { None }
    }
    /// Il numero di un valore che è già un numero.
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn is_undef(&self) -> bool {
        matches!(self, Value::Undef)
    }
    /// `undefined` o `null`.
    pub fn is_nil(&self) -> bool {
        matches!(self, Value::Undef | Value::Null)
    }
    pub fn or_undef(self) -> Value {
        if let Value::Hole = self { Value::Undef } else { self }
    }
}

macro_rules! from {
    ($($t:ty: $x:ident => $e:expr),*) => { $(impl From<$t> for Value { fn from($x: $t) -> Value { $e } })* };
}
from!((): _x => Value::Undef, bool: x => Value::Bool(x), i32: x => Value::Int(x), f64: x => Value::num(x), usize: x => Value::num(x as f64), u32: x => Value::num(x as f64), u16: x => Value::Int(x as i32),
    &str: x => Value::Str(x.into()), String: x => Value::Str(x.into()), Str: x => Value::Str(x), O: x => Value::Obj(x), Option<O>: x => x.map_or(Value::Null, Value::Obj));

/// Attributi di una proprietà: scrivibile, visibile nei cicli, modificabile.
pub const W: u8 = 1;
pub const E: u8 = 2;
pub const C: u8 = 4;
pub const WEC: u8 = 7;
pub const WC: u8 = 5;

pub struct Prop {
    /// `None` = tolta (il posto resta finché la tabella non si rifà).
    pub k: Option<Str>,
    pub v: Value,
    pub f: u8,
}

/// Proprietà in ordine di inserimento; oltre 8 c'è un indice per cercarle.
#[derive(Default)]
pub struct Props {
    pub v: Vec<Prop>,
    map: Option<Box<Vec<u32>>>,
    dead: u32,
}

impl Props {
    #[inline]
    pub fn find(&self, k: &Str) -> Option<usize> {
        let at = k.hint.get() as usize;
        if self.v.get(at).and_then(|p| p.k.as_ref()).is_some_and(|x| x.same(k)) {
            return Some(at);
        }
        let i = self.search(k)?;
        k.hint.set(i as u16);
        Some(i)
    }
    fn search(&self, k: &Str) -> Option<usize> {
        match &self.map {
            None => self.v.iter().position(|p| p.k.as_ref().is_some_and(|x| x.same(k))),
            Some(m) => {
                let mask = m.len() - 1;
                let mut i = k.hash() as usize & mask;
                loop {
                    match m[i] {
                        0 => return None,
                        n => {
                            if self.v[n as usize - 1].k.as_ref().is_some_and(|x| x.same(k)) {
                                return Some(n as usize - 1);
                            }
                        }
                    }
                    i = (i + 1) & mask;
                }
            }
        }
    }
    #[inline]
    pub fn get(&self, k: &Str) -> Option<&Prop> {
        self.find(k).map(|i| &self.v[i])
    }
    pub fn get_mut(&mut self, k: &Str) -> Option<&mut Prop> {
        self.find(k).map(|i| &mut self.v[i])
    }
    /// Byte che la prossima proprietà nuova chiederà, se l'elenco o l'indice devono crescere.
    #[inline]
    pub fn need(&self) -> usize {
        let n = self.v.len();
        let map = self.map.as_ref().is_some_and(|m| (n + 1) * 2 > m.len());
        n * (64 * (n == self.v.capacity()) as usize + 24 * map as usize)
    }
    /// Aggiunge una proprietà che non c'è.
    pub fn add(&mut self, k: Str, v: Value, f: u8) {
        let h = k.hash();
        self.v.push(Prop { k: Some(k), v, f });
        let n = self.v.len();
        match &mut self.map {
            Some(m) if n * 2 <= m.len() => {
                let mask = m.len() - 1;
                let mut i = h as usize & mask;
                while m[i] != 0 {
                    i = (i + 1) & mask;
                }
                m[i] = n as u32;
            }
            None if n <= 8 => {}
            _ => self.index(),
        }
    }
    fn index(&mut self) {
        let size = (self.v.len() * 3).next_power_of_two();
        let mut m = alloc::vec![0u32; size];
        for (j, p) in self.v.iter().enumerate() {
            let Some(k) = &p.k else { continue };
            let mut i = k.hash() as usize & (size - 1);
            while m[i] != 0 {
                i = (i + 1) & (size - 1);
            }
            m[i] = j as u32 + 1;
        }
        self.map = Some(Box::new(m));
    }
    pub fn set(&mut self, k: &Str, v: Value, f: u8) {
        match self.find(k) {
            Some(i) => {
                self.v[i].v = v;
                self.v[i].f = f;
            }
            None => self.add(k.clone(), v, f),
        }
    }
    pub fn remove(&mut self, k: &Str) {
        let Some(i) = self.find(k) else { return };
        if i + 1 == self.v.len() && self.map.is_none() {
            self.v.pop();
            return;
        }
        self.v[i] = Prop { k: None, v: Value::Undef, f: 0 };
        self.dead += 1;
        if self.dead as usize * 2 > self.v.len() {
            self.v.retain(|p| p.k.is_some());
            self.dead = 0;
            self.map = None;
            if self.v.len() > 8 {
                self.index();
            }
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Str, &Prop)> {
        self.v.iter().filter_map(|p| p.k.as_ref().map(|k| (k, p)))
    }
    pub fn len(&self) -> usize {
        self.v.len() - self.dead as usize
    }
}

/// Bit di `Obj::flags`: non estensibile; la ricerca delle proprietà chiede codice suo (`exotic`); elementi non
/// scrivibili; elementi non modificabili; indici anche fra le proprietà; `length` non scrivibile; si può chiamare;
/// si può costruire; `name`, `length` e `prototype` ancora da creare; segnato dalla pulizia; posto libero.
pub const NOEXT: u16 = 1;
pub const EXOTIC: u16 = 2;
pub const ELRO: u16 = 4;
pub const ELNC: u16 = 8;
pub const SPARSE: u16 = 16;
pub const LENRO: u16 = 32;
pub const CALL: u16 = 64;
pub const CTOR: u16 = 128;
pub const LAZY: u16 = 256;
pub const DEAD: u16 = 1024;

/// Funzione nativa di serie: nome, `length`, codice.
pub struct Def(pub &'static str, pub u8, pub Native);

pub enum Kind {
    Plain,
    /// Ambiente di variabili: i valori in `elems`, l'ambiente intorno in `proto`.
    Env,
    /// Array: gli elementi in `elems`; qui la lunghezza quando li supera (code di buchi).
    Array(u32),
    /// `arguments`; se è legato ai parametri: il loro ambiente e il posto di ognuno (`u16::MAX` = slegato).
    Args(Option<Box<(O, Vec<u16>)>>),
    Error,
    Func { code: Rc<Fun>, env: Option<O>, home: Option<O>, fields: Option<O> },
    Native(&'static Def),
    /// Nativa con valori suoi (li legge da `Interp::callee`).
    Clos(Box<(Native, Vec<Value>)>),
    /// funzione, `this` e argomenti fissati
    Bound(Box<(O, Value, Vec<Value>)>),
    /// `new Number(1)`, `Object("a")`…
    Prim(Value),
    Date(f64),
    Regex(Rc<Regex>),
    Map(Box<Coll>),
    Set(Box<Coll>),
    WeakMap(Box<Coll>),
    WeakSet(Box<Coll>),
    WeakRef(Option<Value>),
    Iter(Box<Iter>),
    Gen(Box<Gen>),
    Promise(Box<Prom>),
    /// bersaglio e gestore (`None` = revocato)
    Proxy(Option<(O, O)>),
    /// `ArrayBuffer` (`None` = ceduto con `transfer`).
    Buf(Option<Vec<u8>>),
    /// Array tipizzato, e `DataView`.
    View(View),
    Data(View),
    /// Spazio dei nomi di un modulo: nome, ambiente e posto della variabile.
    Ns(Rc<Vec<(Str, O, u16)>>),
    /// Nodo del documento.
    Node(u32),
    /// Altri oggetti della pagina: elenchi di nodi, stili, eventi, indirizzi…
    Host(Box<Ex>),
}

pub struct Obj {
    pub props: Props,
    /// Proprietà con chiave intera, dense da 0.
    pub elems: Vec<Value>,
    pub proto: Option<O>,
    pub flags: u16,
    pub kind: Kind,
}

impl Obj {
    pub fn new(proto: Option<O>, kind: Kind, flags: u16) -> Obj {
        Obj { props: Props::default(), elems: Vec::new(), proto, flags, kind }
    }
    pub fn is(&self, f: u16) -> bool {
        self.flags & f != 0
    }
}

/// L'arena degli oggetti, a blocchi: crescere non sposta niente.
pub struct Heap {
    blocks: Vec<Vec<Obj>>,
    /// Un posto libero; dentro, in `proto`, c'è il prossimo.
    free: Option<O>,
    /// Memoria chiesta dall'ultima pulizia, a occhio, in pezzi da 32 byte.
    pub since: usize,
    /// Oggetti vivi.
    pub live: usize,
}

const BLOCK: usize = 256;

impl Heap {
    pub fn new() -> Heap {
        let mut h = Heap { blocks: Vec::new(), free: None, since: 0, live: 0 };
        // il posto 0 non si usa: così `Option<O>` occupa quanto `O`
        h.blocks.push(Vec::with_capacity(BLOCK));
        h.blocks[0].push(Obj::new(None, Kind::Plain, DEAD));
        h
    }
    pub fn alloc(&mut self, ob: Obj) -> O {
        self.since += 4;
        self.live += 1;
        if let Some(o) = self.free {
            self.free = core::mem::replace(&mut self[o], ob).proto;
            return o;
        }
        if self.blocks.last().is_none_or(|b| b.len() == BLOCK) {
            self.blocks.push(Vec::with_capacity(BLOCK));
        }
        let b = self.blocks.len() - 1;
        self.blocks[b].push(ob);
        O(NonZeroU32::new((b * BLOCK + self.blocks[b].len() - 1) as u32).unwrap_or(NonZeroU32::MIN))
    }
    /// Libera gli oggetti non segnati; quelli vivi non si toccano.
    pub fn sweep(&mut self, m: &Marks) {
        self.live = 0;
        for (i, part) in self.blocks.iter_mut().flat_map(|b| b.chunks_mut(64)).enumerate() {
            let bits = m.bits.get(i).copied().unwrap_or(0);
            self.live += bits.count_ones() as usize;
            for (k, ob) in part.iter_mut().enumerate().filter(|x| bits >> x.0 & 1 == 0) {
                if let (false, Some(n)) = (ob.is(DEAD), NonZeroU32::new((i * 64 + k) as u32)) {
                    *ob = Obj::new(self.free, Kind::Plain, DEAD);
                    self.free = Some(O(n));
                }
            }
        }
        self.since = 0;
    }
}

/// Gli oggetti che la pulizia ha trovato vivi, un bit ciascuno, e quelli ancora da guardare. Ognuno ci entra una volta
/// sola: un elenco con milioni di copie dello stesso oggetto non chiede memoria.
#[derive(Default)]
pub struct Marks {
    bits: Vec<u64>,
    pub st: Vec<O>,
}

impl Marks {
    pub fn new(h: &Heap) -> Marks {
        Marks { bits: alloc::vec![0; h.blocks.len() * (BLOCK / 64)], st: Vec::with_capacity(h.live) }
    }
    #[inline]
    pub fn push(&mut self, o: O) {
        let bit = 1 << (o.n() % 64);
        match self.bits.get_mut(o.n() as usize / 64) {
            Some(w) if *w & bit != 0 => return,
            Some(w) => *w |= bit,
            // senza i bit è un elenco qualsiasi
            None => {}
        }
        self.st.push(o);
    }
    #[inline]
    pub fn extend<T: Borrow<O>>(&mut self, v: impl IntoIterator<Item = T>) {
        v.into_iter().for_each(|o| self.push(*o.borrow()));
    }
    pub fn pop(&mut self) -> Option<O> {
        self.st.pop()
    }
    pub fn is_empty(&self) -> bool {
        self.st.is_empty()
    }
    pub fn has(&self, o: O) -> bool {
        self.bits.get(o.n() as usize / 64).is_some_and(|w| w >> (o.n() % 64) & 1 != 0)
    }
}

impl Index<O> for Heap {
    type Output = Obj;
    #[inline]
    fn index(&self, o: O) -> &Obj {
        let i = o.0.get() as usize;
        &self.blocks[i / BLOCK][i % BLOCK]
    }
}

impl IndexMut<O> for Heap {
    #[inline]
    fn index_mut(&mut self, o: O) -> &mut Obj {
        let i = o.0.get() as usize;
        &mut self.blocks[i / BLOCK][i % BLOCK]
    }
}
