//! `Object`, `Boolean`, `Symbol` e gli errori.
use super::value::*;
use super::*;
use alloc::vec::Vec;

/// `ToPropertyDescriptor`
pub fn to_desc(it: &mut Interp, v: &Value) -> Result<Desc, Value> {
    let Value::Obj(o) = *v else {
        let s = it.show(v);
        return it.fail("TypeError", &brief!("Property description must be an object: {s}"));
    };
    let mut d = Desc::default();
    let field = |it: &mut Interp, k: &str| -> Result<Option<Value>, Value> {
        let k = it.key(k);
        if it.has_k(o, &k)? { it.get_k(o, &k, v).map(Some) } else { Ok(None) }
    };
    d.e = field(it, "enumerable")?.map(|v| truthy(&v));
    d.c = field(it, "configurable")?.map(|v| truthy(&v));
    d.v = field(it, "value")?;
    d.w = field(it, "writable")?.map(|v| truthy(&v));
    for (k, s) in [("get", false), ("set", true)] {
        let Some(f) = field(it, k)? else { continue };
        if !f.is_undef() && !it.is_callable(&f) {
            let s = it.show(&f);
            return it.fail("TypeError", &brief!("{} must be a function: {s}", if k == "get" { "Getter" } else { "Setter" }));
        }
        *if s { &mut d.set } else { &mut d.get } = Some(f.obj());
    }
    if d.is_acc() && d.is_data() {
        return it.fail("TypeError", "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute");
    }
    Ok(d)
}
/// `FromPropertyDescriptor`
pub fn from_desc(it: &mut Interp, d: &Desc) -> Value {
    let o = it.new_obj();
    let f = |x: Option<O>| x.map_or(Value::Undef, Value::Obj);
    let b = |x: Option<bool>| x.map(Value::Bool);
    for (k, v) in [("value", d.v.clone()), ("writable", b(d.w)), ("get", d.get.map(f)), ("set", d.set.map(f)), ("enumerable", b(d.e)), ("configurable", b(d.c))] {
        if let Some(v) = v {
            it.set_raw(o, k, v, WEC);
        }
    }
    o.into()
}

