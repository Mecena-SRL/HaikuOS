//! `String`. I testi sono in UTF-8, le posizioni in unità UTF-16: per quelli ASCII coincidono.
use super::array::rel;
use super::value::*;
use super::*;
use alloc::vec::Vec;
use core::iter::Peekable;

/// Il testo di `this`.
fn this(it: &mut Interp, t: &Value, name: &str) -> Result<Str, Value> {
    match t {
        Value::Str(s) => Ok(s.clone()),
        t if t.is_nil() => it.fail("TypeError", &brief!("String.prototype.{name} called on null or undefined")),
        t => it.to_str(t),
    }
}
/// Aggiunge le unità da `a` a `b` di un testo (vedi `glue`).
pub fn push(out: &mut String, s: &Str, a: usize, b: usize) {
    if s.ascii() {
        out.push_str(&s.as_str()[a..b]);
    } else if a == 0 && b == s.units() {
        out.push_str(s.as_str());
    } else {
        out.push_str(Str::from_units(&s.wide()[a..b]).as_str());
    }
}
/// Un testo fatto a pezzi: le coppie di surrogati finite a cavallo di due pezzi si ritrovano.
pub fn glue(s: String) -> Str {
    let odd = s.as_bytes().contains(&0xF4);
    let s = Str::from(s);
    if odd { Str::from_units(s.wide()) } else { s }
}
/// Prima posizione di `n` in `h` da `from` in poi.
pub fn find(h: &Str, n: &Str, from: usize) -> Option<usize> {
    if from + n.units() > h.units() {
        return None;
    }
    if h.ascii() {
        return if n.ascii() { h.as_str()[from..].find(n.as_str()).map(|i| i + from) } else { None };
    }
    let (h, n) = (h.wide(), n.wide());
    match n.first() {
        None => Some(from),
        Some(f) => (from..=h.len() - n.len()).find(|i| h[*i] == *f && h[*i..].starts_with(n)),
    }
}

fn string(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = match a.first() {
        None => "".into(),
        Some(Value::Sym(s)) if it.nt.is_none() => return Ok(format!("Symbol({s})").into()),
        Some(v) => it.to_str(v)?,
    };
    let Some(nt) = it.nt else { return Ok(s.into()) };
    let p = it.proto_from(nt, |p| p.string)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::Prim(s.into()), EXOTIC)).into())
}
fn from_char_code(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let [v] = a {
        let c = to_i32(it.to_num(v)?) as u16;
        return Ok(it.char(c));
    }
    let u: Result<Vec<u16>, Value> = a.iter().map(|v| Ok(to_i32(it.to_num(v)?) as u16)).collect();
    Ok(Str::from_units(&u?).into())
}
fn from_code_point(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut u = Vec::with_capacity(a.len());
    for v in a {
        let n = it.to_num(v)?;
        if !(0.0..=1114111.0).contains(&n) || math::trunc(n) != n {
            let s = it.to_str(v)?;
            return it.fail("RangeError", &brief!("Invalid code point {s}"));
        }
        let c = n as u32;
        if c > 0xffff {
            u.extend([0xd800 + ((c - 0x10000) >> 10) as u16, 0xdc00 + (c & 0x3ff) as u16]);
        } else {
            u.push(c as u16);
        }
    }
    Ok(Str::from_units(&u).into())
}
fn raw(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let r = it.get(&o.into(), "raw")?;
    let r = it.to_object(&r)?;
    let n = it.length(r)?;
    let mut s = String::new();
    for i in 0..n {
        let k = it.idx_key(i);
        let v = it.get_k(r, &k, &r.into())?;
        it.tick()?;
        s += it.to_str(&v)?.as_str();
        it.fits(s.len())?;
        if i + 1 < n && i + 1 < a.len() {
            s += it.to_str(&a[i + 1])?.as_str();
        }
    }
    Ok(glue(s).into())
}

