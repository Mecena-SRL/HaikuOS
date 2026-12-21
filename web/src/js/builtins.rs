//! Oggetti e funzioni predefiniti: Object, Function, Array, String, Number, Math, JSON, console, errori.
use super::{num_str, str_num, Interp, Kind, Native, Res, Value};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}
fn def(it: &mut Interp, target: &Value, name: &str, f: Native) {
    let fv = it.make_fn(f);
    let _ = it.put(target, name, fv);
}
fn proto_of(it: &Interp, which: &Value) -> Value {
    let _ = it;
    which.clone()
}
fn num_arg(it: &mut Interp, args: &[Value], i: usize) -> f64 {
    let v = a(args, i);
    it.to_num(&v)
}
fn str_arg(it: &mut Interp, args: &[Value], i: usize) -> Result<String, Value> {
    let v = a(args, i);
    it.to_str(&v)
}

// ---- numeri ----
pub fn floor(n: f64) -> f64 {
    if !n.is_finite() || n.abs() >= 4.5e15 {
        return n;
    }
    let t = n as i64 as f64;
    if t > n { t - 1.0 } else { t }
}
pub fn sqrt(n: f64) -> f64 {
    if n.is_nan() || n < 0.0 {
        return f64::NAN;
    }
    if n == 0.0 || n.is_infinite() {
        return n;
    }
    let mut x = f64::from_bits((n.to_bits() >> 1) + 0x1ff8_0000_0000_0000);
    for _ in 0..6 {
        x = 0.5 * (x + n / x);
    }
    x
}
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if y == 0.5 {
        return sqrt(x);
    }
    if y != floor(y) || y.abs() >= 2147483648.0 || x.is_nan() || x.is_infinite() || x == 0.0 {
        return super::math::pow(x, y);
    }
    if y == floor(y) && y.abs() < 2147483648.0 {
        let mut e = y.abs() as u32;
        let (mut b, mut r) = (x, 1.0);
        while e > 0 {
            if e & 1 == 1 {
                r *= b;
            }
            b *= b;
            e >>= 1;
        }
        return if y < 0.0 { 1.0 / r } else { r };
    }
    f64::NAN
}
fn sin(x: f64) -> f64 {
    const TAU: f64 = 6.283_185_307_179_586;
    if !x.is_finite() {
        return f64::NAN;
    }
    let mut r = x - floor(x / TAU) * TAU;
    if r > TAU / 2.0 {
        r -= TAU;
    }
    let (mut term, mut sum) = (r, r);
    for k in 1..12 {
        term *= -r * r / ((2 * k) as f64 * (2 * k + 1) as f64);
        sum += term;
    }
    sum
}

// ---- Object / Function ----
fn object_ctor(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let v = a(args, 0);
    let proto = match &v {
        Value::Obj(_) => return Ok(v),
        Value::Str(_) => it.protos.string.clone(),
        Value::Num(_) => it.protos.number.clone(),
        Value::Bool(_) => it.protos.boolean.clone(),
        _ => return Ok(it.new_obj()),
    };
    let o = it.new_obj();
    if let Value::Obj(ob) = &o {
        let mut b = ob.borrow_mut();
        b.proto = Some(proto);
        b.props.push(("__prim".into(), v));
    }
    Ok(o)
}
fn obj_keys(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let v = a(args, 0);
    let keys = match &v {
        Value::Obj(o) => it.own_keys(o).into_iter().map(Value::Str).collect(),
        Value::Str(s) => (0..s.chars().count()).map(|i| Value::Str(i.to_string().into())).collect(),
        _ => Vec::new(),
    };
    Ok(it.new_array(keys))
}
fn obj_values(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let v = a(args, 0);
    let mut out = Vec::new();
    if let Value::Obj(o) = &v {
        for k in it.own_keys(o) {
            out.push(it.get(&v, &k)?);
        }
    }
    Ok(it.new_array(out))
}
fn obj_entries(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let v = a(args, 0);
    let mut out = Vec::new();
    if let Value::Obj(o) = &v {
        for k in it.own_keys(o) {
            let x = it.get(&v, &k)?;
            out.push(it.new_array(alloc::vec![Value::Str(k), x]));
        }
    }
    Ok(it.new_array(out))
}
fn obj_assign(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let t = a(args, 0);
    for s in args.iter().skip(1) {
        if let Value::Obj(o) = s {
            for k in it.own_keys(o) {
                let x = it.get(s, &k)?;
                it.put(&t, &k, x)?;
            }
        }
    }
    Ok(t)
}
fn obj_freeze(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(a(args, 0))
}
fn obj_create(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let o = it.new_obj();
    if let (Value::Obj(ob), Value::Obj(p)) = (&o, a(args, 0)) {
        ob.borrow_mut().proto = Some(p);
    } else if let (Value::Obj(ob), Value::Null) = (&o, a(args, 0)) {
        ob.borrow_mut().proto = None;
    }
    Ok(o)
}
fn obj_get_proto(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(match a(args, 0) {
        Value::Obj(o) => o.borrow().proto.clone().map_or(Value::Null, Value::Obj),
        _ => Value::Null,
    })
}
fn obj_from_entries(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let o = it.new_obj();
    for e in it.iterate(&a(args, 0))? {
        let k = it.get(&e, "0")?;
        let v = it.get(&e, "1")?;
        let k = it.key_of(&k)?;
        it.put(&o, &k, v)?;
    }
    Ok(o)
}
fn obj_define(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let k = a(args, 1);
    let k = it.key_of(&k)?;
    let (g, st) = (it.get(&a(args, 2), "get")?, it.get(&a(args, 2), "set")?);
    if let (Value::Obj(t), true) = (&a(args, 0), Interp::is_callable(&g) || Interp::is_callable(&st)) {
        it.define_accessor(t, &k, Interp::is_callable(&g).then_some(g), Interp::is_callable(&st).then_some(st));
        return Ok(a(args, 0));
    }
    let v = it.get(&a(args, 2), "value")?;
    it.put(&a(args, 0), &k, v)?;
    Ok(a(args, 0))
}
fn has_own(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let k = a(args, 0);
    let k = it.key_of(&k)?;
    Ok(Value::Bool(match this {
        Value::Obj(o) => super::props::has_own_prop(o, &k),
        Value::Str(s) => &*k == "length" || k.parse::<usize>().is_ok_and(|i| i < s.chars().count()),
        Value::Undef | Value::Null => return Err(it.err("TypeError", "Cannot convert undefined or null to object")),
        _ => false,
    }))
}
fn obj_has_own(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    has_own(it, &a(args, 0), &args[args.len().min(1)..])
}
fn obj_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let tag = match this {
        Value::Undef => "Undefined".to_string(),
        Value::Null => "Null".to_string(),
        Value::Bool(_) => "Boolean".to_string(),
        Value::Num(_) => "Number".to_string(),
        Value::Str(_) => "String".to_string(),
        Value::Obj(o) => {
            let t = it.get(this, "@@toStringTag")?;
            let ep = it.global.get("Error").and_then(|e| it.get(&e, "prototype").ok());
            let is_err = match (&ep, &o.borrow().proto) {
                (Some(Value::Obj(ep)), Some(p)) => {
                    let mut c = Some(p.clone());
                    let mut f = false;
                    while let Some(x) = c {
                        if Rc::ptr_eq(&x, ep) {
                            f = true;
                            break;
                        }
                        c = x.borrow().proto.clone();
                    }
                    f
                }
                _ => false,
            };
            if let Value::Str(s) = t {
                s.to_string()
            } else {
                match &o.borrow().kind {
                    Kind::Array(_) => "Array",
                    Kind::Func(..) | Kind::Native(_) | Kind::Bound(..) => "Function",
                    Kind::Regex(_) => "RegExp",
                    _ if o.borrow().props.iter().any(|p| &*p.0 == "__t") => "Date",
                    _ if is_err => "Error",
                    _ => "Object",
                }
                .to_string()
            }
        }
    };
    Ok(Value::Str(format!("[object {tag}]").into()))
}
/// `Function(a, b, "corpo")`: compila nell'ambiente globale.
fn function_ctor(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let mut ps = Vec::new();
    for x in &args[..args.len().saturating_sub(1)] {
        ps.push(it.to_str(x)?);
    }
    let body = match args.last() {
        Some(b) => it.to_str(b)?,
        None => String::new(),
    };
    let src = format!("(function anonymous({}\n) {{\n{body}\n}})", ps.join(","));
    let g = it.global.clone();
    it.eval_in(&src, &g)
}
fn fn_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    if !Interp::is_callable(this) {
        return Err(it.err("TypeError", "Function.prototype.toString requires that 'this' be a Function"));
    }
    let n = it.get(this, "name")?;
    let n = if let Value::Str(s) = n { s.to_string() } else { String::new() };
    Ok(Value::Str(format!("function {n}() {{ [native code] }}").into()))
}
fn error_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    if !matches!(this, Value::Obj(_)) {
        return Err(it.err("TypeError", "Error.prototype.toString called on non-object"));
    }
    let n = it.get(this, "name")?;
    let n = if matches!(n, Value::Undef) { "Error".to_string() } else { it.to_str(&n)? };
    let m = it.get(this, "message")?;
    let m = if matches!(m, Value::Undef) { String::new() } else { it.to_str(&m)? };
    Ok(Value::Str(if n.is_empty() { m } else if m.is_empty() { n } else { format!("{n}: {m}") }.into()))
}
fn fn_call(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    it.call(this, a(args, 0), args.iter().skip(1).cloned().collect())
}
fn fn_apply(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let list = match a(args, 1) {
        Value::Undef | Value::Null => Vec::new(),
        v => it.iterate(&v)?,
    };
    it.call(this, a(args, 0), list)
}
fn fn_bind(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let o = it.make_fn(obj_to_string);
    if let Value::Obj(ob) = &o {
        ob.borrow_mut().kind = Kind::Bound(this.clone(), a(args, 0), args.iter().skip(1).cloned().collect());
    }
    Ok(o)
}

