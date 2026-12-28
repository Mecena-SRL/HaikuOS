//! `Map`, `Set`, le versioni deboli e gli iteratori di serie.
use super::value::*;
use super::*;
use alloc::vec::Vec;

struct Entry {
    /// Numero d'ordine: non si riusa mai, così un iteratore ritrova il punto anche se la tabella cambia.
    seq: u32,
    hash: u32,
    k: Value,
    v: Value,
}

/// Coppie in ordine di inserimento; oltre 8 c'è un indice.
#[derive(Default)]
pub struct Coll {
    v: Vec<Entry>,
    map: Vec<u32>,
    dead: usize,
    /// Le prime sono già state tolte: chi usa la tabella come una fila non le ripassa ogni volta.
    low: usize,
    next: u32,
    /// Sono i gettoni di un `FinalizationRegistry`.
    reg: bool,
}

fn hash(k: &Value) -> u32 {
    let mix = |n: u64| (n.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u32;
    match k {
        Value::Str(s) | Value::Sym(s) => s.hash(),
        Value::Int(i) => mix(*i as u32 as u64),
        // -0 e 0 sono la stessa chiave
        Value::Num(n) => mix(if n.is_nan() { 1 << 63 } else { (n + 0.0).to_bits() }),
        Value::Obj(o) => mix(o.n() as u64 | 1 << 32),
        Value::Big(b) => b.hash(),
        Value::Bool(b) => 2 + *b as u32,
        _ => k.is_undef() as u32,
    }
}

/// -0 diventa 0.
fn unsigned(k: Value) -> Value {
    if let Value::Num(n) = k { Value::num(n + 0.0) } else { k }
}

impl Coll {
    pub fn len(&self) -> usize {
        self.v.len() - self.dead
    }
    fn find(&self, k: &Value, h: u32) -> Option<usize> {
        let same = |e: &Entry| e.hash == h && same_value(&e.k, k, true);
        if self.map.is_empty() {
            return self.v.iter().position(same);
        }
        let mask = self.map.len() - 1;
        let mut i = h as usize & mask;
        while self.map[i] != 0 {
            let at = self.map[i] as usize - 1;
            if same(&self.v[at]) {
                return Some(at);
            }
            i = (i + 1) & mask;
        }
        None
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.find(k, hash(k)).map(|i| &self.v[i].v)
    }
    /// Byte che una coppia nuova può chiedere.
    fn need(&self) -> usize {
        let n = self.v.len();
        if n < self.v.capacity() && n * 2 + 2 <= self.map.len() { 0 } else { n * 104 }
    }
    pub fn set(&mut self, k: Value, v: Value) {
        let k = unsigned(k);
        let h = hash(&k);
        if let Some(i) = self.find(&k, h) {
            self.v[i].v = v;
            return;
        }
        self.v.push(Entry { seq: self.next, hash: h, k, v });
        self.next += 1;
        let n = self.v.len();
        if n > 8 && n * 2 > self.map.len() {
            self.index();
        } else if !self.map.is_empty() {
            Self::link(&mut self.map, h, n);
        }
    }
    fn link(map: &mut [u32], h: u32, n: usize) {
        let mask = map.len() - 1;
        let mut i = h as usize & mask;
        while map[i] != 0 {
            i = (i + 1) & mask;
        }
        map[i] = n as u32;
    }
    fn index(&mut self) {
        self.v.retain(|e| !matches!(e.k, Value::Hole));
        (self.dead, self.low) = (0, 0);
        self.map = if self.v.len() > 8 { alloc::vec![0; (self.v.len() * 3).next_power_of_two()] } else { Vec::new() };
        if !self.map.is_empty() {
            self.v.iter().enumerate().for_each(|(i, e)| Self::link(&mut self.map, e.hash, i + 1));
        }
    }
    pub fn remove(&mut self, k: &Value) -> bool {
        let Some(i) = self.find(k, hash(k)) else { return false };
        (self.v[i].k, self.v[i].v) = (Value::Hole, Value::Undef);
        self.dead += 1;
        if self.map.is_empty() || self.dead * 2 > self.v.len() {
            self.index();
        }
        while self.v.get(self.low).is_some_and(|e| matches!(e.k, Value::Hole)) {
            self.low += 1;
        }
        true
    }
    pub fn clear(&mut self) {
        self.v.clear();
        self.map.clear();
        (self.dead, self.low) = (0, 0);
    }
    /// La prima coppia dal numero `seq` in poi, e il numero da cui ripartire.
    pub fn after(&self, seq: u32) -> Option<(u32, &Value, &Value)> {
        let i = self.v.partition_point(|e| e.seq < seq).max(self.low);
        self.v[i..].iter().find(|e| !matches!(e.k, Value::Hole)).map(|e| (e.seq + 1, &e.k, &e.v))
    }
    pub fn pairs(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.v.iter().filter(|e| !matches!(e.k, Value::Hole)).map(|e| (&e.k, &e.v))
    }
    pub fn retain(&mut self, f: impl Fn(&Value) -> bool) {
        let n = self.v.len();
        self.v.retain(|e| f(&e.k));
        if self.v.len() < n {
            self.index();
        }
    }
    pub fn mark(&self, st: &mut Marks) {
        for (k, v) in self.pairs() {
            vm::mark(k, st);
            vm::mark(v, st);
        }
    }
}

/// Dove è arrivato un iteratore di serie; il tipo dice cosa dà: 0 chiavi, 1 valori, 2 coppie.
pub enum Iter {
    Array(Option<O>, usize, u8),
    Str(Str, usize),
    Coll(Option<O>, u32, u8),
    /// `matchAll`: espressione, testo, tutte le occorrenze, Unicode.
    Match(Option<O>, Str, bool, bool),
}

impl Iter {
    pub fn mark(&self, st: &mut Marks) {
        if let Iter::Array(Some(o), ..) | Iter::Coll(Some(o), ..) | Iter::Match(Some(o), ..) = self {
            st.push(*o);
        }
    }
}

impl Interp {
    pub fn new_iter(&mut self, proto: O, i: Iter) -> Value {
        self.alloc(Obj::new(Some(proto), Kind::Iter(i.into()), 0)).into()
    }
    /// Il prossimo valore di un iteratore di serie.
    pub fn iter_next(&mut self, o: O) -> Result<Option<Value>, Value> {
        let Kind::Iter(it) = &mut self.heap[o].kind else { return Ok(None) };
        let (v, i, kind) = match &mut **it {
            Iter::Array(None, ..) | Iter::Coll(None, ..) | Iter::Match(None, ..) => return Ok(None),
            Iter::Str(s, i) => {
                let Some(a) = s.at(*i) else { return Ok(None) };
                let pair = a & 0xfc00 == 0xd800 && s.at(*i + 1).is_some_and(|b| b & 0xfc00 == 0xdc00);
                if !pair {
                    *i += 1;
                    return Ok(Some(self.char(a)));
                }
                *i += 2;
                return Ok(Some(s.sub(*i - 2, *i).into()));
            }
            Iter::Match(Some(r), s, global, uni) => {
                let (r, s, global, uni) = (*r, s.clone(), *global, *uni);
                let m = self.regexp_exec(r, &s)?;
                let end = |it: &mut Interp| {
                    if let Kind::Iter(i) = &mut it.heap[o].kind {
                        if let Iter::Match(r, ..) = &mut **i {
                            *r = None;
                        }
                    }
                };
                if m.is_nil() {
                    end(self);
                    return Ok(None);
                }
                if !global {
                    end(self);
                } else {
                    let t = self.get(&m, "0")?;
                    if self.to_str(&t)?.units() == 0 {
                        self.advance(r, &s, uni)?;
                    }
                }
                return Ok(Some(m));
            }
            Iter::Coll(Some(c), seq, kind) => {
                let (c, n, kind) = (*c, *seq, *kind);
                let next = match &self.heap[c].kind {
                    Kind::Map(m) | Kind::Set(m) => m.after(n).map(|(s, k, v)| (s, k.clone(), v.clone())),
                    _ => None,
                };
                let Kind::Iter(it) = &mut self.heap[o].kind else { return Ok(None) };
                let Iter::Coll(c, seq, _) = &mut **it else { return Ok(None) };
                let Some((s, k, v)) = next else {
                    *c = None;
                    return Ok(None);
                };
                *seq = s;
                return Ok(Some(match kind {
                    0 => k,
                    1 => v,
                    _ => self.new_array(alloc::vec![k, v]),
                }));
            }
            Iter::Array(Some(a), i, kind) => (*a, *i, *kind),
        };
        let n = match &self.heap[v].kind {
            Kind::View(w) => match self.view_len(w) {
                Some(n) => n,
                None => return self.fail("TypeError", "Cannot perform %ArrayIteratorPrototype%.next on a detached ArrayBuffer"),
            },
            _ => self.length(v)?,
        };
        if let Kind::Iter(it) = &mut self.heap[o].kind {
            **it = Iter::Array(Some(v).filter(|_| i < n), i + 1, kind);
        }
        if i >= n {
            return Ok(None);
        }
        let k = Value::from(i);
        if kind == 0 {
            return Ok(Some(k));
        }
        let key = self.to_key(&k)?;
        let x = self.get_k(v, &key, &v.into())?;
        Ok(Some(if kind == 1 { x } else { self.new_array(alloc::vec![k, x]) }))
    }
}

/// La tabella di `this`, se è del tipo giusto (0 `Map`, 1 `Set`, 2 `WeakMap`, 3 `WeakSet`, 4 `FinalizationRegistry`).
fn table<'a>(it: &'a mut Interp, t: &Value, want: u8, name: &str) -> Result<&'a mut Coll, Value> {
    let ok = matches!(t, Value::Obj(o) if match &it.heap[*o].kind { Kind::Map(_) => want == 0, Kind::Set(_) => want == 1, Kind::WeakMap(_) => want == 2, Kind::WeakSet(c) => want == 3 + c.reg as u8, _ => false });
    if !ok {
        let s = it.show(t);
        let class = ["Map", "Set", "WeakMap", "WeakSet", "FinalizationRegistry"][want as usize];
        return it.fail("TypeError", &brief!("Method {class}.prototype.{name} called on incompatible receiver {s}"));
    }
    match t.obj().map(|o| &mut it.heap[o].kind) {
        Some(Kind::Map(c) | Kind::Set(c) | Kind::WeakMap(c) | Kind::WeakSet(c)) => Ok(c),
        _ => Err(Value::Undef),
    }
}
/// Può stare in una tabella debole: un oggetto o un simbolo non registrato.
pub fn weak_ok(it: &Interp, v: &Value) -> bool {
    match v {
        Value::Obj(_) => true,
        Value::Sym(s) => !it.registry.get(s.as_str()).is_some_and(|x| x.same(s)),
        _ => false,
    }
}
fn weak(it: &mut Interp, v: &Value, what: &str) -> Result<(), Value> {
    if weak_ok(it, v) {
        return Ok(());
    }
    let s = it.show(v);
    it.fail("TypeError", &brief!("Invalid value {what}: {s}"))
}

