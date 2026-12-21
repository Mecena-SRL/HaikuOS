//! Funzioni di `Math` scritte a mano (no_std: niente libm).
pub use super::builtins::{floor, sqrt};
use super::num_str;
use super::*;

const LN2: f64 = core::f64::consts::LN_2;
const PI: f64 = core::f64::consts::PI;

fn ldexp(x: f64, k: i32) -> f64 {
    let mut x = x;
    let mut k = k;
    while k > 1000 {
        x *= f64::from_bits(((1000 + 1023) as u64) << 52);
        k -= 1000;
    }
    while k < -1000 {
        x *= f64::from_bits(((-1000 + 1023) as u64) << 52);
        k += 1000;
    }
    x * f64::from_bits(((k + 1023) as u64) << 52)
}

pub fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x > 709.8 {
        return f64::INFINITY;
    }
    if x < -745.2 {
        return 0.0;
    }
    let k = floor(x / LN2 + 0.5);
    let r = x - k * LN2;
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..18 {
        term *= r / n as f64;
        sum += term;
    }
    ldexp(sum, k as i32)
}

pub fn ln(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return x;
    }
    let bits = x.to_bits();
    let mut e = ((bits >> 52) & 0x7ff) as i32;
    let mut m = x;
    if e == 0 {
        m = x * 4503599627370496.0; // sottonormali
        e = ((m.to_bits() >> 52) & 0x7ff) as i32 - 52;
    }
    e -= 1023;
    let mut m = f64::from_bits((m.to_bits() & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    if m > core::f64::consts::SQRT_2 {
        m /= 2.0;
        e += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let (mut term, mut sum) = (s, 0.0);
    for n in 0..30 {
        sum += term / (2 * n + 1) as f64;
        term *= s2;
    }
    2.0 * sum + e as f64 * LN2
}

pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 1.0 && y.is_infinite() {
        return f64::NAN;
    }
    let yint = y == floor(y);
    let odd = yint && y.abs() < 9007199254740992.0 && (y.abs() as u64) & 1 == 1;
    if y.is_infinite() {
        let a = x.abs();
        return if (a > 1.0) == (y > 0.0) { f64::INFINITY } else if a == 1.0 { f64::NAN } else { 0.0 };
    }
    if x == 0.0 {
        let neg = x.is_sign_negative() && odd;
        return if y > 0.0 { if neg { -0.0 } else { 0.0 } } else if neg { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    if x.is_infinite() {
        let neg = x < 0.0 && odd;
        return if y > 0.0 { if neg { f64::NEG_INFINITY } else { f64::INFINITY } } else if neg { -0.0 } else { 0.0 };
    }
    if yint && y.abs() < 2147483648.0 {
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
    if x < 0.0 {
        return f64::NAN;
    }
    exp(y * ln(x))
}

fn atan_core(x: f64) -> f64 {
    // x in [0, 1]
    let (x, add) = if x > 0.4142135623730951 { ((x - 1.0) / (x + 1.0), PI / 4.0) } else { (x, 0.0) };
    let x2 = x * x;
    let (mut term, mut sum) = (x, 0.0);
    for n in 0..40 {
        sum += term / (2 * n + 1) as f64;
        term *= -x2;
    }
    sum + add
}

pub fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let a = x.abs();
    let r = if a > 1.0 { PI / 2.0 - atan_core(1.0 / a) } else { atan_core(a) };
    if x < 0.0 { -r } else { r }
}

pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if y == 0.0 {
        return if x > 0.0 || (x == 0.0 && !x.is_sign_negative()) { y } else if y.is_sign_negative() { -PI } else { PI };
    }
    if x == 0.0 {
        return if y > 0.0 { PI / 2.0 } else { -PI / 2.0 };
    }
    if x.is_infinite() {
        if y.is_infinite() {
            let q = if x > 0.0 { PI / 4.0 } else { 3.0 * PI / 4.0 };
            return if y > 0.0 { q } else { -q };
        }
        return if x > 0.0 { if y < 0.0 { -0.0 } else { 0.0 } } else if y > 0.0 { PI } else { -PI };
    }
    if y.is_infinite() {
        return if y > 0.0 { PI / 2.0 } else { -PI / 2.0 };
    }
    let a = atan(y / x);
    if x > 0.0 { a } else if y >= 0.0 { a + PI } else { a - PI }
}

pub fn asin(x: f64) -> f64 {
    if x.is_nan() || x.abs() > 1.0 {
        return f64::NAN;
    }
    if x.abs() == 1.0 {
        return x * PI / 2.0;
    }
    atan(x / sqrt(1.0 - x * x))
}

pub fn acos(x: f64) -> f64 {
    if x.is_nan() || x.abs() > 1.0 {
        return f64::NAN;
    }
    PI / 2.0 - asin(x)
}

pub fn sin(x: f64) -> f64 {
    const TAU: f64 = 2.0 * PI;
    if !x.is_finite() {
        return f64::NAN;
    }
    if x == 0.0 {
        return x;
    }
    let mut r = x - floor(x / TAU) * TAU;
    if r > PI {
        r -= TAU;
    }
    let (mut term, mut sum) = (r, r);
    for k in 1..14 {
        term *= -r * r / ((2 * k) as f64 * (2 * k + 1) as f64);
        sum += term;
    }
    sum
}

pub fn cos(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    sin(x + PI / 2.0)
}

pub fn tan(x: f64) -> f64 {
    if x == 0.0 {
        return x;
    }
    sin(x) / cos(x)
}

pub fn expm1(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    if x.abs() < 1e-5 {
        return x + x * x / 2.0 + x * x * x / 6.0;
    }
    exp(x) - 1.0
}

pub fn log1p(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    if x < -1.0 {
        return f64::NAN;
    }
    if x.abs() < 1e-5 {
        return x - x * x / 2.0 + x * x * x / 3.0;
    }
    ln(1.0 + x)
}

pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let a = x.abs();
    let mut r = exp(ln(a) / 3.0);
    for _ in 0..3 {
        r -= (r * r * r - a) / (3.0 * r * r);
    }
    let rr = floor(r + 0.5);
    if rr * rr * rr == a {
        r = rr;
    }
    if x < 0.0 { -r } else { r }
}

fn num(it: &mut Interp, a: &[Value], i: usize) -> f64 {
    let v = a.get(i).cloned().unwrap_or(Value::Undef);
    it.to_num(&v)
}

macro_rules! m1 {
    ($($n:ident => $f:expr),*) => {$(
        fn $n(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
            let x = num(it, a, 0);
            let f: fn(f64) -> f64 = $f;
            Ok(Value::Num(f(x)))
        }
    )*};
}
m1!(m_exp => exp, m_log => ln, m_atan => atan, m_asin => asin, m_acos => acos, m_tan => tan, m_expm1 => expm1, m_log1p => log1p, m_cbrt => cbrt,
    m_log2 => |x| { let r = ln(x) / LN2; let k = floor(r + 0.5); if (r - k).abs() < 1e-13 && pow(2.0, k) == x { k } else { r } },
    m_log10 => |x| { let r = ln(x) / core::f64::consts::LN_10; let k = floor(r + 0.5); if (r - k).abs() < 1e-13 && pow(10.0, k) == x { k } else { r } },
    m_sinh => |x| if x == 0.0 || !x.is_finite() { x } else if x.abs() < 1e-5 { x } else { (exp(x) - exp(-x)) / 2.0 },
    m_cosh => |x| if x.is_nan() { x } else { (exp(x) + exp(-x)) / 2.0 },
    m_tanh => |x| if x == 0.0 || x.is_nan() { x } else if x > 20.0 { 1.0 } else if x < -20.0 { -1.0 } else if x.abs() < 1e-5 { x } else { let (a, b) = (exp(x), exp(-x)); (a - b) / (a + b) },
    m_asinh => |x| if x == 0.0 || !x.is_finite() { x } else if x < 0.0 { -ln(-x + sqrt(x * x + 1.0)) } else { ln(x + sqrt(x * x + 1.0)) },
    m_acosh => |x| if x < 1.0 || x.is_nan() { f64::NAN } else { ln(x + sqrt(x * x - 1.0)) },
    m_atanh => |x| if x == 0.0 || x.is_nan() { x } else if x.abs() > 1.0 { f64::NAN } else { 0.5 * ln((1.0 + x) / (1.0 - x)) },
    m_fround => |x| (x as f32) as f64,
    m_sin => sin, m_cos => cos, m_sqrt => sqrt);

fn m_atan2(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (y, x) = (num(it, a, 0), num(it, a, 1));
    Ok(Value::Num(atan2(y, x)))
}
fn m_pow(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (x, y) = (num(it, a, 0), num(it, a, 1));
    Ok(Value::Num(pow(x, y)))
}
fn m_hypot(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut v = Vec::new();
    for i in 0..a.len() {
        v.push(num(it, a, i));
    }
    if v.iter().any(|x| x.is_infinite()) {
        return Ok(Value::Num(f64::INFINITY));
    }
    if v.iter().any(|x| x.is_nan()) {
        return Ok(Value::Num(f64::NAN));
    }
    let m = v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if m == 0.0 {
        return Ok(Value::Num(0.0));
    }
    let s: f64 = v.iter().map(|x| (x / m) * (x / m)).sum();
    Ok(Value::Num(sqrt(s) * m))
}
fn m_clz32(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num((to_i32(x) as u32).leading_zeros() as f64))
}
fn m_imul(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (x, y) = (num(it, a, 0), num(it, a, 1));
    Ok(Value::Num(to_i32(x).wrapping_mul(to_i32(y)) as f64))
}
fn m_round(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(if !x.is_finite() || x == 0.0 || x.abs() >= 4503599627370496.0 {
        x
    } else if x < 0.0 && x >= -0.5 {
        -0.0
    } else {
        floor(x + 0.5)
    }))
}
fn m_min(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut r = f64::INFINITY;
    let mut nan = false;
    for i in 0..a.len() {
        let n = num(it, a, i);
        nan |= n.is_nan();
        if n < r || (n == 0.0 && r == 0.0 && n.is_sign_negative()) {
            r = n;
        }
    }
    Ok(Value::Num(if nan { f64::NAN } else { r }))
}
fn m_max(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut r = f64::NEG_INFINITY;
    let mut nan = false;
    for i in 0..a.len() {
        let n = num(it, a, i);
        nan |= n.is_nan();
        if n > r || (n == 0.0 && r == 0.0 && !n.is_sign_negative()) {
            r = n;
        }
    }
    Ok(Value::Num(if nan { f64::NAN } else { r }))
}
fn m_sign(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(if x.is_nan() || x == 0.0 { x } else if x > 0.0 { 1.0 } else { -1.0 }))
}
fn m_trunc(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(if !x.is_finite() || x == 0.0 { x } else if x < 0.0 { let r = -floor(-x); if r == 0.0 { -0.0 } else { r } } else { floor(x) }))
}
fn m_ceil(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(if !x.is_finite() || x == 0.0 { x } else { let r = -floor(-x); if r == 0.0 && x < 0.0 { -0.0 } else { r } }))
}
fn m_floor(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(floor(x)))
}
fn m_abs(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let x = num(it, a, 0);
    Ok(Value::Num(if x.is_nan() { x } else { x.abs() }))
}

