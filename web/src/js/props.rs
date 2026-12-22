//! Attributi delle proprietà (`defineProperty`, descrittori, `freeze`/`seal`) e i metodi di `Object` che li usano.
use super::*;

pub const NW: u8 = 1;
pub const NE: u8 = 2;
pub const NC: u8 = 4;
/// `name`/`length` virtuali cancellati con `delete`.
const GONE: u8 = 8;
const NOEXT: &str = "%ne";

impl Obj {
    pub fn attr(&self, k: &str) -> u8 {
        self.attrs.iter().find(|a| &*a.0 == k).map_or(0, |a| a.1)
    }
    pub fn set_attr(&mut self, k: &str, v: u8) {
        match self.attrs.iter().position(|a| &*a.0 == k) {
            Some(i) if v == 0 => {
                self.attrs.remove(i);
            }
            Some(i) => self.attrs[i].1 = v,
            None if v != 0 => self.attrs.push((k.into(), v)),
            None => {}
        }
    }
    pub fn noext(&self) -> bool {
        self.attr(NOEXT) != 0
    }
    fn has_own(&self, k: &str) -> bool {
        match &self.kind {
            Kind::Array(a) if k == "length" || k.parse::<usize>().is_ok_and(|i| i < a.len()) => true,
            _ => self.props.iter().any(|p| &*p.0 == k),
        }
    }
    /// Una scrittura semplice è permessa (non sola lettura, non su oggetto non estensibile)?
    pub fn can_put(&self, k: &str) -> bool {
        self.attr(k) & NW == 0 && (!self.noext() || self.has_own(k))
    }
}

/// `name`/`length` delle funzioni, finché non vengono ridefiniti.
pub fn virt(b: &Obj, key: &str) -> Option<Value> {
    if b.attr(key) & GONE != 0 {
        return None;
    }
    match (&b.kind, key) {
        (Kind::Func(f, _), "name") => Some(Value::Str(f.name.as_str().into())),
        (Kind::Func(f, _), "length") => Some(Value::Num(f.params.iter().take_while(|p| p.1.is_none()).count() as f64)),
        (Kind::Plain, "length") => match b.props.iter().find(|p| &*p.0 == "__prim") {
            Some((_, Value::Str(s))) => Some(Value::Num(s.chars().count() as f64)),
            _ => None,
        },
        (Kind::Native(_), "name") => Some(Value::Str("".into())),
        (Kind::Native(_), "length") => Some(Value::Num(0.0)),
        (Kind::Bound(..), "length") => Some(Value::Num(0.0)),
        (Kind::Bound(..), "name") => Some(Value::Str("bound ".into())),
        _ => None,
    }
}

/// Chiavi in ordine ES: prima gli indici interi crescenti, poi le stringhe come inserite.
pub fn order_keys(v: Vec<Rc<str>>) -> Vec<Rc<str>> {
    let isidx = |k: &Rc<str>| k.len() < 10 && !k.is_empty() && k.bytes().all(|c| c.is_ascii_digit()) && (k.len() == 1 || !k.starts_with('0'));
    if !v.iter().any(isidx) {
        return v;
    }
    let (mut n, s): (Vec<_>, Vec<_>) = v.into_iter().partition(isidx);
    n.sort_by_key(|k| k.parse::<u64>().unwrap_or(0));
    n.extend(s);
    n
}

/// `delete o[k]`: false se la proprietà non è configurabile.
pub fn delete(o: &ObjRef, key: &str) -> bool {
    let mut b = o.borrow_mut();
    if b.attr(key) & NC != 0 || (matches!(&b.kind, Kind::Array(_)) && key == "length") {
        return false;
    }
    b.props.retain(|(n, _)| &**n != key);
    let gone = if matches!(b.kind, Kind::Func(..) | Kind::Native(_) | Kind::Bound(..)) && matches!(key, "name" | "length") { GONE } else { 0 };
    b.set_attr(key, gone);
    true
}

enum Slot {
    Data(Value),
    Acc(Option<Value>, Option<Value>),
}