macro_rules! construct {
    ($f:ident, $want:expr, $proto:ident, $kind:ident, $add:literal, $name:literal) => {
        fn $f(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
            let Some(nt) = it.nt else { return it.fail("TypeError", concat!("Constructor ", $name, " requires 'new'")) };
            let p = it.proto_from(nt, |p| p.$proto)?;
            let o = it.alloc(Obj::new(Some(p), Kind::$kind(Coll::default().into()), 0));
            let (v, src) = (Value::Obj(o), arg(a, 0));
            if src.is_nil() {
                return Ok(v);
            }
            let add = it.get(&v, $add)?;
            if !it.is_callable(&add) {
                return it.fail("TypeError", concat!("'undefined' returned for property '", $add, "' of object '#<", $name, ">' is not a function"));
            }
            let fast = matches!(&add, Value::Obj(f) if matches!(it.heap[*f].kind, Kind::Native(d) if d.2 as usize == [m_set as Native, s_add, wm_set, ws_add][$want] as usize));
            it.iterate(src, &mut |it, x| {
                if $want % 2 == 1 {
                    if fast && $want == 1 {
                        s_add(it, &v, &[x])?;
                    } else {
                        it.call(&add, &v, &[x])?;
                    }
                    return Ok(true);
                }
                if x.obj().is_none() {
                    let s = it.show(&x);
                    return it.fail("TypeError", &brief!("Iterator value {s} is not an entry object"));
                }
                let (k, y) = (it.get(&x, "0")?, it.get(&x, "1")?);
                if fast && $want == 0 {
                    put(it, &v, 0, "set", k, y)?;
                } else {
                    it.call(&add, &v, &[k, y])?;
                }
                Ok(true)
            })?;
            Ok(v)
        }
    };
}
construct!(new_map, 0, map, Map, "set", "Map");
construct!(new_set, 1, set, Set, "add", "Set");
construct!(new_weakmap, 2, weakmap, WeakMap, "set", "WeakMap");
construct!(new_weakset, 3, weakset, WeakSet, "add", "WeakSet");

