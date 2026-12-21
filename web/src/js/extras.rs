//! RegExp (con i metodi di String che le usano), Map e Set.
use super::regex::Regex;
use super::{builtins, Interp, Kind, Native, Obj, Res, Value};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}
fn s_arg(it: &mut Interp, args: &[Value], i: usize) -> Result<String, Value> {
    let v = a(args, i);
    it.to_str(&v)
}
fn def(it: &mut Interp, target: &Value, name: &str, f: Native) {
    let fv = it.make_fn(f);
    let _ = it.put(target, name, fv);
}
fn regex_of(v: &Value) -> Option<Rc<Regex>> {
    if let Value::Obj(o) = v {
        if let Kind::Regex(r) = &o.borrow().kind {
            return Some(r.clone());
        }
    }
    None
}

// ---- RegExp ----
pub fn new_regexp(it: &mut Interp, src: &str, flags: &str) -> Res {
    let re = match Regex::new(src, flags) {
        Ok(r) => r,
        Err(e) => return Err(it.err("SyntaxError", &format!("espressione regolare non valida: {e}"))),
    };
    let (g, i, m, y) = (re.global, flags.contains('i'), flags.contains('m'), re.sticky);
    let o = Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: it.regexp_proto.clone(), kind: Kind::Regex(Rc::new(re)) })));
    it.put(&o, "lastIndex", Value::Num(0.0))?;
    it.put(&o, "source", Interp::str(src))?;
    it.put(&o, "flags", Interp::str(flags))?;
    it.put(&o, "global", Value::Bool(g))?;
    it.put(&o, "ignoreCase", Value::Bool(i))?;
    it.put(&o, "multiline", Value::Bool(m))?;
    it.put(&o, "sticky", Value::Bool(y))?;
    Ok(o)
}
fn regexp_ctor(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let p = a(args, 0);
    let (src, mut flags) = match regex_of(&p) {
        Some(r) => (r.source.clone(), r.flags.clone()),
        None => (if matches!(p, Value::Undef) { "(?:)".to_string() } else { it.to_str(&p)? }, String::new()),
    };
    if !matches!(a(args, 1), Value::Undef) {
        flags = s_arg(it, args, 1)?;
    }
    new_regexp(it, &src, &flags)
}

/// Un'esecuzione: l'array del risultato (o null), rispettando `lastIndex` per `g` e `y`.
fn exec_on(it: &mut Interp, re_v: &Value, input: &str) -> Res {
    let Some(re) = regex_of(re_v) else { return Err(it.err("TypeError", "serve una RegExp")) };
    let chars: Vec<char> = input.chars().collect();
    let uses_last = re.global || re.sticky;
    let start = if uses_last {
        let li = it.get(re_v, "lastIndex")?;
        it.to_num(&li).max(0.0) as usize
    } else {
        0
    };
    if start > chars.len() {
        it.put(re_v, "lastIndex", Value::Num(0.0))?;
        return Ok(Value::Null);
    }
    let Some(caps) = re.exec(&chars, start) else {
        if uses_last {
            it.put(re_v, "lastIndex", Value::Num(0.0))?;
        }
        return Ok(Value::Null);
    };
    let (ms, me) = caps[0].unwrap_or((0, 0));
    if uses_last {
        it.put(re_v, "lastIndex", Value::Num(me as f64))?;
    }
    let items: Vec<Value> = caps.iter().map(|c| c.map_or(Value::Undef, |(s, e)| Value::Str(chars[s..e].iter().collect::<String>().into()))).collect();
    let arr = it.new_array(items.clone());
    it.put(&arr, "index", Value::Num(ms as f64))?;
    it.put(&arr, "input", Interp::str(input))?;
    let groups = if re.names.is_empty() {
        Value::Undef
    } else {
        let g = it.new_obj();
        for (n, i) in &re.names {
            it.put(&g, n, items[*i].clone())?;
        }
        g
    };
    it.put(&arr, "groups", groups)?;
    Ok(arr)
}
fn re_exec(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = s_arg(it, args, 0)?;
    exec_on(it, this, &s)
}
fn re_test(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = s_arg(it, args, 0)?;
    Ok(Value::Bool(!matches!(exec_on(it, this, &s)?, Value::Null)))
}
fn re_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let (s, f) = (it.get(this, "source")?, it.get(this, "flags")?);
    Ok(Value::Str(format!("/{}/{}", it.to_str(&s)?, it.to_str(&f)?).into()))
}