fn own_slot(o: &ObjRef, key: &str) -> Option<(Slot, u8)> {
    let b = o.borrow();
    // Proxy: le proprietà proprie sono del bersaglio (trappole getOwnPropertyDescriptor non supportate)
    if let Kind::Proxy(Value::Obj(t), _) = &b.kind {
        return own_slot(t, key);
    }
    let at = b.attr(key);
    if let Kind::Array(a) = &b.kind {
        if key == "length" {
            return Some((Slot::Data(Value::Num(a.len() as f64)), at | NE | NC));
        }
        if let Ok(i) = key.parse::<usize>() {
            return a.get(i).map(|v| (as_slot(v.clone()), at));
        }
    }
    if let Some((_, v)) = b.props.iter().find(|p| &*p.0 == key) {
        return Some((as_slot(v.clone()), at));
    }
    if let Kind::Func(..) | Kind::Native(_) | Kind::Bound(..) = &b.kind {
        if let Some(v) = virt(&b, key) {
            return Some((Slot::Data(v), at | NW | NE));
        }
    }
    None
}

fn as_slot(v: Value) -> Slot {
    if let Value::Obj(ao) = &v {
        if let Kind::Accessor(g, s) = &ao.borrow().kind {
            return Slot::Acc(g.clone(), s.clone());
        }
    }
    Slot::Data(v)
}

pub fn has_own_prop(o: &ObjRef, k: &str) -> bool {
    own_slot(o, k).is_some()
}

pub(crate) fn has_prop(o: &Value, k: &str) -> bool {
    let Value::Obj(o) = o else { return false };
    let mut cur = o.clone();
    loop {
        if own_slot(&cur, k).is_some() {
            return true;
        }
        let n = cur.borrow().proto.clone();
        match n {
            Some(n) => cur = n,
            None => return false,
        }
    }
}

pub fn desc_obj(it: &mut Interp, o: &ObjRef, key: &str) -> Value {
    let Some((slot, at)) = own_slot(o, key) else { return Value::Undef };
    let d = it.new_obj();
    let b = |x: bool| Value::Bool(x);
    match slot {
        Slot::Data(v) => {
            let _ = it.put(&d, "value", v);
            let _ = it.put(&d, "writable", b(at & NW == 0));
        }
        Slot::Acc(g, s) => {
            let _ = it.put(&d, "get", g.unwrap_or(Value::Undef));
            let _ = it.put(&d, "set", s.unwrap_or(Value::Undef));
        }
    }
    let _ = it.put(&d, "enumerable", b(at & NE == 0));
    let _ = it.put(&d, "configurable", b(at & NC == 0));
    d
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => (x.is_nan() && y.is_nan()) || (x == y && (*x != 0.0 || x.is_sign_negative() == y.is_sign_negative())),
        _ => Interp::strict_eq(a, b),
    }
}

