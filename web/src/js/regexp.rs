//! `RegExp`: il costruttore, `exec`, e i metodi che `String` chiama quando riceve un'espressione.
use super::regex::{Regex, MAX_STEPS};
use super::string::{cut, expand, glue, push};
use super::value::*;
use super::*;
use alloc::vec::Vec;

type Caps = Vec<Option<(usize, usize)>>;

/// L'indice dopo `i`, saltando le coppie di surrogati con `u` e `v`.
fn after(s: &Str, i: usize, uni: bool) -> usize {
    let half = |i: usize, h: u16| s.at(i).is_some_and(|c| c & 0xfc00 == h);
    i + 1 + (uni && half(i, 0xd800) && half(i + 1, 0xdc00)) as usize
}

impl Interp {
    /// Un oggetto `RegExp` (`None`: il prototipo di serie). `lastIndex` è sempre la prima proprietà.
    pub fn new_regex(&mut self, r: Rc<Regex>, proto: Option<O>) -> O {
        let o = self.alloc(Obj::new(Some(proto.unwrap_or(self.p.regexp)), Kind::Regex(r), 0));
        let k = self.atoms.get("lastIndex");
        self.heap[o].props.add(k, Value::Int(0), W);
        o
    }
    fn make_regex(&mut self, p: &Value, f: &Value) -> Result<Rc<Regex>, Value> {
        let mut text = |v: &Value| if v.is_undef() { Ok("".into()) } else { self.to_str(v) };
        let (p, f) = (text(p)?, text(f)?);
        Regex::new(p.as_str(), f.as_str(), self.limit()).map(Rc::new).map_err(|e| self.err("SyntaxError", &e))
    }
    /// Un'espressione da un valore qualunque, per `"a".match("b")`.
    pub fn regex_from(&mut self, p: &Value, flags: &str) -> Res {
        let r = self.make_regex(p, &flags.into())?;
        Ok(self.new_regex(r, None).into())
    }
    pub fn is_regexp(&mut self, v: &Value) -> Result<bool, Value> {
        let Value::Obj(o) = v else { return Ok(false) };
        let m = self.get(v, "@@match")?;
        Ok(if m.is_undef() { matches!(self.heap[*o].kind, Kind::Regex(_)) } else { truthy(&m) })
    }