/// Tutte le corrispondenze (per `g`) o la prima, come liste di gruppi in caratteri.
fn all_matches(re: &Regex, chars: &[char], all: bool) -> Vec<super::regex::Caps> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos <= chars.len() {
        let Some(c) = re.exec(chars, pos) else { break };
        let (s, e) = c[0].unwrap_or((pos, pos));
        pos = if e == s { e + 1 } else { e };
        out.push(c);
        if !all {
            break;
        }
    }
    out
}
fn to_regex(it: &mut Interp, v: &Value, flags: &str) -> Result<Value, Value> {
    if regex_of(v).is_some() {
        return Ok(v.clone());
    }
    let s = it.to_str(v)?;
    new_regexp(it, &s, flags)
}
fn str_match(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = it.to_str(this)?;
    let re_v = to_regex(it, &a(args, 0), "")?;
    let re = regex_of(&re_v).ok_or(Value::Undef)?;
    if !re.global {
        return exec_on(it, &re_v, &s);
    }
    let chars: Vec<char> = s.chars().collect();
    let ms = all_matches(&re, &chars, true);
    if ms.is_empty() {
        return Ok(Value::Null);
    }
    let v: Vec<Value> = ms.iter().filter_map(|c| c[0]).map(|(x, y)| Value::Str(chars[x..y].iter().collect::<String>().into())).collect();
    Ok(it.new_array(v))
}
fn str_match_all(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = it.to_str(this)?;
    let re_v = to_regex(it, &a(args, 0), "g")?;
    let re = regex_of(&re_v).ok_or(Value::Undef)?;
    let copy = new_regexp(it, &re.source, &re.flags)?;
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    for c in all_matches(&re, &chars, true) {
        let (ms, _) = c[0].unwrap_or((0, 0));
        let _ = it.put(&copy, "lastIndex", Value::Num(ms as f64));
        let r = exec_on(it, &copy, &s)?;
        out.push(r);
    }
    Ok(it.new_array(out))
}
fn str_search(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let s = it.to_str(this)?;
    let re_v = to_regex(it, &a(args, 0), "")?;
    let re = regex_of(&re_v).ok_or(Value::Undef)?;
    let chars: Vec<char> = s.chars().collect();
    Ok(Value::Num(re.exec(&chars, 0).and_then(|c| c[0]).map_or(-1.0, |(x, _)| x as f64)))
}
fn expand(re: &Regex, chars: &[char], c: &super::regex::Caps, rep: &str) -> String {
    let (ms, me) = c[0].unwrap_or((0, 0));
    let r: Vec<char> = rep.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let group = |n: usize| c.get(n).copied().flatten().map(|(x, y)| chars[x..y].iter().collect::<String>()).unwrap_or_default();
    while i < r.len() {
        if r[i] == '$' && i + 1 < r.len() {
            match r[i + 1] {
                '$' => out.push('$'),
                '&' => out.push_str(&chars[ms..me].iter().collect::<String>()),
                '`' => out.push_str(&chars[..ms].iter().collect::<String>()),
                '\'' => out.push_str(&chars[me..].iter().collect::<String>()),
                d if d.is_ascii_digit() => {
                    let mut n = d as usize - '0' as usize;
                    let mut used = 2;
                    if let Some(d2) = r.get(i + 2).and_then(|x| x.to_digit(10)) {
                        if n * 10 + d2 as usize <= re.ncaps {
                            n = n * 10 + d2 as usize;
                            used = 3;
                        }
                    }
                    if n >= 1 && n <= re.ncaps {
                        out.push_str(&group(n));
                        i += used;
                        continue;
                    }
                    out.push('$');
                    i += 1;
                    continue;
                }
                '<' => {
                    if let Some(end) = r[i + 2..].iter().position(|x| *x == '>') {
                        let name: String = r[i + 2..i + 2 + end].iter().collect();
                        if let Some((_, n)) = re.names.iter().find(|(x, _)| *x == name) {
                            out.push_str(&group(*n));
                            i += end + 3;
                            continue;
                        }
                    }
                    out.push('$');
                    i += 1;
                    continue;
                }
                _ => {
                    out.push('$');
                    i += 1;
                    continue;
                }
            }
            i += 2;
        } else {
            out.push(r[i]);
            i += 1;
        }
    }
    out
}
fn replace_re(it: &mut Interp, this: &Value, args: &[Value], all_needed: bool) -> Res {
    let s = it.to_str(this)?;
    let re_v = a(args, 0);
    let Some(re) = regex_of(&re_v) else { unreachable!() };
    if all_needed && !re.global {
        return Err(it.err("TypeError", "replaceAll richiede una RegExp con l'opzione g"));
    }
    let chars: Vec<char> = s.chars().collect();
    let rep = a(args, 1);
    let mut out = String::new();
    let mut last = 0;
    for c in all_matches(&re, &chars, re.global) {
        let (ms, me) = c[0].unwrap_or((0, 0));
        out.extend(&chars[last..ms]);
        if Interp::is_callable(&rep) {
            let mut cargs: Vec<Value> = c.iter().map(|g| g.map_or(Value::Undef, |(x, y)| Value::Str(chars[x..y].iter().collect::<String>().into()))).collect();
            cargs.push(Value::Num(ms as f64));
            cargs.push(Value::Str(s.as_str().into()));
            let r = it.call(&rep, Value::Undef, cargs)?;
            out.push_str(&it.to_str(&r)?);
        } else {
            let r = it.to_str(&rep)?;
            out.push_str(&expand(&re, &chars, &c, &r));
        }
        last = me;
    }
    out.extend(&chars[last.min(chars.len())..]);
    Ok(Value::Str(out.into()))
}
fn str_replace(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    if regex_of(&a(args, 0)).is_some() {
        replace_re(it, this, args, false)
    } else {
        builtins::str_replace(it, this, args)
    }
}
fn str_replace_all(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    if regex_of(&a(args, 0)).is_some() {
        replace_re(it, this, args, true)
    } else {
        builtins::str_replace_all(it, this, args)
    }
}
fn str_split(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let Some(re) = regex_of(&a(args, 0)) else { return builtins::str_split(it, this, args) };
    let s = it.to_str(this)?;
    let chars: Vec<char> = s.chars().collect();
    let limit = if matches!(a(args, 1), Value::Undef) { usize::MAX } else { it.to_num(&a(args, 1)) as usize };
    let mut out: Vec<Value> = Vec::new();
    let (mut last, mut pos) = (0, 0);
    let text = |x: usize, y: usize| Value::Str(chars[x..y].iter().collect::<String>().into());
    if chars.is_empty() {
        return Ok(it.new_array(if re.exec(&chars, 0).is_some() { Vec::new() } else { alloc::vec![Value::Str("".into())] }));
    }
    while pos < chars.len() {
        let Some(c) = re.exec(&chars, pos) else { break };
        let (ms, me) = c[0].unwrap_or((pos, pos));
        if me == ms && (ms >= chars.len() || ms == last) {
            pos = ms + 1;
            if ms >= chars.len() {
                break;
            }
            continue;
        }
        out.push(text(last, ms));
        out.extend(c.iter().skip(1).map(|g| g.map_or(Value::Undef, |(x, y)| text(x, y))));
        last = me;
        pos = if me == ms { me + 1 } else { me };
    }
    out.push(text(last, chars.len()));
    out.truncate(limit);
    Ok(it.new_array(out))
}