fn object(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Some(nt) = it.nt.filter(|n| Some(*n) != it.callee) {
        let p = it.proto_from(nt, |p| p.object)?;
        return Ok(it.alloc(Obj::new(Some(p), Kind::Plain, 0)).into());
    }
    if arg(a, 0).is_nil() { Ok(it.new_obj().into()) } else { it.to_object(arg(a, 0)).map(Value::Obj) }
}
fn assign(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let to = Value::Obj(it.to_object(arg(a, 0))?);
    for src in a.iter().skip(1).filter(|s| !s.is_nil()) {
        let o = it.to_object(src)?;
        for k in it.own_keys(o)? {
            if it.own(o, &k)?.is_some_and(|p| p.1 & E != 0) {
                let v = it.get_k(o, &k, &o.into())?;
                it.set_v(&to, &k, v, true)?;
            }
        }
    }
    Ok(to)
}
fn define_all(it: &mut Interp, o: O, v: &Value) -> Result<(), Value> {
    let p = it.to_object(v)?;
    let mut list = Vec::new();
    for k in it.own_keys(p)? {
        if it.own(p, &k)?.is_some_and(|x| x.1 & E != 0) {
            let d = it.get_k(p, &k, &p.into())?;
            list.push((k, to_desc(it, &d)?));
        }
    }
    for (k, d) in list {
        it.define_or_throw(o, &k, d)?;
    }
    Ok(())
}
fn create(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let p = match arg(a, 0) {
        Value::Obj(p) => Some(*p),
        Value::Null => None,
        v => {
            let s = it.show(v);
            return it.fail("TypeError", &brief!("Object prototype may only be an Object or null: {s}"));
        }
    };
    let o = it.new_obj();
    p.into_iter().for_each(|p| it.watch(p));
    it.heap[o].proto = p;
    if !arg(a, 1).is_undef() {
        define_all(it, o, arg(a, 1))?;
    }
    Ok(o.into())
}
fn define_property(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return it.fail("TypeError", "Object.defineProperty called on non-object") };
    let k = it.to_key(arg(a, 1))?;
    let d = to_desc(it, arg(a, 2))?;
    it.define_or_throw(*o, &k, d)?;
    Ok(a[0].clone())
}
fn define_properties(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return it.fail("TypeError", "Object.defineProperties called on non-object") };
    define_all(it, *o, arg(a, 1))?;
    Ok(a[0].clone())
}
fn own_desc(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let k = it.to_key(arg(a, 1))?;
    Ok(match it.own(o, &k)? {
        Some((v, f)) => from_desc(it, &Desc::of(v, f)),
        None => Value::Undef,
    })
}
fn own_descs(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let r = it.new_obj();
    for k in it.own_keys(o)? {
        if let Some((v, f)) = it.own(o, &k)? {
            let d = from_desc(it, &Desc::of(v, f));
            it.create(r, &k, d)?;
        }
    }
    Ok(r.into())
}
/// Le proprietà visibili con nome: 0 chiavi, 1 valori, 2 coppie.
pub fn list<const K: u8>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let mut out = Vec::new();
    for k in it.own_keys(o)?.into_iter().filter(|k| !k.is_sym()) {
        let Some((v, f)) = it.own(o, &k)? else { continue };
        if f & E == 0 {
            continue;
        }
        it.more(&out)?;
        let kv = it.key_val(&k);
        if K == 0 {
            out.push(kv);
            continue;
        }
        let v = if matches!(v, Value::Acc(..)) || it.heap[o].is(EXOTIC) { it.get_k(o, &k, &o.into())? } else { v };
        out.push(if K == 1 { v } else { it.new_array(alloc::vec![kv, v]) });
    }
    Ok(it.new_array(out))
}
fn names(it: &mut Interp, a: &[Value], sym: bool) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let k = it.own_keys(o)?;
    let v = k.iter().filter(|k| k.is_sym() == sym).map(|k| it.key_val(k)).collect();
    Ok(it.new_array(v))
}
fn own_names(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    names(it, a, false)
}
fn own_symbols(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    names(it, a, true)
}
fn proto_of(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    it.proto_of(o).map(Value::from)
}
fn set_proto_of(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if arg(a, 0).is_nil() {
        return it.fail("TypeError", "Object.setPrototypeOf called on null or undefined");
    }
    let p = match arg(a, 1) {
        Value::Obj(p) => Some(*p),
        Value::Null => None,
        v => {
            let s = it.show(v);
            return it.fail("TypeError", &brief!("Object prototype may only be an Object or null: {s}"));
        }
    };
    if let Value::Obj(o) = arg(a, 0) {
        if !it.set_proto(*o, p)? {
            return it.fail("TypeError", if it.heap[*o].is(NOEXT) { "#<Object> is not extensible" } else { "Cyclic __proto__ value" });
        }
    }
    Ok(a[0].clone())
}
fn is(_it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(same_value(arg(a, 0), arg(a, 1), false).into())
}
fn has_own(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let k = it.to_key(arg(a, 1))?;
    Ok(it.own(o, &k)?.is_some().into())
}
fn from_entries(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if arg(a, 0).is_nil() {
        return it.fail("TypeError", "undefined is not iterable");
    }
    let o = it.new_obj();
    it.iterate(arg(a, 0), &mut |it, x| {
        if x.obj().is_none() {
            let s = it.show(&x);
            return it.fail("TypeError", &brief!("Iterator value {s} is not an entry object"));
        }
        let (k, v) = (it.get(&x, "0")?, it.get(&x, "1")?);
        let k = it.to_key(&k)?;
        it.create(o, &k, v)?;
        Ok(true)
    })?;
    Ok(o.into())
}
fn prevent(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = arg(a, 0) {
        if !it.prevent_ext(*o)? {
            return it.fail("TypeError", "Cannot prevent extensions");
        }
    }
    Ok(arg(a, 0).clone())
}
/// `seal`, o `freeze` con `hard`.
fn lock(it: &mut Interp, a: &[Value], hard: bool) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return Ok(arg(a, 0).clone()) };
    let o = *o;
    if !it.prevent_ext(o)? {
        return it.fail("TypeError", "Cannot prevent extensions");
    }
    if hard && matches!(it.heap[o].kind, Kind::View(w) if it.view_len(&w).unwrap_or(0) > 0) {
        return it.fail("TypeError", "Cannot freeze array buffer views with elements");
    }
    if !it.heap[o].is(EXOTIC) {
        // gli elementi tutti insieme, le altre proprietà una per una
        it.touch(o);
        let ob = &mut it.heap[o];
        ob.flags |= ELNC | if hard { ELRO | LENRO } else { 0 };
        for p in ob.props.v.iter_mut().filter(|p| p.k.as_ref().is_some_and(|k| !k.is(PRIV))) {
            p.f &= if hard && !matches!(p.v, Value::Acc(..)) { E } else { E | W };
            if p.f & W == 0 {
                if let Some(k) = &p.k {
                    k.kind.set(k.kind.get() | ACC);
                }
            }
        }
        return Ok(a[0].clone());
    }
    for k in it.own_keys(o)? {
        let mut d = Desc { c: Some(false), ..Desc::default() };
        if hard {
            match it.own(o, &k)? {
                None => continue,
                Some((Value::Acc(..), _)) => {}
                Some(_) => d.w = Some(false),
            }
        }
        it.define_or_throw(o, &k, d)?;
    }
    Ok(a[0].clone())
}
fn seal(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    lock(it, a, false)
}
fn freeze(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    lock(it, a, true)
}
fn locked(it: &mut Interp, a: &[Value], hard: bool) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return Ok(true.into()) };
    if it.extensible(*o)? {
        return Ok(false.into());
    }
    for k in it.own_keys(*o)? {
        if let Some((v, f)) = it.own(*o, &k)? {
            if f & C != 0 || (hard && f & W != 0 && !matches!(v, Value::Acc(..))) {
                return Ok(false.into());
            }
        }
    }
    Ok(true.into())
}
fn is_sealed(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    locked(it, a, false)
}
fn is_frozen(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    locked(it, a, true)
}
fn is_extensible(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    match arg(a, 0) {
        Value::Obj(o) => it.extensible(*o).map(Value::Bool),
        _ => Ok(false.into()),
    }
}

