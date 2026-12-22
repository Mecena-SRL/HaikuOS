//! `ArrayBuffer`, array tipizzati e `DataView`.
use super::array::rel;
use super::value::*;
use super::*;
use alloc::vec::Vec;

/// Vista su un buffer: tipo degli elementi (posto in `TYPES`), primo byte, quanti elementi (byte per `DataView`).
#[derive(Clone, Copy)]
pub struct View {
    pub buf: O,
    pub ty: u8,
    pub off: usize,
    pub len: usize,
}

/// Nome e byte per elemento.
pub static TYPES: [(&str, usize); 12] = [
    ("Int8", 1), ("Uint8", 1), ("Uint8Clamped", 1), ("Int16", 2), ("Uint16", 2), ("Int32", 4), ("Uint32", 4), ("Float16", 2), ("Float32", 4), ("Float64", 8), ("BigInt64", 8), ("BigUint64", 8),
];
/// Da qui in poi gli elementi sono BigInt; prima di 7 sono interi.
const BIG: u8 = 10;
/// Il posto di `Uint8Array`.
pub const U8: u8 = 1;
const MAX: usize = 1 << 28;

/// Una chiave che somiglia a un numero (`"-0"`, `"1.5"`): negli array tipizzati non è mai una proprietà.
pub fn numeric(s: &str) -> bool {
    let c = s.as_bytes().first().copied().unwrap_or(0);
    (c.is_ascii_digit() || matches!(c, b'-' | b'I' | b'N')) && (s == "-0" || num_str(str_num(s)) == s)
}

fn read(ty: u8, b: &[u8]) -> Value {
    let w = |n: usize| b[..n].iter().rev().fold(0u64, |v, x| v << 8 | *x as u64);
    match ty {
        0 => Value::Int(b[0] as i8 as i32),
        1 | 2 => Value::Int(b[0] as i32),
        3 => Value::Int(w(2) as i16 as i32),
        4 => Value::Int(w(2) as i32),
        5 => Value::Int(w(4) as i32),
        6 => (w(4) as u32).into(),
        7 => Value::num(math::from_half(w(2) as u16)),
        8 => Value::num(f32::from_bits(w(4) as u32) as f64),
        9 => Value::num(f64::from_bits(w(8))),
        BIG => Value::Big(Rc::new(Big::from_i64(w(8) as i64))),
        _ => Value::Big(Rc::new(Big::from_u64(w(8)))),
    }
}
/// I byte di un numero già convertito.
fn bytes(ty: u8, v: &Value) -> [u8; 8] {
    let n = match v {
        Value::Big(b) => return b.low64().to_le_bytes(),
        Value::Int(i) if ty < 7 && ty != 2 => return (*i as i64 as u64).to_le_bytes(),
        v => v.as_num().unwrap_or(f64::NAN),
    };
    match ty {
        2 => {
            // mezzo si arrotonda al pari
            let f = math::floor(n.clamp(0.0, 255.0));
            let d = n - f;
            (if n.is_nan() { 0 } else { f as u64 + (n < 255.0 && (d > 0.5 || (d == 0.5 && f as u64 & 1 == 1))) as u64 }).to_le_bytes()
        }
        7 => (math::to_half(n) as u64).to_le_bytes(),
        8 => ((n as f32).to_bits() as u64).to_le_bytes(),
        9 => n.to_bits().to_le_bytes(),
        _ => (to_i32(n) as u32 as u64).to_le_bytes(),
    }
}