fn value(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t {
        Value::Str(_) => return Ok(t.clone()),
        Value::Obj(o) => {
            if let Kind::Prim(v @ Value::Str(_)) = &it.heap[*o].kind {
                return Ok(v.clone());
            }
        }
        _ => {}
    }
    it.fail("TypeError", "String.prototype.toString requires that 'this' be a String")
}
fn at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "at")?;
    let i = it.to_int(arg(a, 0))?;
    let i = if i < 0.0 { i + s.units() as f64 } else { i };
    Ok(match if i < 0.0 { None } else { s.at(i as usize) } {
        Some(c) => it.char(c),
        None => Value::Undef,
    })
}
/// L'unità alla posizione richiesta.
fn unit(it: &mut Interp, t: &Value, a: &[Value], name: &str) -> Result<(Str, usize, Option<u16>), Value> {
    let s = this(it, t, name)?;
    let i = match arg(a, 0) {
        Value::Int(i) => *i as f64,
        v => it.to_int(v)?,
    };
    let i = if i < 0.0 { usize::MAX } else { i as usize };
    let c = s.at(i);
    Ok((s, i, c))
}
fn char_at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    Ok(match unit(it, t, a, "charAt")?.2 {
        Some(c) => it.char(c),
        None => "".into(),
    })
}
fn char_code_at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    Ok(unit(it, t, a, "charCodeAt")?.2.map_or(Value::Num(f64::NAN), Value::from))
}
fn code_point_at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (s, i, c) = unit(it, t, a, "codePointAt")?;
    let Some(c) = c else { return Ok(Value::Undef) };
    let d = s.at(i + 1).unwrap_or(0);
    Ok(if c & 0xfc00 == 0xd800 && d & 0xfc00 == 0xdc00 { Value::from(0x10000 + ((c as u32 & 0x3ff) << 10) + (d as u32 & 0x3ff)) } else { c.into() })
}
fn concat(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let mut s = this(it, t, "concat")?;
    for v in a {
        let x = it.to_str(v)?;
        s = it.cat(&s, &x)?;
    }
    Ok(s.into())
}
/// Un testo da cercare: un'espressione regolare qui è un errore.
fn needle(it: &mut Interp, v: &Value, name: &str) -> Result<Str, Value> {
    if it.is_regexp(v)? {
        return it.fail("TypeError", &brief!("First argument to String.prototype.{name} must not be a regular expression"));
    }
    it.to_str(v)
}
fn includes(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "includes")?;
    let n = needle(it, arg(a, 0), "includes")?;
    let i = it.to_int(arg(a, 1))?.clamp(0.0, s.units() as f64) as usize;
    Ok(find(&s, &n, i).is_some().into())
}
/// `n` sta in `s` proprio in `i`?
fn there(s: &Str, n: &Str, i: usize) -> bool {
    if i + n.units() > s.units() {
        false
    } else if s.ascii() {
        n.ascii() && s.as_str()[i..].starts_with(n.as_str())
    } else {
        s.wide()[i..].starts_with(n.wide())
    }
}
fn starts_with(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "startsWith")?;
    let n = needle(it, arg(a, 0), "startsWith")?;
    let i = it.to_int(arg(a, 1))?.clamp(0.0, s.units() as f64) as usize;
    Ok(there(&s, &n, i).into())
}
fn ends_with(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "endsWith")?;
    let n = needle(it, arg(a, 0), "endsWith")?;
    let j = if arg(a, 1).is_undef() { s.units() } else { it.to_int(arg(a, 1))?.clamp(0.0, s.units() as f64) as usize };
    Ok((j >= n.units() && there(&s, &n, j - n.units())).into())
}
fn index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "indexOf")?;
    let n = it.to_str(arg(a, 0))?;
    let i = it.to_int(arg(a, 1))?.clamp(0.0, s.units() as f64) as usize;
    Ok(find(&s, &n, i).map_or(Value::Int(-1), Value::from))
}
fn last_index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "lastIndexOf")?;
    let n = it.to_str(arg(a, 0))?;
    let p = it.to_num(arg(a, 1))?;
    let Some(max) = s.units().checked_sub(n.units()) else { return Ok(Value::Int(-1)) };
    let i = if p.is_nan() { max } else { p.clamp(0.0, max as f64) as usize };
    Ok((0..=i).rev().find(|i| there(&s, &n, *i)).map_or(Value::Int(-1), Value::from))
}
fn slice(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "slice")?;
    let n = s.units();
    let i = rel(it, arg(a, 0), n, 0)?;
    let j = rel(it, arg(a, 1), n, n)?;
    Ok(cut(it, &s, i, j.max(i)))
}
/// Da `a` a `b`; un carattere solo viene dalla tabella.
pub fn cut(it: &mut Interp, s: &Str, a: usize, b: usize) -> Value {
    match s.at(a) {
        Some(c) if b == a + 1 => it.char(c),
        _ if a == b => it.atoms.get("").into(),
        _ => s.sub(a, b).into(),
    }
}
fn substring(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "substring")?;
    let n = s.units() as f64;
    let i = it.to_int(arg(a, 0))?.clamp(0.0, n) as usize;
    let j = if arg(a, 1).is_undef() { s.units() } else { it.to_int(arg(a, 1))?.clamp(0.0, n) as usize };
    Ok(cut(it, &s, i.min(j), i.max(j)))
}
fn substr(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "substr")?;
    let n = s.units();
    let i = rel(it, arg(a, 0), n, 0)?;
    let l = if arg(a, 1).is_undef() { n } else { it.to_int(arg(a, 1))?.clamp(0.0, n as f64) as usize };
    Ok(cut(it, &s, i, (i + l).min(n)))
}
fn lower(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this(it, t, "toLowerCase")?;
    if s.ascii() && !s.as_str().bytes().any(|c| c.is_ascii_uppercase()) {
        return Ok(s.into());
    }
    it.room(s.bytes() * 6 * !s.ascii() as usize, "Invalid string length")?;
    Ok(s.as_str().to_lowercase().into())
}
fn upper(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this(it, t, "toUpperCase")?;
    if s.ascii() && !s.as_str().bytes().any(|c| c.is_ascii_lowercase()) {
        return Ok(s.into());
    }
    it.room(s.bytes() * 6 * !s.ascii() as usize, "Invalid string length")?;
    Ok(s.as_str().to_uppercase().into())
}
fn trim_by(it: &mut Interp, t: &Value, name: &str, f: fn(&str) -> &str) -> Res {
    let s = this(it, t, name)?;
    let r = f(s.as_str());
    Ok(if r.len() == s.as_str().len() { s.into() } else { r.into() })
}
fn trim(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    trim_by(it, t, "trim", |s| s.trim_matches(is_white))
}
fn trim_start(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    trim_by(it, t, "trimStart", |s| s.trim_start_matches(is_white))
}
fn trim_end(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    trim_by(it, t, "trimEnd", |s| s.trim_end_matches(is_white))
}
fn repeat(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "repeat")?;
    let n = it.to_int(arg(a, 0))?;
    if n < 0.0 || n.is_infinite() {
        let v = it.show(arg(a, 0));
        return it.fail("RangeError", &brief!("Invalid count value: {v}"));
    }
    it.fits((n * s.as_str().len() as f64) as usize)?;
    Ok(if s.units() == 0 { s.into() } else { glue(s.as_str().repeat(n as usize)).into() })
}
fn pad(it: &mut Interp, t: &Value, a: &[Value], name: &str, end: bool) -> Res {
    let s = this(it, t, name)?;
    let v = it.to_num(arg(a, 0))?;
    let n = it.to_len(&Value::num(v))?;
    let f = if arg(a, 1).is_undef() { " ".into() } else { it.to_str(arg(a, 1))? };
    if n <= s.units() || f.units() == 0 {
        return Ok(s.into());
    }
    it.fits(n)?;
    let n = n - s.units();
    let mut p = f.as_str().repeat(n / f.units());
    push(&mut p, &f, 0, n % f.units());
    let p = glue(p);
    Ok(if end { s.cat(&p) } else { p.cat(&s) }.into())
}
fn pad_start(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    pad(it, t, a, "padStart", false)
}
fn pad_end(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    pad(it, t, a, "padEnd", true)
}
fn well_formed(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    Ok(this(it, t, "isWellFormed")?.whole().into())
}
fn to_well_formed(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this(it, t, "toWellFormed")?;
    if s.whole() {
        return Ok(s.into());
    }
    let mut out = it.text(s.bytes())?;
    points(s.as_str()).for_each(|c| push_point(&mut out, if char::from_u32(c).is_some() { c } else { 0xfffd }));
    Ok(out.into())
}
fn normalize(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "normalize")?;
    let f = if arg(a, 0).is_undef() { "NFC".into() } else { it.to_str(arg(a, 0))? };
    let (compose, compat) = match f.as_str() {
        "NFC" => (true, false),
        "NFD" => (false, false),
        "NFKC" => (true, true),
        "NFKD" => (false, true),
        _ => return it.fail("RangeError", &brief!("The normalization form should be one of NFC, NFD, NFKC, NFKD.")),
    };
    Ok(if s.ascii() { s.into() } else { glue(it.norm(&s, compose, compat)?).into() })
}
impl Interp {
    /// La forma normale di un testo.
    fn norm(&mut self, s: &Str, compose: bool, compat: bool) -> Result<String, Value> {
        self.host.doc.toil(s.bytes() / 4);
        match uni::normalize(s.as_str(), compose, compat, self.limit()) {
            Some(s) => Ok(s),
            None => self.fail("RangeError", "Invalid string length"),
        }
    }
}

