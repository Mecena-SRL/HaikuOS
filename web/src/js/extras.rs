//! RegExp (con i metodi di String che le usano), Map, Set e Date.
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
fn coll_keys(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 0)?;
    Ok(it.new_array(v))
}
fn coll_values(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 1)?;
    Ok(it.new_array(v))
}
fn coll_entries(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let v = coll_items(it, this, 2)?;
    Ok(it.new_array(v))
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

// ---- Date (UTC, senza fusi orari) ----
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}
fn time_of(it: &mut Interp, this: &Value) -> Result<f64, Value> {
    let t = it.get(this, "__t")?;
    Ok(it.to_num(&t))
}
fn parse_iso(s: &str) -> f64 {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, t),
        None => (s, ""),
    };
    let mut dp = date.split('-');
    let (Some(y), m, d) = (dp.next().and_then(|x| x.parse::<i64>().ok()), dp.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(1), dp.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(1)) else { return f64::NAN };
    let time = time.trim_end_matches('Z');
    let mut tp = time.split(':');
    let h = tp.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let mi = tp.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let sec: f64 = tp.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    ((days_from_civil(y, m, d) * 86400 + h * 3600 + mi * 60) as f64 + sec) * 1000.0
}
fn date_ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let t = match args.len() {
        0 => it.now_ms,
        1 => match &args[0] {
            Value::Str(s) => parse_iso(s),
            v => it.to_num(v),
        },
        _ => {
            let n: Vec<f64> = (0..7).map(|i| if i < args.len() { it.to_num(&args[i]) } else if i == 2 { 1.0 } else { 0.0 }).collect();
            let (y, mo) = (n[0] as i64 + (n[1] as i64).div_euclid(12), (n[1] as i64).rem_euclid(12));
            (days_from_civil(y, mo + 1, 1) as f64 + n[2] - 1.0) * 86400000.0 + n[3] * 3600000.0 + n[4] * 60000.0 + n[5] * 1000.0 + n[6]
        }
    };
    if let Value::Obj(o) = this {
        if matches!(o.borrow().kind, Kind::Plain) {
            it.put(this, "__t", Value::Num(t))?;
            return Ok(this.clone());
        }
    }
    // chiamata senza `new`: stringa dell'istante attuale
    Ok(Value::Str(iso(it.now_ms).into()))
}
fn iso(t: f64) -> String {
    if !t.is_finite() {
        return "Invalid Date".into();
    }
    let ms = t as i64;
    let (days, rem) = (ms.div_euclid(86400000), ms.rem_euclid(86400000));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600000, rem / 60000 % 60, rem / 1000 % 60, rem % 1000)
}
fn date_now(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    Ok(Value::Num(it.now_ms))
}
fn date_parse(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let s = s_arg(it, args, 0)?;
    Ok(Value::Num(parse_iso(&s)))
}
fn d_time(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Num(time_of(it, this)?))
}
fn d_iso(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = time_of(it, this)?;
    if !t.is_finite() {
        return Err(it.err("RangeError", "Invalid time value"));
    }
    Ok(Value::Str(iso(t).into()))
}
fn d_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = time_of(it, this)?;
    Ok(Value::Str(iso(t).into()))
}
fn field(it: &mut Interp, this: &Value, f: u8) -> Res {
    let t = time_of(it, this)?;
    if !t.is_finite() {
        return Ok(Value::Num(f64::NAN));
    }
    let ms = t as i64;
    let (days, rem) = (ms.div_euclid(86400000), ms.rem_euclid(86400000));
    let (y, m, d) = civil_from_days(days);
    Ok(Value::Num(match f {
        0 => y,
        1 => m - 1,
        2 => d,
        3 => rem / 3600000,
        4 => rem / 60000 % 60,
        5 => rem / 1000 % 60,
        6 => rem % 1000,
        _ => (days + 4).rem_euclid(7),
    } as f64))
}
macro_rules! dfield {
    ($n:ident, $f:expr) => {
        fn $n(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
            field(it, this, $f)
        }
    };
}
dfield!(d_year, 0);
dfield!(d_month, 1);
dfield!(d_date, 2);
dfield!(d_hours, 3);
dfield!(d_minutes, 4);
dfield!(d_seconds, 5);
dfield!(d_millis, 6);
dfield!(d_day, 7);
fn d_offset(_: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    Ok(Value::Num(0.0))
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
    let dp = it.new_obj();
    let d = ctor(it, "Date", date_ctor, &dp);
    def(it, &d, "now", date_now);
    def(it, &d, "parse", date_parse);
    for (k, f) in [
        ("getTime", d_time as Native), ("valueOf", d_time), ("toISOString", d_iso), ("toJSON", d_iso), ("toString", d_to_string), ("getFullYear", d_year), ("getMonth", d_month),
        ("getDate", d_date), ("getHours", d_hours), ("getMinutes", d_minutes), ("getSeconds", d_seconds), ("getMilliseconds", d_millis), ("getDay", d_day), ("getUTCFullYear", d_year),
        ("getUTCMonth", d_month), ("getUTCDate", d_date), ("getUTCHours", d_hours), ("getUTCMinutes", d_minutes), ("getUTCSeconds", d_seconds), ("getUTCDay", d_day),
        ("getTimezoneOffset", d_offset),
    ] {
        def(it, &dp, k, f);
    }
    let _ = ToString::to_string(&0);
}