fn has_own_property(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let k = it.to_key(arg(a, 0))?;
    let o = it.to_object(t)?;
    Ok(it.own(o, &k)?.is_some().into())
}
fn is_prototype_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let Value::Obj(mut x) = *arg(a, 0) else { return Ok(false.into()) };
    let o = it.to_object(t)?;
    while let Some(p) = it.proto_of(x)? {
        if p == o {
            return Ok(true.into());
        }
        x = p;
    }
    Ok(false.into())
}
fn enumerable(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let k = it.to_key(arg(a, 0))?;
    let o = it.to_object(t)?;
    Ok(it.own(o, &k)?.is_some_and(|p| p.1 & E != 0).into())
}
pub fn to_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let class = match t {
        Value::Undef => return Ok("[object Undefined]".into()),
        Value::Null => return Ok("[object Null]".into()),
        _ => {
            let o = it.to_object(t)?;
            if it.is_array(&o.into())? {
                "Array"
            } else {
                match &it.heap[o].kind {
                    _ if it.heap[o].is(CALL) => "Function",
                    Kind::Args(_) => "Arguments",
                    Kind::Error => "Error",
                    Kind::Prim(Value::Str(_)) => "String",
                    Kind::Prim(Value::Bool(_)) => "Boolean",
                    Kind::Prim(Value::Int(_) | Value::Num(_)) => "Number",
                    Kind::Date(_) => "Date",
                    Kind::Regex(_) => "RegExp",
                    _ => "Object",
                }
            }
        }
    };
    let tag = it.get(t, "@@toStringTag")?;
    Ok(match tag {
        Value::Str(s) => format!("[object {s}]"),
        _ => format!("[object {class}]"),
    }
    .into())
}
fn to_locale_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let f = it.get(t, "toString")?;
    it.call(&f, t, &[])
}
fn value_of(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    it.to_object(t).map(Value::Obj)
}
fn get_proto(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    it.proto_of(o).map(Value::from)
}
fn set_proto(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if t.is_nil() {
        return it.fail("TypeError", "Object.prototype.__proto__ called on null or undefined");
    }
    let p = match arg(a, 0) {
        Value::Obj(p) => Some(*p),
        Value::Null => None,
        _ => return Ok(Value::Undef),
    };
    if let Value::Obj(o) = t {
        if !it.set_proto(*o, p)? {
            return it.fail("TypeError", "Cyclic __proto__ value");
        }
    }
    Ok(Value::Undef)
}
/// `__defineGetter__` e `__defineSetter__`
fn old_define<const SET: bool>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    if !it.is_callable(arg(a, 1)) {
        return it.fail("TypeError", "Object.prototype.__defineGetter__: Expecting function");
    }
    let f = Some(arg(a, 1).obj());
    let k = it.to_key(arg(a, 0))?;
    let d = Desc { e: Some(true), c: Some(true), ..Desc::default() };
    it.define_or_throw(o, &k, if SET { Desc { set: f, ..d } } else { Desc { get: f, ..d } })?;
    Ok(Value::Undef)
}
fn old_lookup<const SET: bool>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let mut o = it.to_object(t)?;
    let k = it.to_key(arg(a, 0))?;
    loop {
        if let Some((v, _)) = it.own(o, &k)? {
            return Ok(if let Value::Acc(g, s) = v { if SET { s } else { g }.map_or(Value::Undef, Value::Obj) } else { Value::Undef });
        }
        match it.proto_of(o)? {
            Some(p) => o = p,
            None => return Ok(Value::Undef),
        }
    }
}