/// Confronto per le persone: prima le lettere, poi gli accenti, poi le maiuscole; spazi e segni prima dei
/// numeri, i numeri prima delle lettere. `level`: 1 solo lettere, 2 anche accenti, 3 tutto.
/// I testi con lettere accentate arrivano già scomposti.
fn collate(a: &str, b: &str, numeric: bool, level: u8) -> Ordering {
    let small = |c: char| c.to_lowercase().next().unwrap_or(c);
    let base = |s| str::chars(s).filter(|c| uni::combining(*c) == 0);
    let letters = |s| base(s).map(|c| (if c.is_alphabetic() { 3 } else if c.is_numeric() { 2 } else if is_white(c) { 0 } else { 1u8 }, small(c)));
    let mut o = if numeric { by_number(letters(a).peekable(), letters(b).peekable()) } else { letters(a).cmp(letters(b)) };
    if level > 1 {
        // ogni segno, e dopo quante lettere viene
        let marks = |s| str::chars(s).scan(0, |n, c| {
            let mark = uni::combining(c) > 0;
            *n += !mark as usize;
            Some((*n, c, mark))
        }).filter(|x| x.2);
        o = o.then_with(|| marks(a).cmp(marks(b)));
    }
    if level > 2 { o.then_with(|| base(a).map(|c| small(c) != c).cmp(base(b).map(|c| small(c) != c))) } else { o }
}
/// Le cifre di fila valgono come un numero.
fn by_number<I: Iterator<Item = (u8, char)>>(mut x: Peekable<I>, mut y: Peekable<impl Iterator<Item = (u8, char)>>) -> Ordering {
    let digit = |c: &(u8, char)| c.1.is_ascii_digit();
    loop {
        if x.peek().is_some_and(digit) && y.peek().is_some_and(digit) {
            while x.next_if(|c| c.1 == '0').is_some() {}
            while y.next_if(|c| c.1 == '0').is_some() {}
            let mut o = Ordering::Equal;
            // a parità di cifre decide la prima diversa
            while let (p @ Some(_), q) | (p, q @ Some(_)) = (x.next_if(digit), y.next_if(digit)) {
                o = if p.is_some() && q.is_some() { o.then(p.cmp(&q)) } else { return p.is_some().cmp(&q.is_some()) };
            }
            if o.is_ne() {
                return o;
            }
            continue;
        }
        let (p, q) = (x.next(), y.next());
        if p != q || p.is_none() {
            return p.cmp(&q);
        }
    }
}
fn locale_compare(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let s = this(it, t, "localeCompare")?;
    let x = it.to_str(arg(a, 0))?;
    let (mut num, mut level) = (false, 3);
    if let o @ Value::Obj(_) = arg(a, 2) {
        num = truthy(&it.get(o, "numeric")?);
        if let Value::Str(s) = it.get(o, "sensitivity")? {
            level = match s.as_str() {
                "base" => 1,
                "accent" => 2,
                _ => 3,
            };
        }
    }
    if s == x {
        return Ok(Value::Int(0));
    }
    let (s, x) = if s.ascii() && x.ascii() { (s, x) } else { (it.norm(&s, false, false)?.into(), it.norm(&x, false, false)?.into()) };
    Ok(Value::Int(collate(s.as_str(), x.as_str(), num, level) as i32))
}

