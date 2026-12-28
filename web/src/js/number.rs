//! `Number`, `BigInt`, `parseInt`, `parseFloat` e la codifica degli indirizzi.
use super::value::*;
use super::*;
use alloc::vec::Vec;

impl Interp {
    /// `ToBigInt`
    pub fn to_bigint(&mut self, v: &Value) -> Result<Rc<Big>, Value> {
        match self.to_prim(v, Hint::Num)? {
            Value::Big(b) => Ok(b),
            Value::Bool(b) => Ok(Rc::new(Big::from_i64(b as i64))),
            Value::Str(s) => match self.read_big(&s) {
                Some(b) => Ok(Rc::new(b)),
                None => self.fail("SyntaxError", &brief!("Cannot convert {s} to a BigInt")),
            },
            v => {
                let s = self.show(&v);
                self.fail("TypeError", &brief!("Cannot convert {s} to a BigInt"))
            }
        }
    }
}

fn number(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let n = match a.first() {
        None => Value::Int(0),
        Some(v) => match it.to_numeric(v)? {
            Value::Big(b) => Value::num(b.to_f64()),
            v => v,
        },
    };
    let Some(nt) = it.nt else { return Ok(n) };
    let p = it.proto_from(nt, |p| p.number)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::Prim(n), 0)).into())
}
fn is_finite(_it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(arg(a, 0).as_num().is_some_and(f64::is_finite).into())
}
fn is_nan(_it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(arg(a, 0).as_num().is_some_and(f64::is_nan).into())
}
fn is_integer(_it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(arg(a, 0).as_num().is_some_and(|n| n.is_finite() && math::trunc(n) == n).into())
}
fn is_safe(_it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(arg(a, 0).as_num().is_some_and(|n| n.abs() <= 9007199254740991.0 && math::trunc(n) == n).into())
}
fn g_is_finite(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(it.to_num(arg(a, 0))?.is_finite().into())
}
fn g_is_nan(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(it.to_num(arg(a, 0))?.is_nan().into())
}
fn parse_float(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let v @ Value::Int(_) = arg(a, 0) {
        return Ok(v.clone());
    }
    let s = it.to_str(arg(a, 0))?;
    let t = s.as_str().trim_start_matches(is_white);
    let b = t.as_bytes();
    let sign = matches!(b.first(), Some(b'+' | b'-')) as usize;
    if t[sign..].starts_with("Infinity") {
        return Ok(Value::Num(if b[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY }));
    }
    let run = |i: usize| b.get(i..).map_or(0, |b| b.iter().take_while(|c| c.is_ascii_digit()).count());
    let whole = run(sign);
    let mut end = sign + whole;
    let mut frac = 0;
    if b.get(end) == Some(&b'.') {
        frac = run(end + 1);
        end += if whole + frac > 0 { 1 + frac } else { 0 };
    }
    if whole + frac == 0 {
        return Ok(Value::Num(f64::NAN));
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let s = matches!(b.get(end + 1), Some(b'+' | b'-')) as usize;
        let n = run(end + 1 + s);
        end += if n > 0 { 1 + s + n } else { 0 };
    }
    Ok(Value::num(t[..end].parse().unwrap_or(f64::NAN)))
}
fn parse_int(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let (v @ Value::Int(_), Value::Undef | Value::Int(10)) = (arg(a, 0), arg(a, 1)) {
        return Ok(v.clone());
    }
    let s = it.to_str(arg(a, 0))?;
    let mut r = to_i32(it.to_num(arg(a, 1))?);
    let mut t = s.as_str().trim_start_matches(is_white);
    let neg = t.starts_with('-');
    t = t.strip_prefix(['+', '-']).unwrap_or(t);
    if r == 0 || r == 16 {
        if let Some(x) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            (t, r) = (x, 16);
        }
    }
    r = if r == 0 { 10 } else { r };
    if !(2..=36).contains(&r) {
        return Ok(Value::Num(f64::NAN));
    }
    let r = r as u32;
    let n = t.chars().take_while(|c| c.is_digit(r)).count();
    if n == 0 {
        return Ok(Value::Num(f64::NAN));
    }
    let v = match u64::from_str_radix(&t[..n], r) {
        Ok(v) if v < 1 << 53 => v as f64,
        _ if r == 10 => t[..n].parse().unwrap_or(f64::INFINITY),
        // oltre 1024 cifre, in ogni base, è più del numero più grande
        _ => Some(t[..n].trim_start_matches('0')).filter(|t| t.len() <= 1024).and_then(|t| Big::digits(t, r)).map_or(f64::INFINITY, |b| b.to_f64()),
    };
    Ok(Value::num(if neg { -v } else { v }))
}