/// `Object.defineProperty` senza lanciare: Ok(false) se rifiutata.
pub fn define_own(it: &mut Interp, o: &ObjRef, key: &str, d: &Value) -> Result<bool, Value> {
    if !matches!(d, Value::Obj(_)) {
        return Err(it.err("TypeError", "Property description must be an object"));
    }
    let tb = |it: &mut Interp, k: &str| -> Result<Option<bool>, Value> { if has_prop(d, k) { let v = it.get(d, k)?; Ok(Some(Interp::truthy(&v))) } else { Ok(None) } };
    let en = tb(it, "enumerable")?;
    let cf = tb(it, "configurable")?;
    let val = if has_prop(d, "value") { Some(it.get(d, "value")?) } else { None };
    let wr = tb(it, "writable")?;
    let fnarg = |it: &mut Interp, k: &str| -> Result<Option<Option<Value>>, Value> {
        if !has_prop(d, k) {
            return Ok(None);
        }
        let v = it.get(d, k)?;
        match v {
            Value::Undef => Ok(Some(None)),
            v if Interp::is_callable(&v) => Ok(Some(Some(v))),
            _ => Err(it.err("TypeError", &format!("{k} deve essere una funzione"))),
        }
    };
    let g = fnarg(it, "get")?;
    let s = fnarg(it, "set")?;
    let is_acc = g.is_some() || s.is_some();
    if is_acc && (val.is_some() || wr.is_some()) {
        return Err(it.err("TypeError", "descrittore misto"));
    }
    let cur = own_slot(o, key);
    let is_arr_len = matches!(&o.borrow().kind, Kind::Array(_)) && key == "length";
    let Some((slot, at)) = cur else {
        if o.borrow().noext() {
            return Ok(false);
        }
        let at = (if en == Some(true) { 0 } else { NE }) | (if cf == Some(true) { 0 } else { NC }) | (if !is_acc && wr != Some(true) { NW } else { 0 });
        let v = if is_acc { acc_val(g.flatten(), s.flatten()) } else { val.unwrap_or(Value::Undef) };
        let mut b = o.borrow_mut();
        if let Kind::Array(a) = &mut b.kind {
            if let Ok(i) = key.parse::<usize>() {
                if i > a.len() + 10_000_000 {
                    return Ok(false);
                }
                if i >= a.len() {
                    a.resize(i + 1, Value::Undef);
                }
                a[i] = v;
                b.set_attr(key, at);
                return Ok(true);
            }
        }
        b.props.push((key.into(), v));
        b.set_attr(key, at);
        return Ok(true);
    };
    if at & NC != 0 {
        let cur_en = at & NE == 0;
        let bad = cf == Some(true) || en.is_some_and(|e| e != cur_en);
        let kind_chg = match &slot {
            Slot::Data(_) => is_acc,
            Slot::Acc(..) => val.is_some() || wr.is_some(),
        };
        if bad || kind_chg {
            return Ok(false);
        }
        match &slot {
            Slot::Data(v) => {
                if at & NW != 0 && (wr == Some(true) || val.as_ref().is_some_and(|n| !same(n, v))) {
                    return Ok(false);
                }
            }
            Slot::Acc(cg, cs) => {
                let diff = |n: &Option<Option<Value>>, c: &Option<Value>| n.as_ref().is_some_and(|n| match (n, c) {
                    (Some(a), Some(b)) => !same(a, b),
                    (None, None) => false,
                    _ => true,
                });
                if diff(&g, cg) || diff(&s, cs) {
                    return Ok(false);
                }
            }
        }
    }
    // applica
    let mut nat = at;
    let setb = |f: u8, v: Option<bool>, at: &mut u8| {
        if let Some(v) = v {
            if v { *at &= !f } else { *at |= f }
        }
    };
    setb(NE, en, &mut nat);
    setb(NC, cf, &mut nat);
    let newv = match slot {
        Slot::Data(old) => {
            if is_acc {
                nat &= !NW;
                Some(acc_val(g.flatten(), s.flatten()))
            } else {
                setb(NW, wr, &mut nat);
                val
            }
            .or(if false { Some(old) } else { None })
        }
        Slot::Acc(cg, cs) => {
            if val.is_some() || wr.is_some() {
                nat |= NW;
                setb(NW, wr, &mut nat);
                Some(val.unwrap_or(Value::Undef))
            } else {
                Some(acc_val(g.unwrap_or(cg), s.unwrap_or(cs)))
            }
        }
    };
    if is_arr_len {
        if let Some(v) = &newv {
            let n = it.to_num(v);
            if n < 0.0 || n != (n as u64) as f64 || n > 4294967295.0 {
                return Err(it.err("RangeError", "Invalid array length"));
            }
            if n < 1e7 {
                if let Kind::Array(a) = &mut o.borrow_mut().kind {
                    a.resize(n as usize, Value::Undef);
                }
            }
        }
        o.borrow_mut().set_attr(key, nat & NW);
        return Ok(true);
    }
    let mut b = o.borrow_mut();
    if let Some(v) = newv {
        match &mut b.kind {
            Kind::Array(a) if key.parse::<usize>().is_ok() => a[key.parse::<usize>().unwrap_or(0)] = v,
            _ => match b.props.iter_mut().find(|p| &*p.0 == key) {
                Some(p) => p.1 = v,
                None => b.props.push((key.into(), v)),
            },
        }
    } else if !b.props.iter().any(|p| &*p.0 == key) && !matches!(&b.kind, Kind::Array(_)) {
        // name/length virtuali: materializza il valore corrente
        if let Some(v) = virt(&b, key) {
            b.props.push((key.into(), v));
        }
    }
    b.set_attr(key, nat);
    Ok(true)
}

fn acc_val(g: Option<Value>, s: Option<Value>) -> Value {
    Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: None, kind: Kind::Accessor(g, s) })))
}

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Undef)
}

fn need_obj(it: &mut Interp, v: &Value) -> Result<ObjRef, Value> {
    match v {
        Value::Obj(o) => Ok(o.clone()),
        _ => Err(it.err("TypeError", "Object.defineProperty called on non-object")),
    }
}

