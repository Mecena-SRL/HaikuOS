//! `Proxy`: ogni operazione interna passa dal gestore, con i controlli dello standard sul risultato. E `Reflect`.
use super::object::{from_desc, to_desc};
use super::value::*;
use super::*;
use alloc::collections::BTreeSet;
use alloc::vec::Vec;

impl Interp {
    /// Bersaglio, gestore e funzione che intercetta `name` (`None` = si va dritti al bersaglio).
    fn trap(&mut self, o: O, name: &str) -> Result<(O, Value, Option<Value>), Value> {
        let Kind::Proxy(Some((t, h))) = self.heap[o].kind else {
            return self.fail("TypeError", &brief!("Cannot perform '{name}' on a proxy that has been revoked"));
        };
        if self.deep() {
            return self.fail("RangeError", "Maximum call stack size exceeded");
        }
        let h = Value::Obj(h);
        let f = self.method(&h, name)?;
        Ok((t, h, f))
    }
    fn broken<X>(&mut self, name: &str, k: &Key) -> Result<X, Value> {
        let k = self.key_val(k);
        let k = self.show_key(&k);
        self.fail("TypeError", &brief!("'{name}' on proxy: trap result for property '{k}' is not compatible with the target"))
    }

    pub fn proxy_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let (t, h, f) = self.trap(o, "getOwnPropertyDescriptor")?;
        let Some(f) = f else { return self.own(t, k) };
        let kv = self.key_val(k);
        let r = self.call(&f, &h, &[t.into(), kv])?;
        let old = self.own(t, k)?;
        if r.is_undef() {
            let fixed = match &old {
                None => false,
                Some((_, f)) => f & C == 0 || !self.extensible(t)?,
            };
            return if fixed { self.broken("getOwnPropertyDescriptor", k) } else { Ok(None) };
        }
        if r.obj().is_none() {
            return self.broken("getOwnPropertyDescriptor", k);
        }
        let ext = self.extensible(t)?;
        let d = to_desc(self, &r)?;
        let full = Desc { w: if d.is_acc() { None } else { Some(d.w == Some(true)) }, e: Some(d.e == Some(true)), c: Some(d.c == Some(true)), v: if d.is_acc() { None } else { Some(d.v.unwrap_or_default()) }, get: d.get, set: d.set };
        if !compatible(ext, &full, &old) || (full.c == Some(false) && old.as_ref().is_none_or(|x| x.1 & C != 0 || (full.w == Some(false) && x.1 & W != 0))) {
            return self.broken("getOwnPropertyDescriptor", k);
        }
        let bits = if full.w == Some(true) { W } else { 0 } | if full.e == Some(true) { E } else { 0 } | if full.c == Some(true) { C } else { 0 };
        Ok(Some(if full.is_acc() { (Value::Acc(full.get.flatten(), full.set.flatten()), bits) } else { (full.v.unwrap_or_default(), bits) }))
    }
    pub fn proxy_define(&mut self, o: O, k: &Key, d: Desc) -> Result<bool, Value> {
        let (t, h, f) = self.trap(o, "defineProperty")?;
        let Some(f) = f else { return self.define(t, k, d) };
        let (kv, x) = (self.key_val(k), from_desc(self, &d));
        if !truthy(&self.call(&f, &h, &[t.into(), kv, x])?) {
            return Ok(false);
        }
        let old = self.own(t, k)?;
        let ext = self.extensible(t)?;
        let fixed = d.c == Some(false);
        let bad = match &old {
            None => !ext || fixed,
            Some((_, f)) => !compatible(ext, &d, &old) || (fixed && f & C != 0) || (d.is_data() && f & (C | W) == W && d.w == Some(false)),
        };
        if bad { self.broken("defineProperty", k) } else { Ok(true) }
    }
    pub fn proxy_get(&mut self, o: O, k: &Key, this: &Value) -> Res {
        let (t, h, f) = self.trap(o, "get")?;
        let Some(f) = f else { return self.get_k(t, k, this) };
        let kv = self.key_val(k);
        let v = self.call(&f, &h, &[t.into(), kv, this.clone()])?;
        match self.own(t, k)? {
            Some((Value::Acc(None, _), f)) if f & C == 0 && !v.is_undef() => self.broken("get", k),
            Some((Value::Acc(..), _)) => Ok(v),
            Some((x, f)) if f & (C | W) == 0 && !same_value(&x, &v, false) => self.broken("get", k),
            _ => Ok(v),
        }
    }
    pub fn proxy_set(&mut self, o: O, k: &Key, v: Value, this: &Value) -> Result<bool, Value> {
        let (t, h, f) = self.trap(o, "set")?;
        let Some(f) = f else { return self.set_k(t, k, v, this) };
        let kv = self.key_val(k);
        if !truthy(&self.call(&f, &h, &[t.into(), kv, v.clone(), this.clone()])?) {
            return Ok(false);
        }
        match self.own(t, k)? {
            Some((Value::Acc(_, None), f)) if f & C == 0 => self.broken("set", k),
            Some((Value::Acc(..), _)) => Ok(true),
            Some((x, f)) if f & (C | W) == 0 && !same_value(&x, &v, false) => self.broken("set", k),
            _ => Ok(true),
        }
    }
    pub fn proxy_has(&mut self, o: O, k: &Key) -> Result<bool, Value> {
        let (t, h, f) = self.trap(o, "has")?;
        let Some(f) = f else { return self.has_k(t, k) };
        let kv = self.key_val(k);
        let r = truthy(&self.call(&f, &h, &[t.into(), kv])?);
        if !r {
            if let Some((_, f)) = self.own(t, k)? {
                if f & C == 0 || !self.extensible(t)? {
                    return self.broken("has", k);
                }
            }
        }
        Ok(r)
    }
    pub fn proxy_delete(&mut self, o: O, k: &Key) -> Result<bool, Value> {
        let (t, h, f) = self.trap(o, "deleteProperty")?;
        let Some(f) = f else { return self.del_k(t, k) };
        let kv = self.key_val(k);
        if !truthy(&self.call(&f, &h, &[t.into(), kv])?) {
            return Ok(false);
        }
        if let Some((_, f)) = self.own(t, k)? {
            if f & C == 0 || !self.extensible(t)? {
                return self.broken("deleteProperty", k);
            }
        }
        Ok(true)
    }
    pub fn proxy_keys(&mut self, o: O) -> Result<Vec<Key>, Value> {
        let (t, h, f) = self.trap(o, "ownKeys")?;
        let Some(f) = f else { return self.own_keys(t) };
        let r = self.call(&f, &h, &[t.into()])?;
        let Value::Obj(l) = r else { return self.fail("TypeError", "CreateListFromArrayLike called on non-object") };
        let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
        for i in 0..self.length(l)? {
            if out.len() == out.capacity() {
                self.room(out.len() * 120, "Invalid array length")?;
            }
            self.tick()?;
            let v = self.get_k(l, &Key::I(i as u32), &r)?;
            if !matches!(v, Value::Str(_) | Value::Sym(_)) {
                let s = self.show(&v);
                return self.fail("TypeError", &brief!("{s} is not a valid property name"));
            }
            let k = self.to_key(&v)?;
            if !seen.insert(k.id()) {
                return self.fail("TypeError", "'ownKeys' on proxy: trap returned duplicate entries");
            }
            out.push(k);
        }
        let ext = self.extensible(t)?;
        let mut left = out.len();
        for k in self.own_keys(t)? {
            self.tick()?;
            let fixed = self.own(t, &k)?.is_some_and(|x| x.1 & C == 0);
            if seen.contains(&k.id()) {
                left -= 1;
            } else if fixed || !ext {
                return self.broken("ownKeys", &k);
            }
        }
        if !ext && left > 0 {
            return self.fail("TypeError", "'ownKeys' on proxy: trap returned extra keys but proxy target is non-extensible");
        }
        Ok(out)
    }
    pub fn proxy_proto(&mut self, o: O) -> Result<Option<O>, Value> {
        let (t, h, f) = self.trap(o, "getPrototypeOf")?;
        let Some(f) = f else { return self.proto_of(t) };
        let r = match self.call(&f, &h, &[t.into()])? {
            Value::Obj(p) => Some(p),
            Value::Null => None,
            _ => return self.fail("TypeError", "'getPrototypeOf' on proxy: trap returned neither object nor null"),
        };
        if !self.extensible(t)? && self.proto_of(t)? != r {
            return self.fail("TypeError", "'getPrototypeOf' on proxy: proxy target is non-extensible but the trap did not return its actual prototype");
        }
        Ok(r)
    }
    pub fn proxy_set_proto(&mut self, o: O, p: Option<O>) -> Result<bool, Value> {
        let (t, h, f) = self.trap(o, "setPrototypeOf")?;
        let Some(f) = f else { return self.set_proto(t, p) };
        if !truthy(&self.call(&f, &h, &[t.into(), p.into()])?) {
            return Ok(false);
        }
        if !self.extensible(t)? && self.proto_of(t)? != p {
            return self.fail("TypeError", "'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on the non-extensible proxy target");
        }
        Ok(true)
    }
    /// `isExtensible`, o `preventExtensions` con `stop`.
    pub fn proxy_ext(&mut self, o: O, stop: bool) -> Result<bool, Value> {
        let name = if stop { "preventExtensions" } else { "isExtensible" };
        let (t, h, f) = self.trap(o, name)?;
        let Some(f) = f else { return if stop { self.prevent_ext(t) } else { self.extensible(t) } };
        let r = truthy(&self.call(&f, &h, &[t.into()])?);
        if (stop && !r) || (self.extensible(t)? == if stop { false } else { r }) {
            return Ok(r);
        }
        self.fail("TypeError", &brief!("'{name}' on proxy: trap result does not reflect extensibility of proxy target"))
    }
    /// Cosa chiamare davvero: funzione, `this`, argomenti.
    pub fn proxy_apply(&mut self, o: O, this: Value, args: Vec<Value>) -> Result<(Value, Value, Vec<Value>), Value> {
        let (t, h, f) = self.trap(o, "apply")?;
        let Some(f) = f else { return Ok((t.into(), this, args)) };
        let a = self.new_array(args);
        Ok((f, h, alloc::vec![t.into(), this, a]))
    }
    pub fn proxy_construct(&mut self, o: O, args: Vec<Value>, nt: O) -> Res {
        let (t, h, f) = self.trap(o, "construct")?;
        let Some(f) = f else { return self.construct(&t.into(), &args, Some(nt)) };
        let a = self.new_array(args);
        let r = self.call(&f, &h, &[t.into(), a, nt.into()])?;
        if r.obj().is_none() {
            return self.fail("TypeError", "proxy [[Construct]] must return an object");
        }
        Ok(r)
    }
}