impl Interp {
    fn buf(&self, o: O) -> Option<&Vec<u8>> {
        if let Kind::Buf(b) = &self.heap[o].kind { b.as_ref() } else { None }
    }
    /// Lunghezza di una vista; `None` se il buffer è stato ceduto.
    pub fn view_len(&self, w: &View) -> Option<usize> {
        self.buf(w.buf).map(|_| w.len)
    }
    pub fn view_get(&self, w: &View, i: usize) -> Option<Value> {
        if i >= w.len {
            return None;
        }
        let n = TYPES[w.ty as usize].1;
        let at = w.off + i * n;
        Some(read(w.ty, self.buf(w.buf)?.get(at..at + n)?))
    }
    /// Un valore del tipo giusto per gli elementi di `ty`.
    fn elem(&mut self, ty: u8, v: &Value) -> Res {
        if ty >= BIG {
            return Ok(Value::Big(self.to_bigint(v)?));
        }
        if let Value::Int(_) | Value::Num(_) = v { Ok(v.clone()) } else { self.to_num(v).map(Value::num) }
    }
    /// Scrive un elemento; fuori dai limiti non succede niente.
    pub fn view_set(&mut self, o: O, i: usize, v: &Value) -> Result<(), Value> {
        let Kind::View(w) = self.heap[o].kind else { return Ok(()) };
        let v = self.elem(w.ty, v)?;
        self.view_put(&w, i, &v);
        Ok(())
    }
    fn view_put(&mut self, w: &View, i: usize, v: &Value) {
        let n = TYPES[w.ty as usize].1;
        if let (true, Kind::Buf(Some(b))) = (i < w.len, &mut self.heap[w.buf].kind) {
            if let Some(b) = b.get_mut(w.off + i * n..w.off + (i + 1) * n) {
                b.copy_from_slice(&bytes(w.ty, v)[..n]);
            }
        }
    }
    /// `n` byte a zero, se ci stanno.
    fn zeros(&mut self, n: usize) -> Result<Vec<u8>, Value> {
        if self.over(n) { self.fail("RangeError", "Array buffer allocation failed") } else { Ok(alloc::vec![0; n]) }
    }
    pub fn new_buf(&mut self, b: Vec<u8>) -> O {
        self.heap.since += b.len() / 32;
        self.alloc(Obj::new(Some(self.p.buffer), Kind::Buf(Some(b)), 0))
    }
    /// Un array tipizzato nuovo su `b` intero (per chi ospita il motore).
    pub fn new_view(&mut self, ty: u8, b: Vec<u8>) -> Value {
        let len = b.len() / TYPES[ty as usize].1;
        let buf = self.new_buf(b);
        let proto = self.typed_protos[ty as usize];
        self.alloc(Obj::new(Some(proto), Kind::View(View { buf, ty, off: 0, len }), EXOTIC)).into()
    }
    /// I byte di un buffer o di una vista.
    pub fn bytes_of(&self, v: &Value) -> Option<Vec<u8>> {
        let ob = &self.heap[v.obj()?];
        match &ob.kind {
            Kind::Buf(b) => b.clone(),
            Kind::View(w) | Kind::Data(w) => {
                let n = if let Kind::View(_) = ob.kind { TYPES[w.ty as usize].1 } else { 1 };
                self.buf(w.buf)?.get(w.off..w.off + w.len * n).map(|b| b.to_vec())
            }
            _ => None,
        }
    }
}

/// La vista di `this`, anche se il suo buffer non c'è più.
pub(super) fn view(it: &mut Interp, t: &Value) -> Result<View, Value> {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::View(w)) => Ok(*w),
        _ => it.fail("TypeError", "this is not a typed array"),
    }
}
/// La vista di `this`, viva.
pub(super) fn this(it: &mut Interp, t: &Value) -> Result<(O, View), Value> {
    if let Value::Obj(o) = t {
        if let Kind::View(w) = it.heap[*o].kind {
            if it.view_len(&w).is_some() {
                return Ok((*o, w));
            }
            return it.fail("TypeError", "Cannot perform the operation on a detached ArrayBuffer");
        }
    }
    it.fail("TypeError", "this is not a typed array")
}

fn new_buffer(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Constructor ArrayBuffer requires 'new'") };
    let n = index(it, arg(a, 0))?;
    let p = it.proto_from(nt, |p| p.buffer)?;
    if n > MAX {
        return it.fail("RangeError", "Array buffer allocation failed");
    }
    let b = it.zeros(n)?;
    let o = it.new_buf(b);
    it.heap[o].proto = Some(p);
    Ok(o.into())
}
/// `ToIndex`
pub fn index(it: &mut Interp, v: &Value) -> Result<usize, Value> {
    let n = it.to_int(v)?;
    if !(0.0..=9007199254740991.0).contains(&n) {
        return it.fail("RangeError", "Invalid offset or length");
    }
    Ok(n as usize)
}
fn this_buf(it: &mut Interp, t: &Value) -> Result<O, Value> {
    match t {
        Value::Obj(o) if matches!(it.heap[*o].kind, Kind::Buf(_)) => Ok(*o),
        _ => it.fail("TypeError", "this is not an ArrayBuffer"),
    }
}
fn buf_len(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = this_buf(it, t)?;
    Ok(it.buf(o).map_or(0, Vec::len).into())
}
fn buf_detached(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = this_buf(it, t)?;
    Ok(it.buf(o).is_none().into())
}
fn detached(it: &mut Interp) -> Res {
    it.fail("TypeError", "Cannot perform the operation on a detached ArrayBuffer")
}
fn buf_slice(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = this_buf(it, t)?;
    let Some(n) = it.buf(o).map(Vec::len) else { return detached(it) };
    let i = rel(it, arg(a, 0), n, 0)?;
    let j = rel(it, arg(a, 1), n, n)?.max(i);
    let c = it.species(t, |p| p.buffer_ctor)?;
    let r = it.construct(&c, &[(j - i).into()], None)?;
    let ro = this_buf(it, &r)?;
    let Some(m) = it.buf(ro).map(Vec::len) else { return detached(it) };
    if ro == o || m < j - i {
        return it.fail("TypeError", "ArrayBuffer subclass returned an invalid buffer");
    }
    if it.buf(o).is_none() {
        return detached(it);
    }
    let all = |buf| View { buf, ty: 1, off: 0, len: j - i };
    copy(it, &View { off: i, ..all(o) }, &all(ro), 0);
    Ok(r)
}
/// Cede il contenuto a un buffer nuovo: il vecchio resta vuoto.
fn buf_transfer(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = this_buf(it, t)?;
    let n = if arg(a, 0).is_undef() { None } else { Some(index(it, arg(a, 0))?) };
    let Kind::Buf(b) = &mut it.heap[o].kind else { return Ok(Value::Undef) };
    let Some(mut b) = b.take() else { return detached(it) };
    if n.is_some_and(|n| n > MAX || n > b.len() && it.over(n)) {
        it.heap[o].kind = Kind::Buf(Some(b));
        return it.fail("RangeError", "Array buffer allocation failed");
    }
    b.resize(n.unwrap_or(b.len()), 0);
    Ok(it.new_buf(b).into())
}
fn is_view(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(matches!(arg(a, 0), Value::Obj(o) if matches!(it.heap[*o].kind, Kind::View(_) | Kind::Data(_))).into())
}