/// Passa il lavoro al metodo di un'espressione regolare (`Symbol.match`…), se c'è.
fn hand(it: &mut Interp, t: &Value, v: &Value, sym: &str, rest: &[Value]) -> Result<bool, Value> {
    if t.is_nil() {
        let n = sym.trim_start_matches('@');
        return it.fail("TypeError", &brief!("String.prototype.{n} called on null or undefined"));
    }
    if v.obj().is_none() {
        return Ok(false);
    }
    let Some(f) = it.method(v, sym)? else { return Ok(false) };
    let mut a = alloc::vec![t.clone()];
    a.extend_from_slice(rest);
    it.tail = Tail::Call(f, v.clone(), a);
    Ok(true)
}
fn by_regex(it: &mut Interp, t: &Value, a: &[Value], sym: &str, flags: &str) -> Res {
    if hand(it, t, arg(a, 0), sym, &[])? {
        return Ok(Value::Undef);
    }
    let s = it.to_str(t)?;
    let r = it.regex_from(arg(a, 0), flags)?;
    let f = it.get(&r, sym)?;
    it.tail = Tail::Call(f, r, alloc::vec![s.into()]);
    Ok(Value::Undef)
}
fn match_(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    by_regex(it, t, a, "@@match", "")
}
fn search(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    by_regex(it, t, a, "@@search", "")
}
/// `matchAll` e `replaceAll` vogliono la `g`.
fn need_g(it: &mut Interp, v: &Value, name: &str) -> Result<(), Value> {
    if v.obj().is_some() && it.is_regexp(v)? {
        let f = it.get(v, "flags")?;
        if f.is_nil() || !it.to_str(&f)?.as_str().contains('g') {
            return it.fail("TypeError", &brief!("String.prototype.{name} called with a non-global RegExp argument"));
        }
    }
    Ok(())
}
fn match_all(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if !t.is_nil() {
        need_g(it, arg(a, 0), "matchAll")?;
    }
    by_regex(it, t, a, "@@matchAll", "g")
}
/// Il testo che sostituisce `m`, trovato in `s` da `pos`: `$1`, `$&`, `$<nome>`…
#[allow(clippy::too_many_arguments)]
pub fn expand(it: &mut Interp, out: &mut String, tpl: &Str, m: &Str, s: &Str, pos: usize, caps: &[Value], groups: &Value) -> Result<(), Value> {
    let t = tpl.as_str();
    if !t.contains('$') {
        out.push_str(t);
        return Ok(());
    }
    let mut rest = t;
    while let Some(i) = rest.find('$') {
        it.fits(out.len())?;
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let b = rest.as_bytes();
        let dig = |i: usize| b.get(i).filter(|c| c.is_ascii_digit()).map(|c| (c - b'0') as usize);
        match b.first() {
            Some(b'$') => {
                out.push('$');
                rest = &rest[1..];
            }
            Some(b'&') => {
                out.push_str(m.as_str());
                rest = &rest[1..];
            }
            Some(b'`') => {
                push(out, s, 0, pos);
                rest = &rest[1..];
            }
            Some(b'\'') => {
                push(out, s, (pos + m.units()).min(s.units()), s.units());
                rest = &rest[1..];
            }
            Some(b'<') if !groups.is_undef() => match rest.find('>') {
                Some(e) => {
                    let k = it.key_str(&rest[1..e].into());
                    let v = it.get_v(groups, &k)?;
                    if !v.is_undef() {
                        out.push_str(it.to_str(&v)?.as_str());
                    }
                    rest = &rest[e + 1..];
                }
                None => out.push('$'),
            },
            Some(b'0'..=b'9') => {
                let (one, two) = (dig(0).unwrap_or(0), dig(1).map(|d| dig(0).unwrap_or(0) * 10 + d));
                let n = match two {
                    Some(n) if n > 0 && n <= caps.len() => (n, 2),
                    _ => (one, 1),
                };
                if n.0 > 0 && n.0 <= caps.len() {
                    if let v @ Value::Str(_) = &caps[n.0 - 1] {
                        out.push_str(it.to_str(v)?.as_str());
                    }
                    rest = &rest[n.1..];
                } else {
                    out.push('$');
                }
            }
            _ => out.push('$'),
        }
    }
    out.push_str(rest);
    Ok(())
}
fn replace_by(it: &mut Interp, t: &Value, a: &[Value], all: bool) -> Res {
    if t.is_nil() {
        return it.fail("TypeError", "String.prototype.replace called on null or undefined");
    }
    if all {
        need_g(it, arg(a, 0), "replaceAll")?;
    }
    if hand(it, t, arg(a, 0), "@@replace", &[arg(a, 1).clone()])? {
        return Ok(Value::Undef);
    }
    let (s, n) = (it.to_str(t)?, it.to_str(arg(a, 0))?);
    let f = arg(a, 1);
    let tpl = if it.is_callable(f) { None } else { Some(it.to_str(f)?) };
    let (mut out, mut end, mut from) = (String::new(), 0, 0);
    while let Some(i) = find(&s, &n, from) {
        push(&mut out, &s, end, i);
        end = i + n.units();
        match &tpl {
            Some(t) => expand(it, &mut out, t, &n, &s, i, &[], &Value::Undef)?,
            None => {
                let r = it.call(f, &Value::Undef, &[n.clone().into(), i.into(), s.clone().into()])?;
                out.push_str(it.to_str(&r)?.as_str());
            }
        }
        it.fits(out.len())?;
        from = end.max(i + 1);
        if !all || from > s.units() {
            break;
        }
    }
    if end == 0 && out.is_empty() && from == 0 {
        return Ok(s.into());
    }
    push(&mut out, &s, end, s.units());
    Ok(glue(out).into())
}
fn replace(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    replace_by(it, t, a, false)
}
fn replace_all(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    replace_by(it, t, a, true)
}
fn split(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if hand(it, t, arg(a, 0), "@@split", &[arg(a, 1).clone()])? {
        return Ok(Value::Undef);
    }
    let s = it.to_str(t)?;
    let max = if arg(a, 1).is_undef() { u32::MAX } else { to_i32(it.to_num(arg(a, 1))?) as u32 } as usize;
    let sep = it.to_str(arg(a, 0))?;
    let mut v = Vec::new();
    if max == 0 {
        return Ok(it.new_array(v));
    }
    if arg(a, 0).is_undef() {
        return Ok(it.new_array(alloc::vec![s.into()]));
    }
    if sep.units() == 0 {
        it.room(s.units().min(max) * 24, "Invalid array length")?;
        v.extend((0..s.units().min(max)).map(|i| it.char(s.at(i).unwrap_or(0))));
        return Ok(it.new_array(v));
    }
    let mut from = 0;
    while let Some(i) = find(&s, &sep, from) {
        it.more(&v)?;
        v.push(cut(it, &s, from, i));
        if v.len() >= max {
            return Ok(it.new_array(v));
        }
        from = i + sep.units();
    }
    v.push(cut(it, &s, from, s.units()));
    Ok(it.new_array(v))
}
fn iter(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let s = this(it, t, "[Symbol.iterator]")?;
    Ok(it.new_iter(it.p.string_iterator, coll::Iter::Str(s, 0)))
}