/// Tutte le chiavi proprie (anche non enumerabili), nell'ordine ES.
pub fn all_keys(o: &ObjRef) -> Vec<Rc<str>> {
    let b = o.borrow();
    let mut v: Vec<Rc<str>> = Vec::new();
    if let Kind::Array(a) = &b.kind {
        v.extend((0..a.len()).map(|i| Rc::from(i.to_string().as_str())));
    }
    let hidden = |k: &str| k.starts_with("__") || k.starts_with('%') || k.starts_with('#') || k.starts_with("@@");
    v.extend(b.props.iter().filter(|(k, _)| !hidden(k)).map(|(k, _)| k.clone()));
    let mut v = order_keys(v);
    for extra in ["length", "name"] {
        if virt(&b, extra).is_some() && !v.iter().any(|k| &**k == extra) {
            v.push(extra.into());
        }
    }
    if matches!(&b.kind, Kind::Array(_)) {
        v.push("length".into());
    }
    v
}

fn define_property(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = need_obj(it, &arg(a, 0))?;
    let k = it.key_of(&arg(a, 1))?;
    if !define_own(it, &o, &k, &arg(a, 2))? {
        return Err(it.err("TypeError", &format!("Cannot redefine property: {k}")));
    }
    Ok(arg(a, 0))
}

fn define_props_on(it: &mut Interp, o: &ObjRef, props: &Value) -> Result<(), Value> {
    let Value::Obj(p) = props else {
        return Err(it.err("TypeError", "Cannot convert undefined or null to object"));
    };
    let mut ds = Vec::new();
    for k in it.own_keys(p) {
        let d = it.get(props, &k)?;
        ds.push((k, d));
    }
    for (k, d) in ds {
        if !define_own(it, o, &k, &d)? {
            return Err(it.err("TypeError", &format!("Cannot redefine property: {k}")));
        }
    }
    Ok(())
}

fn define_properties(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = need_obj(it, &arg(a, 0))?;
    define_props_on(it, &o, &arg(a, 1))?;
    Ok(arg(a, 0))
}

pub fn create(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.new_obj();
    match arg(a, 0) {
        Value::Obj(p) => {
            if let Value::Obj(ob) = &o {
                ob.borrow_mut().proto = Some(p);
            }
        }
        Value::Null => {
            if let Value::Obj(ob) = &o {
                ob.borrow_mut().proto = None;
            }
        }
        _ => return Err(it.err("TypeError", "Object prototype may only be an Object or null")),
    }
    if let (Value::Obj(ob), p) = (&o, arg(a, 1)) {
        if !matches!(p, Value::Undef) {
            define_props_on(it, ob, &p)?;
        }
    }
    Ok(o)
}

fn gopd(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let k = it.key_of(&arg(a, 1))?;
    match arg(a, 0) {
        Value::Obj(o) => Ok(desc_obj(it, &o, &k)),
        Value::Str(s) => {
            let i = k.parse::<usize>().ok().filter(|i| *i < s.chars().count());
            let d = it.new_obj();
            if let Some(i) = i {
                let _ = it.put(&d, "value", Value::Str(s.chars().nth(i).map(|c| c.to_string()).unwrap_or_default().into()));
                let _ = it.put(&d, "writable", Value::Bool(false));
                let _ = it.put(&d, "enumerable", Value::Bool(true));
                let _ = it.put(&d, "configurable", Value::Bool(false));
                Ok(d)
            } else {
                Ok(Value::Undef)
            }
        }
        Value::Undef | Value::Null => Err(it.err("TypeError", "Cannot convert undefined or null to object")),
        _ => Ok(Value::Undef),
    }
}

fn gopds(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let r = it.new_obj();
    if let Value::Obj(o) = arg(a, 0) {
        for k in all_keys(&o) {
            let d = desc_obj(it, &o, &k);
            let _ = it.put(&r, &k, d);
        }
    }
    Ok(r)
}

fn gopn(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let ks = match arg(a, 0) {
        Value::Obj(o) => all_keys(&o).into_iter().map(Value::Str).collect(),
        Value::Str(s) => (0..s.chars().count()).map(|i| Value::Str(i.to_string().into())).chain([Value::Str("length".into())]).collect(),
        Value::Undef | Value::Null => return Err(it.err("TypeError", "Cannot convert undefined or null to object")),
        _ => Vec::new(),
    };
    Ok(it.new_array(ks))
}