/// Mette una coppia nella tabella, se c'è posto.
fn put(it: &mut Interp, t: &Value, kind: u8, name: &str, k: Value, v: Value) -> Result<(), Value> {
    let need = table(it, t, kind, name)?.need();
    it.room(need, "memoria esaurita")?;
    table(it, t, kind, name)?.set(k, v);
    Ok(())
}
fn m_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    put(it, t, 0, "set", arg(a, 0).clone(), arg(a, 1).clone())?;
    Ok(t.clone())
}
fn s_add(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let v = unsigned(arg(a, 0).clone());
    put(it, t, 1, "add", v.clone(), v)?;
    Ok(t.clone())
}
fn wm_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    table(it, t, 2, "set")?;
    weak(it, arg(a, 0), "used as weak map key")?;
    put(it, t, 2, "set", arg(a, 0).clone(), arg(a, 1).clone())?;
    Ok(t.clone())
}
fn ws_add(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    table(it, t, 3, "add")?;
    weak(it, arg(a, 0), "used in weak set")?;
    put(it, t, 3, "add", arg(a, 0).clone(), Value::Undef)?;
    Ok(t.clone())
}
/// `getOrInsert` di `Map` (0) e `WeakMap` (2).
fn insert<const W: u8>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if let Some(v) = table(it, t, W, "getOrInsert")?.get(arg(a, 0)) {
        return Ok(v.clone());
    }
    if W == 0 { m_set(it, t, a) } else { wm_set(it, t, a) }?;
    Ok(arg(a, 1).clone())
}
macro_rules! shared {
    ($($want:literal: $get:ident $has:ident $del:ident $size:ident $clear:ident $each:ident),*) => { $(
        #[allow(dead_code)]
        fn $get(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
            Ok(table(it, t, $want, "get")?.get(arg(a, 0)).cloned().unwrap_or_default())
        }
        fn $has(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
            Ok(table(it, t, $want, "has")?.get(arg(a, 0)).is_some().into())
        }
        fn $del(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
            Ok(table(it, t, $want, "delete")?.remove(arg(a, 0)).into())
        }
        #[allow(dead_code)]
        fn $size(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
            Ok(table(it, t, $want, "size")?.len().into())
        }
        #[allow(dead_code)]
        fn $clear(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
            table(it, t, $want, "clear")?.clear();
            Ok(Value::Undef)
        }
        #[allow(dead_code)]
        fn $each(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
            table(it, t, $want, "forEach")?;
            let f = arg(a, 0);
            if !it.is_callable(f) {
                let s = it.show(f);
                return it.fail("TypeError", &brief!("{s} is not a function"));
            }
            let mut at = 0;
            while let Some((n, k, v)) = table(it, t, $want, "forEach")?.after(at).map(|(n, k, v)| (n, k.clone(), v.clone())) {
                at = n;
                it.call(f, arg(a, 1), &[v, k, t.clone()])?;
            }
            Ok(Value::Undef)
        }
    )* };
}
shared!(0: m_get m_has m_del m_size m_clear m_each, 1: s_get s_has s_del s_size s_clear s_each, 2: wm_get wm_has wm_del wm_size wm_clear wm_each, 3: ws_get ws_has ws_del ws_size ws_clear ws_each);