fn boolean(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let b = Value::Bool(truthy(arg(a, 0)));
    let Some(nt) = it.nt else { return Ok(b) };
    let p = it.proto_from(nt, |p| p.boolean)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::Prim(b), 0)).into())
}
fn bool_value(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t {
        Value::Bool(_) => Ok(t.clone()),
        Value::Obj(o) if matches!(it.heap[*o].kind, Kind::Prim(Value::Bool(_))) => if let Kind::Prim(v) = &it.heap[*o].kind { Ok(v.clone()) } else { Ok(Value::Undef) },
        _ => it.fail("TypeError", "Boolean.prototype.valueOf requires that 'this' be a Boolean"),
    }
}
fn bool_string(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let b = bool_value(it, t, a)?;
    it.to_str(&b).map(Value::Str)
}

fn symbol(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if it.nt.is_some() {
        return it.fail("TypeError", "Symbol is not a constructor");
    }
    if arg(a, 0).is_undef() {
        return Ok(Value::Sym(Str::symbol(None, ATOM)));
    }
    let d = it.to_str(arg(a, 0))?;
    Ok(Value::Sym(Str::symbol(Some(d.as_str()), ATOM)))
}
fn symbol_for(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let k = it.to_str(arg(a, 0))?;
    if let Some(s) = it.registry.get(k.as_str()) {
        return Ok(Value::Sym(s.clone()));
    }
    let s = Str::symbol(Some(k.as_str()), ATOM);
    it.registry.insert(k.as_str().into(), s.clone());
    Ok(Value::Sym(s))
}
fn key_for(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Sym(s) = arg(a, 0) else {
        let s = it.show(arg(a, 0));
        return it.fail("TypeError", &brief!("{s} is not a symbol"));
    };
    Ok(if it.registry.get(s.as_str()).is_some_and(|x| x.same(s)) { s.as_str().into() } else { Value::Undef })
}
fn this_symbol(it: &mut Interp, t: &Value) -> Result<Str, Value> {
    match t {
        Value::Sym(s) => return Ok(s.clone()),
        Value::Obj(o) => {
            if let Kind::Prim(Value::Sym(s)) = &it.heap[*o].kind {
                return Ok(s.clone());
            }
        }
        _ => {}
    }
    it.fail("TypeError", "this is not a symbol")
}
fn symbol_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this_symbol(it, t)?;
    let s = it.cat(&"Symbol(".into(), &s.as_str().into())?;
    Ok(it.cat(&s, &")".into())?.into())
}
fn symbol_value(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    this_symbol(it, t).map(Value::Sym)
}
fn symbol_desc(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this_symbol(it, t)?;
    Ok(if s.is(NODESC) { Value::Undef } else { s.as_str().into() })
}