fn gops(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let ks = match arg(a, 0) {
        Value::Obj(o) => o.borrow().props.iter().filter(|p| p.0.starts_with("@@")).map(|p| Value::Str(p.0.clone())).collect(),
        _ => Vec::new(),
    };
    Ok(it.new_array(ks))
}

/// Imposta `bits` su tutte le proprietà proprie e chiude l'estensibilità.
fn lock(o: &ObjRef, bits: u8, data_only_w: bool) {
    let mut b = o.borrow_mut();
    for k in all_keys_b(&b) {
        // `try_borrow`: il valore può essere l'oggetto stesso (`o.self = o`), già preso in scrittura.
        let acc = matches!(b.props.iter().find(|p| p.0 == k), Some((_, Value::Obj(x))) if x.try_borrow().is_ok_and(|x| matches!(x.kind, Kind::Accessor(..))));
        let at = b.attr(&k) | NC | if data_only_w && !acc { bits } else { 0 };
        b.set_attr(&k, at);
    }
    b.set_attr(NOEXT, 1);
}

fn all_keys_b(b: &Obj) -> Vec<Rc<str>> {
    let mut v: Vec<Rc<str>> = Vec::new();
    if let Kind::Array(a) = &b.kind {
        v.extend((0..a.len()).map(|i| Rc::from(i.to_string().as_str())));
        v.push("length".into());
    }
    v.extend(b.props.iter().filter(|(k, _)| !k.starts_with('%')).map(|(k, _)| k.clone()));
    v
}

fn freeze(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = arg(a, 0) {
        lock(&o, NW, true);
    }
    Ok(arg(a, 0))
}
fn seal(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = arg(a, 0) {
        lock(&o, 0, false);
    }
    Ok(arg(a, 0))
}
fn prevent_ext(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = arg(a, 0) {
        o.borrow_mut().set_attr(NOEXT, 1);
    }
    Ok(arg(a, 0))
}
fn is_ext(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(Value::Bool(matches!(arg(a, 0), Value::Obj(o) if !o.borrow().noext())))
}
fn is_locked(a: &[Value], writable_too: bool) -> bool {
    match arg(a, 0) {
        Value::Obj(o) => {
            let b = o.borrow();
            b.noext()
                && all_keys_b(&b).iter().all(|k| {
                    let at = own_slot_attr(&o, &b, k);
                    at & NC != 0 && (!writable_too || at & NW != 0 || matches!(b.props.iter().find(|p| &*p.0 == &**k), Some((_, Value::Obj(x))) if matches!(x.borrow().kind, Kind::Accessor(..))))
                })
        }
        _ => true,
    }
}
fn own_slot_attr(_o: &ObjRef, b: &Obj, k: &str) -> u8 {
    let at = b.attr(k);
    if matches!(&b.kind, Kind::Array(_)) && k == "length" { at | NC } else { at }
}
fn is_frozen(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(Value::Bool(is_locked(a, true)))
}
fn is_sealed(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(Value::Bool(is_locked(a, false)))
}

fn set_proto(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let p = match arg(a, 1) {
        Value::Obj(p) => Some(p),
        Value::Null => None,
        _ => return Err(it.err("TypeError", "Object prototype may only be an Object or null")),
    };
    if let Value::Obj(o) = arg(a, 0) {
        // niente cicli
        let mut c = p.clone();
        while let Some(x) = c {
            if Rc::ptr_eq(&x, &o) {
                return Err(it.err("TypeError", "Cyclic __proto__ value"));
            }
            c = x.borrow().proto.clone();
        }
        if o.borrow().noext() && !match (&o.borrow().proto, &p) { (Some(a), Some(b)) => Rc::ptr_eq(a, b), (None, None) => true, _ => false } {
            return Err(it.err("TypeError", "#<Object> is not extensible"));
        }
        o.borrow_mut().proto = p;
    } else if matches!(arg(a, 0), Value::Undef | Value::Null) {
        return Err(it.err("TypeError", "Object.setPrototypeOf called on null or undefined"));
    }
    Ok(arg(a, 0))
}

fn object_is(_: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(Value::Bool(same(&arg(a, 0), &arg(a, 1))))
}

fn prop_is_enum(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    let k = it.key_of(&arg(a, 0))?;
    Ok(Value::Bool(match this {
        Value::Obj(o) => own_slot(o, &k).is_some_and(|(_, at)| at & NE == 0),
        _ => false,
    }))
}

