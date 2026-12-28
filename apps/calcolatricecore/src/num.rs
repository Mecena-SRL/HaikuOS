//! Numeri a virgola mobile senza libreria matematica (no_std): radice, esponenziale, logaritmo,
//! seno, arcotangente, potenza e il testo dei risultati. Circa 15 cifre giuste.
//! I conti veri si fanno in decimale (`Dec`, 18 cifre): 0,1+0,2 fa 0,3 e gli interi restano interi.
use crate::expr::Fail;
use alloc::format;
use alloc::string::{String, ToString};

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
    // Horner dal termine più piccolo: l'errore resta nell'ultima cifra.
    let sum = (1..=16).rev().fold(1.0, |s, i| 1.0 + r * s / i as f64);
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
    (c != 0.0).then_some(s / c)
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

/// Numero decimale `m × 10^e` con al più 18 cifre in `m`, senza zeri in coda.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Dec {
    m: i64,
    e: i32,
}

pub type R = Result<Dec, Fail>;

fn p10(k: i32) -> i128 {
    10i128.pow(k as u32)
}

/// `m / 10^k` arrotondato (mezzo lontano da zero); oltre le 38 cifre non resta niente.
fn shr(m: i128, k: i32) -> i128 {
    if k > 38 {
        return 0;
    }
    let d = p10(k);
    (m + m.signum() * (d / 2)) / d
}

/// Quante cifre ha |m|.
fn len(m: i128) -> i32 {
    m.unsigned_abs().checked_ilog10().map_or(0, |l| l as i32 + 1)
}

// Errori da conto (`R`), non i tratti di `core::ops`.
#[allow(clippy::should_implement_trait)]
impl Dec {
    pub const ZERO: Dec = Dec { m: 0, e: 0 };

    /// Da un prodotto o una somma: arrotonda a 18 cifre e controlla l'ordine di grandezza.
    fn new(m: i128, e: i32) -> R {
        let k = (len(m) - 18).max(0);
        let (mut m, mut e) = (if k > 0 { shr(m, k) } else { m }, e.saturating_add(k));
        while m != 0 && m % 10 == 0 {
            m /= 10;
            e += 1;
        }
        match e.saturating_add(len(m)) {
            _ if m == 0 => Ok(Dec::ZERO),
            n if n > 309 => Err(Fail::Big),
            n if n < -320 => Ok(Dec::ZERO),
            _ => Ok(Dec { m: m as i64, e }),
        }
    }

    pub fn int(n: i64) -> Dec {
        Dec::new(n as i128, 0).unwrap_or_default()
    }

    /// `[-]cifre[.cifre][e[-]esponente]`; oltre la 19ª cifra si conta solo il posto.
    pub fn parse(s: &str) -> Option<Dec> {
        let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
        let (num, exp) = s.split_once('e').unwrap_or((s, "0"));
        let (mut m, mut e, mut dot, mut any) = (0i128, exp.parse::<i32>().ok()?.clamp(-99_999, 99_999), false, false);
        for c in num.chars() {
            match c.to_digit(10) {
                Some(d) if m < p10(19) => {
                    m = m * 10 + d as i128;
                    e -= dot as i32;
                    any = true;
                }
                Some(_) => e += !dot as i32,
                None if c == '.' && !dot => dot = true,
                None => return None,
            }
        }
        any.then(|| Dec::new(if neg { -m } else { m }, e).ok()).flatten()
    }

    /// Da un conto in virgola mobile, con `sig` cifre buone.
    pub fn from_f64(x: f64, sig: usize) -> R {
        if x.is_nan() {
            return Err(Fail::Domain);
        }
        Dec::parse(&format!("{:.*e}", sig - 1, x)).ok_or(Fail::Big)
    }

    pub fn to_f64(self) -> f64 {
        format!("{}e{}", self.m, self.e).parse().unwrap_or(f64::NAN)
    }

    /// Come si salva.
    pub fn code(self) -> String {
        format!("{}e{}", self.m, self.e)
    }

    pub fn is_zero(self) -> bool {
        self.m == 0
    }

    pub fn negative(self) -> bool {
        self.m < 0
    }

    pub fn neg(self) -> Dec {
        Dec { m: -self.m, e: self.e }
    }

    pub fn abs(self) -> Dec {
        Dec { m: self.m.abs(), e: self.e }
    }

    /// L'intero, se è un intero che sta in un i64.
    pub fn to_int(self) -> Option<i64> {
        (0..19).contains(&self.e).then(|| self.m.checked_mul(10i64.pow(self.e as u32))).flatten()
    }