// ---- Map / Set ----
fn same(x: &Value, y: &Value) -> bool {
    match (x, y) {
        (Value::Num(p), Value::Num(q)) if p.is_nan() && q.is_nan() => true,
        _ => Interp::strict_eq(x, y),
    }
}
fn with_coll<R>(it: &mut Interp, this: &Value, f: impl FnOnce(&mut Vec<(Value, Value)>, bool) -> R) -> Result<R, Value> {
    if let Value::Obj(o) = this {
        if let Kind::Coll(v, set) = &mut o.borrow_mut().kind {
            let set = *set;
            return Ok(f(v, set));
        }
    }
    Err(it.err("TypeError", "serve una Map o un Set"))
}
fn coll_ctor(it: &mut Interp, this: &Value, args: &[Value], set: bool) -> Res {
    let Value::Obj(o) = this else { return Err(it.err("TypeError", "va usata con new")) };
    o.borrow_mut().kind = Kind::Coll(Vec::new(), set);
    if !matches!(a(args, 0), Value::Undef | Value::Null) {
        for x in it.iterate(&a(args, 0))? {
            if set {
                coll_set(it, this, &[x])?;
            } else {
                let (k, v) = (it.get(&x, "0")?, it.get(&x, "1")?);
                coll_set(it, this, &[k, v])?;
            }
        }
    }
    Ok(this.clone())
}
fn map_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    coll_ctor(it, this, args, false)
}
fn set_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    coll_ctor(it, this, args, true)
}
fn coll_get(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let k = a(args, 0);
    with_coll(it, this, |v, _| v.iter().find(|(x, _)| same(x, &k)).map_or(Value::Undef, |(_, y)| y.clone()))
}
fn coll_set(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (k, val) = (a(args, 0), a(args, 1));
    with_coll(it, this, |v, set| {
        let val = if set { Value::Undef } else { val };
        match v.iter_mut().find(|(x, _)| same(x, &k)) {
            Some(e) => e.1 = val,
            None => v.push((k, val)),
        }
    })?;
    Ok(this.clone())
}
fn coll_has(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let k = a(args, 0);
    Ok(Value::Bool(with_coll(it, this, |v, _| v.iter().any(|(x, _)| same(x, &k)))?))
}
fn coll_delete(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let k = a(args, 0);
    Ok(Value::Bool(with_coll(it, this, |v, _| match v.iter().position(|(x, _)| same(x, &k)) {
        Some(i) => {
            v.remove(i);
            true
        }
        None => false,
    })?))
}
fn coll_clear(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    with_coll(it, this, |v, _| v.clear())?;
    Ok(Value::Undef)
}
fn coll_items(it: &mut Interp, this: &Value, what: u8) -> Result<Vec<Value>, Value> {
    let (v, set) = with_coll(it, this, |v, s| (v.clone(), s))?;
    Ok(v.into_iter().map(|(k, x)| match what {
        0 => k,
        1 => if set { k } else { x },
        _ => it.new_array(alloc::vec![k.clone(), if set { k } else { x }]),
    }).collect())
}
/// Iteratore (`next()`) sopra i valori: quello di `Array.prototype.values`.
fn array_iter(it: &mut Interp, v: Vec<Value>) -> Res {
    let arr = it.new_array(v);
    let f = it.get(&arr, "values")?;
    it.call(&f, arr, Vec::new())
}
fn coll_keys(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 0)?;
    array_iter(it, v)
}
fn coll_values(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 1)?;
    array_iter(it, v)
}
fn coll_entries(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 2)?;
    array_iter(it, v)
}
fn coll_for_each(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let f = a(args, 0);
    let (v, set) = with_coll(it, this, |v, s| (v.clone(), s))?;
    for (k, x) in v {
        let val = if set { k.clone() } else { x };
        it.call(&f, Value::Undef, alloc::vec![val, k, this.clone()])?;
    }
    Ok(Value::Undef)
}