/// I vecchi metodi che fanno pezzi di HTML: marcatore e attributo.
fn html(it: &mut Interp, t: &Value, a: &[Value], name: &str, tag: &str, attr: &str) -> Res {
    let s = this(it, t, name)?;
    let mut out = format!("<{tag}");
    if !attr.is_empty() {
        let v = it.to_str(arg(a, 0))?;
        out = it.text(v.bytes() + v.as_str().matches('"').count() * 5 + 32)?;
        out.extend(["<", tag, " ", attr, "=\""]);
        v.as_str().split_inclusive('"').for_each(|p| out.extend([p.trim_end_matches('"'), if p.ends_with('"') { "&quot;" } else { "" }]));
        out.push('"');
    }
    out.push('>');
    let s = it.cat(&out.into(), &s)?;
    Ok(it.cat(&s, &format!("</{tag}>").into())?.into())
}
macro_rules! html {
    ($($f:ident $n:literal $tag:literal $attr:literal),*) => {
        $(fn $f(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
            html(it, t, a, $n, $tag, $attr)
        })*
        pub static HTML: &[Def] = &[$(Def($n, $attr.is_empty() as u8 ^ 1, $f)),*];
    };
}
html!(anchor "anchor" "a" "name", big "big" "big" "", blink "blink" "blink" "", bold "bold" "b" "", fixed "fixed" "tt" "", fontcolor "fontcolor" "font" "color", fontsize "fontsize" "font" "size",
    italics "italics" "i" "", link "link" "a" "href", small "small" "small" "", strike "strike" "strike" "", sub "sub" "sub" "", sup "sup" "sup" "");