    /// Un'espressione con tutto di serie: si può usare senza passare dai suoi metodi.
    fn plain_regex(&mut self, o: O) -> Option<Rc<Regex>> {
        let (exec, flags) = (self.atoms.get("exec"), self.atoms.get("flags"));
        let (ob, p) = (&self.heap[o], &self.heap[self.p.regexp].props);
        let Kind::Regex(r) = &ob.kind else { return None };
        let ok = ob.proto == Some(self.p.regexp)
            && ob.props.len() == 1
            && matches!(ob.props.v[0], Prop { v: Value::Int(_), f, .. } if f & W != 0)
            && matches!(p.get(&exec), Some(Prop { v: Value::Obj(f), .. }) if *f == self.p.regexp_exec)
            && matches!(p.get(&flags), Some(Prop { v: Value::Acc(Some(g), _), .. }) if matches!(self.heap[*g].kind, Kind::Native(d) if d.0 == "get flags"));
        ok.then(|| r.clone())
    }
    fn regex_at(&mut self, r: &Rc<Regex>, s: &Str, at: usize) -> Result<Option<Caps>, Value> {
        let mut steps = MAX_STEPS;
        let m = r.exec(s, at, &mut steps);
        self.host.doc.toil((MAX_STEPS - steps) / 4);
        self.tick()?;
        match m {
            Ok(None) => Ok(None),
            Ok(Some(m)) => {
                self.last_match = Some((r.clone(), s.clone(), m[0].map_or(0, |m| m.0)));
                Ok(Some(m))
            }
            Err(()) => self.fail("Error", "espressione regolare troppo lenta"),
        }
    }
    /// L'`exec` di serie: dove ha trovato, con `lastIndex` aggiornato.
    fn regex_run(&mut self, o: O, s: &Str) -> Result<Option<(Rc<Regex>, Caps)>, Value> {
        let v = self.heap[o].props.v[0].v.clone();
        let at = self.to_len(&v)?;
        let Kind::Regex(r) = &self.heap[o].kind else { return Ok(None) };
        let r = r.clone();
        let moves = r.global || r.sticky;
        let at = if moves { at } else { 0 };
        let m = if at > s.units() { None } else { self.regex_at(&r, s, at)? };
        if moves {
            self.put(&o.into(), "lastIndex", m.as_ref().and_then(|m| m[0]).map_or(0, |m| m.1).into())?;
        }
        Ok(m.map(|m| (r, m)))
    }
    fn groups(&mut self, r: &Regex, mut f: impl FnMut(&mut Interp, usize) -> Value) -> Value {
        if r.names.is_empty() {
            return Value::Undef;
        }
        let o = self.alloc(Obj::new(None, Kind::Plain, 0));
        for (n, at) in &r.names {
            // lo stesso nome in rami diversi: vale quello che ha preso qualcosa
            let v = at.iter().map(|i| f(self, *i)).find(|v| !v.is_undef()).unwrap_or_default();
            let k = self.atoms.get(n);
            self.heap[o].props.set(&k, v, WEC);
        }
        o.into()
    }
    /// L'array che torna `exec`.
    fn match_array(&mut self, r: &Regex, s: &Str, m: &Caps) -> Value {
        let v: Vec<Value> = m.iter().map(|c| c.map_or(Value::Undef, |(a, b)| cut(self, s, a, b))).collect();
        let groups = self.groups(r, |_, i| v[i].clone());
        let a = self.new_array(v);
        let Value::Obj(o) = a else { return a };
        self.set_raw(o, "index", m[0].map_or(0, |m| m.0).into(), WEC);
        self.set_raw(o, "input", s.clone().into(), WEC);
        self.set_raw(o, "groups", groups, WEC);
        if r.flags.contains('d') {
            let v: Vec<Value> = m.iter().map(|c| c.map_or(Value::Undef, |(a, b)| self.new_array(alloc::vec![a.into(), b.into()]))).collect();
            let groups = self.groups(r, |_, i| v[i].clone());
            let x = self.new_array(v);
            if let Value::Obj(x) = x {
                self.set_raw(x, "groups", groups, WEC);
            }
            self.set_raw(o, "indices", x, WEC);
        }
        a
    }
    /// `RegExpExec`: passa dall'`exec` dell'oggetto, che può essere di chiunque.
    pub fn regexp_exec(&mut self, o: O, s: &Str) -> Res {
        let v = Value::Obj(o);
        let f = self.get(&v, "exec")?;
        if self.is_callable(&f) && f.obj() != Some(self.p.regexp_exec) {
            let r = self.call(&f, &v, &[s.clone().into()])?;
            if r.obj().is_none() && !matches!(r, Value::Null) {
                return self.fail("TypeError", "object null or function expected");
            }
            return Ok(r);
        }
        need(self, &v, "exec")?;
        Ok(match self.regex_run(o, s)? {
            Some((r, m)) => self.match_array(&r, s, &m),
            None => Value::Null,
        })
    }
    /// Avanti di un carattere, dopo un'occorrenza vuota.
    pub fn advance(&mut self, o: O, s: &Str, uni: bool) -> Result<(), Value> {
        let v = self.get(&o.into(), "lastIndex")?;
        let i = self.to_len(&v)?;
        self.put(&o.into(), "lastIndex", after(s, i, uni).into())
    }
    /// I gruppi dell'ultima ricerca riuscita: si rifà la ricerca da dove aveva trovato.
    fn last_caps(&self) -> Option<(Str, Caps)> {
        let (r, s, at) = self.last_match.as_ref()?;
        Some((s.clone(), r.exec(s, *at, &mut MAX_STEPS.clone()).ok()??))
    }
}

/// `this` deve essere un'espressione.
fn need(it: &mut Interp, t: &Value, name: &str) -> Result<O, Value> {
    match t {
        Value::Obj(o) if matches!(it.heap[*o].kind, Kind::Regex(_)) => Ok(*o),
        _ => {
            let s = it.show(t);
            it.fail("TypeError", &brief!("Receiver is not a RegExp: RegExp.prototype.{name} called on {s}"))
        }
    }
}
/// `this` basta che sia un oggetto.
fn object(it: &mut Interp, t: &Value, name: &str) -> Result<O, Value> {
    match t {
        Value::Obj(o) => Ok(*o),
        _ => it.fail("TypeError", &brief!("RegExp.prototype.{name} called on incompatible receiver")),
    }
}
fn flags_of(it: &mut Interp, t: &Value) -> Result<Str, Value> {
    let f = it.get(t, "flags")?;
    it.to_str(&f)
}
fn uni(f: &Str) -> bool {
    f.as_str().contains(['u', 'v'])
}