fn abstract_ctor(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    it.fail("TypeError", "Abstract class TypedArray not directly constructable")
}
fn new_typed<const T: u8>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (name, size) = TYPES[T as usize];
    let Some(nt) = it.nt else { return it.fail("TypeError", &format!("Constructor {name}Array requires 'new'")) };
    let src = arg(a, 0);
    let proto = |it: &mut Interp| it.proto_or(nt, it.typed_protos[T as usize]);
    let make = |it: &mut Interp, p: O, buf: O, off: usize, len: usize| Value::Obj(it.alloc(Obj::new(Some(p), Kind::View(View { buf, ty: T, off, len }), EXOTIC)));
    let fresh = |it: &mut Interp, p: O, n: usize| -> Result<(Value, View), Value> {
        if n > MAX / size {
            return it.fail("RangeError", &format!("Invalid typed array length: {n}"));
        }
        let b = it.zeros(n * size)?;
        let buf = it.new_buf(b);
        Ok((make(it, p, buf, 0, n), View { buf, ty: T, off: 0, len: n }))
    };
    let Value::Obj(o) = src else {
        let n = index(it, src)?;
        let p = proto(it)?;
        return fresh(it, p, n).map(|x| x.0);
    };
    let p = proto(it)?;
    match it.heap[*o].kind {
        Kind::Buf(_) => {
            let off = index(it, arg(a, 1))?;
            if off % size != 0 {
                return it.fail("RangeError", &format!("start offset of {name}Array should be a multiple of {size}"));
            }
            let len = if arg(a, 2).is_undef() { None } else { Some(index(it, arg(a, 2))?) };
            let Some(n) = it.buf(*o).map(Vec::len) else { return detached(it) };
            let len = match len {
                None if n % size != 0 => return it.fail("RangeError", &format!("byte length of {name}Array should be a multiple of {size}")),
                None if off > n => return it.fail("RangeError", &format!("Start offset {off} is outside the bounds of the buffer")),
                None => (n - off) / size,
                Some(l) if l.saturating_mul(size).saturating_add(off) > n => return it.fail("RangeError", &format!("Invalid typed array length: {l}")),
                Some(l) => l,
            };
            Ok(make(it, p, *o, off, len))
        }
        Kind::View(w) => {
            let Some(n) = it.view_len(&w) else { return detached(it) };
            if (w.ty >= BIG) != (T >= BIG) {
                return it.fail("TypeError", "Cannot mix BigInt and other types, use explicit conversions");
            }
            let (v, to) = fresh(it, p, n)?;
            copy(it, &w, &to, 0);
            Ok(v)
        }
        _ => {
            // con un iteratore prima si raccoglie tutto, poi si converte: convertire può cambiare la sorgente
            let list = match it.method(src, "@@iterator")? {
                Some(_) if it.plain_array(*o) && matches!(it.heap[*o].kind, Kind::Array(n) if n as usize == it.heap[*o].elems.len()) && !it.heap[*o].elems.iter().any(|v| matches!(v, Value::Hole)) => it.heap[*o].elems.clone(),
                Some(f) => {
                    let mut s = if it.plain_array(*o) { it.steps(src)? } else { it.steps_from(src, &f)? };
                    it.collect(&mut s)?
                }
                None => {
                    let n = it.length(*o)?;
                    let (v, w) = fresh(it, p, n)?;
                    for i in 0..n {
                        let x = it.get_k(*o, &Key::I(i as u32), src)?;
                        let x = it.elem(T, &x)?;
                        it.view_put(&w, i, &x);
                    }
                    return Ok(v);
                }
            };
            let (v, w) = fresh(it, p, list.len())?;
            for (i, x) in list.iter().enumerate() {
                let x = it.elem(T, x)?;
                it.view_put(&w, i, &x);
            }
            Ok(v)
        }
    }
}
/// Copia tutti gli elementi di `from` in `to` da `at`.
fn copy(it: &mut Interp, from: &View, to: &View, at: usize) {
    let (n, m) = (TYPES[from.ty as usize].1, TYPES[to.ty as usize].1);
    let same = from.ty == to.ty || (n == 1 && to.ty != 2 && m == 1);
    let (z, d) = (from.off..from.off + from.len * n, to.off + at * m..to.off + (at + from.len) * m);
    let Kind::Buf(Some(b)) = &mut it.heap[to.buf].kind else { return };
    if d.end > b.len() {
        return;
    }
    // il buffer d'arrivo esce un momento dal mucchio: così si legge dall'altro senza copie
    let mut b = core::mem::take(b);
    let own = if from.buf == to.buf { b.get(z.clone()).map(|b| b.to_vec()) } else { None };
    if let Some(src) = own.as_deref().or_else(|| it.buf(from.buf)?.get(z)) {
        if same {
            b[d].copy_from_slice(src);
        } else {
            for (x, d) in src.chunks_exact(n).zip(b[d].chunks_exact_mut(m)) {
                d.copy_from_slice(&bytes(to.ty, &read(from.ty, x))[..m]);
            }
        }
    }
    it.heap[to.buf].kind = Kind::Buf(Some(b));
}

