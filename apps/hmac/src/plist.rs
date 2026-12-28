//! Elenchi scritti su file: le tre forme dei `.plist` (XML, binaria, quella antica coi `=` e i `;`, che è anche quella dei `.strings`), e JSON.
use crate::cf::{self, Body::*, *};
use crate::found::*;
use crate::objc::*;
use crate::*;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Quello che c'è in un file; zero se non si legge.
pub fn read(p: &str) -> Ref { folder::slurp(p).ok().and_then(|b| parse(&b)).unwrap_or(0) }
pub fn parse(b: &[u8]) -> Option<Ref> {
    if b.starts_with(b"bplist0") { return Packed::open(b); }
    let t: String = match b { [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..] => String::from_utf16_lossy(&decode(b, 0x100)?), [0xEF, 0xBB, 0xBF, r @ ..] => String::from_utf8_lossy(r).into(), _ => String::from_utf8_lossy(b).into() };
    let s = t.trim_start();
    if s.starts_with("<?xml") || s.starts_with("<!DOCTYPE") || s.starts_with("<plist") { let mut r = s; return xml(&mut r); }
    let mut o = Old { s: &t };
    o.skip();
    if o.s.is_empty() { return Some(empty_map()); }
    if o.s.starts_with(['{', '(', '<']) { return o.value(); }
    // Un `.strings`: solo coppie, senza graffe.
    let mut k = Old { s: o.s };
    k.pairs().or_else(|| o.value())
}
fn mapped(v: Vec<(Ref, Ref)>) -> Ref { let r = empty_map(); unsafe { if let Some(m) = map(r) { for (k, v) in v { m.put(k, v, 2); CFRelease(k); CFRelease(v); } } } r }

/// Il prossimo segno `<…>` e il testo prima.
fn tag<'a>(s: &mut &'a str) -> Option<(&'a str, &'a str)> {
    loop {
        let i = s.find('<')?;
        let before = &s[..i];
        if s[i..].starts_with("<!--") { *s = &s[i + s[i..].find("-->")? + 3..]; continue; }
        if let Some(r) = s[i..].strip_prefix("<![CDATA[") { let e = r.find("]]>")?; *s = &r[e + 3..]; return Some((&r[..e], "")); }
        let e = i + s[i..].find('>')?;
        let t = &s[i + 1..e];
        *s = &s[e + 1..];
        if t.starts_with(['?', '!']) { continue; }
        return Some((before, t));
    }
}
pub fn plain(t: &str) -> String {
    let (mut o, mut r) = (String::new(), t);
    while let Some(i) = r.find('&') {
        o += &r[..i];
        let Some(e) = r[i..].find(';') else { break };
        let n = &r[i + 1..i + e];
        o.push(match n { "lt" => '<', "gt" => '>', "amp" => '&', "quot" => '"', "apos" => '\'', _ => n.strip_prefix("#x").map_or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32).unwrap_or('?') });
        r = &r[i + e + 1..];
    }
    o + r
}
fn xml(s: &mut &str) -> Option<Ref> { loop { let (_, t) = tag(s)?; if !t.starts_with("plist") { return node(s, t); } } }
fn node(s: &mut &str, t: &str) -> Option<Ref> {
    let (name, closed) = (t.trim_end_matches('/').split_whitespace().next()?, t.ends_with('/'));
    if let "true" | "false" = name { if !closed { tag(s)?; } return Some(if name == "true" { unsafe { kCFBooleanTrue as Ref } } else { unsafe { kCFBooleanFalse as Ref } }); }
    if name == "array" || name == "dict" {
        let mut v = Vec::new();
        if !closed { loop { let (_, t) = tag(s)?; if t.starts_with('/') { break; } v.push(if t.trim_end_matches('/') == "key" { cf::new(&inside(s, t)?) } else { node(s, t)? }); } }
        return Some(if name == "array" { listed(v) } else { mapped(v.chunks_exact(2).map(|c| (c[0], c[1])).collect()) });
    }
    let x = inside(s, t)?;
    let w = x.trim();
    Some(match name {
        "string" | "key" => cf::new(&x), "integer" => made(Int(w.strip_prefix("0x").map_or_else(|| w.trim_start_matches('+').parse().or_else(|_| w.parse::<u64>().map(|v| v as i64)).ok(), |h| i64::from_str_radix(h, 16).ok())?, 4)),
        "real" => made(Real(w.parse().ok()?, 6)), "data" => made(Data(from64(w.as_bytes())?)), "date" => made(Date(time::read("%Y-%m-%dT%H:%M:%SZ", w, Some("GMT"))? - SINCE_1970)), _ => return None,
    })
}
/// Il testo fino alla chiusura.
fn inside(s: &mut &str, t: &str) -> Option<String> {
    let mut o = String::new();
    if t.ends_with('/') { return Some(o); }
    loop { let raw = s.starts_with("<![CDATA["); let (b, t) = tag(s)?; if raw { o += b; } else { o += &plain(b); } if t.starts_with('/') { return Some(o); } }
}