// ---- Array ----
fn items(it: &mut Interp, this: &Value) -> Result<Vec<Value>, Value> {
    if let Value::Obj(o) = this {
        if let Kind::Array(v) = &o.borrow().kind {
            return Ok(v.clone());
        }
    }
    // array-like generico: `length` e indici
    let n = match this {
        Value::Undef | Value::Null => return Err(it.err("TypeError", "Cannot convert undefined or null to object")),
        Value::Obj(_) | Value::Str(_) => {
            let l = it.get(this, "length")?;
            let l = it.to_num(&l);
            if l.is_nan() || l <= 0.0 { 0.0 } else { l.min(9007199254740991.0) }
        }
        _ => 0.0,
    };
    if n > 10_000_000.0 {
        return Err(it.err("RangeError", "indice troppo grande"));
    }
    let mut v = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        v.push(it.get(this, &i.to_string())?);
    }
    Ok(v)
}
fn with_arr<R>(it: &mut Interp, this: &Value, f: impl FnOnce(&mut Vec<Value>) -> R) -> Result<R, Value> {
    if let Value::Obj(o) = this {
        if let Kind::Array(v) = &mut o.borrow_mut().kind {
            return Ok(f(v));
        }
        let mut v = items(it, this)?;
        let old = v.len();
        let r = f(&mut v);
        for (i, x) in v.iter().enumerate() {
            it.put(this, &i.to_string(), x.clone())?;
        }
        for i in v.len()..old {
            o.borrow_mut().props.retain(|p| *p.0 != *i.to_string());
        }
        it.put(this, "length", Value::Num(v.len() as f64))?;
        return Ok(r);
    }
    items(it, this)?;
    Err(it.err("TypeError", "serve un oggetto"))
}
fn array_ctor(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    if let [Value::Num(n)] = args {
        if *n >= 0.0 && *n < 1e7 {
            return Ok(it.new_array(alloc::vec![Value::Undef; *n as usize]));
        }
    }
    Ok(it.new_array(args.to_vec()))
}
fn array_is(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    fn arr(v: &Value) -> bool {
        matches!(v, Value::Obj(o) if match &o.borrow().kind { Kind::Array(_) => true, Kind::Proxy(t, _) => arr(t), _ => false })
    }
    Ok(Value::Bool(arr(&a(args, 0))))
}
fn array_of(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(it.new_array(args.to_vec()))
}
fn array_from(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let src = a(args, 0);
    let mut v = match &src {
        // array-like senza iteratore ({length: n}); gli iterabili (Set, Map, generatori) per la via normale
        Value::Obj(o) if !matches!(o.borrow().kind, Kind::Array(_) | Kind::Coll(..)) && matches!(it.get(&src, "@@iterator")?, Value::Undef | Value::Null) => {
            let n = it.get(&src, "length")?;
            let n = it.to_num(&n);
            let mut v = Vec::new();
            for i in 0..(if n.is_finite() && n > 0.0 { n.min(1e7) as usize } else { 0 }) {
                v.push(it.get(&src, &i.to_string())?);
            }
            v
        }
        _ => it.iterate(&src)?,
    };
    let f = a(args, 1);
    if Interp::is_callable(&f) {
        for (i, x) in v.iter_mut().enumerate() {
            *x = it.call(&f, Value::Undef, alloc::vec![x.clone(), Value::Num(i as f64)])?;
        }
    }
    Ok(it.new_array(v))
}
fn arr_push(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    Ok(Value::Num(with_arr(it, this, |v| {
        v.extend(args.iter().cloned());
        v.len()
    })? as f64))
}
fn arr_pop(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(with_arr(it, this, |v| v.pop())?.unwrap_or(Value::Undef))
}
fn arr_shift(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(with_arr(it, this, |v| if v.is_empty() { None } else { Some(v.remove(0)) })?.unwrap_or(Value::Undef))
}
fn arr_unshift(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    Ok(Value::Num(with_arr(it, this, |v| {
        for (i, x) in args.iter().enumerate() {
            v.insert(i, x.clone());
        }
        v.len()
    })? as f64))
}
fn rel(n: f64, len: usize, default: usize) -> usize {
    if n.is_nan() {
        return default;
    }
    let l = len as f64;
    (if n < 0.0 { (l + n).max(0.0) } else { n.min(l) }) as usize
}
fn arr_slice(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let s = if matches!(a(args, 0), Value::Undef) { 0 } else { rel(num_arg(it, args, 0), v.len(), 0) };
    let e = if matches!(a(args, 1), Value::Undef) { v.len() } else { rel(num_arg(it, args, 1), v.len(), v.len()) };
    Ok(it.new_array(if s < e { v[s..e].to_vec() } else { Vec::new() }))
}
fn arr_splice(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let len = items(it, this)?.len();
    let s = rel(num_arg(it, args, 0), len, 0);
    let n = if args.len() < 2 { len - s } else { (num_arg(it, args, 1).max(0.0) as usize).min(len - s) };
    let ins: Vec<Value> = args.iter().skip(2).cloned().collect();
    let removed = with_arr(it, this, |v| v.splice(s..s + n, ins).collect::<Vec<_>>())?;
    Ok(it.new_array(removed))
}
fn arr_concat(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut v = items(it, this)?;
    for x in args {
        match items(it, x) {
            Ok(m) => v.extend(m),
            Err(_) => v.push(x.clone()),
        }
    }
    Ok(it.new_array(v))
}
fn arr_join(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let sep = if matches!(a(args, 0), Value::Undef) { ",".to_string() } else { str_arg(it, args, 0)? };
    let mut out = String::new();
    for (i, x) in v.iter().enumerate() {
        if i > 0 {
            out.push_str(&sep);
        }
        if !matches!(x, Value::Undef | Value::Null) {
            out.push_str(&it.to_str(x)?);
        }
    }
    Ok(Value::Str(out.into()))
}
fn arr_index_of(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let x = a(args, 0);
    Ok(Value::Num(v.iter().position(|y| Interp::strict_eq(y, &x)).map_or(-1.0, |i| i as f64)))
}
fn arr_last_index_of(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let x = a(args, 0);
    Ok(Value::Num(v.iter().rposition(|y| Interp::strict_eq(y, &x)).map_or(-1.0, |i| i as f64)))
}
fn arr_includes(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let x = a(args, 0);
    Ok(Value::Bool(v.iter().any(|y| Interp::strict_eq(y, &x) || (matches!((y, &x), (Value::Num(p), Value::Num(q)) if p.is_nan() && q.is_nan())))))
}
fn arr_reverse(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    with_arr(it, this, |v| v.reverse())?;
    Ok(this.clone())
}
fn arr_at(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let n = num_arg(it, args, 0);
    let i = if n < 0.0 { v.len() as f64 + n } else { n };
    Ok(if i >= 0.0 { v.get(i as usize).cloned().unwrap_or(Value::Undef) } else { Value::Undef })
}
fn arr_fill(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let x = a(args, 0);
    with_arr(it, this, |v| v.iter_mut().for_each(|y| *y = x.clone()))?;
    Ok(this.clone())
}
fn flat_into(it: &mut Interp, src: Vec<Value>, depth: f64, out: &mut Vec<Value>) -> Result<(), Value> {
    for x in src {
        if depth >= 1.0 && matches!(&x, Value::Obj(o) if matches!(o.borrow().kind, Kind::Array(_))) {
            let inner = items(it, &x)?;
            flat_into(it, inner, depth - 1.0, out)?;
        } else {
            out.push(x);
        }
    }
    Ok(())
}
fn arr_flat(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let d = match args.first() {
        None | Some(Value::Undef) => 1.0,
        Some(v) => {
            let n = it.to_num(v);
            if n.is_nan() { 0.0 } else { n }
        }
    };
    let src = items(it, this)?;
    let mut out = Vec::new();
    flat_into(it, src, d, &mut out)?;
    Ok(it.new_array(out))
}
/// Chiama `f(elemento, indice, array)`.
fn each(it: &mut Interp, this: &Value, args: &[Value], mut step: impl FnMut(&mut Interp, usize, &Value, Value) -> Result<bool, Value>) -> Result<(), Value> {
    let f = a(args, 0);
    if !Interp::is_callable(&f) {
        return Err(it.err("TypeError", "serve una funzione"));
    }
    for (i, x) in items(it, this)?.iter().enumerate() {
        let r = it.call(&f, a(args, 1), alloc::vec![x.clone(), Value::Num(i as f64), this.clone()])?;
        if !step(it, i, x, r)? {
            break;
        }
    }
    Ok(())
}
fn arr_for_each(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    each(it, this, args, |_, _, _, _| Ok(true))?;
    Ok(Value::Undef)
}
fn arr_map(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut out = Vec::new();
    each(it, this, args, |_, _, _, r| {
        out.push(r);
        Ok(true)
    })?;
    Ok(it.new_array(out))
}
fn arr_filter(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut out = Vec::new();
    each(it, this, args, |_, _, x, r| {
        if Interp::truthy(&r) {
            out.push(x.clone());
        }
        Ok(true)
    })?;
    Ok(it.new_array(out))
}
fn arr_find(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut found = Value::Undef;
    each(it, this, args, |_, _, x, r| {
        if Interp::truthy(&r) {
            found = x.clone();
            return Ok(false);
        }
        Ok(true)
    })?;
    Ok(found)
}
fn arr_find_index(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut found = -1.0;
    each(it, this, args, |_, i, _, r| {
        if Interp::truthy(&r) {
            found = i as f64;
            return Ok(false);
        }
        Ok(true)
    })?;
    Ok(Value::Num(found))
}
fn arr_some(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut f = false;
    each(it, this, args, |_, _, _, r| {
        f = Interp::truthy(&r);
        Ok(!f)
    })?;
    Ok(Value::Bool(f))
}
fn arr_every(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut all = true;
    each(it, this, args, |_, _, _, r| {
        all = Interp::truthy(&r);
        Ok(all)
    })?;
    Ok(Value::Bool(all))
}
fn reduce(it: &mut Interp, this: &Value, args: &[Value], rev: bool) -> Res {
    let f = a(args, 0);
    let mut v = items(it, this)?;
    let n = v.len();
    let idx: Vec<usize> = if rev { (0..n).rev().collect() } else { (0..n).collect() };
    if rev {
        v.reverse();
        v.reverse();
    }
    let mut it_idx = idx.into_iter();
    let mut acc = if args.len() > 1 {
        a(args, 1)
    } else {
        match it_idx.next() {
            Some(i) => v[i].clone(),
            None => return Err(it.err("TypeError", "reduce di un array vuoto senza valore iniziale")),
        }
    };
    for i in it_idx {
        acc = it.call(&f, Value::Undef, alloc::vec![acc, v[i].clone(), Value::Num(i as f64), this.clone()])?;
    }
    Ok(acc)
}
fn arr_reduce(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    reduce(it, this, args, false)
}
fn arr_reduce_right(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    reduce(it, this, args, true)
}
fn compare(it: &mut Interp, x: &Value, y: &Value, cmp: &Value) -> Result<f64, Value> {
    match (x, y) {
        (Value::Undef, Value::Undef) => return Ok(0.0),
        (Value::Undef, _) => return Ok(1.0),
        (_, Value::Undef) => return Ok(-1.0),
        _ => {}
    }
    if Interp::is_callable(cmp) {
        let r = it.call(cmp, Value::Undef, alloc::vec![x.clone(), y.clone()])?;
        return Ok(it.to_num(&r));
    }
    let (p, q) = (it.to_str(x)?, it.to_str(y)?);
    Ok(match p.cmp(&q) {
        core::cmp::Ordering::Less => -1.0,
        core::cmp::Ordering::Equal => 0.0,
        core::cmp::Ordering::Greater => 1.0,
    })
}
fn merge_sort(it: &mut Interp, v: Vec<Value>, cmp: &Value) -> Result<Vec<Value>, Value> {
    if v.len() <= 1 {
        return Ok(v);
    }
    let mid = v.len() / 2;
    let l = merge_sort(it, v[..mid].to_vec(), cmp)?;
    let r = merge_sort(it, v[mid..].to_vec(), cmp)?;
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::with_capacity(v.len());
    while i < l.len() && j < r.len() {
        if compare(it, &l[i], &r[j], cmp)? <= 0.0 {
            out.push(l[i].clone());
            i += 1;
        } else {
            out.push(r[j].clone());
            j += 1;
        }
    }
    out.extend_from_slice(&l[i..]);
    out.extend_from_slice(&r[j..]);
    Ok(out)
}
fn arr_sort(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let v = items(it, this)?;
    let sorted = merge_sort(it, v, &a(args, 0))?;
    with_arr(it, this, |v| *v = sorted)?;
    Ok(this.clone())
}