fn buffer(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::View(w)) => Ok(w.buf.into()),
        _ => it.fail("TypeError", "this is not a typed array"),
    }
}
fn sizes(it: &mut Interp, t: &Value, f: fn(&View) -> usize) -> Res {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::View(w)) => Ok(it.view_len(w).map_or(0, |_| f(w)).into()),
        _ => it.fail("TypeError", "this is not a typed array"),
    }
}
fn byte_length(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    sizes(it, t, |w| w.len * TYPES[w.ty as usize].1)
}
fn byte_offset(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    sizes(it, t, |w| w.off)
}
fn length(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    sizes(it, t, |w| w.len)
}
fn tag(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    Ok(match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::View(w)) => format!("{}Array", TYPES[w.ty as usize].0).into(),
        _ => Value::Undef,
    })
}
/// Controlla `this` e torna la lunghezza (per il preludio).
pub fn valid(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    this(it, arg(a, 0)).map(|x| x.1.len.into())
}
/// Un array tipizzato nuovo della specie di `a[0]`, con gli argomenti che seguono.
pub fn species_new(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let w = view(it, arg(a, 0))?;
    let def = it.typed_ctors[w.ty as usize].into();
    let c = it.species_or(arg(a, 0), def)?;
    let r = it.construct(&c, &a[1..], None)?;
    let (_, x) = this(it, &r)?;
    if (x.ty >= BIG) != (w.ty >= BIG) {
        return it.fail("TypeError", "Content type mismatch between typed arrays");
    }
    if let (Some(Value::Int(n)), true) = (a.get(1), a.len() == 2) {
        if (x.len as i32) < *n {
            return it.fail("TypeError", "Derived typed array is too small");
        }
    }
    Ok(r)
}