/// La forma antica.
struct Old<'a> { s: &'a str }
impl Old<'_> {
    fn skip(&mut self) {
        loop {
            self.s = self.s.trim_start();
            if self.s.starts_with("//") { self.s = self.s.find('\n').map_or("", |i| &self.s[i..]); } else if self.s.starts_with("/*") { self.s = self.s.find("*/").map_or("", |i| &self.s[i + 2..]); } else { return; }
        }
    }
    fn take(&mut self, c: char) -> bool { self.skip(); if let Some(r) = self.s.strip_prefix(c) { self.s = r; true } else { false } }
    fn word(&mut self) -> Option<String> {
        self.skip();
        let q = self.s.chars().next()?;
        if q != '"' && q != '\'' {
            let n = self.s.find(|c: char| !(c.is_alphanumeric() || "_$/:.-".contains(c))).unwrap_or(self.s.len());
            let w = &self.s[..n];
            self.s = &self.s[n..];
            return (n > 0).then(|| w.into());
        }
        let (mut o, mut it) = (String::new(), self.s.char_indices().skip(1).peekable());
        while let Some((i, c)) = it.next() {
            if c == q { self.s = &self.s[i + 1..]; return Some(o); }
            if c != '\\' { o.push(c); continue; }
            let c = it.next()?.1;
            match c {
                'n' => o.push('\n'), 't' => o.push('\t'), 'r' => o.push('\r'),
                'U' | 'u' => { let mut v = 0; for _ in 0..4 { let Some(d) = it.peek().and_then(|c| c.1.to_digit(16)) else { break }; v = v * 16 + d; it.next(); } o.push(char::from_u32(v).unwrap_or('?')); }
                '0'..='7' => { let mut v = c as u32 - 48; for _ in 0..2 { let Some(d) = it.peek().and_then(|c| c.1.to_digit(8)) else { break }; v = v * 8 + d; it.next(); } o.push(char::from_u32(v).unwrap_or('?')); }
                c => o.push(c),
            }
        }
        None
    }
    fn pairs(&mut self) -> Option<Ref> {
        let mut v = Vec::new();
        loop {
            self.skip();
            if self.s.is_empty() || self.s.starts_with('}') { return Some(mapped(v)); }
            let k = cf::new(&self.word()?);
            let x = if self.take('=') { self.value()? } else { unsafe { held(k) } };
            v.push((k, x));
            if !self.take(';') && !self.s.is_empty() && !self.s.starts_with('}') { return None; }
        }
    }
    fn value(&mut self) -> Option<Ref> {
        if self.take('{') { let r = self.pairs()?; return self.take('}').then_some(r); }
        if self.take('(') { let mut v = Vec::new(); while !self.take(')') { v.push(self.value()?); if !self.take(',') { return self.take(')').then(|| listed(v)); } } return Some(listed(v)); }
        if self.take('<') { let e = self.s.find('>')?; let h: Vec<u8> = self.s[..e].bytes().filter(|c| !c.is_ascii_whitespace()).collect(); self.s = &self.s[e + 1..]; return Some(made(Data(h.chunks_exact(2).map(|c| core::str::from_utf8(c).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).collect::<Option<_>>()?))); }
        self.word().map(|w| cf::new(&w))
    }
}

