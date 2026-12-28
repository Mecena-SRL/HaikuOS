//! `JSON`: lettura e scrittura con una pila propria, così un dato molto annidato non consuma quella di Rust.
use super::value::*;
use super::*;
use alloc::vec::Vec;

struct Rd<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
}

impl Rd<'_> {
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(9 | 10 | 13 | 32)) {
            self.i += 1;
        }
    }
    fn next(&mut self) -> u8 {
        self.ws();
        self.b.get(self.i).copied().unwrap_or(0)
    }
    /// Un testo; il cursore è dopo le virgolette.
    fn text(&mut self) -> Option<Str> {
        let from = self.i;
        loop {
            match *self.b.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(self.s[from..self.i - 1].into());
                }
                b'\\' => break,
                0..=31 => return None,
                _ => self.i += 1,
            }
        }
        let mut s = String::from(&self.s[from..self.i]);
        let mut odd = false;
        loop {
            let at = self.i;
            while !matches!(*self.b.get(self.i)?, b'"' | b'\\' | 0..=31) {
                self.i += 1;
            }
            s += &self.s[at..self.i];
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                return Some(if odd { string::glue(s) } else { s.into() });
            }
            if c != b'\\' {
                self.i -= 1;
                return None;
            }
            self.i += 1;
            s.push(match *self.b.get(self.i - 1)? {
                c @ (b'"' | b'\\' | b'/') => c as char,
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => {
                    let h = self.s.get(self.i..self.i + 4).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))?;
                    self.i += 4;
                    let u = u16::from_str_radix(h, 16).ok()?;
                    odd |= u & 0xf800 == 0xd800;
                    s += Str::from_units(&[u]).as_str();
                    continue;
                }
                _ => {
                    self.i -= 1;
                    return None;
                }
            });
        }
    }
    fn number(&mut self) -> Option<Value> {
        let from = self.i;
        let run = |i: usize| self.b.get(i..).map_or(0, |b| b.iter().take_while(|c| c.is_ascii_digit()).count());
        let neg = (self.b[from] == b'-') as usize;
        let mut i = from + neg;
        let n = run(i);
        if n == 0 || (n > 1 && self.b[i] == b'0') {
            self.i = i + (n > 0) as usize;
            return None;
        }
        i += n;
        if n < 10 && !matches!(self.b.get(i), Some(b'.' | b'e' | b'E')) {
            self.i = i;
            let v = self.s[from..i].parse::<i32>().ok()?;
            return Some(if v == 0 && neg > 0 { Value::Num(-0.0) } else { Value::Int(v) });
        }
        if self.b.get(i) == Some(&b'.') {
            let f = run(i + 1);
            self.i = i + 1;
            i += 1 + f;
            if f == 0 {
                return None;
            }
        }
        if matches!(self.b.get(i), Some(b'e' | b'E')) {
            i += 1 + matches!(self.b.get(i + 1), Some(b'+' | b'-')) as usize;
            let e = run(i);
            self.i = i;
            i += e;
            if e == 0 {
                return None;
            }
        }
        self.i = i;
        self.s[from..i].parse().ok().map(Value::num)
    }
}