fn iter(it: &mut Interp, t: &Value, want: u8, kind: u8, name: &str) -> Res {
    table(it, t, want, name)?;
    let p = if want == 0 { it.p.map_iterator } else { it.p.set_iterator };
    Ok(it.new_iter(p, Iter::Coll(t.obj(), 0, kind)))
}
fn m_keys(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    iter(it, t, 0, 0, "keys")
}
fn m_values(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    iter(it, t, 0, 1, "values")
}
fn m_entries(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    iter(it, t, 0, 2, "entries")
}
fn s_values(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    iter(it, t, 1, 1, "values")
}
fn s_entries(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    iter(it, t, 1, 2, "entries")
}

/// `next` di un iteratore di serie: il prototipo dice quale tipo si aspetta.
macro_rules! nexts {
    ($($f:ident $pat:pat, $name:literal);*) => { $(
        fn $f(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
            let o = t.obj().filter(|o| matches!(&it.heap[*o].kind, Kind::Iter(i) if matches!((&**i, it.heap[*o].proto), $pat)));
            let Some(o) = o else {
                let s = it.show(t);
                return it.fail("TypeError", &brief!(concat!($name, ".prototype.next called on incompatible receiver {}"), s));
            };
            let v = it.iter_next(o)?;
            let done = v.is_none();
            Ok(it.iter_result(v.unwrap_or_default(), done))
        }
    )* };
}
nexts!(array_next (Iter::Array(..), _), "Array Iterator"; string_next (Iter::Str(..), _), "String Iterator"; coll_next (Iter::Coll(..), _), "Map Iterator"; match_next (Iter::Match(..), _), "RegExp String Iterator");