// ---- String ----
fn ts(it: &mut Interp, this: &Value) -> Result<String, Value> {
    it.to_str(this)
}
fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}
fn sub(c: &[char], s: usize, e: usize) -> Value {
    Value::Str(c[s.min(c.len())..e.min(c.len()).max(s.min(c.len()))].iter().collect::<String>().into())
}
/// `this` è l'oggetto appena creato da `new` con quel prototipo? Allora diventa il wrapper di `prim`.
fn wrap(it: &mut Interp, this: &Value, proto: &super::ObjRef, prim: Value) -> Res {
    if let Value::Obj(o) = this {
        let fresh = matches!(o.borrow().kind, Kind::Plain) && o.borrow().props.is_empty() && o.borrow().proto.as_ref().is_some_and(|p| Rc::ptr_eq(p, proto));
        if fresh {
            o.borrow_mut().props.push(("__prim".into(), prim));
            return Ok(this.clone());
        }
    }
    let _ = it;
    Ok(prim)
}
/// Valore primitivo di `this` (primitivo o wrapper) del tipo voluto: 0 numero, 1 stringa, 2 booleano.
fn this_prim(it: &mut Interp, this: &Value, ty: u8) -> Res {
    let ok = |v: &Value| matches!((v, ty), (Value::Num(_), 0) | (Value::Str(_), 1) | (Value::Bool(_), 2));
    if ok(this) {
        return Ok(this.clone());
    }
    if let Value::Obj(o) = this {
        let p = o.borrow().props.iter().find(|p| &*p.0 == "__prim").map(|p| p.1.clone());
        if let Some(p) = p.filter(|p| ok(p)) {
            return Ok(p);
        }
    }
    Err(it.err("TypeError", "metodo chiamato su un oggetto del tipo sbagliato"))
}
fn str_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    if let [Value::Str(s)] = args {
        if s.starts_with("@@") {
            return Ok(Value::Str(format!("Symbol({})", super::sym_desc(s)).into()));
        }
    }
    let s = Value::Str(if args.is_empty() { String::new() } else { str_arg(it, args, 0)? }.into());
    let p = it.protos.string.clone();
    wrap(it, this, &p, s)
}
fn str_value_of(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    this_prim(it, this, 1)
}
fn str_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    match this_prim(it, this, 1)? {
        Value::Str(s) if s.starts_with("@@") => Ok(Value::Str(format!("Symbol({})", super::sym_desc(&s)).into())),
        v => Ok(v),
    }
}
fn num_value_of(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    this_prim(it, this, 0)
}
fn bool_value_of(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    this_prim(it, this, 2)
}
fn str_char_at(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let c = chars(&ts(it, this)?);
    let i = num_arg(it, args, 0);
    let i = if i.is_nan() { 0.0 } else { i };
    Ok(if i >= 0.0 { sub(&c, i as usize, i as usize + 1) } else { Interp::str("") })
}
fn str_char_code(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let c = chars(&ts(it, this)?);
    let i = num_arg(it, args, 0);
    let i = if i.is_nan() { 0.0 } else { i };
    Ok(Value::Num(if i >= 0.0 { c.get(i as usize).map_or(f64::NAN, |c| *c as u32 as f64) } else { f64::NAN }))
}
fn str_from_char_code(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let s: String = args.iter().map(|x| char::from_u32(it.to_num(x) as u32).unwrap_or('\u{fffd}')).collect();
    Ok(Value::Str(s.into()))
}
fn find_from(c: &[char], pat: &[char], from: usize) -> Option<usize> {
    (from..=c.len().checked_sub(pat.len())?).find(|&i| c[i..i + pat.len()] == *pat)
}
fn str_index_of(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (c, p) = (chars(&ts(it, this)?), chars(&str_arg(it, args, 0)?));
    let from = if args.len() > 1 { num_arg(it, args, 1).max(0.0) as usize } else { 0 };
    Ok(Value::Num(find_from(&c, &p, from).map_or(-1.0, |i| i as f64)))
}
fn str_last_index_of(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (c, p) = (chars(&ts(it, this)?), chars(&str_arg(it, args, 0)?));
    Ok(Value::Num((0..=c.len().saturating_sub(p.len())).rev().find(|&i| c.len() >= p.len() && c[i..i + p.len()] == *p).map_or(-1.0, |i| i as f64)))
}
fn str_includes(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (s, p) = (ts(it, this)?, str_arg(it, args, 0)?);
    Ok(Value::Bool(s.contains(p.as_str())))
}
fn str_starts(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (s, p) = (ts(it, this)?, str_arg(it, args, 0)?);
    Ok(Value::Bool(s.starts_with(p.as_str())))
}
fn str_ends(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (s, p) = (ts(it, this)?, str_arg(it, args, 0)?);
    Ok(Value::Bool(s.ends_with(p.as_str())))
}
fn str_slice(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let c = chars(&ts(it, this)?);
    let s = if matches!(a(args, 0), Value::Undef) { 0 } else { rel(num_arg(it, args, 0), c.len(), 0) };
    let e = if matches!(a(args, 1), Value::Undef) { c.len() } else { rel(num_arg(it, args, 1), c.len(), c.len()) };
    Ok(sub(&c, s, e))
}
fn str_substring(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let c = chars(&ts(it, this)?);
    let clamp = |n: f64| if n.is_nan() { 0 } else { n.max(0.0).min(c.len() as f64) as usize };
    let s = clamp(num_arg(it, args, 0));
    let e = if matches!(a(args, 1), Value::Undef) { c.len() } else { clamp(num_arg(it, args, 1)) };
    Ok(sub(&c, s.min(e), s.max(e)))
}
fn str_substr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let c = chars(&ts(it, this)?);
    let s = rel(num_arg(it, args, 0), c.len(), 0);
    let n = if matches!(a(args, 1), Value::Undef) { c.len() } else { num_arg(it, args, 1).max(0.0) as usize };
    Ok(sub(&c, s, s.saturating_add(n)))
}
fn str_upper(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Str(ts(it, this)?.to_uppercase().into()))
}
fn str_lower(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Str(ts(it, this)?.to_lowercase().into()))
}
fn str_trim(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Str(ts(it, this)?.trim().into()))
}
fn str_trim_start(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Str(ts(it, this)?.trim_start().into()))
}
fn str_trim_end(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Str(ts(it, this)?.trim_end().into()))
}
fn str_repeat(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = ts(it, this)?;
    let n = num_arg(it, args, 0);
    if !(0.0..1e6).contains(&n) || s.len() as f64 * n > 1e7 {
        return Err(it.err("RangeError", "repeat: conteggio non valido"));
    }
    Ok(Value::Str(s.repeat(n as usize).into()))
}
fn pad(it: &mut Interp, this: &Value, args: &[Value], start: bool) -> Res {
    let s = ts(it, this)?;
    let n = num_arg(it, args, 0).max(0.0).min(1e6) as usize;
    let f = if matches!(a(args, 1), Value::Undef) { " ".to_string() } else { str_arg(it, args, 1)? };
    let len = s.chars().count();
    if len >= n || f.is_empty() {
        return Ok(Value::Str(s.into()));
    }
    let fill: String = f.chars().cycle().take(n - len).collect();
    Ok(Value::Str(if start { fill + &s } else { s + &fill }.into()))
}
fn str_pad_start(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    pad(it, this, args, true)
}
fn str_pad_end(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    pad(it, this, args, false)
}
fn str_concat(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let mut s = ts(it, this)?;
    for x in args {
        s.push_str(&it.to_str(x)?);
    }
    Ok(Value::Str(s.into()))
}
pub(super) fn str_split(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = ts(it, this)?;
    let limit = if matches!(a(args, 1), Value::Undef) { usize::MAX } else { num_arg(it, args, 1) as usize };
    let parts: Vec<Value> = match a(args, 0) {
        Value::Undef => alloc::vec![Value::Str(s.into())],
        sep => {
            let sep = it.to_str(&sep)?;
            if sep.is_empty() {
                s.chars().map(|c| Value::Str(c.to_string().into())).collect()
            } else {
                s.split(sep.as_str()).map(|p| Value::Str(p.into())).collect()
            }
        }
    };
    Ok(it.new_array(parts.into_iter().take(limit).collect()))
}
fn replace(it: &mut Interp, this: &Value, args: &[Value], all: bool) -> Res {
    let s = ts(it, this)?;
    if matches!(a(args, 0), Value::Obj(_)) {
        return Err(it.err("TypeError", "le espressioni regolari non sono ancora supportate"));
    }
    let pat = str_arg(it, args, 0)?;
    let rep = a(args, 1);
    let mut out = String::new();
    let mut rest = s.as_str();
    let mut pos = 0usize;
    while let Some(i) = rest.find(pat.as_str()) {
        out.push_str(&rest[..i]);
        if Interp::is_callable(&rep) {
            let r = it.call(&rep, Value::Undef, alloc::vec![Value::Str(pat.as_str().into()), Value::Num((pos + s[..0].len()) as f64)])?;
            out.push_str(&it.to_str(&r)?);
        } else {
            out.push_str(&it.to_str(&rep)?);
        }
        let step = i + pat.len();
        pos += step;
        if pat.is_empty() {
            match rest.chars().next() {
                Some(c) => {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
                None => {
                    rest = "";
                    break;
                }
            }
            if !all {
                break;
            }
            continue;
        }
        rest = &rest[step..];
        if !all {
            break;
        }
    }
    out.push_str(rest);
    Ok(Value::Str(out.into()))
}
pub(super) fn str_replace(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    replace(it, this, args, false)
}
pub(super) fn str_replace_all(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    replace(it, this, args, true)
}
fn str_locale_cmp(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (x, y) = (ts(it, this)?, str_arg(it, args, 0)?);
    Ok(Value::Num(match x.cmp(&y) {
        core::cmp::Ordering::Less => -1.0,
        core::cmp::Ordering::Equal => 0.0,
        core::cmp::Ordering::Greater => 1.0,
    }))
}

// ---- Number / globali ----
fn num_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let n = if args.is_empty() { 0.0 } else { it.to_numeric(&args[0])? };
    let p = it.protos.number.clone();
    wrap(it, this, &p, Value::Num(n))
}
fn bool_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let p = it.protos.boolean.clone();
    wrap(it, this, &p, Value::Bool(Interp::truthy(&a(args, 0))))
}
fn parse_float(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let s = str_arg(it, args, 0)?;
    let t = s.trim_start();
    let mut best = f64::NAN;
    for (i, c) in t.char_indices() {
        if !(c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E')) {
            break;
        }
        if let Ok(v) = t[..i + c.len_utf8()].parse::<f64>() {
            best = v;
        }
    }
    if t.starts_with("Infinity") {
        return Ok(Value::Num(f64::INFINITY));
    }
    Ok(Value::Num(best))
}
fn parse_int(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let s = str_arg(it, args, 0)?;
    let mut t = s.trim();
    let mut radix = if matches!(a(args, 1), Value::Undef) { 0 } else { super::to_i32(num_arg(it, args, 1)) as u32 };
    let neg = t.starts_with('-');
    t = t.trim_start_matches(['-', '+']);
    if (radix == 0 || radix == 16) && (t.starts_with("0x") || t.starts_with("0X")) {
        t = &t[2..];
        radix = 16;
    }
    if radix == 0 {
        radix = 10;
    }
    if !(2..=36).contains(&radix) {
        return Ok(Value::Num(f64::NAN));
    }
    let mut v = 0f64;
    let mut any = false;
    for c in t.chars() {
        match c.to_digit(radix) {
            Some(d) => {
                v = v * radix as f64 + d as f64;
                any = true;
            }
            None => break,
        }
    }
    Ok(Value::Num(if !any { f64::NAN } else if neg { -v } else { v }))
}
fn is_nan(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(num_arg(it, args, 0).is_nan()))
}
fn is_finite(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(num_arg(it, args, 0).is_finite()))
}
fn num_is_safe_integer(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(matches!(a(args, 0), Value::Num(n) if n.is_finite() && n == floor(n) && n.abs() <= 9007199254740991.0)))
}
fn num_is_integer(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(matches!(a(args, 0), Value::Num(n) if n.is_finite() && n == floor(n))))
}
fn num_is_nan(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(matches!(a(args, 0), Value::Num(n) if n.is_nan())))
}
fn num_to_string(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let n = match this_prim(it, this, 0)? {
        Value::Num(n) => n,
        _ => 0.0,
    };
    let radix = if matches!(a(args, 0), Value::Undef) { 10 } else { num_arg(it, args, 0) as u32 };
    if radix == 10 || !(2..=36).contains(&radix) || !n.is_finite() || n != floor(n) {
        return Ok(Value::Str(num_str(n).into()));
    }
    let mut v = n.abs() as u64;
    let mut out = Vec::new();
    while v > 0 || out.is_empty() {
        out.push(core::char::from_digit((v % radix as u64) as u32, radix).unwrap_or('0'));
        v /= radix as u64;
    }
    if n < 0.0 {
        out.push('-');
    }
    out.reverse();
    Ok(Value::Str(out.into_iter().collect::<String>().into()))
}
fn num_to_fixed(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let n = it.to_num(this);
    let d = num_arg(it, args, 0);
    let d = if d.is_nan() { 0 } else { d.clamp(0.0, 100.0) as usize };
    if !n.is_finite() {
        return Ok(Value::Str(num_str(n).into()));
    }
    if n.abs() >= 1e21 {
        return Ok(Value::Str(num_str(n).into()));
    }
    // cifre esatte con 30 decimali in più, poi arrotondamento «a metà verso l'alto»
    let hi = format!("{:.*}", d + 30, n.abs());
    let (ip, fp) = hi.split_once('.').unwrap_or((&hi, ""));
    let mut digits: Vec<u8> = ip.bytes().chain(fp.bytes().take(d)).collect();
    if fp.as_bytes().get(d).is_some_and(|c| *c >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let il = digits.len() - d;
    let mut out = String::new();
    if n < 0.0 {
        out.push('-');
    }
    out.push_str(&String::from_utf8_lossy(&digits[..il]));
    if d > 0 {
        out.push('.');
        out.push_str(&String::from_utf8_lossy(&digits[il..]));
    }
    Ok(Value::Str(out.into()))
}
fn bool_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let b = this_prim(it, this, 2)?;
    Ok(Value::Str(it.to_str(&b)?.into()))
}