fn regexp(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (p, f) = (arg(a, 0), arg(a, 1));
    let like = it.is_regexp(p)?;
    let nt = match (it.nt, it.callee) {
        (Some(nt), _) => nt,
        (None, me) => {
            if like && f.is_undef() {
                let c = it.get(p, "constructor")?;
                if c.obj() == me {
                    return Ok(p.clone());
                }
            }
            it.p.regexp_ctor
        }
    };
    let (p, f) = match p.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Regex(r)) => (Value::from(r.source.as_str()), if f.is_undef() { r.flags.as_str().into() } else { f.clone() }),
        _ if like => (it.get(p, "source")?, if f.is_undef() { it.get(p, "flags")? } else { f.clone() }),
        _ => (p.clone(), f.clone()),
    };
    let proto = it.proto_from(nt, |p| p.regexp)?;
    let r = it.make_regex(&p, &f)?;
    Ok(it.new_regex(r, Some(proto)).into())
}
fn compile(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = need(it, t, "compile")?;
    let r = match arg(a, 0).obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Regex(_)) if !arg(a, 1).is_undef() => return it.fail("TypeError", "Invalid flags supplied to RegExp.prototype.compile"),
        Some(Kind::Regex(r)) => r.clone(),
        _ => it.make_regex(arg(a, 0), arg(a, 1))?,
    };
    it.heap[o].kind = Kind::Regex(r);
    it.put(t, "lastIndex", Value::Int(0))?;
    Ok(t.clone())
}
fn exec(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = need(it, t, "exec")?;
    let s = it.to_str(arg(a, 0))?;
    Ok(match it.regex_run(o, &s)? {
        Some((r, m)) => it.match_array(&r, &s, &m),
        None => Value::Null,
    })
}
fn test(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = object(it, t, "test")?;
    let s = it.to_str(arg(a, 0))?;
    if it.plain_regex(o).is_some() {
        return Ok(it.regex_run(o, &s)?.is_some().into());
    }
    Ok((!it.regexp_exec(o, &s)?.is_nil()).into())
}
fn to_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    object(it, t, "toString")?;
    let s = it.get(t, "source")?;
    let s = it.to_str(&s)?;
    let f = flags_of(it, t)?;
    Ok(format!("/{s}/{f}").into())
}

fn flag<const C: char>(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Regex(r)) => Ok(r.flags.contains(C).into()),
        _ if t.obj() == Some(it.p.regexp) => Ok(Value::Undef),
        _ => it.fail("TypeError", "RegExp flag getter called on non-RegExp object"),
    }
}
fn flags(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    object(it, t, "flags")?;
    let mut s = String::new();
    for (n, c) in [("hasIndices", 'd'), ("global", 'g'), ("ignoreCase", 'i'), ("multiline", 'm'), ("dotAll", 's'), ("unicode", 'u'), ("unicodeSets", 'v'), ("sticky", 'y')] {
        if truthy(&it.get(t, n)?) {
            s.push(c);
        }
    }
    Ok(s.into())
}
/// Il modello come si scriverebbe fra due barre.
fn source(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let r = match t.obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Regex(r)) if !r.source.is_empty() => r.clone(),
        Some(Kind::Regex(_)) => return Ok("(?:)".into()),
        _ if t.obj() == Some(it.p.regexp) => return Ok("(?:)".into()),
        _ => return it.fail("TypeError", "RegExp.prototype.source getter called on non-RegExp object"),
    };
    let (mut out, mut esc, mut class) = (String::with_capacity(r.source.len()), false, false);
    for c in r.source.chars() {
        let nl = match c {
            '\n' => "n",
            '\r' => "r",
            '\u{2028}' => "u2028",
            '\u{2029}' => "u2029",
            _ => "",
        };
        if !esc && (!nl.is_empty() || (c == '/' && !class)) {
            out.push('\\');
        }
        if nl.is_empty() {
            out.push(c);
        } else {
            out += nl;
        }
        match c {
            _ if esc => {}
            '[' => class = true,
            ']' => class = false,
            _ => {}
        }
        esc = c == '\\' && !esc;
    }
    Ok(out.into())
}