/// Sostituisce/aggiunge le funzioni di `Math` e le costanti.
pub fn install(it: &mut Interp) {
    let Some(m) = it.global.get("Math") else { return };
    for (n, f) in [
        ("exp", m_exp as Native), ("log", m_log), ("atan", m_atan), ("asin", m_asin), ("acos", m_acos), ("tan", m_tan), ("expm1", m_expm1), ("log1p", m_log1p), ("cbrt", m_cbrt),
        ("log2", m_log2), ("log10", m_log10), ("sinh", m_sinh), ("cosh", m_cosh), ("tanh", m_tanh), ("asinh", m_asinh), ("acosh", m_acosh), ("atanh", m_atanh), ("fround", m_fround),
        ("sin", m_sin), ("cos", m_cos), ("sqrt", m_sqrt), ("atan2", m_atan2), ("pow", m_pow), ("hypot", m_hypot), ("clz32", m_clz32), ("imul", m_imul), ("round", m_round),
        ("min", m_min), ("max", m_max), ("sign", m_sign), ("trunc", m_trunc), ("ceil", m_ceil), ("floor", m_floor), ("abs", m_abs),
    ] {
        let fv = it.make_fn(f);
        let _ = it.put(&m, n, fv);
    }
    for (k, v) in [("LN2", LN2), ("LN10", core::f64::consts::LN_10), ("LOG2E", core::f64::consts::LOG2_E), ("LOG10E", core::f64::consts::LOG10_E), ("SQRT2", core::f64::consts::SQRT_2), ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2)] {
        let _ = it.put(&m, k, Value::Num(v));
    }
}