fn at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let i = it.to_int(arg(a, 0))?;
    let i = if i < 0.0 { i + w.len as f64 } else { i };
    Ok(if i < 0.0 { Value::Undef } else { it.view_get(&w, i as usize).unwrap_or_default() })
}
fn copy_within(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let to = rel(it, arg(a, 0), w.len, 0)?;
    let i = rel(it, arg(a, 1), w.len, 0)?;
    let j = rel(it, arg(a, 2), w.len, w.len)?;
    this(it, t)?;
    let n = j.saturating_sub(i).min(w.len - to);
    let z = TYPES[w.ty as usize].1;
    if let (true, Kind::Buf(Some(b))) = (n > 0, &mut it.heap[w.buf].kind) {
        b.copy_within(w.off + i * z..w.off + (i + n) * z, w.off + to * z);
    }
    Ok(t.clone())
}
fn fill(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let v = it.elem(w.ty, arg(a, 0))?;
    let i = rel(it, arg(a, 1), w.len, 0)?;
    let j = rel(it, arg(a, 2), w.len, w.len)?;
    this(it, t)?;
    let z = TYPES[w.ty as usize].1;
    let x = bytes(w.ty, &v);
    if let (true, Kind::Buf(Some(b))) = (i < j, &mut it.heap[w.buf].kind) {
        b[w.off + i * z..w.off + j * z].chunks_exact_mut(z).for_each(|c| c.copy_from_slice(&x[..z]));
    }
    Ok(t.clone())
}
fn reverse(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let z = TYPES[w.ty as usize].1;
    if let Kind::Buf(Some(b)) = &mut it.heap[w.buf].kind {
        let b = &mut b[w.off..w.off + w.len * z];
        b.reverse();
        b.chunks_exact_mut(z).for_each(|c| c.reverse());
    }
    Ok(t.clone())
}
/// `indexOf`, `lastIndexOf`, `includes`
fn seek(it: &mut Interp, t: &Value, a: &[Value], last: bool, zero: bool) -> Result<Option<usize>, Value> {
    let (_, w) = this(it, t)?;
    if w.len == 0 {
        return Ok(None);
    }
    let same = |it: &Interp, i: usize| match it.view_get(&w, i) {
        Some(v) => if zero { same_value(&v, arg(a, 0), true) } else { strict_eq(&v, arg(a, 0)) },
        None => zero && arg(a, 0).is_undef(),
    };
    if last {
        let n = if a.len() > 1 { it.to_int(&a[1])? } else { w.len as f64 - 1.0 };
        let n = if n < 0.0 { n + w.len as f64 } else { n.min(w.len as f64 - 1.0) };
        return Ok(if n < 0.0 { None } else { (0..=n as usize).rev().find(|i| same(it, *i)) });
    }
    let i = rel(it, arg(a, 1), w.len, 0)?;
    Ok((i..w.len).find(|i| same(it, *i)))
}
fn index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    Ok(seek(it, t, a, false, false)?.map_or(Value::Int(-1), Value::from))
}
fn last_index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    Ok(seek(it, t, a, true, false)?.map_or(Value::Int(-1), Value::from))
}
fn includes(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    Ok(seek(it, t, a, false, true)?.is_some().into())
}
fn join(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let sep = if arg(a, 0).is_undef() { ",".into() } else { it.to_str(arg(a, 0))? };
    let mut s = String::new();
    for i in 0..w.len {
        if i > 0 {
            s.push_str(sep.as_str());
        }
        if let Some(v) = it.view_get(&w, i) {
            s.push_str(it.to_str(&v)?.as_str());
        }
    }
    Ok(s.into())
}
fn to_locale_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let mut s = String::new();
    for i in 0..w.len {
        if i > 0 {
            s.push(',');
        }
        if let Some(v) = it.view_get(&w, i) {
            let v = it.invoke(&v, "toLocaleString", &[])?;
            s.push_str(it.to_str(&v)?.as_str());
        }
    }
    Ok(s.into())
}
fn set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let to = view(it, t)?;
    let at = it.to_int(arg(a, 1))?;
    if at < 0.0 {
        return it.fail("RangeError", "offset is out of bounds");
    }
    if it.view_len(&to).is_none() {
        return detached(it);
    }
    let src = arg(a, 0);
    if let Some(Kind::View(w)) = src.obj().map(|o| &it.heap[o].kind) {
        let w = *w;
        let Some(n) = it.view_len(&w) else { return detached(it) };
        if (w.ty >= BIG) != (to.ty >= BIG) {
            return it.fail("TypeError", "Cannot mix BigInt and other types, use explicit conversions");
        }
        if at + n as f64 > to.len as f64 {
            return it.fail("RangeError", "offset is out of bounds");
        }
        copy(it, &w, &to, at as usize);
        return Ok(Value::Undef);
    }
    let o = it.to_object(src)?;
    let n = it.length(o)?;
    if at + n as f64 > to.len as f64 {
        return it.fail("RangeError", "offset is out of bounds");
    }
    for i in 0..n {
        let v = it.get_k(o, &Key::I(i as u32), &o.into())?;
        let v = it.elem(to.ty, &v)?;
        it.view_put(&to, at as usize + i, &v);
    }
    Ok(Value::Undef)
}
fn slice(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let i = rel(it, arg(a, 0), w.len, 0)?;
    let j = rel(it, arg(a, 1), w.len, w.len)?.max(i);
    let r = species_new(it, &Value::Undef, &[t.clone(), (j - i).into()])?;
    if j > i {
        this(it, t)?;
        let (_, x) = this(it, &r)?;
        let z = TYPES[w.ty as usize].1;
        let from = w.off + i * z;
        match &mut it.heap[w.buf].kind {
            // sullo stesso buffer si copia un byte alla volta, in avanti
            Kind::Buf(Some(b)) if x.buf == w.buf && x.ty == w.ty => (0..(j - i) * z).for_each(|k| b[x.off + k] = b[from + k]),
            _ => copy(it, &View { off: from, len: j - i, ..w }, &x, 0),
        }
    }
    Ok(r)
}
fn subarray(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let w = view(it, t)?;
    let n = it.view_len(&w).unwrap_or(0);
    let i = rel(it, arg(a, 0), n, 0)?;
    let j = rel(it, arg(a, 1), n, n)?.max(i);
    let c = it.species_or(t, it.typed_ctors[w.ty as usize].into())?;
    let r = it.construct(&c, &[w.buf.into(), (w.off + i * TYPES[w.ty as usize].1).into(), (j - i).into()], None)?;
    let (_, x) = this(it, &r)?;
    if (x.ty >= BIG) != (w.ty >= BIG) {
        return it.fail("TypeError", "Content type mismatch between typed arrays");
    }
    Ok(r)
}
/// `new C(n)` controllato, per `from` e `of`.
pub fn create(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let r = it.construct(arg(a, 0), &a[1..], None)?;
    let (_, w) = this(it, &r)?;
    if a[1].as_num().is_some_and(|n| (w.len as f64) < n) {
        return it.fail("TypeError", "Derived typed array is too small");
    }
    Ok(r)
}
/// Ordine numerico, senza funzione di confronto: si ordinano interi a 64 bit fatti per stare nello stesso ordine.
pub fn sort_num(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, arg(a, 0))?;
    it.room(w.len * 8, "memoria esaurita")?;
    let n = TYPES[w.ty as usize].1;
    let turn = |x: i64| x ^ ((x >> 63) as u64 >> 1) as i64;
    let Kind::Buf(Some(b)) = &mut it.heap[w.buf].kind else { return detached(it) };
    let b = &mut b[w.off..w.off + w.len * n];
    let key = |c: &[u8]| match read(w.ty, c) {
        Value::Big(x) if w.ty == BIG => x.low64() as i64,
        Value::Big(x) => x.low64() as i64 ^ i64::MIN,
        // NaN in fondo, -0 prima di 0
        x if w.ty > 6 => turn(x.as_num().filter(|x| !x.is_nan()).unwrap_or(f64::NAN.abs()).to_bits() as i64),
        x => x.as_num().unwrap_or(0.0) as i64,
    };
    let mut v: Vec<i64> = b.chunks_exact(n).map(key).collect();
    v.sort_unstable();
    for (x, d) in v.into_iter().zip(b.chunks_exact_mut(n)) {
        d.copy_from_slice(&match w.ty {
            7..BIG => bytes(w.ty, &Value::Num(f64::from_bits(turn(x) as u64))),
            0..=BIG => x.to_le_bytes(),
            _ => (x ^ i64::MIN).to_le_bytes(),
        }[..n]);
    }
    Ok(a[0].clone())
}
fn with(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, t)?;
    let i = it.to_int(arg(a, 0))?;
    let i = if i < 0.0 { i + w.len as f64 } else { i };
    let v = it.elem(w.ty, arg(a, 1))?;
    if i < 0.0 || i >= w.len as f64 || it.view_len(&w).is_none() {
        return it.fail("RangeError", "Invalid typed array index");
    }
    let b = it.zeros(w.len * TYPES[w.ty as usize].1)?;
    let r = it.new_view(w.ty, b);
    let (_, x) = this(it, &r)?;
    copy(it, &w, &x, 0);
    it.view_put(&x, i as usize, &v);
    Ok(r)
}
/// Una copia dello stesso tipo, senza specie (`toSorted`, `toReversed`).
pub fn clone(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, arg(a, 0))?;
    let b = it.zeros(w.len * TYPES[w.ty as usize].1)?;
    let r = it.new_view(w.ty, b);
    let (_, x) = this(it, &r)?;
    copy(it, &w, &x, 0);
    Ok(r)
}
fn iter<const K: u8>(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (o, _) = this(it, t)?;
    Ok(it.new_iter(it.p.array_iterator, coll::Iter::Array(Some(o), 0, K)))
}