pub static CTOR: Def = Def("String", 1, string);
pub static STATIC: &[Def] = &[Def("fromCharCode", 1, from_char_code), Def("fromCodePoint", 1, from_code_point), Def("raw", 1, raw)];
pub static PROTO: &[Def] = &[
    Def("at", 1, at), Def("charAt", 1, char_at), Def("charCodeAt", 1, char_code_at), Def("codePointAt", 1, code_point_at), Def("concat", 1, concat), Def("endsWith", 1, ends_with), Def("includes", 1, includes),
    Def("indexOf", 1, index_of), Def("isWellFormed", 0, well_formed), Def("lastIndexOf", 1, last_index_of), Def("localeCompare", 1, locale_compare), Def("match", 1, match_), Def("matchAll", 1, match_all),
    Def("normalize", 0, normalize), Def("padEnd", 1, pad_end), Def("padStart", 1, pad_start), Def("repeat", 1, repeat), Def("replace", 2, replace), Def("replaceAll", 2, replace_all), Def("search", 1, search),
    Def("slice", 2, slice), Def("split", 2, split), Def("substr", 2, substr), Def("substring", 2, substring), Def("startsWith", 1, starts_with), Def("toString", 0, value),
    Def("toWellFormed", 0, to_well_formed), Def("trim", 0, trim), Def("trimStart", 0, trim_start), Def("trimEnd", 0, trim_end), Def("toLocaleLowerCase", 0, lower), Def("toLocaleUpperCase", 0, upper),
    Def("toLowerCase", 0, lower), Def("toUpperCase", 0, upper), Def("valueOf", 0, value), Def("@@iterator", 0, iter),
];