fn match_(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = object(it, t, "[Symbol.match]")?;
    let s = it.to_str(arg(a, 0))?;
    let f = flags_of(it, t)?;
    if !f.as_str().contains('g') {
        return it.regexp_exec(o, &s);
    }
    it.put(t, "lastIndex", Value::Int(0))?;
    let mut v = Vec::new();
    if let Some(r) = it.plain_regex(o) {
        let mut at = 0;
        while at <= s.units() {
            let Some(m) = it.regex_at(&r, &s, at)? else { break };
            let (a, b) = m[0].unwrap_or_default();
            it.more(&v)?;
            v.push(cut(it, &s, a, b));
            at = if a == b { after(&s, b, r.unicode) } else { b };
        }
    } else {
        loop {
            let m = it.regexp_exec(o, &s)?;
            if m.is_nil() {
                break;
            }
            let x = it.get(&m, "0")?;
            let x = it.to_str(&x)?;
            if x.units() == 0 {
                it.advance(o, &s, uni(&f))?;
            }
            it.more(&v)?;
            v.push(x.into());
        }
    }
    Ok(if v.is_empty() { Value::Null } else { it.new_array(v) })
}
fn match_all(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    object(it, t, "[Symbol.matchAll]")?;
    let s = it.to_str(arg(a, 0))?;
    let c = it.species(t, |p| p.regexp_ctor)?;
    let f = flags_of(it, t)?;
    let m = it.construct(&c, &[t.clone(), f.clone().into()], None)?;
    let at = it.get(t, "lastIndex")?;
    let at = it.to_len(&at)?;
    it.put(&m, "lastIndex", at.into())?;
    Ok(it.new_iter(it.p.regexp_iterator, coll::Iter::Match(m.obj(), s, f.as_str().contains('g'), uni(&f))))
}
fn search(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = object(it, t, "[Symbol.search]")?;
    let s = it.to_str(arg(a, 0))?;
    let old = it.get(t, "lastIndex")?;
    if !same_value(&old, &Value::Int(0), false) {
        it.put(t, "lastIndex", Value::Int(0))?;
    }
    let r = it.regexp_exec(o, &s)?;
    let now = it.get(t, "lastIndex")?;
    if !same_value(&now, &old, false) {
        it.put(t, "lastIndex", old)?;
    }
    if r.is_nil() { Ok(Value::Int(-1)) } else { it.get(&r, "index") }
}

/// Un'occorrenza da sostituire: testo trovato, dove, gruppi, gruppi con nome.
struct Hit(Str, usize, Vec<Value>, Value);

fn replace(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = object(it, t, "[Symbol.replace]")?;
    let s = it.to_str(arg(a, 0))?;
    let f = arg(a, 1);
    let tpl = if it.is_callable(f) { None } else { Some(it.to_str(f)?) };
    let fl = flags_of(it, t)?;
    let global = fl.as_str().contains('g');
    if global {
        it.put(t, "lastIndex", Value::Int(0))?;
    }
    let (mut out, mut end) = (String::new(), 0);
    let mut add = |it: &mut Interp, h: Hit| -> Result<(), Value> {
        let Hit(m, at, mut caps, groups) = h;
        let ahead = at >= end;
        if ahead {
            push(&mut out, &s, end, at);
        }
        let mut new = String::new();
        let to = if ahead { &mut out } else { &mut new };
        match &tpl {
            Some(t) => expand(it, to, t, &m, &s, at, &caps, &groups)?,
            None => {
                caps.insert(0, m.clone().into());
                caps.extend([at.into(), s.clone().into()]);
                if !groups.is_undef() {
                    caps.push(groups);
                }
                let r = it.call(f, &Value::Undef, &caps)?;
                to.push_str(it.to_str(&r)?.as_str());
            }
        }
        if ahead {
            end = at + m.units();
        }
        it.fits(out.len())
    };
    if let Some(r) = it.plain_regex(o) {
        let mut at = 0;
        while at <= s.units() {
            let m = if global { it.regex_at(&r, &s, at)? } else { it.regex_run(o, &s)?.map(|m| m.1) };
            let Some(m) = m else { break };
            let base = it.temps.len();
            let (x, y) = m[0].unwrap_or_default();
            let caps: Vec<Value> = m[1..].iter().map(|c| c.map_or(Value::Undef, |(a, b)| cut(it, &s, a, b))).collect();
            let groups = it.groups(&r, |_, i| caps[i - 1].clone());
            add(it, Hit(s.sub(x, y), x, caps, groups))?;
            it.temps.truncate(base);
            if !global {
                break;
            }
            at = if x == y { after(&s, y, r.unicode) } else { y };
        }
    } else {
        let mut hits = Vec::new();
        loop {
            let m = it.regexp_exec(o, &s)?;
            if m.is_nil() {
                break;
            }
            hits.push(m.clone());
            if !global {
                break;
            }
            let x = it.get(&m, "0")?;
            if it.to_str(&x)?.units() == 0 {
                it.advance(o, &s, uni(&fl))?;
            }
        }
        for h in hits {
            let n = it.length(h.obj().unwrap_or(o))?.max(1);
            let m = it.get(&h, "0")?;
            let m = it.to_str(&m)?;
            let at = it.get(&h, "index")?;
            let at = it.to_int(&at)?.clamp(0.0, s.units() as f64) as usize;
            let mut caps = Vec::new();
            for i in 1..n {
                let k = it.idx_key(i);
                let v = it.get_v(&h, &k)?;
                caps.push(if v.is_undef() { v } else { it.to_str(&v)?.into() });
            }
            let mut groups = it.get(&h, "groups")?;
            if tpl.is_some() && !groups.is_undef() {
                groups = it.to_object(&groups)?.into();
            }
            add(it, Hit(m, at, caps, groups))?;
        }
    }
    if end == 0 && out.is_empty() {
        return Ok(s.into());
    }
    push(&mut out, &s, end.min(s.units()), s.units());
    Ok(glue(out).into())
}

