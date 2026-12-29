//! Base 64 ed esadecimale: `atob`, `btoa` e i metodi di `Uint8Array`.
use super::typed::{this, view};
use super::value::*;
use super::*;

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const ALPHABET: (&str, &[&str]) = ("alphabet", &["base64", "base64url"]);
/// Cosa fare con un ultimo gruppo incompleto.
const LAST: (&str, &[&str]) = ("lastChunkHandling", &["loose", "strict", "stop-before-partial"]);
const STRICT: usize = 1;
const STOP: usize = 2;

pub fn encode(b: &[u8], url: bool, pad: bool) -> String {
    let tab = if url { URL } else { STD };
    let mut out = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = c.iter().fold(0, |n, x| n << 8 | *x as u32) << (8 * (3 - c.len()));
        for k in 0..4 {
            if k <= c.len() {
                out.push(tab[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// Quanto testo è servito, i byte (fino a `max`) e se il testo è sbagliato.
type Got = (usize, Vec<u8>, bool);

fn decode(s: &Str, url: bool, last: usize, max: usize) -> Got {
    let n = s.units();
    let (mut read, mut out) = (0, Vec::with_capacity(max.min(n / 4 * 3 + 3)));
    if max == 0 {
        return (0, out, false);
    }
    let skip = |mut i: usize| {
        while matches!(s.at(i), Some(9 | 10 | 12 | 13 | 32)) {
            i += 1;
        }
        i
    };
    // `k` caratteri da 6 bit del gruppo aperto
    let (mut acc, mut k, mut i) = (0u32, 0, 0);
    let tail = |mut out: Vec<u8>, acc: u32, k: i32| {
        out.push((acc >> (6 * k - 8)) as u8);
        if k == 3 {
            out.push((acc >> 2) as u8);
        }
        (n, out, false)
    };
    loop {
        i = skip(i);
        let Some(c) = s.at(i) else {
            return match k {
                0 => (n, out, false),
                _ if last == STOP => (read, out, false),
                1 => (read, out, true),
                _ if last == STRICT => (read, out, true),
                _ => tail(out, acc, k),
            };
        };
        i += 1;
        let v = match c {
            65..=90 => c - 65,
            97..=122 => c - 71,
            48..=57 => c + 4,
            43 if !url => 62,
            47 if !url => 63,
            45 if url => 62,
            95 if url => 63,
            61 if k >= 2 => {
                i = skip(i);
                if k == 2 {
                    match s.at(i) {
                        None => return (read, out, last != STOP),
                        Some(61) => i = skip(i + 1),
                        _ => {}
                    }
                }
                let extra = acc & if k == 2 { 15 } else { 3 };
                return if i < n || (last == STRICT && extra != 0) { (read, out, true) } else { tail(out, acc, k) };
            }
            _ => return (read, out, true),
        };
        if k >= 2 && max - out.len() == k as usize - 1 {
            return (read, out, false);
        }
        (acc, k) = (acc << 6 | v as u32, k + 1);
        if k == 4 {
            out.extend([(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            (acc, k, read) = (0, 0, i);
            if out.len() == max {
                return (read, out, false);
            }
        }
    }
}
fn unhex(s: &Str, max: usize) -> Got {
    let mut out = Vec::with_capacity(max.min(s.units() / 2));
    if s.units() & 1 == 1 {
        return (0, out, true);
    }
    let digit = |i| s.at(i).and_then(|c| char::from_u32(c as u32)?.to_digit(16));
    let mut i = 0;
    while i < s.units() && out.len() < max {
        let (Some(a), Some(b)) = (digit(i), digit(i + 1)) else { return (i, out, true) };
        out.push((a << 4 | b) as u8);
        i += 2;
    }
    (i, out, false)
}

fn first(it: &mut Interp, a: &[Value]) -> Result<Str, Value> {
    match a {
        [] => it.fail("TypeError", "1 argument required, but only 0 present."),
        a => it.to_str(&a[0]),
    }
}
fn btoa(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = first(it, a)?;
    if s.as_str().chars().any(|c| c as u32 > 255) {
        return it.dom_error("InvalidCharacterError", "The string to be encoded contains characters outside of the Latin1 range.");
    }
    it.fits(s.units() * 2)?;
    let mut b = Vec::with_capacity(s.units());
    b.extend(s.as_str().chars().map(|c| c as u8));
    Ok(encode(&b, false, true).into())
}
fn atob(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = first(it, a)?;
    match decode(&s, false, 0, usize::MAX) {
        (_, b, false) => {
            let mut out = it.text(b.len() + b.iter().filter(|b| **b > 127).count())?;
            out.extend(b.iter().map(|b| *b as char));
            Ok(out.into())
        }
        _ => it.dom_error("InvalidCharacterError", "The string to be decoded is not correctly encoded."),
    }
}

/// Il valore di un'opzione fra quelli ammessi; il primo se manca.
fn option(it: &mut Interp, o: &Value, (name, all): (&str, &[&str])) -> Result<usize, Value> {
    let v = match o {
        Value::Undef => return Ok(0),
        Value::Obj(_) => it.get(o, name)?,
        _ => return it.fail("TypeError", "options must be an object"),
    };
    let i = match &v {
        Value::Undef => Some(0),
        Value::Str(s) => all.iter().position(|x| *x == s.as_str()),
        _ => None,
    };
    i.map_or_else(|| it.fail("TypeError", &brief!("Invalid value for option '{name}'")), Ok)
}
fn text(it: &mut Interp, v: &Value) -> Result<Str, Value> {
    v.str().cloned().map_or_else(|| it.fail("TypeError", "expected input to be a string"), Ok)
}
fn only_u8(it: &mut Interp, t: &Value) -> Result<(), Value> {
    if view(it, t)?.ty == 1 { Ok(()) } else { it.fail("TypeError", "this is not a Uint8Array") }
}
fn bad<X>(it: &mut Interp) -> Result<X, Value> {
    it.fail("SyntaxError", "The input is not correctly encoded")
}
fn fresh(it: &mut Interp, (_, b, wrong): Got) -> Res {
    if wrong { bad(it) } else { Ok(it.new_view(1, b)) }
}
/// Scrive nell'array quello che si è letto, anche prima di un errore.
fn store(it: &mut Interp, t: &Value, f: impl Fn(usize) -> Got) -> Res {
    let (_, w) = this(it, t)?;
    let (read, b, wrong) = f(w.len);
    if let Kind::Buf(Some(to)) = &mut it.heap[w.buf].kind {
        to[w.off..w.off + b.len()].copy_from_slice(&b);
    }
    if wrong {
        return bad(it);
    }
    let o = it.new_obj();
    for (k, n) in [("read", read), ("written", b.len())] {
        it.set_raw(o, k, n.into(), WEC);
    }
    Ok(o.into())
}

fn from_base64(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = text(it, arg(a, 0))?;
    let (url, last) = (option(it, arg(a, 1), ALPHABET)? == 1, option(it, arg(a, 1), LAST)?);
    fresh(it, decode(&s, url, last, usize::MAX))
}
fn from_hex(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = text(it, arg(a, 0))?;
    fresh(it, unhex(&s, usize::MAX))
}
fn set_base64(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    only_u8(it, t)?;
    let s = text(it, arg(a, 0))?;
    let (url, last) = (option(it, arg(a, 1), ALPHABET)? == 1, option(it, arg(a, 1), LAST)?);
    store(it, t, |max| decode(&s, url, last, max))
}
fn set_hex(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    only_u8(it, t)?;
    let s = text(it, arg(a, 0))?;
    store(it, t, |max| unhex(&s, max))
}
fn to_base64(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    only_u8(it, t)?;
    let url = option(it, arg(a, 0), ALPHABET)? == 1;
    let bare = arg(a, 0).obj().is_some() && truthy(&it.get(arg(a, 0), "omitPadding")?);
    let (_, w) = this(it, t)?;
    it.fits(w.len * 2)?;
    Ok(encode(it.bytes_of(t).unwrap_or(&[]), url, !bare).into())
}
fn to_hex(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    only_u8(it, t)?;
    let (_, w) = this(it, t)?;
    it.fits(w.len * 3)?;
    Ok(it.bytes_of(t).unwrap_or(&[]).iter().map(|b| format!("{b:02x}")).collect::<String>().into())
}

pub static GLOBAL: &[Def] = &[Def("btoa", 1, btoa), Def("atob", 1, atob)];
pub static STATIC: &[Def] = &[Def("fromBase64", 1, from_base64), Def("fromHex", 1, from_hex)];
pub static PROTO: &[Def] = &[Def("setFromBase64", 1, set_base64), Def("setFromHex", 1, set_hex), Def("toBase64", 0, to_base64), Def("toHex", 0, to_hex)];