// ---- Math ----
macro_rules! math1 {
    ($name:ident, $f:expr) => {
        fn $name(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
            let x = num_arg(it, args, 0);
            let f: fn(f64) -> f64 = $f;
            Ok(Value::Num(f(x)))
        }
    };
}
math1!(m_floor, floor);
math1!(m_ceil, |x| -floor(-x));
math1!(m_round, |x| floor(x + 0.5));
math1!(m_trunc, |x| if x < 0.0 { -floor(-x) } else { floor(x) });
math1!(m_abs, |x| if x < 0.0 { -x } else { x });
math1!(m_sqrt, sqrt);
math1!(m_sin, sin);
math1!(m_cos, |x| sin(x + 1.570_796_326_794_896_6));
math1!(m_sign, |x| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x });
fn m_min(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let mut r = f64::INFINITY;
    for x in args {
        let n = it.to_num(x);
        if n.is_nan() {
            return Ok(Value::Num(n));
        }
        r = r.min(n);
    }
    Ok(Value::Num(r))
}
fn m_max(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let mut r = f64::NEG_INFINITY;
    for x in args {
        let n = it.to_num(x);
        if n.is_nan() {
            return Ok(Value::Num(n));
        }
        r = r.max(n);
    }
    Ok(Value::Num(r))
}
fn m_pow(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Num(pow(num_arg(it, args, 0), num_arg(it, args, 1))))
}
fn m_random(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    it.rng ^= it.rng << 13;
    it.rng ^= it.rng >> 7;
    it.rng ^= it.rng << 17;
    Ok(Value::Num((it.rng >> 11) as f64 / (1u64 << 53) as f64))
}