fn split(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = object(it, t, "[Symbol.split]")?;
    let s = it.to_str(arg(a, 0))?;
    let c = it.species(t, |p| p.regexp_ctor)?;
    let f = flags_of(it, t)?;
    // la conversione del limite può cambiare `exec` o l'espressione
    let plain = if c.obj() == Some(it.p.regexp_ctor) && arg(a, 1).obj().is_none() { it.plain_regex(o) } else { None };
    let by = if plain.is_some() {
        o
    } else {
        let g = if f.as_str().contains('y') { f.clone() } else { format!("{f}y").into() };
        it.construct(&c, &[t.clone(), g.into()], None)?.obj().unwrap_or(o)
    };
    let max = if arg(a, 1).is_undef() { u32::MAX } else { to_i32(it.to_num(arg(a, 1))?) as u32 } as usize;
    let (n, uni) = (s.units(), uni(&f));
    let mut v = Vec::new();
    if max == 0 {
        return Ok(it.new_array(v));
    }
    if n == 0 {
        let hit = match &plain {
            Some(r) => it.regex_at(r, &s, 0)?.is_some(),
            None => !it.regexp_exec(by, &s)?.is_nil(),
        };
        if !hit {
            v.push(s.into());
        }
        return Ok(it.new_array(v));
    }
    let (mut from, mut at) = (0, 0);
    while at < n {
        // dove comincia e finisce il prossimo separatore, e i suoi gruppi
        let (x, y, caps) = match &plain {
            Some(r) => match it.regex_at(r, &s, at)? {
                Some(m) => {
                    let (x, y) = m[0].unwrap_or_default();
                    (x, y, m[1..].iter().map(|c| c.map_or(Value::Undef, |(a, b)| cut(it, &s, a, b))).collect())
                }
                None if r.sticky => {
                    at = after(&s, at, uni);
                    continue;
                }
                None => break,
            },
            None => {
                let b = Value::Obj(by);
                it.put(&b, "lastIndex", at.into())?;
                let m = it.regexp_exec(by, &s)?;
                if m.is_nil() {
                    at = after(&s, at, uni);
                    continue;
                }
                let e = it.get(&b, "lastIndex")?;
                let e = it.to_len(&e)?.min(n);
                if e == from {
                    at = after(&s, at, uni);
                    continue;
                }
                // i gruppi si leggono dopo aver messo il pezzo: qui non fa differenza
                let k = it.length(m.obj().unwrap_or(o))?.max(1);
                let caps = (1..k).map(|i| it.get_v(&m, &Key::I(i as u32))).collect::<Result<Vec<_>, _>>()?;
                (at, e, caps)
            }
        };
        if x >= n {
            break;
        }
        if y == from {
            at = after(&s, x, uni);
            continue;
        }
        it.more(&v)?;
        v.push(cut(it, &s, from, x));
        v.extend(caps);
        if v.len() >= max {
            v.truncate(max);
            return Ok(it.new_array(v));
        }
        (from, at) = (y, y);
    }
    v.push(cut(it, &s, from, n));
    Ok(it.new_array(v))
}