fn new_data(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Constructor DataView requires 'new'") };
    let Some(buf) = arg(a, 0).obj().filter(|o| matches!(it.heap[*o].kind, Kind::Buf(_))) else { return it.fail("TypeError", "First argument to DataView constructor must be an ArrayBuffer") };
    let off = index(it, arg(a, 1))?;
    let Some(n) = it.buf(buf).map(Vec::len) else { return detached(it) };
    if off > n {
        return it.fail("RangeError", &format!("Start offset {off} is outside the bounds of the buffer"));
    }
    let len = if arg(a, 2).is_undef() { n - off } else { index(it, arg(a, 2))? };
    if off.saturating_add(len) > n {
        return it.fail("RangeError", &format!("Invalid DataView length {len}"));
    }
    let p = it.proto_from(nt, |p| p.dataview)?;
    if it.buf(buf).is_none() {
        return detached(it);
    }
    Ok(it.alloc(Obj::new(Some(p), Kind::Data(View { buf, ty: 1, off, len }), 0)).into())
}
fn data(it: &mut Interp, t: &Value) -> Result<View, Value> {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Data(w)) => Ok(*w),
        _ => it.fail("TypeError", "this is not a DataView"),
    }
}
fn dv_buffer(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    data(it, t).map(|w| w.buf.into())
}
fn dv_len(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let w = data(it, t)?;
    Ok(it.view_len(&w).unwrap_or(0).into())
}
fn dv_off(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let w = data(it, t)?;
    Ok(it.view_len(&w).map_or(0, |_| w.off).into())
}
/// Dove cade una lettura o una scrittura di `n` byte.
fn place(it: &mut Interp, w: &View, i: usize, n: usize) -> Result<usize, Value> {
    if it.view_len(w).is_none() {
        return detached(it).map(|_| 0);
    }
    if i.saturating_add(n) > w.len {
        return it.fail("RangeError", "Offset is outside the bounds of the DataView");
    }
    Ok(w.off + i)
}
fn dv_get<const T: u8>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let w = data(it, t)?;
    let i = index(it, arg(a, 0))?;
    let n = TYPES[T as usize].1;
    let at = place(it, &w, i, n)?;
    let mut b = [0; 8];
    if let Some(x) = it.buf(w.buf) {
        b[..n].copy_from_slice(&x[at..at + n]);
    }
    if !truthy(arg(a, 1)) {
        b[..n].reverse();
    }
    Ok(read(T, &b))
}
fn dv_set<const T: u8>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let w = data(it, t)?;
    let i = index(it, arg(a, 0))?;
    let v = it.elem(T, arg(a, 1))?;
    let n = TYPES[T as usize].1;
    let at = place(it, &w, i, n)?;
    let mut b = bytes(T, &v);
    if !truthy(arg(a, 2)) {
        b[..n].reverse();
    }
    if let Kind::Buf(Some(x)) = &mut it.heap[w.buf].kind {
        x[at..at + n].copy_from_slice(&b[..n]);
    }
    Ok(Value::Undef)
}