impl Interp {
    pub fn json_parse(&mut self, s: &str) -> Res {
        let mut r = Rd { s, b: s.as_bytes(), i: 0 };
        // oggetti e array aperti, con la chiave in attesa del valore
        let mut st: Vec<(O, Option<Str>)> = Vec::new();
        let v = 'out: loop {
            self.tick()?;
            let c = r.next();
            let mut v = match c {
                b'{' | b'[' => {
                    r.i += 1;
                    let o = if c == b'{' { self.new_obj() } else { self.new_array(Vec::new()).obj().unwrap_or(self.global) };
                    if r.next() == c + 2 {
                        r.i += 1;
                        Some(Value::Obj(o))
                    } else {
                        self.room((st.len() + 1).next_power_of_two() * 24 * (st.len() == st.capacity()) as usize, "memoria esaurita")?;
                        st.push((o, None));
                        None
                    }
                }
                b'"' => {
                    r.i += 1;
                    r.text().map(Value::Str).or(Some(Value::Hole))
                }
                b'-' | b'0'..=b'9' => r.number().or(Some(Value::Hole)),
                _ => {
                    let word = [("true", Value::Bool(true)), ("false", Value::Bool(false)), ("null", Value::Null)].into_iter().find(|w| s[r.i..].starts_with(w.0));
                    r.i += word.as_ref().map_or(0, |w| w.0.len());
                    Some(word.map_or(Value::Hole, |w| w.1))
                }
            };
            loop {
                if let Some(Value::Hole) = v {
                    return self.json_error(&r);
                }
                let Some((o, k)) = st.last_mut() else {
                    let Some(v) = v else { return self.json_error(&r) };
                    r.ws();
                    if r.i < r.b.len() {
                        return self.json_error(&r);
                    }
                    break 'out v;
                };
                let (o, arr) = (*o, matches!(self.heap[*o].kind, Kind::Array(_)));
                if let Some(x) = v.take() {
                    if arr {
                        self.grow(o, 1)?;
                        self.heap[o].elems.push(x);
                    } else if let Some(k) = k.take() {
                        let k = self.key_str(&k);
                        self.put_own(o, &k, x, WEC);
                    }
                    match r.next() {
                        b',' => r.i += 1,
                        c if c == if arr { b']' } else { b'}' } => {
                            r.i += 1;
                            st.pop();
                            // il contenitore appena chiuso è il valore da mettere in quello intorno
                            v = Some(Value::Obj(o));
                            continue;
                        }
                        _ => return self.json_error(&r),
                    }
                }
                if !arr {
                    if r.next() != b'"' {
                        return self.json_error(&r);
                    }
                    r.i += 1;
                    let Some(key) = r.text() else { return self.json_error(&r) };
                    if r.next() != b':' {
                        return self.json_error(&r);
                    }
                    r.i += 1;
                    if let Some(x) = st.last_mut() {
                        x.1 = Some(key);
                    }
                }
                break;
            }
        };
        Ok(v)
    }
    fn json_error(&mut self, r: &Rd) -> Res {
        let m = match r.s.get(r.i..).and_then(|s| s.chars().next()) {
            None => "Unexpected end of JSON input".into(),
            Some(c) => {
                let near: String = r.s.chars().take(40).collect();
                format!("Unexpected token '{c}', \"{near}{}\" is not valid JSON", if near.len() < r.s.len() { "\"..." } else { "" }).replace("\"...\"", "\"...")
            }
        };
        self.fail("SyntaxError", &m)
    }
}

fn parse(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = it.to_str(arg(a, 0))?;
    let v = it.json_parse(s.as_str())?;
    if !it.is_callable(arg(a, 1)) {
        return Ok(v);
    }
    let root = it.new_obj();
    it.set_raw(root, "", v, WEC);
    let k = it.key("");
    revive(it, root, &k, arg(a, 1))
}
/// Passa ogni valore, dai più interni, alla funzione di chi legge.
fn revive(it: &mut Interp, o: O, k: &Key, f: &Value) -> Res {
    if it.deep() {
        return it.fail("RangeError", "Maximum call stack size exceeded");
    }
    let v = it.get_k(o, k, &o.into())?;
    if let Value::Obj(x) = v {
        let keys = if it.is_array(&v)? {
            (0..it.length(x)?).map(|i| it.idx_key(i)).collect()
        } else {
            let all = it.own_keys(x)?;
            let mut vis = Vec::new();
            for k in all {
                if !k.is_sym() && it.own(x, &k)?.is_some_and(|p| p.1 & E != 0) {
                    vis.push(k);
                }
            }
            vis
        };
        for k in keys {
            match revive(it, x, &k, f)? {
                Value::Undef => it.del_k(x, &k)?,
                v => it.define(x, &k, Desc::data(v, WEC))?,
            };
        }
    }
    let kv = it.key_val(k);
    it.call(f, &o.into(), &[kv, v])
}