// ---- URI e formati numerici ----
const URI_RESERVED: &str = ";/?:@&=+$,#";
const URI_MARK: &str = "-_.!~*'()";

fn uri_encode(it: &mut Interp, a: &[Value], keep: &str) -> Res {
    let s = match a.first() {
        Some(v) => it.to_str(v)?,
        None => "undefined".into(),
    };
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || URI_MARK.contains(c) || keep.contains(c) {
            out.push(c);
        } else {
            let mut b = [0u8; 4];
            for x in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("%{x:02X}"));
            }
        }
    }
    Ok(Value::Str(out.into()))
}
fn uri_decode(it: &mut Interp, a: &[Value], keep: &str) -> Res {
    let s = match a.first() {
        Some(v) => it.to_str(v)?,
        None => "undefined".into(),
    };
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let h = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
        let Some(x) = h else { return Err(it.err("URIError", "URI malformed")) };
        if x < 0x80 && keep.contains(x as char) {
            out.extend_from_slice(&b[i..i + 3]);
        } else {
            out.push(x);
        }
        i += 3;
    }
    match String::from_utf8(out) {
        Ok(s) => Ok(Value::Str(s.into())),
        Err(_) => Err(it.err("URIError", "URI malformed")),
    }
}
fn encode_uri_component(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    uri_encode(it, a, "")
}
fn encode_uri(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    uri_encode(it, a, URI_RESERVED)
}
fn decode_uri_component(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    uri_decode(it, a, "")
}
fn decode_uri(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    uri_decode(it, a, URI_RESERVED)
}