fn weakref(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Constructor WeakRef requires 'new'") };
    weak(it, arg(a, 0), "used as WeakRef target")?;
    let p = it.proto_from(nt, |p| p.weakref)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::WeakRef(Some(arg(a, 0).clone())), 0)).into())
}
fn deref(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::WeakRef(v)) => {
            let v = v.clone().unwrap_or_default();
            it.hold(&v);
            Ok(v)
        }
        _ => it.fail("TypeError", "WeakRef.prototype.deref called on incompatible receiver"),
    }
}
/// `FinalizationRegistry`: si può creare, ma le chiamate di pulizia non arrivano mai (lo standard lo permette).
fn finreg(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Constructor FinalizationRegistry requires 'new'") };
    if !it.is_callable(arg(a, 0)) {
        return it.fail("TypeError", "FinalizationRegistry: cleanup must be callable");
    }
    let p = it.proto_from(nt, |p| p.finreg)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::WeakSet(Coll { reg: true, ..Coll::default() }.into()), 0)).into())
}
fn reg_add(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    table(it, t, 4, "register")?;
    weak(it, arg(a, 0), "passed to FinalizationRegistry.prototype.register")?;
    if same_value(arg(a, 0), arg(a, 1), false) {
        return it.fail("TypeError", "FinalizationRegistry.prototype.register: target and holdings must not be same");
    }
    let token = arg(a, 2);
    if !token.is_undef() {
        weak(it, token, "used as unregister token")?;
        table(it, t, 4, "register")?.set(token.clone(), Value::Undef);
    }
    Ok(Value::Undef)
}
fn reg_del(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    table(it, t, 4, "unregister")?;
    weak(it, arg(a, 0), "used as unregister token")?;
    Ok(table(it, t, 4, "unregister")?.remove(arg(a, 0)).into())
}

pub static MAP: &[Def] = &[
    Def("get", 1, m_get), Def("set", 2, m_set), Def("has", 1, m_has), Def("delete", 1, m_del), Def("clear", 0, m_clear), Def("entries", 0, m_entries), Def("forEach", 1, m_each), Def("keys", 0, m_keys),
    Def("get size", 0, m_size), Def("values", 0, m_values), Def("getOrInsert", 2, insert::<0>),
];
pub static SET: &[Def] = &[
    Def("has", 1, s_has), Def("add", 1, s_add), Def("delete", 1, s_del), Def("clear", 0, s_clear), Def("entries", 0, s_entries), Def("forEach", 1, s_each), Def("get size", 0, s_size), Def("values", 0, s_values),
];
pub static WEAKMAP: &[Def] = &[Def("delete", 1, wm_del), Def("get", 1, wm_get), Def("set", 2, wm_set), Def("has", 1, wm_has), Def("getOrInsert", 2, insert::<2>)];
pub static WEAKSET: &[Def] = &[Def("delete", 1, ws_del), Def("has", 1, ws_has), Def("add", 1, ws_add)];
pub static WEAKREF: &[Def] = &[Def("deref", 0, deref)];
pub static FINREG: &[Def] = &[Def("register", 2, reg_add), Def("unregister", 1, reg_del)];
pub static CTORS: [Def; 6] = [Def("Map", 0, new_map), Def("Set", 0, new_set), Def("WeakMap", 0, new_weakmap), Def("WeakSet", 0, new_weakset), Def("WeakRef", 1, weakref), Def("FinalizationRegistry", 1, finreg)];
pub static NEXTS: [Def; 4] = [Def("next", 0, array_next), Def("next", 0, string_next), Def("next", 0, coll_next), Def("next", 0, match_next)];