/// La forma binaria: in fondo c'è dove comincia ogni cosa.
struct Packed<'a> { b: &'a [u8], at: usize, wide: usize, refs: usize, n: usize }
impl Packed<'_> {
    fn open(b: &[u8]) -> Option<Ref> {
        let t = b.len().checked_sub(32)?;
        let p = Packed { b, wide: b[t + 6] as usize, refs: b[t + 7] as usize, n: 0, at: 0 };
        let p = Packed { n: p.num(t + 8, 8)?, at: p.num(t + 24, 8)?, ..p };
        p.one(p.num(t + 16, 8)?, 0)
    }
    fn num(&self, at: usize, n: usize) -> Option<usize> { Some(self.b.get(at..at.checked_add(n)?)?.iter().fold(0, |v, &c| v << 8 | c as usize)) }
    fn one(&self, i: usize, deep: usize) -> Option<Ref> {
        if i >= self.n || deep > 64 { return None; }
        let at = self.num(self.at + i * self.wide, self.wide)?;
        let m = *self.b.get(at)?;
        let (mut n, mut p) = ((m & 15) as usize, at + 1);
        if m >> 4 >= 4 && n == 15 { let w = 1 << (*self.b.get(p)? & 15); n = self.num(p + 1, w)?; p += 1 + w; }
        let part = |n: usize| self.b.get(p..p.checked_add(n)?);
        Some(match m >> 4 {
            0 => match m { 8 => unsafe { kCFBooleanFalse as Ref }, 9 => unsafe { kCFBooleanTrue as Ref }, _ => unsafe { kCFNull as Ref } },
            1 => { let w = 1 << n; let v = self.num(p + if w > 8 { w - 8 } else { 0 }, w.min(8))?; made(Int(v as i64, if w > 4 { 4 } else { 3 })) }
            2 => made(match n { 2 => Real(f32::from_bits(self.num(p, 4)? as u32) as f64, 5), _ => Real(f64::from_bits(self.num(p, 8)? as u64), 6) }),
            3 => made(Date(f64::from_bits(self.num(p, 8)? as u64))), 4 => made(Data(part(n)?.to_vec())), 5 => made(Text(part(n)?.iter().map(|&c| c as u16).collect(), Vec::new())),
            6 => made(Text(part(n.checked_mul(2)?)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect(), Vec::new())), 8 => made(Int(self.num(p, n + 1)? as i64, 4)),
            10 | 12 => listed((0..n).map(|k| self.one(self.num(p + k * self.refs, self.refs)?, deep + 1)).collect::<Option<_>>()?),
            13 => mapped((0..n).map(|k| Some((self.one(self.num(p + k * self.refs, self.refs)?, deep + 1)?, self.one(self.num(p + (n + k) * self.refs, self.refs)?, deep + 1)?))).collect::<Option<_>>()?),
            _ => return None,
        })
    }
}

