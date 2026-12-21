//! Numeri a virgola mobile senza libreria matematica (no_std): radice, esponenziale, logaritmo,
//! seno, arcotangente, potenza e il testo dei risultati. Circa 15 cifre giuste, se ne mostrano 12.
use alloc::format;
use alloc::string::String;

pub use core::f64::consts::{E, PI};
const LN2: f64 = core::f64::consts::LN_2;
const LN2_HI: f64 = 6.931_471_803_691_238e-1;
const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
/// π/2 in due pezzi: il primo ha 33 bit, così `k * P1` è esatto.
const P1: f64 = 1.570_796_326_734_125_6;
const P1T: f64 = 6.077_100_506_506_192e-11;

pub fn abs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & !(1 << 63))
}

pub fn floor(x: f64) -> f64 {
    if x.is_nan() || abs(x) >= 4.0e15 {
        return x;
    }
    let i = x as i64 as f64;
    if i > x {
        i - 1.0
    } else {
        i
    }
}

pub fn round(x: f64) -> f64 {
    floor(x + 0.5)
}

pub fn sqrt(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 || x == f64::INFINITY {
        return if x == 0.0 || x == f64::INFINITY { x } else { f64::NAN };
    }
    let mut g = f64::from_bits((x.to_bits() >> 1) + 0x1FF8_0000_0000_0000);
    for _ in 0..5 {
        g = 0.5 * (g + x / g);
    }
    g
}

fn pow2(k: i32) -> f64 {
    f64::from_bits(((k + 1023) as u64) << 52)
}

pub fn exp(x: f64) -> f64 {
    if x.is_nan() || x < -745.0 {
        return if x.is_nan() { x } else { 0.0 };
    }
    if x > 709.78 {
        return f64::INFINITY;
    }
    let k = round(x / LN2);
    let r = (x - k * LN2_HI) - k * LN2_LO;
    let (mut term, mut sum) = (1.0, 1.0);
    for i in 1..=16 {
        term *= r / i as f64;
        sum += term;
    }
    let k = k as i32;
    sum * pow2(k / 2) * pow2(k - k / 2)
}

/// Logaritmo naturale; per x ≤ 0 non c'è (chi chiama controlla prima).
pub fn ln(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 || x == f64::INFINITY {
        return if x == 0.0 { f64::NEG_INFINITY } else if x == f64::INFINITY { x } else { f64::NAN };
    }
    let (mut bits, mut e) = (x.to_bits(), 0i32);
    if bits >> 52 == 0 {
        bits = (x * 18_014_398_509_481_984.0).to_bits();
        e = -54;
    }
    e += (bits >> 52) as i32 - 1023;
    let mut m = f64::from_bits((bits & 0x000F_FFFF_FFFF_FFFF) | (1023 << 52));
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        e += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let (mut term, mut sum, mut k) = (s, 0.0, 1.0);
    for _ in 0..12 {
        sum += term / k;
        term *= s2;
        k += 2.0;
    }
    e as f64 * LN2 + 2.0 * sum
}

pub fn log10(x: f64) -> f64 {
    snap(ln(x) / core::f64::consts::LN_10)
}

pub fn log2(x: f64) -> f64 {
    snap(ln(x) / LN2)
}

/// Un risultato che dista un soffio da un intero è quell'intero (log 1000 = 3).
fn snap(y: f64) -> f64 {
    let r = round(y);
    if abs(y - r) < 1e-13 * (1.0 + abs(y)) {
        r
    } else {
        y
    }
}

fn ksin(r: f64) -> f64 {
    let (r2, mut term, mut sum) = (r * r, r, r);
    for i in 1..=9 {
        term *= -r2 / ((2 * i) as f64 * (2 * i + 1) as f64);
        sum += term;
    }
    sum
}

fn kcos(r: f64) -> f64 {
    let (r2, mut term, mut sum) = (r * r, 1.0, 1.0);
    for i in 1..=9 {
        term *= -r2 / ((2 * i - 1) as f64 * (2 * i) as f64);
        sum += term;
    }
    sum
}

