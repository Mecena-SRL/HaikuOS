//! `Proxy` (trappole get/set/has/deleteProperty; ownKeys e apply passano al bersaglio) e `Reflect`.
//! Basta per le librerie reattive (Vue 3, MobX, Immer): il resto delle trappole è ignorato.

use super::{props, Interp, Kind, Native, ObjRef, Res, Value};
use alloc::{rc::Rc, vec, vec::Vec};
use core::cell::RefCell;

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}

/// Bersaglio e gestore, se `o` è un Proxy.
pub fn parts(o: &ObjRef) -> Option<(Value, Value)> {
    match &o.borrow().kind {
        Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
        _ => None,
    }
}

/// La trappola `name` del gestore, se è una funzione.
pub fn trap(it: &mut Interp, h: &Value, name: &str) -> Result<Option<Value>, Value> {
    let f = it.get(h, name)?;
    Ok(Interp::is_callable(&f).then_some(f))
}

pub fn get(it: &mut Interp, t: Value, h: Value, key: &str, recv: &Value) -> Res {
    match trap(it, &h, "get")? {
        Some(f) => it.call(&f, h, vec![t, Interp::str(key), recv.clone()]),
        None => it.get(&t, key),
    }
}

pub fn put(it: &mut Interp, t: Value, h: Value, key: &str, val: Value, recv: &Value) -> Result<(), Value> {
    match trap(it, &h, "set")? {
        Some(f) => it.call(&f, h, vec![t, Interp::str(key), val, recv.clone()]).map(drop),
        None => it.put(&t, key, val),
    }
}

pub fn has(it: &mut Interp, t: Value, h: Value, key: &str) -> Result<bool, Value> {
    match trap(it, &h, "has")? {
        Some(f) => Ok(Interp::truthy(&it.call(&f, h, vec![t, Interp::str(key)])?)),
        None => Ok(props::has_prop(&t, key)),
    }
}

pub fn delete(it: &mut Interp, t: Value, h: Value, key: &str) -> Result<bool, Value> {
    match trap(it, &h, "deleteProperty")? {
        Some(f) => Ok(Interp::truthy(&it.call(&f, h, vec![t, Interp::str(key)])?)),
        None => Ok(matches!(&t, Value::Obj(o) if props::delete(o, key))),
    }
}

fn proxy_ctor(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let (t, h) = (a(args, 0), a(args, 1));
    let (Value::Obj(to), Value::Obj(_)) = (&t, &h) else {
        return Err(it.err("TypeError", "Cannot create proxy with a non-object as target or handler"));
    };
    let proto = to.borrow().proto.clone();
    let o = super::Obj { props: Vec::new(), attrs: Vec::new(), proto, kind: Kind::Proxy(t, h) };
    Ok(Value::Obj(Rc::new(RefCell::new(o))))
}

fn key(it: &mut Interp, args: &[Value]) -> Result<Rc<str>, Value> {
    it.key_of(&a(args, 1))
}
fn r_get(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let k = key(it, args)?;
    it.get(&a(args, 0), &k)
}
fn r_set(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let k = key(it, args)?;
    it.put(&a(args, 0), &k, a(args, 2)).map(|_| Value::Bool(true))
}
fn r_has(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let k = key(it, args)?;
    match a(args, 0) {
        Value::Obj(o) => match parts(&o) {
            Some((t, h)) => has(it, t, h, &k).map(Value::Bool),
            None => Ok(Value::Bool(props::has_prop(&Value::Obj(o), &k))),
        },
        _ => Err(it.err("TypeError", "Reflect.has su un non oggetto")),
    }
}
fn r_delete(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let k = key(it, args)?;
    Ok(Value::Bool(matches!(a(args, 0), Value::Obj(o) if props::delete(&o, &k))))
}
fn r_own_keys(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let Value::Obj(o) = a(args, 0) else { return Err(it.err("TypeError", "Reflect.ownKeys su un non oggetto")) };
    let ks = it.own_keys(&o).into_iter().map(|k| Value::Str(k)).collect();
    Ok(it.new_array(ks))
}
fn r_apply(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let list = match a(args, 2) {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Array(v) => v.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    it.call(&a(args, 0), a(args, 1), list)
}
fn r_construct(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    let list = match a(args, 1) {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Array(v) => v.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    it.construct(&a(args, 0), list)
}
/// Le altre passano alle omonime di `Object` (defineProperty, getPrototypeOf, …).
fn via_object(it: &mut Interp, name: &str, args: &[Value]) -> Res {
    let o = it.global.get("Object").unwrap_or(Value::Undef);
    let f = it.get(&o, name)?;
    it.call(&f, o, args.to_vec())
}
fn r_define(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "defineProperty", args).map(|_| Value::Bool(true))
}
fn r_proto(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "getPrototypeOf", args)
}
fn r_set_proto(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "setPrototypeOf", args).map(|_| Value::Bool(true))
}
fn r_desc(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "getOwnPropertyDescriptor", args)
}
fn r_ext(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "isExtensible", args)
}
fn r_prevent(it: &mut Interp, _: &Value, args: &[Value]) -> Res {
    via_object(it, "preventExtensions", args).map(|_| Value::Bool(true))
}

pub fn install(it: &mut Interp) {
    let p = it.make_fn(proxy_ctor);
    it.global.declare("Proxy", p, true);
    let r = it.new_obj();
    let fs: [(&str, Native); 12] = [
        ("get", r_get), ("set", r_set), ("has", r_has), ("deleteProperty", r_delete), ("ownKeys", r_own_keys), ("apply", r_apply), ("construct", r_construct),
        ("defineProperty", r_define), ("getPrototypeOf", r_proto), ("setPrototypeOf", r_set_proto), ("getOwnPropertyDescriptor", r_desc), ("isExtensible", r_ext),
    ];
    for (k, f) in fs {
        let fv = it.make_fn(f);
        let _ = it.put(&r, k, fv);
    }
    let fv = it.make_fn(r_prevent);
    let _ = it.put(&r, "preventExtensions", fv);
    it.global.declare("Reflect", r, true);
}