/// La proprietà nuova è compatibile con quella che c'è?
fn compatible(ext: bool, d: &Desc, old: &Option<(Value, u8)>) -> bool {
    let Some((v, f)) = old else { return ext };
    if f & C != 0 {
        return true;
    }
    if d.c == Some(true) || d.e.is_some_and(|e| e != (f & E != 0)) {
        return false;
    }
    match v {
        Value::Acc(g, s) => !d.is_data() && d.get.is_none_or(|x| x == *g) && d.set.is_none_or(|x| x == *s),
        v => !d.is_acc() && (f & W != 0 || (d.w != Some(true) && d.v.as_ref().is_none_or(|x| same_value(x, v, false)))),
    }
}

fn make(it: &mut Interp, a: &[Value]) -> Result<O, Value> {
    let (Value::Obj(t), Value::Obj(h)) = (arg(a, 0), arg(a, 1)) else { return it.fail("TypeError", "Cannot create proxy with a non-object as target or handler") };
    let fl = it.heap[*t].flags & (CALL | value::CTOR) | EXOTIC;
    Ok(it.alloc(Obj::new(None, Kind::Proxy(Some((*t, *h))), fl)))
}
fn new_proxy(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if it.nt.is_none() {
        return it.fail("TypeError", "Constructor Proxy requires 'new'");
    }
    make(it, a).map(Value::Obj)
}
fn revocable(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let p = make(it, a)?;
    let f = it.new_clos("", 0, revoke, alloc::vec![p.into()]);
    let o = it.new_obj();
    it.set_raw(o, "proxy", p.into(), WEC);
    it.set_raw(o, "revoke", f.into(), WEC);
    Ok(o.into())
}
fn revoke(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    if let (Value::Obj(p), Some(Kind::Clos(c))) = (it.bound(0), it.callee.map(|c| &mut it.heap[c].kind)) {
        c.1[0] = Value::Undef;
        it.heap[p].kind = Kind::Proxy(None);
    }
    Ok(Value::Undef)
}