// ---- console, timer, errori ----
fn console_log(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let parts: Vec<String> = args.iter().map(|x| it.show(x)).collect();
    it.log.push(parts.join(" "));
    Ok(Value::Undef)
}
fn set_timeout(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let f = a(args, 0);
    if !Interp::is_callable(&f) {
        return Err(it.err("TypeError", "setTimeout richiede una funzione"));
    }
    let d = num_arg(it, args, 1);
    let d = if d.is_nan() || d < 0.0 { 0.0 } else { d.min(1e12) };
    it.next_timer += 1;
    let id = it.next_timer;
    it.timers.push((it.vclock + d, id, f, args.iter().skip(2).cloned().collect()));
    Ok(Value::Num(id as f64))
}
fn clear_timeout(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let id = num_arg(it, args, 0);
    it.timers.retain(|t| t.1 as f64 != id);
    Ok(Value::Undef)
}
macro_rules! errctor {
    ($f:ident, $n:expr) => {
        fn $f(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
            let m = if matches!(a(args, 0), Value::Undef) { String::new() } else { str_arg(it, args, 0)? };
            let e = it.err($n, &m);
            if let Value::Obj(opts) = a(args, 1) {
                if super::props::has_own_prop(&opts, "cause") {
                    let c = it.get(&a(args, 1), "cause")?;
                    if let Value::Obj(eo) = &e {
                        eo.borrow_mut().props.push(("cause".into(), c));
                        eo.borrow_mut().set_attr("cause", super::props::NE);
                    }
                }
            }
            Ok(e)
        }
    };
}
errctor!(error_ctor, "Error");
errctor!(eval_error, "EvalError");
errctor!(uri_error, "URIError");
errctor!(type_error, "TypeError");
errctor!(range_error, "RangeError");
errctor!(reference_error, "ReferenceError");
errctor!(syntax_error, "SyntaxError");