/// `Atomics`: qui c'è un filo solo, ogni operazione è già indivisibile.
fn atomic<const OP: u8>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, arg(a, 0))?;
    if matches!(w.ty, 2 | 7 | 8 | 9) {
        return it.fail("TypeError", "Atomics: this typed array type is not allowed");
    }
    let i = index(it, arg(a, 1))?;
    if i >= w.len {
        return it.fail("RangeError", "Invalid atomic access index");
    }
    let num = |it: &mut Interp, v: &Value| if w.ty >= BIG { it.elem(w.ty, v) } else { it.to_int(v).map(|n| Value::num(n + 0.0)) };
    let x = if OP == LOAD { Value::Undef } else { num(it, arg(a, 2))? };
    let y = if OP == CAS { num(it, arg(a, 3))? } else { Value::Undef };
    this(it, arg(a, 0))?;
    let old = it.view_get(&w, i).unwrap_or_default();
    let n = TYPES[w.ty as usize].1;
    let raw = |v: &Value| u64::from_le_bytes(bytes(w.ty, v));
    let (o, v) = (raw(&old), raw(&x));
    let new = match OP {
        ADD => o.wrapping_add(v),
        AND => o & v,
        CAS => if (o ^ v) << (64 - n * 8) == 0 { raw(&y) } else { o },
        LOAD => return Ok(old),
        OR => o | v,
        SUB => o.wrapping_sub(v),
        XOR => o ^ v,
        _ => v,
    };
    let at = w.off + i * n;
    if let Kind::Buf(Some(b)) = &mut it.heap[w.buf].kind {
        b[at..at + n].copy_from_slice(&new.to_le_bytes()[..n]);
    }
    Ok(if OP == STORE { x } else { old })
}
const ADD: u8 = 0;
const AND: u8 = 1;
const CAS: u8 = 2;
const LOAD: u8 = 3;
const OR: u8 = 4;
const SUB: u8 = 5;
const XOR: u8 = 6;
const STORE: u8 = 7;
fn lock_free(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(matches!(it.to_int(arg(a, 0))? as i64, 1 | 2 | 4 | 8).into())
}
/// Nessuno aspetta mai: svegliare non trova nessuno, aspettare non si può.
fn notify(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (_, w) = this(it, arg(a, 0))?;
    if !matches!(w.ty, 5 | BIG) {
        return it.fail("TypeError", "Atomics.notify: this typed array type is not allowed");
    }
    if index(it, arg(a, 1))? >= w.len {
        return it.fail("RangeError", "Invalid atomic access index");
    }
    if !arg(a, 2).is_undef() {
        it.to_int(arg(a, 2))?;
    }
    Ok(Value::Int(0))
}
fn wait(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    it.fail("TypeError", "Atomics.wait cannot be called in this context")
}
fn pause(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if !arg(a, 0).is_undef() && arg(a, 0).as_num().is_none_or(|n| math::trunc(n) != n || n.is_infinite()) {
        return it.fail("TypeError", "Atomics.pause: argument must be an integral Number");
    }
    Ok(Value::Undef)
}
pub static ATOMICS: &[Def] = &[
    Def("add", 3, atomic::<ADD>), Def("and", 3, atomic::<AND>), Def("compareExchange", 4, atomic::<CAS>), Def("exchange", 3, atomic::<8>), Def("isLockFree", 1, lock_free), Def("load", 2, atomic::<LOAD>),
    Def("notify", 3, notify), Def("or", 3, atomic::<OR>), Def("pause", 0, pause), Def("store", 3, atomic::<STORE>), Def("sub", 3, atomic::<SUB>), Def("wait", 4, wait), Def("waitAsync", 4, wait), Def("xor", 3, atomic::<XOR>),
];