/// (seno, coseno) di x radianti.
fn sincos(x: f64) -> (f64, f64) {
    let k = round(x * (2.0 / PI));
    let r = (x - k * P1) - k * P1T;
    let (s, c) = (ksin(r), kcos(r));
    match (k as i64).rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// Seno, coseno e tangente: in gradi o in radianti. Gli angoli retti sono esatti. La tangente
/// di un angolo retto non c'è (`None`).
pub fn sin(x: f64, rad: bool) -> f64 {
    trig(x, rad).0
}

pub fn cos(x: f64, rad: bool) -> f64 {
    trig(x, rad).1
}

pub fn tan(x: f64, rad: bool) -> Option<f64> {
    let (s, c) = trig(x, rad);
    (c != 0.0).then(|| s / c)
}

fn trig(x: f64, rad: bool) -> (f64, f64) {
    if rad {
        let (s, c) = sincos(x);
        // Quello che resta di π in un doppio non è zero: ma qui lo è.
        let z = |v: f64| if abs(v) < 1e-15 && abs(x) > 1e-6 { 0.0 } else { v };
        return (z(s), z(c));
    }
    let d = x - 360.0 * floor(x / 360.0);
    let q = d / 90.0;
    if q == floor(q) {
        return match q as i32 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    sincos(d * (PI / 180.0))
}

pub fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let (a, big) = (abs(x), abs(x) > 1.0);
    let mut t = if big { 1.0 / a } else { a };
    for _ in 0..2 {
        t /= 1.0 + sqrt(1.0 + t * t);
    }
    let (t2, mut term, mut sum, mut k) = (t * t, t, 0.0, 1.0);
    for _ in 0..13 {
        sum += term / k;
        term *= -t2;
        k += 2.0;
    }
    let r = if big { PI / 2.0 - 4.0 * sum } else { 4.0 * sum };
    if x < 0.0 {
        -r
    } else {
        r
    }
}

/// Arcoseno di |x| ≤ 1.
pub fn asin(x: f64) -> f64 {
    if abs(x) == 1.0 {
        return if x < 0.0 { -PI / 2.0 } else { PI / 2.0 };
    }
    atan(x / sqrt(1.0 - x * x))
}

/// Dal valore in radianti all'angolo nell'unità scelta.
pub fn angle(r: f64, rad: bool) -> f64 {
    if rad {
        r
    } else {
        snap(r * (180.0 / PI))
    }
}

pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    let a = abs(x);
    let mut y = exp(ln(a) / 3.0);
    y -= (y * y * y - a) / (3.0 * y * y);
    let r = round(y);
    let y = if r * r * r == a { r } else { y };
    if x < 0.0 {
        -y
    } else {
        y
    }
}

fn powi(mut b: f64, e: i64) -> f64 {
    let mut n = e.unsigned_abs();
    let mut r = 1.0;
    while n > 0 {
        if n & 1 == 1 {
            r *= b;
        }
        b *= b;
        n >>= 1;
    }
    if e < 0 {
        1.0 / r
    } else {
        r
    }
}

/// x elevato a y; NaN se non esiste (base negativa con esponente non intero).
pub fn pow(x: f64, y: f64) -> f64 {
    if y == floor(y) && abs(y) <= 1.0e9 {
        powi(x, y as i64)
    } else if x > 0.0 {
        exp(y * ln(x))
    } else if x == 0.0 {
        if y > 0.0 {
            0.0
        } else {
            f64::INFINITY
        }
    } else {
        f64::NAN
    }
}

/// n! per n intero da 0 a 170.
pub fn fact(n: f64) -> Option<f64> {
    if !(0.0..=170.0).contains(&n) || n != floor(n) {
        return None;
    }
    Some((2..=n as u32).fold(1.0, |a, i| a * i as f64))
}

/// Cifre significative di |x| (12, senza zeri in coda) ed esponente della prima.
fn digits(x: f64) -> (String, i32) {
    let s = format!("{:.11e}", abs(x));
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let mut d: String = m.chars().filter(|c| *c != '.').collect();
    while d.len() > 1 && d.ends_with('0') {
        d.pop();
    }
    (d, e.parse().unwrap_or(0))
}

/// Parte intera col punto delle migliaia, se serve.
fn group(i: &str, on: bool) -> String {
    let mut s = String::new();
    for (k, c) in i.chars().enumerate() {
        if on && k > 0 && (i.len() - k).is_multiple_of(3) {
            s.push('.');
        }
        s.push(c);
    }
    s
}

/// Il numero come si legge: virgola decimale, 12 cifre, notazione scientifica fuori da
/// 0,000001 … 999999999999 (`1,5E20`); `dec` decimali fissi (0 = quanti servono).
pub fn fmt(x: f64, grp: bool, dec: u8) -> String {
    let a = abs(x);
    let body;
    if dec > 0 && a < 1.0e15 && a * pow(10.0, dec as f64) < 1.0e18 {
        let p = 10u64.pow(dec as u32);
        let n = (a * p as f64 + 0.5) as u64;
        body = format!("{},{:0w$}", group(&format!("{}", n / p), grp), n % p, w = dec as usize);
    } else if a == floor(a) && a < 1.0e15 {
        body = group(&format!("{}", a as u64), grp);
    } else {
        let (d, e) = digits(a);
        if (-6..12).contains(&e) {
            let mut b;
            let k = (e + 1).max(0) as usize;
            let (int, frac) = if e >= 0 {
                (if d.len() >= k { d[..k].into() } else { format!("{d}{}", "0".repeat(k - d.len())) }, d.get(k..).unwrap_or("").into())
            } else {
                ("0".into(), format!("{}{d}", "0".repeat((-e - 1) as usize)))
            };
            b = group(&int, grp);
            if !frac.is_empty() {
                b = format!("{b},{frac}");
            }
            body = b;
        } else {
            body = format!("{}{}{}E{e}", &d[..1], if d.len() > 1 { "," } else { "" }, &d[1.min(d.len())..]);
        }
    }
    // Un risultato che si arrotonda a zero non porta il segno.
    if x < 0.0 && body.chars().any(|c| c.is_ascii_digit() && c != '0') {
        format!("−{body}")
    } else {
        body
    }
}