fn this(it: &mut Interp, t: &Value, name: &str) -> Result<f64, Value> {
    if let Some(n) = t.as_num() {
        return Ok(n);
    }
    if let Value::Obj(o) = t {
        if let Kind::Prim(v) = &it.heap[*o].kind {
            if let Some(n) = v.as_num() {
                return Ok(n);
            }
        }
    }
    it.fail("TypeError", &brief!("Number.prototype.{name} requires that 'this' be a Number"))
}
/// `x · 10^p` senza errori: all'intero più vicino (a metà si va in su), o senza `near` quello sotto.
fn scaled(x: f64, p: i32, near: bool) -> Big {
    let bits = x.to_bits();
    let (e, m) = ((bits >> 52 & 0x7ff) as i64, bits & 0xf_ffff_ffff_ffff);
    let (m, e) = if e == 0 { (m, -1074) } else { (m | 1 << 52, e - 1075) };
    let ten = |n: i32| Big::from_i64(10).pow(&Big::from_i64(n.max(0) as i64)).unwrap_or_default();
    let two = |n: i64| Big::from_i64(1).shl(&Big::from_i64(n.max(0))).unwrap_or_default();
    let num = Big::from_u64(m).mul(&two(e)).and_then(|b| b.mul(&ten(p))).unwrap_or_default();
    let den = two(-e).mul(&ten(-p)).unwrap_or_default();
    if near { num.add(&num).add(&den).div_rem(&den.add(&den)).0 } else { num.div_rem(&den).0 }
}
/// Le prime `p` cifre di `x > 0` e l'esponente della prima.
fn digits(x: f64, p: i32) -> (String, i32) {
    let s = format!("{x:e}");
    let mut e: i32 = s.split_once('e').and_then(|x| x.1.parse().ok()).unwrap_or(0);
    // il testo più corto può essere già salito alla potenza di dieci dopo
    if (scaled(x, p - 1 - e, false).to_string(10).len() as i32) < p {
        e -= 1;
    }
    let mut d = scaled(x, p - 1 - e, true).to_string(10);
    if d.len() as i32 > p {
        e += 1;
        d.truncate(p as usize);
    }
    (d, e)
}
fn sci(sign: &str, d: &str, e: i32) -> Value {
    let dot = if d.len() > 1 { "." } else { "" };
    format!("{sign}{}{dot}{}e{}{}", &d[..1], &d[1..], if e < 0 { '-' } else { '+' }, e.abs()).into()
}
fn to_fixed(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = this(it, t, "toFixed")?;
    let f = it.to_int(arg(a, 0))?;
    if !(0.0..=100.0).contains(&f) {
        return it.fail("RangeError", "toFixed() digits argument must be between 0 and 100");
    }
    if !x.is_finite() || x.abs() >= 1e21 {
        return Ok(num_str(x).into());
    }
    let f = f as usize;
    let s = scaled(x.abs(), f as i32, true).to_string(10);
    let s = format!("{s:0>w$}", w = f + 1);
    let sign = if x < 0.0 { "-" } else { "" };
    let (i, d) = s.split_at(s.len() - f);
    Ok(if f == 0 { format!("{sign}{i}") } else { format!("{sign}{i}.{d}") }.into())
}
fn to_precision(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = this(it, t, "toPrecision")?;
    if arg(a, 0).is_undef() {
        return Ok(num_str(x).into());
    }
    let p = it.to_int(arg(a, 0))?;
    if !x.is_finite() {
        return Ok(num_str(x).into());
    }
    if !(1.0..=100.0).contains(&p) {
        return it.fail("RangeError", "toPrecision() argument must be between 1 and 100");
    }
    let p = p as i32;
    let sign = if x < 0.0 { "-" } else { "" };
    let (d, e) = if x == 0.0 { ("0".repeat(p as usize), 0) } else { digits(x.abs(), p) };
    if e < -6 || e >= p {
        return Ok(sci(sign, &d, e));
    }
    Ok(if e < 0 {
        format!("{sign}0.{}{d}", "0".repeat(-e as usize - 1))
    } else if e == p - 1 {
        format!("{sign}{d}")
    } else {
        format!("{sign}{}.{}", &d[..e as usize + 1], &d[e as usize + 1..])
    }
    .into())
}
fn to_exponential(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = this(it, t, "toExponential")?;
    let f = it.to_int(arg(a, 0))?;
    if !x.is_finite() {
        return Ok(num_str(x).into());
    }
    if !(0.0..=100.0).contains(&f) {
        return it.fail("RangeError", "toExponential() argument must be between 0 and 100");
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let (d, e) = if arg(a, 0).is_undef() {
        let s = format!("{:e}", x.abs());
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        (m.replace('.', ""), e.parse().unwrap_or(0))
    } else if x == 0.0 {
        ("0".repeat(f as usize + 1), 0)
    } else {
        digits(x.abs(), f as i32 + 1)
    };
    Ok(sci(sign, &d, e))
}
/// Un numero in un'altra base, con le cifre decimali che bastano a distinguerlo.
fn radix(x: f64, r: u32) -> String {
    if !x.is_finite() || r == 10 {
        return num_str(x);
    }
    let a = x.abs();
    let mut whole = math::trunc(a);
    let mut frac = a - whole;
    // metà della distanza dal numero dopo
    let mut delta = (0.5 * (f64::from_bits(a.to_bits() + 1) - a)).max(f64::from_bits(1));
    let mut d: Vec<u32> = Vec::new();
    if frac >= delta {
        loop {
            frac *= r as f64;
            delta *= r as f64;
            let n = frac as u32;
            d.push(n);
            frac -= n as f64;
            if frac > 0.5 || (frac == 0.5 && n & 1 == 1) {
                if frac + delta > 1.0 {
                    // si arrotonda in su, con il riporto
                    loop {
                        match d.pop() {
                            None => {
                                whole += 1.0;
                                break;
                            }
                            Some(n) if n + 1 < r => {
                                d.push(n + 1);
                                break;
                            }
                            _ => {}
                        }
                    }
                    break;
                }
            }
            if frac < delta {
                break;
            }
        }
    }
    let mut s = String::from(if x < 0.0 { "-" } else { "" });
    s += &Big::from_f64(whole).unwrap_or_default().to_string(r);
    if !d.is_empty() {
        s.push('.');
        s.extend(d.iter().filter_map(|n| char::from_digit(*n, r)));
    }
    s
}
fn base(it: &mut Interp, v: &Value) -> Result<u32, Value> {
    let r = if v.is_undef() { 10.0 } else { it.to_int(v)? };
    if (2.0..=36.0).contains(&r) { Ok(r as u32) } else { it.fail("RangeError", "toString() radix must be between 2 and 36") }
}
fn to_string(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = this(it, t, "toString")?;
    let r = base(it, arg(a, 0))?;
    if r == 10 { it.to_str(&Value::num(x)).map(Value::Str) } else { Ok(radix(x, r).into()) }
}
fn value_of(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    this(it, t, "valueOf").map(Value::num)
}

fn bigint(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if it.nt.is_some() {
        return it.fail("TypeError", "BigInt is not a constructor");
    }
    let p = it.to_prim(arg(a, 0), Hint::Num)?;
    if let Some(n) = p.as_num() {
        return match Big::from_f64(n) {
            Some(b) => it.big(Some(b)),
            None => it.fail("RangeError", &brief!("The number {} cannot be converted to a BigInt because it is not an integer", num_str(n))),
        };
    }
    it.to_bigint(&p).map(Value::Big)
}
fn wrap(it: &mut Interp, a: &[Value], signed: bool) -> Res {
    let n = typed::index(it, arg(a, 0))?;
    let b = it.to_bigint(arg(a, 1))?;
    if !signed && b.is_neg() && n > 1 << 20 {
        return it.big(None);
    }
    it.big(Some(b.wrap(n, signed)))
}
fn as_int(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    wrap(it, a, true)
}
fn as_uint(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    wrap(it, a, false)
}
fn big_value(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    match t {
        Value::Big(_) => return Ok(t.clone()),
        Value::Obj(o) => {
            if let Kind::Prim(v @ Value::Big(_)) = &it.heap[*o].kind {
                return Ok(v.clone());
            }
        }
        _ => {}
    }
    it.fail("TypeError", "BigInt.prototype.valueOf requires that 'this' be a BigInt")
}
fn big_string(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let Value::Big(b) = big_value(it, t, a)? else { return Ok(Value::Undef) };
    let r = base(it, arg(a, 0))?;
    Ok(it.square(&b).to_string(r).into())
}

// ── Indirizzi, vecchie codifiche, base 64 ─────────────────────────────────────────────────────

fn encode(it: &mut Interp, a: &[Value], keep: &str) -> Res {
    let s = it.to_str(arg(a, 0))?;
    // i byte del testo, uno per volta; falso se c'è mezzo carattere
    let each = |f: &mut dyn FnMut(u8)| points(s.as_str()).all(|c| char::from_u32(c).map(|c| c.encode_utf8(&mut [0; 4]).bytes().for_each(&mut *f)).is_some());
    let plain = |b: u8| b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b);
    let mut n = 0;
    if !each(&mut |b| n += if plain(b) { 1 } else { 3 }) {
        return it.fail("URIError", "URI malformed");
    }
    let mut out = it.text(n)?;
    let hex = |n: u8| b"0123456789ABCDEF"[n as usize] as char;
    each(&mut |b| if plain(b) { out.push(b as char) } else { out.extend(['%', hex(b >> 4), hex(b & 15)]) });
    Ok(out.into())
}
fn decode(it: &mut Interp, a: &[Value], keep: &str) -> Res {
    let s = it.to_str(arg(a, 0))?;
    let b = s.as_str().as_bytes();
    it.fits(b.len() * 2)?;
    let mut out = it.text(b.len())?;
    let mut i = 0;
    while let Some(n) = s.as_str()[i..].find('%') {
        out += &s.as_str()[i..i + n];
        i += n;
        // una sequenza UTF-8 intera di `%XX`
        let hex = |i: usize| s.as_str().get(i + 1..i + 3).filter(|h| b[i] == b'%' && h.bytes().all(|c| c.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok());
        let n = match hex(i).unwrap_or(0x80) {
            0..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => 0,
        };
        let mut q = [0; 4];
        let whole = (0..n).all(|k| i + 3 * k < b.len() && hex(i + 3 * k).map(|x| q[k] = x).is_some());
        match core::str::from_utf8(&q[..n]) {
            Ok(c) if whole && n > 0 => {
                if n == 1 && keep.contains(c) {
                    out += &s.as_str()[i..i + 3];
                } else {
                    c.chars().for_each(|c| push_point(&mut out, c as u32));
                }
            }
            _ => return it.fail("URIError", "URI malformed"),
        }
        i += 3 * n;
    }
    out += &s.as_str()[i..];
    Ok(string::glue(out).into())
}
const MARK: &str = "-_.!~*'()";
const ALL: &str = "-_.!~*'();/?:@&=+$,#";
fn encode_uri(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    encode(it, a, ALL)
}
fn encode_part(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    encode(it, a, MARK)
}
fn decode_uri(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    decode(it, a, &ALL[MARK.len()..])
}
fn decode_part(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    decode(it, a, "")
}
fn escape(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = it.to_str(arg(a, 0))?;
    let plain = |c: u16| char::from_u32(c as u32).filter(|k| k.is_ascii_alphanumeric() || "@*_+-./".contains(*k));
    let all = || (0..s.units()).filter_map(|i| s.at(i));
    let mut out = it.text(all().map(|c| if plain(c).is_some() { 1 } else if c < 256 { 3 } else { 6 }).sum())?;
    for c in all() {
        match plain(c) {
            Some(k) => out.push(k),
            None if c < 256 => out += &format!("%{c:02X}"),
            None => out += &format!("%u{c:04X}"),
        }
    }
    Ok(out.into())
}
fn unescape(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = it.to_str(arg(a, 0))?;
    if !s.as_str().contains('%') {
        return Ok(s.into());
    }
    let hex = |i: usize, n: usize| (i..i + n).try_fold(0, |v, i| Some(v * 16 + char::from_u32(s.at(i)? as u32)?.to_digit(16)?));
    // ogni unità da sola: le due metà di un carattere si uniscono alla fine
    let mut out = it.text(s.bytes().max(s.units() * 4 * !s.ascii() as usize))?;
    let mut i = 0;
    while let Some(c) = s.at(i) {
        let (c, n) = match c {
            37 if s.at(i + 1) == Some(117) => hex(i + 2, 4).map_or((37, 1), |c| (c, 6)),
            37 => hex(i + 1, 2).map_or((37, 1), |c| (c, 3)),
            c => (c as u32, 1),
        };
        push_point(&mut out, c);
        i += n;
    }
    Ok(string::glue(out).into())
}
pub static CTOR: Def = Def("Number", 1, number);
pub static PARSE: &[Def] = &[Def("parseFloat", 1, parse_float), Def("parseInt", 2, parse_int)];
pub static STATIC: &[Def] = &[Def("isFinite", 1, is_finite), Def("isInteger", 1, is_integer), Def("isNaN", 1, is_nan), Def("isSafeInteger", 1, is_safe)];
pub static PROTO: &[Def] = &[Def("toExponential", 1, to_exponential), Def("toFixed", 1, to_fixed), Def("toPrecision", 1, to_precision), Def("toString", 1, to_string), Def("valueOf", 0, value_of)];
pub static BIG: Def = Def("BigInt", 1, bigint);
pub static BIG_STATIC: &[Def] = &[Def("asIntN", 2, as_int), Def("asUintN", 2, as_uint)];
pub static BIG_PROTO: &[Def] = &[Def("toString", 0, big_string), Def("valueOf", 0, big_value)];
pub static GLOBAL: &[Def] = &[
    Def("isFinite", 1, g_is_finite), Def("isNaN", 1, g_is_nan), Def("decodeURI", 1, decode_uri), Def("decodeURIComponent", 1, decode_part), Def("encodeURI", 1, encode_uri),
    Def("encodeURIComponent", 1, encode_part), Def("escape", 1, escape), Def("unescape", 1, unescape),
];