pub static BUFFER_CTOR: Def = Def("ArrayBuffer", 1, new_buffer);
pub static DATA_CTOR: Def = Def("DataView", 1, new_data);
pub static ABSTRACT: Def = Def("TypedArray", 0, abstract_ctor);
pub static CTORS: [Def; 12] = [
    Def("Int8Array", 3, new_typed::<0>), Def("Uint8Array", 3, new_typed::<1>), Def("Uint8ClampedArray", 3, new_typed::<2>), Def("Int16Array", 3, new_typed::<3>), Def("Uint16Array", 3, new_typed::<4>),
    Def("Int32Array", 3, new_typed::<5>), Def("Uint32Array", 3, new_typed::<6>), Def("Float16Array", 3, new_typed::<7>), Def("Float32Array", 3, new_typed::<8>), Def("Float64Array", 3, new_typed::<9>),
    Def("BigInt64Array", 3, new_typed::<10>), Def("BigUint64Array", 3, new_typed::<11>),
];
pub static BUFFER: &[Def] = &[
    Def("get byteLength", 0, buf_len), Def("slice", 2, buf_slice), Def("get detached", 0, buf_detached), Def("transfer", 0, buf_transfer), Def("transferToFixedLength", 0, buf_transfer),
];
pub static BUFFER_STATIC: &[Def] = &[Def("isView", 1, is_view)];
pub static TYPED: &[Def] = &[
    Def("get buffer", 0, buffer), Def("get byteLength", 0, byte_length), Def("get byteOffset", 0, byte_offset), Def("get length", 0, length), Def("entries", 0, iter::<2>), Def("keys", 0, iter::<0>),
    Def("values", 0, iter::<1>), Def("at", 1, at), Def("copyWithin", 2, copy_within), Def("fill", 1, fill), Def("includes", 1, includes), Def("indexOf", 1, index_of), Def("join", 1, join),
    Def("lastIndexOf", 1, last_index_of), Def("reverse", 0, reverse), Def("set", 1, set), Def("slice", 2, slice), Def("subarray", 2, subarray), Def("toLocaleString", 0, to_locale_string), Def("with", 2, with), Def("get @@toStringTag", 0, tag),
];
pub static DATA: &[Def] = &[
    Def("get buffer", 0, dv_buffer), Def("get byteLength", 0, dv_len), Def("get byteOffset", 0, dv_off), Def("getInt8", 1, dv_get::<0>), Def("setInt8", 2, dv_set::<0>), Def("getUint8", 1, dv_get::<1>),
    Def("setUint8", 2, dv_set::<1>), Def("getInt16", 1, dv_get::<3>), Def("setInt16", 2, dv_set::<3>), Def("getUint16", 1, dv_get::<4>), Def("setUint16", 2, dv_set::<4>), Def("getInt32", 1, dv_get::<5>),
    Def("setInt32", 2, dv_set::<5>), Def("getUint32", 1, dv_get::<6>), Def("setUint32", 2, dv_set::<6>), Def("getFloat16", 1, dv_get::<7>), Def("setFloat16", 2, dv_set::<7>),
    Def("getFloat32", 1, dv_get::<8>), Def("setFloat32", 2, dv_set::<8>), Def("getFloat64", 1, dv_get::<9>), Def("setFloat64", 2, dv_set::<9>), Def("getBigInt64", 1, dv_get::<10>),
    Def("setBigInt64", 2, dv_set::<10>), Def("getBigUint64", 1, dv_get::<11>), Def("setBigUint64", 2, dv_set::<11>),
];