/// `RegExp.escape`: il testo da cercare così com'è.
fn escape(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Str(s) = arg(a, 0) else { return it.fail("TypeError", "RegExp.escape requires a string") };
    let mut out = String::with_capacity(s.bytes() + 8);
    for n in points(s.as_str()) {
        it.fits(out.len())?;
        let c = char::from_u32(n).unwrap_or('\0');
        match c {
            _ if out.is_empty() && c.is_ascii_alphanumeric() => out += &format!("\\x{n:02x}"),
            '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' => out.extend(['\\', c]),
            '\t' => out += "\\t",
            '\n' => out += "\\n",
            '\u{b}' => out += "\\v",
            '\u{c}' => out += "\\f",
            '\r' => out += "\\r",
            _ if ",-=<>#&!%:;@~'`\"".contains(c) || is_white(c) || (0xd800..0xe000).contains(&n) => out += &if n < 256 { format!("\\x{n:02x}") } else { format!("\\u{n:04x}") },
            _ => push_point(&mut out, n),
        }
    }
    Ok(out.into())
}
/// `RegExp.$1` e compagni: i gruppi dell'ultima ricerca (10 testo, 11 trovato, 12 ultimo gruppo, 13 prima, 14 dopo).
fn legacy<const N: usize>(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    if t.obj() != Some(it.p.regexp_ctor) {
        return it.fail("TypeError", "RegExp legacy accessor called on incompatible receiver");
    }
    let Some((s, m)) = it.last_caps() else { return Ok("".into()) };
    let (x, y) = m[0].unwrap_or_default();
    let at = match N {
        10 => Some((0, s.units())),
        11 => Some((x, y)),
        12 if m.len() > 1 => m[m.len() - 1],
        13 => Some((0, x)),
        14 => Some((y, s.units())),
        n => m.get(n).copied().flatten(),
    };
    Ok(at.map_or("".into(), |(a, b)| cut(it, &s, a, b)))
}
/// `RegExp.input = …`: si accetta e non serve a niente.
fn set_input(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    if t.obj() == Some(it.p.regexp_ctor) { Ok(Value::Undef) } else { it.fail("TypeError", "RegExp legacy accessor called on incompatible receiver") }
}

pub static CTOR: Def = Def("RegExp", 2, regexp);
pub static STATIC: &[Def] = &[
    Def("escape", 1, escape), Def("get input", 0, legacy::<10>), Def("set input", 1, set_input), Def("get $_", 0, legacy::<10>), Def("set $_", 1, set_input), Def("get lastMatch", 0, legacy::<11>),
    Def("get $&", 0, legacy::<11>), Def("get lastParen", 0, legacy::<12>), Def("get $+", 0, legacy::<12>), Def("get leftContext", 0, legacy::<13>), Def("get $`", 0, legacy::<13>),
    Def("get rightContext", 0, legacy::<14>), Def("get $'", 0, legacy::<14>), Def("get $1", 0, legacy::<1>), Def("get $2", 0, legacy::<2>), Def("get $3", 0, legacy::<3>), Def("get $4", 0, legacy::<4>),
    Def("get $5", 0, legacy::<5>), Def("get $6", 0, legacy::<6>), Def("get $7", 0, legacy::<7>), Def("get $8", 0, legacy::<8>), Def("get $9", 0, legacy::<9>),
];
pub static PROTO: &[Def] = &[
    Def("exec", 1, exec), Def("get dotAll", 0, flag::<'s'>), Def("get flags", 0, flags), Def("get global", 0, flag::<'g'>), Def("get hasIndices", 0, flag::<'d'>), Def("get ignoreCase", 0, flag::<'i'>),
    Def("get multiline", 0, flag::<'m'>), Def("get source", 0, source), Def("get sticky", 0, flag::<'y'>), Def("get unicode", 0, flag::<'u'>), Def("get unicodeSets", 0, flag::<'v'>), Def("compile", 2, compile),
    Def("toString", 0, to_string), Def("test", 1, test), Def("@@match", 1, match_), Def("@@matchAll", 1, match_all), Def("@@replace", 2, replace), Def("@@search", 1, search), Def("@@split", 2, split),
];