/// Un testo fra virgolette, come lo vuole JSON.
pub fn quote(out: &mut String, s: &str) {
    out.push('"');
    let mut from = 0;
    let mut cs = s.char_indices().peekable();
    while let Some((i, c)) = cs.next() {
        let code = code_point(c);
        // due metà di fila sono un carattere intero
        if code >= 32 && c != '"' && c != '\\' && (code == c as u32 || code < 0xDC00 && cs.next_if(|l| code_point(l.1) & !0x3ff == 0xDC00).is_some()) {
            continue;
        }
        out.push_str(&s[from..i]);
        from = i + c.len_utf8();
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            _ => out.push_str(&format!("\\u{code:04x}")),
        }
    }
    out.push_str(&s[from..]);
    out.push('"');
}

struct Wr {
    f: Value,
    only: Option<Vec<Key>>,
    gap: String,
    out: String,
}
struct Open {
    o: O,
    /// Chiavi di un oggetto; per un array `None`.
    keys: Option<Vec<Key>>,
    n: usize,
    i: usize,
    some: bool,
}

impl Interp {
    /// Applica `toJSON` e la funzione di chi scrive, e apre gli oggetti che valgono un testo o un numero.
    fn json_value(&mut self, w: &Wr, holder: Option<O>, k: &Key, mut v: Value) -> Res {
        if matches!(v, Value::Obj(_) | Value::Big(_)) {
            let f = self.get(&v, "toJSON")?;
            if self.is_callable(&f) {
                let kv = self.key_val(k);
                v = self.call(&f, &v, &[kv])?;
            }
        }
        if !w.f.is_undef() {
            let h = match holder {
                Some(h) => h,
                None => {
                    let h = self.new_obj();
                    self.set_raw(h, "", v.clone(), WEC);
                    h
                }
            };
            let kv = self.key_val(k);
            v = self.call(&w.f, &h.into(), &[kv, v])?;
        }
        if let Value::Obj(o) = &v {
            return match &self.heap[*o].kind {
                Kind::Prim(Value::Str(_)) => self.to_str(&v).map(Value::Str),
                Kind::Prim(Value::Int(_) | Value::Num(_)) => self.to_num(&v).map(Value::num),
                Kind::Prim(x @ (Value::Bool(_) | Value::Big(_))) => Ok(x.clone()),
                _ if self.heap[*o].is(CALL) => Ok(Value::Undef),
                _ => Ok(v),
            };
        }
        Ok(if let Value::Sym(_) = v { Value::Undef } else { v })
    }
    /// Scrive un valore già pronto; un oggetto si apre soltanto.
    fn json_put(&mut self, w: &mut Wr, st: &mut Vec<Open>, v: &Value) -> Result<(), Value> {
        match v {
            Value::Str(s) => {
                let s = s.as_str();
                if s.len() > BIG / 8 {
                    // un segno nascosto diventa `\\u0001`, mezzo carattere (qui 4 byte) `\\ud800`
                    let long = s.bytes().filter(|b| *b < 32 || matches!(b, b'"' | b'\\' | 0xf4)).count();
                    let n = s.len() + long * 5 + 2;
                    self.fits(w.out.len() + n)?;
                    w.out.reserve(n);
                }
                quote(&mut w.out, s);
            }
            Value::Num(n) if !n.is_finite() => w.out.push_str("null"),
            Value::Big(_) => return self.fail("TypeError", "Do not know how to serialize a BigInt"),
            Value::Obj(o) => {
                self.host.doc.toil(st.len() / 8);
                if st.iter().any(|x| x.o == *o) {
                    let s = self.show_obj(v);
                    return self.fail("TypeError", &brief!("Converting circular structure to JSON\n    --> starting at object with constructor '{}'\n    --- property closes the circle", s.trim_start_matches("#<").trim_end_matches('>')));
                }
                if st.len() > 20_000 {
                    return self.fail("RangeError", "Maximum call stack size exceeded");
                }
                let (keys, n) = if self.is_array(v)? {
                    w.out.push('[');
                    (None, self.length(*o)?)
                } else {
                    w.out.push('{');
                    let k = match &w.only {
                        Some(k) => k.clone(),
                        None => {
                            let mut vis = Vec::new();
                            for k in self.own_keys(*o)? {
                                if !k.is_sym() && self.own(*o, &k)?.is_some_and(|p| p.1 & E != 0) {
                                    vis.push(k);
                                }
                            }
                            vis
                        }
                    };
                    let n = k.len();
                    (Some(k), n)
                };
                st.push(Open { o: *o, keys, n, i: 0, some: false });
            }
            v => {
                let s = self.to_str(v)?;
                w.out.push_str(s.as_str());
            }
        }
        Ok(())
    }
    /// `None` se il valore non si può scrivere (`undefined`, una funzione…).
    fn json_write(&mut self, w: &mut Wr, v: Value) -> Result<bool, Value> {
        let k = self.key("");
        let v = self.json_value(w, None, &k, v)?;
        if v.is_undef() {
            return Ok(false);
        }
        let mut st = Vec::new();
        self.json_put(w, &mut st, &v)?;
        let line = |w: &mut Wr, n: usize| {
            if !w.gap.is_empty() {
                w.out.push('\n');
                for _ in 0..n {
                    w.out.push_str(&w.gap);
                }
            }
        };
        while let Some(t) = st.last_mut() {
            if t.i == t.n {
                let (some, arr) = (t.some, t.keys.is_none());
                st.pop();
                if some {
                    line(w, st.len());
                }
                w.out.push(if arr { ']' } else { '}' });
                continue;
            }
            self.tick()?;
            let i = t.i;
            t.i += 1;
            let (o, some) = (t.o, t.some);
            let key = t.keys.as_ref().map(|k| k[i].clone());
            let k = match &key {
                Some(k) => k.clone(),
                None => self.idx_key(i),
            };
            let v = self.get_k(o, &k, &o.into())?;
            let v = self.json_value(w, Some(o), &k, v)?;
            if key.is_some() && v.is_undef() {
                continue;
            }
            if some {
                w.out.push(',');
            }
            if let Some(t) = st.last_mut() {
                t.some = true;
            }
            line(w, st.len());
            if let Some(k) = key {
                let kv = self.key_val(&k);
                quote(&mut w.out, self.show_key(&kv).as_str());
                w.out.push_str(if w.gap.is_empty() { ":" } else { ": " });
            }
            if v.is_undef() {
                w.out.push_str("null");
            } else {
                self.json_put(w, &mut st, &v)?;
            }
            self.fits(w.out.len())?;
        }
        Ok(true)
    }
}
fn stringify(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut w = Wr { f: Value::Undef, only: None, gap: String::new(), out: String::new() };
    let r = arg(a, 1);
    if it.is_callable(r) {
        w.f = r.clone();
    } else if it.is_array(r)? {
        let Value::Obj(o) = r else { return Ok(Value::Undef) };
        let mut keys: Vec<Key> = Vec::new();
        for i in 0..it.length(*o)? {
            let v = it.get_k(*o, &Key::I(i as u32), r)?;
            let ok = match &v {
                Value::Str(_) | Value::Int(_) | Value::Num(_) => true,
                Value::Obj(o) => matches!(it.heap[*o].kind, Kind::Prim(Value::Str(_) | Value::Int(_) | Value::Num(_))),
                _ => false,
            };
            if ok {
                let s = it.to_str(&v)?;
                let k = it.key_str(&s);
                it.host.doc.toil(keys.len() / 8);
                it.tick()?;
                if !keys.iter().any(|x| x.same(&k)) {
                    keys.push(k);
                }
            }
        }
        w.only = Some(keys);
    }
    let mut sp = arg(a, 2).clone();
    if let Value::Obj(o) = &sp {
        sp = match &it.heap[*o].kind {
            Kind::Prim(Value::Str(_)) => it.to_str(&sp)?.into(),
            Kind::Prim(Value::Int(_) | Value::Num(_)) => it.to_num(&sp)?.into(),
            _ => sp,
        };
    }
    match &sp {
        Value::Str(s) => w.gap = s.sub(0, s.units().min(10)).as_str().into(),
        Value::Int(_) | Value::Num(_) => w.gap = " ".repeat(it.to_int(&sp)?.clamp(0.0, 10.0) as usize),
        _ => {}
    }
    Ok(if it.json_write(&mut w, arg(a, 0).clone())? { string::glue(w.out).into() } else { Value::Undef })
}

pub static JSON: &[Def] = &[Def("parse", 2, parse), Def("stringify", 3, stringify)];