/// Cifre significative di `x` con `p` cifre (arrotondate): (cifre, esponente decimale).
fn sig_digits(x: f64, p: usize) -> (String, i32) {
    let e = format!("{:.*e}", p - 1, x);
    let (m, ex) = e.split_once('e').unwrap_or((&e, "0"));
    (m.chars().filter(|c| *c != '.').collect(), ex.parse().unwrap_or(0))
}
fn num_this(it: &mut Interp, t: &Value) -> Result<f64, Value> {
    match t {
        Value::Num(n) => Ok(*n),
        Value::Obj(o) => match o.borrow().props.iter().find(|p| &*p.0 == "__prim") {
            Some((_, Value::Num(n))) => Ok(*n),
            _ => Err(it.err("TypeError", "non è un numero")),
        },
        _ => Err(it.err("TypeError", "non è un numero")),
    }
}
fn to_precision(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = num_this(it, t)?;
    if matches!(a.first(), None | Some(Value::Undef)) || !x.is_finite() {
        return Ok(Value::Str(num_str(x).into()));
    }
    let p = it.to_numeric(&a[0])?;
    let p = if p.is_nan() { 0.0 } else if p < 0.0 { -floor(-p) } else { floor(p) };
    if !(1.0..=100.0).contains(&p) {
        return Err(it.err("RangeError", "toPrecision() argument must be between 1 and 100"));
    }
    let p = p as usize;
    if x == 0.0 {
        return Ok(Value::Str(if p > 1 { format!("0.{}", "0".repeat(p - 1)) } else { "0".into() }.into()));
    }
    let (d, e) = sig_digits(x.abs(), p);
    let sign = if x < 0.0 { "-" } else { "" };
    let s = if e < -6 || e >= p as i32 {
        let m = if p > 1 { format!("{}.{}", &d[..1], &d[1..]) } else { d };
        format!("{sign}{m}e{}{}", if e < 0 { '-' } else { '+' }, e.abs())
    } else if e >= 0 {
        let ip = e as usize + 1;
        if ip >= p { format!("{sign}{d}") } else { format!("{sign}{}.{}", &d[..ip], &d[ip..]) }
    } else {
        format!("{sign}0.{}{d}", "0".repeat((-e - 1) as usize))
    };
    Ok(Value::Str(s.into()))
}
fn to_exponential(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let x = num_this(it, t)?;
    let f = match a.first() {
        None | Some(Value::Undef) => None,
        Some(v) => Some(it.to_numeric(v)?),
    };
    if !x.is_finite() {
        return Ok(Value::Str(num_str(x).into()));
    }
    if let Some(f) = f {
        if !(0.0..=100.0).contains(&f) {
            return Err(it.err("RangeError", "toExponential() argument must be between 0 and 100"));
        }
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let (d, e) = if x == 0.0 {
        ("0".repeat(f.map_or(1, |f| f as usize + 1)), 0)
    } else if let Some(f) = f {
        sig_digits(x.abs(), f as usize + 1)
    } else {
        let s = format!("{:e}", x.abs());
        let (m, ex) = s.split_once('e').unwrap_or((&s, "0"));
        (m.chars().filter(|c| *c != '.').collect(), ex.parse().unwrap_or(0))
    };
    let m = if d.len() > 1 { format!("{}.{}", &d[..1], &d[1..]) } else { d };
    Ok(Value::Str(format!("{sign}{m}e{}{}", if e < 0 { '-' } else { '+' }, e.abs()).into()))
}

pub fn install_uri(it: &mut Interp) {
    for (n, f) in [("encodeURIComponent", encode_uri_component as Native), ("encodeURI", encode_uri), ("decodeURIComponent", decode_uri_component), ("decodeURI", decode_uri)] {
        let fv = it.make_fn(f);
        it.global.declare(n, fv, true);
    }
    if let Some(Value::Obj(np)) = it.global.get("Number").and_then(|n| it.get(&n, "prototype").ok()) {
        let np = Value::Obj(np);
        for (n, f) in [("toPrecision", to_precision as Native), ("toExponential", to_exponential)] {
            let fv = it.make_fn(f);
            let _ = it.put(&np, n, fv);
        }
    }
}