    pub fn add(self, b: Dec) -> R {
        if self.m == 0 || b.m == 0 {
            return Ok(if self.m == 0 { b } else { self });
        }
        let (a, b) = if self.e >= b.e { (self, b) } else { (b, self) };
        let s = (a.e - b.e).min(19);
        Dec::new(a.m as i128 * p10(s) + shr(b.m as i128, a.e - b.e - s), a.e - s)
    }

    pub fn sub(self, b: Dec) -> R {
        self.add(b.neg())
    }

    pub fn mul(self, b: Dec) -> R {
        Dec::new(self.m as i128 * b.m as i128, self.e + b.e)
    }

    pub fn div(self, b: Dec) -> R {
        if b.m == 0 {
            return Err(Fail::Div);
        }
        if self.m == 0 {
            return Ok(self);
        }
        let up = 18 - len(self.m as i128);
        Dec::new(self.m as i128 * p10(up) * p10(20) / b.m as i128, self.e - up - 20 - b.e)
    }

    pub fn floor(self) -> Dec {
        if self.e >= 0 {
            return self;
        }
        let q = if self.e < -18 { -((self.m < 0) as i64) } else { self.m.div_euclid(10i64.pow(-self.e as u32)) };
        Dec::int(q)
    }

    pub fn sqrt(self) -> R {
        if self.m < 0 {
            return Err(Fail::Domain);
        }
        let mut g = Dec::from_f64(sqrt(self.to_f64()), 17)?;
        // Un passo di Newton in decimale: i quadrati perfetti tornano esatti.
        if !g.is_zero() {
            g = g.add(self.div(g)?)?.mul(Dec { m: 5, e: -1 })?;
        }
        Ok(g)
    }

    pub fn pow(self, y: Dec) -> R {
        if y == (Dec { m: 5, e: -1 }) {
            return self.sqrt();
        }
        let Some(n) = y.to_int().filter(|n| n.unsigned_abs() <= 100_000) else {
            return Dec::from_f64(pow(self.to_f64(), y.to_f64()), 15);
        };
        match self.powu(n.unsigned_abs()) {
            r if n >= 0 => r,
            // Un numero enorme al denominatore: zero.
            Err(Fail::Big) => Ok(Dec::ZERO),
            r => Dec::int(1).div(r?),
        }
    }

    fn powu(mut self, mut k: u64) -> R {
        let mut r = Dec::int(1);
        while k > 0 {
            if k & 1 == 1 {
                r = r.mul(self)?;
            }
            k >>= 1;
            if k > 0 {
                self = self.mul(self)?;
            }
        }
        Ok(r)
    }

    /// n! per n intero da 0 a 170.
    pub fn fact(self) -> R {
        let n = self.to_int().or((self.m == 0).then_some(0)).filter(|n| (0..=170).contains(n)).ok_or(Fail::Domain)?;
        (2..=n).try_fold(Dec::int(1), |a, i| a.mul(Dec::int(i)))
    }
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

/// Il numero come si legge: virgola decimale, interi fino a 18 cifre, il resto a 15, notazione
/// scientifica sotto 0,000001 e da 10^18 (`1,5E20`); `dec` decimali fissi (0 = quanti servono).
pub fn fmt(v: Dec, grp: bool, dec: u8) -> String {
    let (mut m, mut e) = (v.m as i128, v.e);
    let fixed = dec > 0 && e + len(m) <= 18;
    let cut = if fixed { -(dec as i32) - e } else if e < 0 { len(m) - 15 } else { 0 };
    if cut > 0 {
        (m, e) = (shr(m, cut), e + cut);
    }
    let mut d = m.unsigned_abs().to_string();
    if !fixed {
        while d.len() > 1 && d.ends_with('0') {
            d.pop();
            e += 1;
        }
    }
    // Posto della prima cifra (0 = le unità).
    let top = if m == 0 { 0 } else { d.len() as i32 + e - 1 };
    let body = if fixed || (-6..18).contains(&top) {
        let places = if fixed { dec as i32 } else { (-e).max(0) };
        d.push_str(&"0".repeat((e + places).max(0) as usize));
        if d.len() as i32 <= places {
            d.insert_str(0, &"0".repeat(places as usize + 1 - d.len()));
        }
        let (i, f) = d.split_at(d.len() - places as usize);
        if f.is_empty() {
            group(i, grp)
        } else {
            format!("{},{f}", group(i, grp))
        }
    } else {
        format!("{}{}{}E{top}", &d[..1], if d.len() > 1 { "," } else { "" }, &d[1..])
    };
    // Un risultato che si arrotonda a zero non porta il segno.
    if v.m < 0 && body.chars().any(|c| c.is_ascii_digit() && c != '0') {
        format!("−{body}")
    } else {
        body
    }
}