// ---- JSON ----
fn json_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
/// Contesto di `JSON.stringify`: funzione o lista di chiavi del replacer, rientro e pila (cicli).
struct Ser {
    rep: Option<Value>,
    allow: Option<Vec<Rc<str>>>,
    ind: String,
    stack: Vec<super::ObjRef>,
}
fn json_str(it: &mut Interp, holder: &Value, key: &str, v: Value, cx: &mut Ser, cur: &str) -> Result<Option<String>, Value> {
    let mut v = v;
    if matches!(v, Value::Obj(_)) {
        let tj = it.get(&v, "toJSON")?;
        if Interp::is_callable(&tj) {
            v = it.call(&tj, v.clone(), alloc::vec![Value::Str(key.into())])?;
        }
    }
    if let Some(r) = cx.rep.clone() {
        v = it.call(&r, holder.clone(), alloc::vec![Value::Str(key.into()), v])?;
    }
    // wrapper -> primitivo
    if let Value::Obj(o) = &v {
        let pr = o.borrow().props.iter().find(|p| &*p.0 == "__prim").map(|p| p.1.clone());
        if let Some(p) = pr {
            v = match p {
                Value::Num(_) => Value::Num(it.to_numeric(&v)?),
                Value::Str(_) => Value::Str(it.to_str(&v)?.into()),
                p => p,
            };
        }
    }
    Ok(match &v {
        Value::Undef => None,
        Value::Null => Some("null".into()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Num(n) => Some(if n.is_finite() { num_str(*n) } else { "null".into() }),
        Value::Str(s) if s.starts_with("@@") => None,
        Value::Str(s) => Some(json_quote(s)),
        Value::Obj(o) => {
            if Interp::is_callable(&v) {
                return Ok(None);
            }
            if cx.stack.iter().any(|x| Rc::ptr_eq(x, o)) {
                return Err(it.err("TypeError", "Converting circular structure to JSON"));
            }
            if cx.stack.len() > 200 {
                return Err(it.err("RangeError", "JSON troppo annidato"));
            }
            cx.stack.push(o.clone());
            let ind = cx.ind.clone();
            let inner = format!("{cur}{ind}");
            let (nl, sep) = if ind.is_empty() { (String::new(), String::from(",")) } else { (format!("\n{inner}"), format!(",\n{inner}")) };
            let close = if ind.is_empty() { String::new() } else { format!("\n{cur}") };
            let is_arr = matches!(o.borrow().kind, Kind::Array(_));
            let r = if is_arr {
                let mut parts = Vec::new();
                for (i, x) in items(it, &v)?.into_iter().enumerate() {
                    parts.push(json_str(it, &v, &i.to_string(), x, cx, &inner)?.unwrap_or_else(|| "null".into()));
                }
                if parts.is_empty() { "[]".into() } else { format!("[{nl}{}{close}]", parts.join(&sep)) }
            } else {
                let keys = match &cx.allow {
                    Some(a) => a.clone(),
                    None => it.own_keys(o),
                };
                let mut parts = Vec::new();
                for k in keys {
                    let x = it.get(&v, &k)?;
                    if let Some(s) = json_str(it, &v, &k, x, cx, &inner)? {
                        parts.push(format!("{}:{}{s}", json_quote(&k), if ind.is_empty() { "" } else { " " }));
                    }
                }
                if parts.is_empty() { "{}".into() } else { format!("{{{nl}{}{close}}}", parts.join(&sep)) }
            };
            cx.stack.pop();
            Some(r)
        }
    })
}
fn json_stringify(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let mut sp = a(args, 2);
    if let Value::Obj(o) = &sp {
        let pr = o.borrow().props.iter().find(|p| &*p.0 == "__prim").map(|p| p.1.clone());
        sp = match pr {
            Some(Value::Num(_)) => Value::Num(it.to_numeric(&sp)?),
            Some(Value::Str(_)) => Value::Str(it.to_str(&sp)?.into()),
            _ => sp,
        };
    }
    let ind = match sp {
        Value::Num(n) => " ".repeat(if n.is_nan() { 0.0 } else { n.clamp(0.0, 10.0) } as usize),
        Value::Str(s) => s.chars().take(10).collect(),
        _ => String::new(),
    };
    let r = a(args, 1);
    let (rep, allow) = match &r {
        r if Interp::is_callable(r) => (Some(r.clone()), None),
        Value::Obj(o) if matches!(o.borrow().kind, Kind::Array(_)) => {
            let mut l: Vec<Rc<str>> = Vec::new();
            for x in items(it, &r)? {
                let k: Option<Rc<str>> = match &x {
                    Value::Str(s) => Some(s.clone()),
                    Value::Num(_) => Some(it.to_str(&x)?.into()),
                    Value::Obj(o) if o.borrow().props.iter().any(|p| &*p.0 == "__prim") => Some(it.to_str(&x)?.into()),
                    _ => None,
                };
                if let Some(k) = k {
                    if !l.contains(&k) {
                        l.push(k);
                    }
                }
            }
            (None, Some(l))
        }
        _ => (None, None),
    };
    let mut cx = Ser { rep, allow, ind, stack: Vec::new() };
    let holder = it.new_obj();
    let v = a(args, 0);
    it.put(&holder, "", v.clone())?;
    Ok(json_str(it, &holder, "", v, &mut cx, "")?.map_or(Value::Undef, |s| Value::Str(s.into())))
}
struct J<'a> {
    c: &'a [char],
    i: usize,
}
impl J<'_> {
    fn ws(&mut self) {
        while self.c.get(self.i).is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
            self.i += 1;
        }
    }
    fn lit(&mut self, w: &str) -> bool {
        let n = w.chars().count();
        if self.c.len() >= self.i + n && self.c[self.i..self.i + n].iter().copied().eq(w.chars()) {
            self.i += n;
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut s = String::new();
        loop {
            let c = *self.c.get(self.i).ok_or("stringa non chiusa")?;
            self.i += 1;
            match c {
                '"' => return Ok(s),
                '\\' => {
                    let e = *self.c.get(self.i).ok_or("escape incompleto")?;
                    self.i += 1;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'b' => s.push('\u{8}'),
                        'f' => s.push('\u{c}'),
                        '"' | '\\' | '/' => s.push(e),
                        'u' => {
                            let h: String = self.c.get(self.i..self.i + 4).ok_or("\\u incompleto")?.iter().collect();
                            self.i += 4;
                            s.push(char::from_u32(u32::from_str_radix(&h, 16).map_err(|_| "\\u non valido")?).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err("escape non valido".into()),
                    }
                }
                c if (c as u32) < 0x20 => return Err("carattere di controllo nella stringa".into()),
                c => s.push(c),
            }
        }
    }
    fn value(&mut self, it: &mut Interp, depth: u32) -> Result<Value, String> {
        if depth > 200 {
            return Err("JSON troppo annidato".into());
        }
        self.ws();
        match self.c.get(self.i).copied().ok_or("JSON incompleto")? {
            '{' => {
                self.i += 1;
                let o = it.new_obj();
                self.ws();
                if self.c.get(self.i) == Some(&'}') {
                    self.i += 1;
                    return Ok(o);
                }
                loop {
                    self.ws();
                    if self.c.get(self.i) != Some(&'"') {
                        return Err("chiave attesa".into());
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.c.get(self.i) != Some(&':') {
                        return Err("`:` atteso".into());
                    }
                    self.i += 1;
                    let v = self.value(it, depth + 1)?;
                    let _ = it.put(&o, &k, v);
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => self.i += 1,
                        Some('}') => {
                            self.i += 1;
                            return Ok(o);
                        }
                        _ => return Err("`,` o `}` atteso".into()),
                    }
                }
            }
            '[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.c.get(self.i) == Some(&']') {
                    self.i += 1;
                    return Ok(it.new_array(v));
                }
                loop {
                    v.push(self.value(it, depth + 1)?);
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => self.i += 1,
                        Some(']') => {
                            self.i += 1;
                            return Ok(it.new_array(v));
                        }
                        _ => return Err("`,` o `]` atteso".into()),
                    }
                }
            }
            '"' => Ok(Value::Str(self.string()?.into())),
            _ if self.lit("true") => Ok(Value::Bool(true)),
            _ if self.lit("false") => Ok(Value::Bool(false)),
            _ if self.lit("null") => Ok(Value::Null),
            _ => {
                let s = self.i;
                let digits = |j: &mut J| {
                    let st = j.i;
                    while j.c.get(j.i).is_some_and(|c| c.is_ascii_digit()) {
                        j.i += 1;
                    }
                    j.i > st
                };
                if self.c.get(self.i) == Some(&'-') {
                    self.i += 1;
                }
                let ok = if self.c.get(self.i) == Some(&'0') {
                    self.i += 1;
                    true
                } else {
                    digits(self)
                };
                let mut ok = ok;
                if ok && self.c.get(self.i) == Some(&'.') {
                    self.i += 1;
                    ok = digits(self);
                }
                if ok && matches!(self.c.get(self.i), Some('e' | 'E')) {
                    self.i += 1;
                    if matches!(self.c.get(self.i), Some('+' | '-')) {
                        self.i += 1;
                    }
                    ok = digits(self);
                }
                let t: String = self.c[s..self.i].iter().collect();
                if !ok {
                    return Err(format!("carattere inatteso a {s}"));
                }
                t.parse::<f64>().map(Value::Num).map_err(|_| format!("carattere inatteso a {s}"))
            }
        }
    }
}
fn json_revive(it: &mut Interp, holder: &Value, key: &str, rv: &Value) -> Res {
    let v = it.get(holder, key)?;
    if let Value::Obj(o) = &v {
        let keys = if matches!(o.borrow().kind, Kind::Array(_)) { (0..items(it, &v)?.len()).map(|i| Rc::from(i.to_string().as_str())).collect() } else { it.own_keys(o) };
        for k in keys {
            let nv = json_revive(it, &v, &k, rv)?;
            if matches!(nv, Value::Undef) {
                super::props::delete(o, &k);
            } else {
                it.put(&v, &k, nv)?;
            }
        }
    }
    it.call(rv, holder.clone(), alloc::vec![Value::Str(key.into()), v])
}
pub(crate) fn json_parse(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let s: Vec<char> = str_arg(it, args, 0)?.chars().collect();
    let mut j = J { c: &s, i: 0 };
    let r = j.value(it, 0);
    j.ws();
    let v = match r {
        Ok(v) if j.i >= s.len() => v,
        Ok(_) => return Err(it.err("SyntaxError", "JSON: testo dopo il valore")),
        Err(e) => return Err(it.err("SyntaxError", &format!("JSON: {e}"))),
    };
    let rv = a(args, 1);
    if Interp::is_callable(&rv) {
        let root = it.new_obj();
        it.put(&root, "", v)?;
        return json_revive(it, &root, "", &rv);
    }
    Ok(v)
}