/// I costruttori degli errori: il tipo è il nome della funzione.
fn error(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let f = it.callee.unwrap_or(it.global);
    let name = if let Kind::Native(d) = it.heap[f].kind { d.0 } else { "Error" };
    let nt = it.nt.unwrap_or(f);
    let p = it.proto_or(nt, it.p.error_of(name))?;
    let o = it.alloc(Obj::new(Some(p), Kind::Error, 0));
    let (msg, opt) = if name == "AggregateError" { (arg(a, 1), arg(a, 2)) } else { (arg(a, 0), arg(a, 1)) };
    let mut head = String::from(name);
    if !msg.is_undef() {
        let s = it.to_str(msg)?;
        head += &brief!(": {s}");
        it.set_raw(o, "message", s.into(), WC);
    }
    if let Value::Obj(x) = opt {
        let k = it.key("cause");
        if it.has_k(*x, &k)? {
            let c = it.get_k(*x, &k, opt)?;
            it.put_own(o, &k, c, WC);
        }
    }
    if name == "AggregateError" {
        let v = it.list(arg(a, 0))?;
        let v = it.new_array(v);
        it.set_raw(o, "errors", v, WC);
    }
    // con una classe derivata il nome è quello della classe
    if nt != f {
        if let Ok(Value::Str(n)) = it.get(&nt.into(), "name") {
            if !n.as_str().is_empty() {
                head = head.replacen(name, n.as_str(), 1);
            }
        }
    }
    let s = it.stack(&head);
    it.set_raw(o, "stack", s.into(), WC);
    Ok(o.into())
}
fn error_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    if t.obj().is_none() {
        return it.fail("TypeError", "Error.prototype.toString requires that 'this' be a JSReceiver");
    }
    let n = it.get(t, "name")?;
    let n = if n.is_undef() { "Error".into() } else { it.to_str(&n)? };
    let m = it.get(t, "message")?;
    let m = if m.is_undef() { "".into() } else { it.to_str(&m)? };
    if m.units() == 0 || n.units() == 0 {
        return Ok(if m.units() == 0 { n } else { m }.into());
    }
    let n = it.cat(&n, &": ".into())?;
    Ok(it.cat(&n, &m)?.into())
}
fn is_error(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(matches!(arg(a, 0), Value::Obj(o) if matches!(it.heap[*o].kind, Kind::Error)).into())
}
/// `Error.captureStackTrace(o)`
fn capture(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = arg(a, 0) {
        let head = error_string(it, arg(a, 0), &[])?;
        let head = it.to_str(&head)?;
        let s = it.stack(head.as_str());
        it.set_raw(*o, "stack", s.into(), WC);
    }
    Ok(Value::Undef)
}

pub static CTOR: Def = Def("Object", 1, object);
pub static STATIC: &[Def] = &[
    Def("assign", 2, assign), Def("create", 2, create), Def("defineProperty", 3, define_property), Def("defineProperties", 2, define_properties), Def("entries", 1, list::<2>), Def("freeze", 1, freeze),
    Def("fromEntries", 1, from_entries), Def("getOwnPropertyDescriptor", 2, own_desc), Def("getOwnPropertyDescriptors", 1, own_descs), Def("getOwnPropertyNames", 1, own_names),
    Def("getOwnPropertySymbols", 1, own_symbols), Def("getPrototypeOf", 1, proto_of), Def("hasOwn", 2, has_own), Def("is", 2, is), Def("isExtensible", 1, is_extensible), Def("isFrozen", 1, is_frozen),
    Def("isSealed", 1, is_sealed), Def("keys", 1, list::<0>), Def("preventExtensions", 1, prevent), Def("seal", 1, seal), Def("setPrototypeOf", 2, set_proto_of), Def("values", 1, list::<1>),
];
pub static PROTO: &[Def] = &[
    Def("hasOwnProperty", 1, has_own_property), Def("isPrototypeOf", 1, is_prototype_of), Def("propertyIsEnumerable", 1, enumerable), Def("toLocaleString", 0, to_locale_string), Def("toString", 0, to_string),
    Def("valueOf", 0, value_of), Def("get __proto__", 0, get_proto), Def("set __proto__", 1, set_proto), Def("__defineGetter__", 2, old_define::<false>), Def("__defineSetter__", 2, old_define::<true>),
    Def("__lookupGetter__", 1, old_lookup::<false>), Def("__lookupSetter__", 1, old_lookup::<true>),
];
pub static BOOLEAN: Def = Def("Boolean", 1, boolean);
pub static BOOL_PROTO: &[Def] = &[Def("toString", 0, bool_string), Def("valueOf", 0, bool_value)];
pub static SYMBOL: Def = Def("Symbol", 0, symbol);
pub static SYM_STATIC: &[Def] = &[Def("for", 1, symbol_for), Def("keyFor", 1, key_for)];
pub static SYM_PROTO: &[Def] = &[Def("toString", 0, symbol_string), Def("valueOf", 0, symbol_value), Def("get description", 0, symbol_desc)];
pub static SYM_PRIM: Def = Def("@@toPrimitive", 1, symbol_value);
pub static ERRORS: [Def; 8] = [
    Def("Error", 1, error), Def("TypeError", 1, error), Def("RangeError", 1, error), Def("SyntaxError", 1, error), Def("ReferenceError", 1, error), Def("EvalError", 1, error), Def("URIError", 1, error),
    Def("AggregateError", 2, error),
];
pub static ERR_PROTO: &[Def] = &[Def("toString", 0, error_string)];
pub static ERR_STATIC: &[Def] = &[Def("captureStackTrace", 2, capture), Def("isError", 1, is_error)];