fn target(it: &mut Interp, a: &[Value], name: &str) -> Result<O, Value> {
    match arg(a, 0) {
        Value::Obj(o) => Ok(*o),
        _ => it.fail("TypeError", &brief!("Reflect.{name} called on non-object")),
    }
}
pub fn r_apply(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if !it.is_callable(arg(a, 0)) {
        let t = it.show(arg(a, 0));
        return it.fail("TypeError", &brief!("{t} is not a function"));
    }
    let v = it.array_like(arg(a, 2))?;
    it.tail = Tail::Call(arg(a, 0).clone(), arg(a, 1).clone(), v);
    Ok(Value::Undef)
}
fn r_construct(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let nt = if a.len() > 2 { &a[2] } else { arg(a, 0) };
    for f in [arg(a, 0), nt] {
        if !it.is_ctor(f) {
            let t = it.show(f);
            return it.fail("TypeError", &brief!("{t} is not a constructor"));
        }
    }
    let v = it.array_like(arg(a, 1))?;
    it.construct(arg(a, 0), &v, nt.obj())
}
fn r_define(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "defineProperty")?;
    let k = it.to_key(arg(a, 1))?;
    let d = to_desc(it, arg(a, 2))?;
    it.define(o, &k, d).map(Value::Bool)
}
fn r_delete(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "deleteProperty")?;
    let k = it.to_key(arg(a, 1))?;
    it.del_k(o, &k).map(Value::Bool)
}
fn r_get(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "get")?;
    let k = it.to_key(arg(a, 1))?;
    it.get_k(o, &k, if a.len() > 2 { &a[2] } else { &a[0] })
}
fn r_set(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "set")?;
    let k = it.to_key(arg(a, 1))?;
    it.set_k(o, &k, arg(a, 2).clone(), if a.len() > 3 { &a[3] } else { &a[0] }).map(Value::Bool)
}
fn r_own(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "getOwnPropertyDescriptor")?;
    let k = it.to_key(arg(a, 1))?;
    Ok(match it.own(o, &k)? {
        Some((v, f)) => from_desc(it, &Desc::of(v, f)),
        None => Value::Undef,
    })
}
fn r_proto(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "getPrototypeOf")?;
    it.proto_of(o).map(Value::from)
}
fn r_set_proto(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "setPrototypeOf")?;
    let p = match arg(a, 1) {
        Value::Obj(p) => Some(*p),
        Value::Null => None,
        _ => return it.fail("TypeError", "Object prototype may only be an Object or null"),
    };
    it.set_proto(o, p).map(Value::Bool)
}
fn r_has(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "has")?;
    let k = it.to_key(arg(a, 1))?;
    it.has_k(o, &k).map(Value::Bool)
}
fn r_ext(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "isExtensible")?;
    it.extensible(o).map(Value::Bool)
}
fn r_prevent(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "preventExtensions")?;
    it.prevent_ext(o).map(Value::Bool)
}
fn r_keys(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = target(it, a, "ownKeys")?;
    let k = it.own_keys(o)?;
    let v = k.iter().map(|k| it.key_val(k)).collect();
    Ok(it.new_array(v))
}

pub static CTOR: Def = Def("Proxy", 2, new_proxy);
pub static STATIC: &[Def] = &[Def("revocable", 2, revocable)];
pub static REFLECT: &[Def] = &[
    Def("defineProperty", 3, r_define), Def("deleteProperty", 2, r_delete), Def("apply", 3, r_apply), Def("construct", 2, r_construct), Def("get", 2, r_get), Def("getOwnPropertyDescriptor", 2, r_own),
    Def("getPrototypeOf", 1, r_proto), Def("has", 2, r_has), Def("isExtensible", 1, r_ext), Def("ownKeys", 1, r_keys), Def("preventExtensions", 1, r_prevent), Def("set", 3, r_set),
    Def("setPrototypeOf", 2, r_set_proto),
];