fn safe(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
unsafe fn show(o: &mut String, r: Ref, deep: usize) {
    let tab = "\t".repeat(deep);
    *o += &tab;
    let line = match body(r) {
        Bool(b) => if *b { "<true/>".into() } else { "<false/>".into() }, Int(i, _) => alloc::format!("<integer>{i}</integer>"), Real(f, _) => alloc::format!("<real>{f}</real>"), Data(d) => alloc::format!("<data>{}</data>", to64(d)),
        Date(t) => alloc::format!("<date>{}</date>", time::written("%Y-%m-%dT%H:%M:%SZ", *t + SINCE_1970, None)),
        List(v, _) => { *o += "<array>\n"; for &x in v.iter() { show(o, x, deep + 1); } tab + "</array>" }
        Dict(m) => { *o += "<dict>\n"; let mut v: Vec<(String, Ref)> = m.in_order().into_iter().map(|e| (string(e.0), e.1)).collect(); v.sort(); for (k, x) in v { *o += &alloc::format!("{tab}\t<key>{}</key>\n", safe(&k)); show(o, x, deep + 1); } tab + "</dict>" }
        _ => alloc::format!("<string>{}</string>", safe(&string(r))),
    };
    *o += &line;
    o.push('\n');
}
/// Sempre in XML.
pub unsafe fn write(r: Ref) -> Vec<u8> { let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n"); show(&mut o, r, 0); (o + "</plist>\n").into_bytes() }
unsafe fn fits(r: Ref) -> bool { match body(r) { List(v, _) => v.iter().all(|&x| fits(x)), Dict(m) => m.in_order().iter().all(|e| is_kind(e.0, &NSString.class) && fits(e.1)), Bool(_) | Int(..) | Real(..) | Data(_) | Date(_) => true, _ => is_kind(r, &NSString.class) } }
unsafe fn got(b: &[u8], err: *mut Ref) -> Ref { parse(b).unwrap_or_else(|| { folder::oops(err, 3840, ""); 0 }) }
fn form(b: &[u8]) -> isize { if b.starts_with(b"bplist") { 200 } else if b.trim_ascii_start().starts_with(b"<") { 100 } else { 1 } }

c! {
    fn CFPropertyListCreateWithData(_a: usize, d: Ref, _how: usize, f: *mut isize, err: *mut Ref) -> Ref { let b = data(d); if !f.is_null() { *f = form(b); } let mut e = 0; let r = got(b, &mut e); if e != 0 && !err.is_null() { *err = held(e); } r }
    fn CFPropertyListCreateFromXMLData(_a: usize, d: Ref, _how: usize, _err: *mut Ref) -> Ref { got(data(d), core::ptr::null_mut()) }
    fn CFPropertyListCreateData(_a: usize, r: Ref, _f: isize, _how: usize, _err: *mut Ref) -> Ref { if fits(r) { made(Data(write(r))) } else { 0 } }
    fn CFPropertyListCreateXMLData(_a: usize, r: Ref) -> Ref { if fits(r) { made(Data(write(r))) } else { 0 } }
    fn CFPropertyListCreateDeepCopy(_a: usize, r: Ref, _how: usize) -> Ref { deep(r) }
    fn CFPropertyListIsValid(r: Ref, _f: isize) -> bool { fits(r) }
}
pub unsafe fn deep(r: Ref) -> Ref { match body(r) { List(v, _) => listed(v.clone().into_iter().map(|x| deep(x)).collect()), Dict(m) => mapped(m.in_order().into_iter().map(|e| (deep(e.0), deep(e.1))).collect()), Text(..) => CFStringCreateCopy(0, r), Data(d) => made(Data(d.clone())), _ => held(r) } }
class! { NSPropertyListSerialization: NSObject;
    + "propertyListWithData:options:format:error:"(_c, d: Ref, _how: usize, f: *mut isize, err: *mut Ref) -> Ref { let b = data(d); if !f.is_null() { *f = form(b); } auto(got(b, err)) }
    + "propertyListFromData:mutabilityOption:format:errorDescription:"(_c, d: Ref, _how: usize, f: *mut isize, err: *mut Ref) -> Ref { let b = data(d); if !f.is_null() { *f = form(b); } let r = auto(got(b, core::ptr::null_mut())); if !err.is_null() { *err = if r == 0 { words("Unexpected data") } else { 0 }; } r }
    + "dataWithPropertyList:format:options:error:"(_c, r: Ref, _f: isize, _how: usize, err: *mut Ref) -> Ref { if fits(r) { auto(made(Data(write(r)))) } else { folder::oops(err, 3851, ""); 0 } }
    + "dataFromPropertyList:format:errorDescription:"(_c, r: Ref, _f: isize, _err: *mut Ref) -> Ref { if fits(r) { auto(made(Data(write(r)))) } else { 0 } }
    + "propertyList:isValidForFormat:"(_c, r: Ref, _f: isize) -> bool { fits(r) }
}

struct Json<'a> { b: &'a [u8], i: usize }
impl Json<'_> {
    fn next(&mut self) -> Option<u8> { while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) { self.i += 1; } self.b.get(self.i).copied() }
    fn take(&mut self, c: u8) -> bool { let y = self.next() == Some(c); self.i += y as usize; y }
    fn text(&mut self) -> Option<String> {
        if !self.take(b'"') { return None; }
        let mut o: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(o).ok(),
                b'\\' => { let c = *self.b.get(self.i)?; self.i += 1; match c {
                    b'n' => o.push(10), b't' => o.push(9), b'r' => o.push(13), b'b' => o.push(8), b'f' => o.push(12),
                    b'u' => { let four = |s: &mut Self| { let h = core::str::from_utf8(s.b.get(s.i..s.i + 4)?).ok()?; s.i += 4; u16::from_str_radix(h, 16).ok() }; let mut u = alloc::vec![four(self)?]; if u[0] & 0xFC00 == 0xD800 && self.b[self.i..].starts_with(b"\\u") { self.i += 2; u.push(four(self)?); } o.extend(String::from_utf16_lossy(&u).bytes()); }
                    c => o.push(c),
                } }
                c => o.push(c),
            }
        }
    }
    fn value(&mut self, deep: usize) -> Option<Ref> {
        if deep > 500 { return None; }
        match self.next()? {
            b'"' => self.text().map(|t| cf::new(&t)),
            b'{' => { self.i += 1; let mut v = Vec::new(); if self.take(b'}') { return Some(empty_map()); } loop { self.next(); let k = cf::new(&self.text()?); if !self.take(b':') { return None; } v.push((k, self.value(deep + 1)?)); if self.take(b'}') { return Some(mapped(v)); } if !self.take(b',') { return None; } } }
            b'[' => { self.i += 1; let mut v = Vec::new(); if self.take(b']') { return Some(listed(v)); } loop { v.push(self.value(deep + 1)?); if self.take(b']') { return Some(listed(v)); } if !self.take(b',') { return None; } } }
            _ => {
                let n = self.b[self.i..].iter().take_while(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)).count();
                let w = core::str::from_utf8(&self.b[self.i..self.i + n]).ok()?;
                self.i += n;
                unsafe { match w { "true" => Some(kCFBooleanTrue as Ref), "false" => Some(kCFBooleanFalse as Ref), "null" => Some(kCFNull as Ref), _ => w.parse().map(|i| made(Int(i, 4))).or_else(|_| w.parse().map(|f| made(Real(f, 6)))).ok() } }
            }
        }
    }
}
fn quote(t: &str) -> String { let mut o = String::from("\""); for c in t.chars() { match c { '"' => o += "\\\"", '\\' => o += "\\\\", '\n' => o += "\\n", '\t' => o += "\\t", '\r' => o += "\\r", '/' => o += "\\/", c if (c as u32) < 32 => o += &alloc::format!("\\u{:04x}", c as u32), c => o.push(c) } } o.push('"'); o }
unsafe fn json(o: &mut String, r: Ref, how: usize, deep: usize) {
    let line = |n: usize| if how & 1 != 0 { ["\n", &"  ".repeat(n)].concat() } else { String::new() };
    match body(r) {
        Bool(b) => *o += if *b { "true" } else { "false" }, Int(i, _) => *o += &i.to_string(), Real(f, _) => *o += &f.to_string(), _ if r == kCFNull as Ref => *o += "null",
        List(v, _) => { o.push('['); for (i, &x) in v.iter().enumerate() { if i > 0 { o.push(','); } *o += &line(deep + 1); json(o, x, how, deep + 1); } if !v.is_empty() { *o += &line(deep); } o.push(']'); }
        Dict(m) => { let mut v: Vec<(String, Ref)> = m.in_order().into_iter().map(|e| (string(e.0), e.1)).collect(); if how & 2 != 0 { v.sort(); } o.push('{'); for (i, (k, x)) in v.iter().enumerate() { if i > 0 { o.push(','); } *o += &line(deep + 1); *o += &quote(k); *o += if how & 1 != 0 { " : " } else { ":" }; json(o, *x, how, deep + 1); } if !v.is_empty() { *o += &line(deep); } o.push('}'); }
        _ => *o += &quote(&string(r)),
    }
}
class! { NSJSONSerialization: NSObject;
    + "JSONObjectWithData:options:error:"(_c, d: Ref, _how: usize, err: *mut Ref) -> Ref { let mut j = Json { b: data(d), i: 0 }; match j.value(0) { Some(r) if j.next().is_none() => auto(r), _ => { folder::oops(err, 3840, ""); 0 } } }
    + "dataWithJSONObject:options:error:"(_c, r: Ref, how: usize, _err: *mut Ref) -> Ref { let mut o = String::new(); json(&mut o, r, how, 0); auto(made(Data(o.into_bytes()))) }
    + "isValidJSONObject:"(_c, r: Ref) -> bool { matches!(body(r), List(..) | Dict(_)) }
}