pub fn install(it: &mut Interp) {
    let g = |it: &mut Interp, n: &str, v: Value| it.global.declare(n, v, true);
    let obj_p = Value::Obj(it.protos.object.clone());
    let fn_p = Value::Obj(it.protos.function.clone());
    let arr_p = Value::Obj(it.protos.array.clone());
    let str_p = Value::Obj(it.protos.string.clone());
    let num_p = Value::Obj(it.protos.number.clone());
    let bool_p = Value::Obj(it.protos.boolean.clone());
    let _ = proto_of(it, &obj_p);

    // costruttore con prototipo
    let ctor = |it: &mut Interp, name: &str, f: Native, proto: &Value| -> Value {
        let c = it.make_fn(f);
        let _ = it.put(&c, "prototype", proto.clone());
        let _ = it.put(proto, "constructor", c.clone());
        it.global.declare(name, c.clone(), true);
        c
    };

    let o = ctor(it, "Object", object_ctor, &obj_p);
    for (n, f) in [("keys", obj_keys as Native), ("values", obj_values), ("entries", obj_entries), ("assign", obj_assign), ("freeze", obj_freeze), ("seal", obj_freeze), ("create", obj_create), ("getPrototypeOf", obj_get_proto), ("fromEntries", obj_from_entries), ("defineProperty", obj_define), ("hasOwn", obj_has_own)] {
        def(it, &o, n, f);
    }
    def(it, &obj_p, "hasOwnProperty", has_own);
    def(it, &obj_p, "toString", obj_to_string);

    ctor(it, "Function", function_ctor, &fn_p);
    def(it, &fn_p, "toString", fn_to_string);
    def(it, &fn_p, "call", fn_call);
    def(it, &fn_p, "apply", fn_apply);
    def(it, &fn_p, "bind", fn_bind);

    let ar = ctor(it, "Array", array_ctor, &arr_p);
    def(it, &ar, "isArray", array_is);
    def(it, &ar, "of", array_of);
    def(it, &ar, "from", array_from);
    for (n, f) in [
        ("push", arr_push as Native), ("pop", arr_pop), ("shift", arr_shift), ("unshift", arr_unshift), ("slice", arr_slice), ("splice", arr_splice), ("concat", arr_concat), ("join", arr_join),
        ("indexOf", arr_index_of), ("lastIndexOf", arr_last_index_of), ("includes", arr_includes), ("reverse", arr_reverse), ("at", arr_at), ("fill", arr_fill), ("flat", arr_flat),
        ("forEach", arr_for_each), ("map", arr_map), ("filter", arr_filter), ("find", arr_find), ("findIndex", arr_find_index), ("some", arr_some), ("every", arr_every),
        ("reduce", arr_reduce), ("reduceRight", arr_reduce_right), ("sort", arr_sort),
    ] {
        def(it, &arr_p, n, f);
    }

    let s = ctor(it, "String", str_ctor, &str_p);
    def(it, &s, "fromCharCode", str_from_char_code);
    for (n, f) in [
        ("charAt", str_char_at as Native), ("charCodeAt", str_char_code), ("codePointAt", str_char_code), ("indexOf", str_index_of), ("lastIndexOf", str_last_index_of), ("includes", str_includes),
        ("startsWith", str_starts), ("endsWith", str_ends), ("slice", str_slice), ("substring", str_substring), ("substr", str_substr), ("toUpperCase", str_upper), ("toLowerCase", str_lower),
        ("trim", str_trim), ("trimStart", str_trim_start), ("trimEnd", str_trim_end), ("repeat", str_repeat), ("padStart", str_pad_start), ("padEnd", str_pad_end), ("concat", str_concat),
        ("split", str_split), ("replace", str_replace), ("replaceAll", str_replace_all), ("localeCompare", str_locale_cmp), ("toString", str_to_string), ("valueOf", str_value_of), ("at", str_char_at),
    ] {
        def(it, &str_p, n, f);
    }

    let n = ctor(it, "Number", num_ctor, &num_p);
    def(it, &n, "isInteger", num_is_integer);
    def(it, &n, "isSafeInteger", num_is_safe_integer);
    def(it, &n, "isNaN", num_is_nan);
    def(it, &n, "isFinite", num_is_finite_strict);
    def(it, &n, "parseFloat", parse_float);
    def(it, &n, "parseInt", parse_int);
    for (k, v) in [("MAX_SAFE_INTEGER", 9007199254740991.0), ("MIN_SAFE_INTEGER", -9007199254740991.0), ("EPSILON", f64::EPSILON), ("MAX_VALUE", f64::MAX), ("POSITIVE_INFINITY", f64::INFINITY), ("NEGATIVE_INFINITY", f64::NEG_INFINITY), ("NaN", f64::NAN)] {
        let _ = it.put(&n, k, Value::Num(v));
    }
    def(it, &num_p, "toString", num_to_string);
    def(it, &num_p, "toFixed", num_to_fixed);
    def(it, &num_p, "valueOf", num_value_of);
    ctor(it, "Boolean", bool_ctor, &bool_p);
    def(it, &bool_p, "toString", bool_to_string);
    def(it, &bool_p, "valueOf", bool_value_of);
    def(it, &str_p, "valueOf", str_value_of);

    let m = it.new_obj();
    for (k, f) in [("floor", m_floor as Native), ("ceil", m_ceil), ("round", m_round), ("trunc", m_trunc), ("abs", m_abs), ("sqrt", m_sqrt), ("sin", m_sin), ("cos", m_cos), ("sign", m_sign), ("min", m_min), ("max", m_max), ("pow", m_pow), ("random", m_random)] {
        def(it, &m, k, f);
    }
    let _ = it.put(&m, "PI", Value::Num(core::f64::consts::PI));
    let _ = it.put(&m, "E", Value::Num(core::f64::consts::E));
    g(it, "Math", m);

    let j = it.new_obj();
    def(it, &j, "stringify", json_stringify);
    def(it, &j, "parse", json_parse);
    g(it, "JSON", j);

    let c = it.new_obj();
    for k in ["log", "info", "warn", "error", "debug"] {
        def(it, &c, k, console_log);
    }
    g(it, "console", c);

    for (k, f) in [("parseInt", parse_int as Native), ("parseFloat", parse_float), ("isNaN", is_nan), ("isFinite", is_finite), ("setTimeout", set_timeout), ("clearTimeout", clear_timeout)] {
        let fv = it.make_fn(f);
        g(it, k, fv);
    }
    g(it, "NaN", Value::Num(f64::NAN));
    g(it, "Infinity", Value::Num(f64::INFINITY));
    g(it, "undefined", Value::Undef);

    // errori: ognuno con il suo prototipo, tutti figli di Error.prototype
    let ep = it.new_obj();
    if let Value::Obj(e) = &ep {
        e.borrow_mut().proto = Some(it.protos.object.clone());
    }
    for (name, f) in [("Error", error_ctor as Native), ("TypeError", type_error), ("RangeError", range_error), ("ReferenceError", reference_error), ("SyntaxError", syntax_error), ("EvalError", eval_error), ("URIError", uri_error)] {
        let p = if name == "Error" {
            ep.clone()
        } else {
            let p = it.new_obj();
            if let (Value::Obj(po), Value::Obj(e)) = (&p, &ep) {
                po.borrow_mut().proto = Some(e.clone());
            }
            p
        };
        let _ = it.put(&p, "name", Interp::str(name));
        let _ = it.put(&p, "message", Interp::str(""));
        if name == "Error" {
            def(it, &p, "toString", error_to_string);
        }
        ctor(it, name, f, &p);
    }
    let _ = Rc::new(0);
}
fn num_is_finite_strict(_: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    Ok(Value::Bool(matches!(a(args, 0), Value::Num(n) if n.is_finite())))
}
#[allow(dead_code)]
fn _s(s: &str) -> f64 {
    str_num(s)
}