pub fn install(it: &mut Interp) {
    let ctor = |it: &mut Interp, name: &str, f: Native, proto: &Value| -> Value {
        let c = it.make_fn(f);
        let _ = it.put(&c, "prototype", proto.clone());
        let _ = it.put(proto, "constructor", c.clone());
        it.global.declare(name, c.clone(), true);
        c
    };
    let rp = it.new_obj();
    if let Value::Obj(o) = &rp {
        it.regexp_proto = Some(o.clone());
    }
    ctor(it, "RegExp", regexp_ctor, &rp);
    def(it, &rp, "exec", re_exec);
    def(it, &rp, "test", re_test);
    def(it, &rp, "toString", re_to_string);
    let sp = Value::Obj(it.protos.string.clone());
    for (k, f) in [("match", str_match as Native), ("matchAll", str_match_all), ("search", str_search), ("replace", str_replace), ("replaceAll", str_replace_all), ("split", str_split)] {
        def(it, &sp, k, f);
    }
    for (name, f, is_set) in [("Map", map_ctor as Native, false), ("WeakMap", map_ctor, false), ("Set", set_ctor, true), ("WeakSet", set_ctor, true)] {
        let p = it.new_obj();
        ctor(it, name, f, &p);
        let common: [(&str, Native); 8] = [("has", coll_has), ("delete", coll_delete), ("clear", coll_clear), ("keys", coll_keys), ("values", coll_values), ("entries", coll_entries), ("forEach", coll_for_each), ("get", coll_get)];
        for (k, f) in common {
            if is_set && k == "get" {
                continue;
            }
            def(it, &p, k, f);
        }
        def(it, &p, if is_set { "add" } else { "set" }, coll_set);
    }
    let _ = ToString::to_string(&0);
}