fn is_proto_of(_: &mut Interp, this: &Value, a: &[Value]) -> Res {
    let (Value::Obj(p), Value::Obj(o)) = (this, arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let mut c = o.borrow().proto.clone();
    while let Some(x) = c {
        if Rc::ptr_eq(&x, p) {
            return Ok(Value::Bool(true));
        }
        c = x.borrow().proto.clone();
    }
    Ok(Value::Bool(false))
}

fn value_of(_: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(this.clone())
}

const LENS: &[(&str, u8)] = &[
    ("push", 1), ("concat", 1), ("includes", 1), ("indexOf", 1), ("lastIndexOf", 1), ("join", 1), ("forEach", 1), ("map", 1), ("filter", 1), ("find", 1), ("findIndex", 1), ("some", 1),
    ("every", 1), ("reduce", 1), ("reduceRight", 1), ("sort", 1), ("at", 1), ("fill", 1), ("isArray", 1), ("from", 1), ("splice", 2), ("slice", 2), ("unshift", 1), ("charAt", 1),
    ("charCodeAt", 1), ("codePointAt", 1), ("padStart", 1), ("padEnd", 1), ("repeat", 1), ("startsWith", 1), ("endsWith", 1), ("split", 2), ("replace", 2), ("replaceAll", 2), ("match", 1),
    ("matchAll", 1), ("search", 1), ("substring", 2), ("substr", 2), ("localeCompare", 1), ("keys", 1), ("values", 1), ("entries", 1), ("assign", 2), ("create", 2), ("defineProperty", 3),
    ("defineProperties", 2), ("getOwnPropertyDescriptor", 2), ("getOwnPropertyDescriptors", 1), ("getOwnPropertyNames", 1), ("getOwnPropertySymbols", 1), ("getPrototypeOf", 1),
    ("setPrototypeOf", 2), ("freeze", 1), ("seal", 1), ("preventExtensions", 1), ("isExtensible", 1), ("isFrozen", 1), ("isSealed", 1), ("is", 2), ("fromEntries", 1), ("hasOwn", 2),
    ("hasOwnProperty", 1), ("isPrototypeOf", 1), ("propertyIsEnumerable", 1), ("call", 1), ("apply", 2), ("bind", 1), ("parseInt", 2), ("parseFloat", 1), ("isNaN", 1), ("isFinite", 1),
    ("isInteger", 1), ("isSafeInteger", 1), ("toFixed", 1), ("floor", 1), ("ceil", 1), ("round", 1), ("trunc", 1), ("abs", 1), ("sqrt", 1), ("sin", 1), ("cos", 1), ("tan", 1), ("sign", 1),
    ("cbrt", 1), ("fround", 1), ("clz32", 1), ("exp", 1), ("log", 1), ("log2", 1), ("log10", 1), ("log1p", 1), ("expm1", 1), ("asin", 1), ("acos", 1), ("atan", 1), ("sinh", 1), ("cosh", 1),
    ("tanh", 1), ("asinh", 1), ("acosh", 1), ("atanh", 1), ("atan2", 2), ("pow", 2), ("imul", 2), ("hypot", 2), ("max", 2), ("min", 2), ("setFullYear", 3), ("setMonth", 2),
    ("setDate", 1), ("setHours", 4), ("setMinutes", 3), ("setSeconds", 2), ("setMilliseconds", 1), ("setTime", 1), ("setUTCFullYear", 3), ("setUTCMonth", 2), ("setUTCDate", 1),
    ("setUTCHours", 4), ("setUTCMinutes", 3), ("setUTCSeconds", 2), ("setUTCMilliseconds", 1), ("parse", 2), ("UTC", 7), ("Date", 7), ("Number", 1), ("String", 1), ("Boolean", 1),
    ("Object", 1), ("Array", 1), ("Function", 1), ("Promise", 1), ("Error", 1), ("TypeError", 1), ("RangeError", 1), ("ReferenceError", 1), ("SyntaxError", 1), ("EvalError", 1),
    ("URIError", 1), ("RegExp", 2), ("all", 1), ("allSettled", 1), ("race", 1), ("resolve", 1), ("reject", 1), ("then", 2), ("catch", 1), ("finally", 1), ("stringify", 3),
    ("set", 2), ("get", 1), ("has", 1), ("delete", 1), ("add", 1), ("fromCharCode", 1), ("exec", 1), ("test", 1), ("flat", 0), ("toPrecision", 1), ("toExponential", 1),
];

/// Registra i metodi (non enumerabili) e rende non enumerabili i built-in già definiti.
pub fn install(it: &mut Interp) {
    let o = it.global.get("Object").unwrap_or(Value::Undef);
    for (n, f) in [
        ("defineProperty", define_property as Native), ("defineProperties", define_properties), ("create", create), ("getOwnPropertyDescriptor", gopd), ("getOwnPropertyDescriptors", gopds),
        ("getOwnPropertyNames", gopn), ("getOwnPropertySymbols", gops), ("freeze", freeze), ("seal", seal), ("preventExtensions", prevent_ext), ("isExtensible", is_ext),
        ("isFrozen", is_frozen), ("isSealed", is_sealed), ("setPrototypeOf", set_proto), ("is", object_is),
    ] {
        let fv = it.make_fn(f);
        let _ = it.put(&o, n, fv);
    }
    let op = Value::Obj(it.protos.object.clone());
    for (n, f) in [("propertyIsEnumerable", prop_is_enum as Native), ("isPrototypeOf", is_proto_of), ("valueOf", value_of)] {
        let fv = it.make_fn(f);
        let _ = it.put(&op, n, fv);
    }
    // tutto ciò che è già nei built-in resta nascosto a `for-in`/`keys`
    let mut targets: Vec<ObjRef> = Vec::new();
    let names: Vec<Rc<str>> = it.global.vars.borrow().iter().map(|x| x.0.clone()).collect();
    let protos = [&it.protos.object, &it.protos.function, &it.protos.array, &it.protos.string, &it.protos.number, &it.protos.boolean];
    targets.extend(protos.iter().map(|p| (*p).clone()));
    for n in names {
        if let Some(Value::Obj(c)) = it.global.get(&n) {
            targets.push(c.clone());
            if let Some(Value::Obj(p)) = c.borrow().props.iter().find(|p| &*p.0 == "prototype").map(|p| p.1.clone()) {
                targets.push(p);
            }
        }
    }
    for t in &targets {
        let mut b = t.borrow_mut();
        let ks: Vec<Rc<str>> = b.props.iter().map(|p| p.0.clone()).collect();
        for k in ks {
            let at = b.attr(&k);
            b.set_attr(&k, at | NE);
        }
    }
    // nome e lunghezza dei metodi nativi
    for t in &targets {
        let fs: Vec<(Rc<str>, ObjRef)> = t.borrow().props.iter().filter_map(|(k, v)| match v {
            Value::Obj(f) if matches!(f.borrow().kind, Kind::Native(_)) && !k.starts_with('%') && !k.starts_with("__") => Some((k.clone(), f.clone())),
            _ => None,
        }).collect();
        for (k, f) in fs {
            let mut b = f.borrow_mut();
            if b.props.iter().any(|p| &*p.0 == "name") {
                continue;
            }
            let n = LENS.iter().find(|(n, _)| *n == &*k).map_or(0, |x| x.1);
            let nm: Rc<str> = if let Some(g) = k.strip_prefix("@@") { format!("[Symbol.{g}]").into() } else { k.clone() };
            b.props.push(("name".into(), Value::Str(nm)));
            b.set_attr("name", NW | NE);
            if n > 0 {
                b.props.push(("length".into(), Value::Num(n as f64)));
                b.set_attr("length", NW | NE);
            }
        }
    }
    // i costruttori prendono il nome del globale
    let names: Vec<Rc<str>> = it.global.vars.borrow().iter().map(|x| x.0.clone()).collect();
    for n in names {
        if let Some(Value::Obj(c)) = it.global.get(&n) {
            let mut b = c.borrow_mut();
            if matches!(b.kind, Kind::Native(_)) && !b.props.iter().any(|p| &*p.0 == "name") && b.props.iter().any(|p| &*p.0 == "prototype") {
                b.props.push(("name".into(), Value::Str(n.clone())));
                b.set_attr("name", NW | NE);
                let l = LENS.iter().find(|(k, _)| **k == *n).map_or(0, |x| x.1);
                if l > 0 {
                    b.props.push(("length".into(), Value::Num(l as f64)));
                    b.set_attr("length", NW | NE);
                }
            }
        }
    }
}
