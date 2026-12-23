//! Funzioni di `Math` scritte a mano (senza `std` non ci sono): formule e coefficienti di fdlibm, errore sotto o
//! intorno a un'unità dell'ultima cifra.
use super::bigint::Big;
use super::*;
use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, LN_2, PI};

const LN2_HI: f64 = 0.6931471803691238;
const LN2_LO: f64 = 1.9082149292705877e-10;
/// La parte di π che non sta in `PI`.
const PI_LO: f64 = 1.2246467991473532e-16;

/// `c[0] + x * (c[1] + x * …)`
fn poly(x: f64, c: &[f64]) -> f64 {
    c.iter().rev().fold(0.0, |r, c| r * x + c)
}

/// Toglie la parte decimale.
pub fn trunc(x: f64) -> f64 {
    let e = (x.to_bits() >> 52 & 0x7ff) as i32 - 1023;
    if e >= 52 {
        return x;
    }
    let keep = if e < 0 { 1 << 63 } else { !((1u64 << (52 - e)) - 1) };
    f64::from_bits(x.to_bits() & keep)
}
pub fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if t > x { t - 1.0 } else { t }
}
pub fn ceil(x: f64) -> f64 {
    -floor(-x)
}
pub fn round(x: f64) -> f64 {
    let f = floor(x);
    if x - f >= 0.5 { if f == -1.0 { -0.0 } else { f + 1.0 } } else { f }
}

/// Un numero in mezza precisione (16 bit), arrotondato al pari in un colpo solo.
pub fn to_half(x: f64) -> u16 {
    let (sign, a) = ((x.is_sign_negative() as u16) << 15, x.abs());
    if a.is_nan() {
        return 0x7e00;
    }
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    // quante volte ci sta l'ultima cifra: 2^-24 per i numeri piccoli
    let e = ((a.to_bits() >> 52) as i32 - 1023).max(-14);
    let v = scale(a, 10 - e);
    let (n, d) = (v as u16, v - floor(v));
    sign | (((e + 14) as u16) << 10) + n + (d > 0.5 || (d == 0.5 && n & 1 == 1)) as u16
}
pub fn from_half(h: u16) -> f64 {
    let (e, m) = ((h >> 10 & 31) as i32, (h & 1023) as f64);
    let v = match e {
        31 => if m > 0.0 { f64::NAN } else { f64::INFINITY },
        0 => scale(m, -24),
        _ => scale(m + 1024.0, e - 25),
    };
    if h >> 15 == 1 { -v } else { v }
}

/// Radice quadrata esatta (arrotondata), con gli interi.
pub fn sqrt(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 || x.is_infinite() {
        return if x < 0.0 { f64::NAN } else { x };
    }
    let (m, e) = split(x);
    // m · 2^e con esponente pari e 125 bit: la radice ne ha 63, il resto si riassume nell'ultimo
    let (m, e) = if e & 1 != 0 { ((m as u128) << 73, e - 73) } else { ((m as u128) << 72, e - 72) };
    let r = m.isqrt();
    scale((r as u64 | (r * r != m) as u64) as f64, e / 2)
}
/// Mantissa intera di 53 bit ed esponente.
fn split(x: f64) -> (u64, i32) {
    let (e, m) = ((x.to_bits() >> 52 & 0x7ff) as i32, x.to_bits() & 0xf_ffff_ffff_ffff);
    if e > 0 {
        return (m | 1 << 52, e - 1075);
    }
    let z = m.leading_zeros() as i32 - 11;
    (m << z, -1074 - z)
}
/// `x · 2^k`
fn scale(mut x: f64, mut k: i32) -> f64 {
    let p = |k: i32| f64::from_bits(((k + 1023) as u64) << 52);
    while k > 1000 && x != 0.0 && x.is_finite() {
        x *= p(1000);
        k -= 1000;
    }
    while k < -1000 && x != 0.0 {
        x *= p(-1000);
        k += 1000;
    }
    x * p(k.clamp(-1000, 1000))
}

pub fn exp(x: f64) -> f64 {
    if x.is_nan() || x > 709.8 {
        return x + f64::INFINITY;
    }
    if x < -745.2 {
        return 0.0;
    }
    if x == 1.0 {
        return core::f64::consts::E;
    }
    let k = round(x / LN_2);
    let (hi, lo) = (x - k * LN2_HI, k * LN2_LO);
    scale(exp_part(hi, lo), k as i32)
}
/// `e^(hi - lo)` con l'argomento sotto 0,35.
fn exp_part(hi: f64, lo: f64) -> f64 {
    let r = hi - lo;
    let t = r * r;
    let c = r - t * poly(t, &[0.16666666666666602, -0.0027777777777015593, 6.613756321437934e-05, -1.6533902205465252e-06, 4.1381367970572385e-08]);
    1.0 - ((lo - (r * c) / (2.0 - c)) - hi)
}
/// `x = m · 2^k` con `m` fra √½ e √2.
fn log_split(x: f64) -> (f64, i32) {
    let (m, e) = split(x);
    let f = f64::from_bits(m & 0xf_ffff_ffff_ffff | 1023 << 52);
    if f > core::f64::consts::SQRT_2 { (f / 2.0, e + 53) } else { (f, e + 52) }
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
    let (m, k) = log_split(x);
    let (f, k) = (m - 1.0, k as f64);
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * poly(z, &LG);
    let h = 0.5 * f * f;
    k * LN2_HI - ((h - (s * (h + r) + k * LN2_LO)) - f)
}
const LG: [f64; 7] = [0.6666666666666735, 0.3999999999940942, 0.2857142874366239, 0.22222198432149784, 0.1818357216161805, 0.15313837699209373, 0.14798198605116586];
fn log10(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 || x.is_infinite() {
        return ln(x);
    }
    let (m, k) = log_split(x);
    // sotto uno la mantissa si tiene fra ½ e 1: i due pezzi non si cancellano
    let (m, k) = if k < 0 && m >= 1.0 { (m / 2.0, k + 1) } else if k > 0 && m < 1.0 { (m * 2.0, k - 1) } else { (m, k) };
    let k = k as f64;
    k * 3.694239077158931e-13 + 0.4342944819032518 * ln(m) + k * 0.30102999566361177
}
fn log2(x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 || x.is_infinite() {
        return ln(x);
    }
    let (m, k) = log_split(x);
    let f = m - 1.0;
    if f == 0.0 {
        return k as f64;
    }
    // ln(m) in due pezzi, per 1/ln 2 in due pezzi
    let s = f / (2.0 + f);
    let z = s * s;
    let h = 0.5 * f * f;
    let r = s * (h + z * poly(z, &LG));
    let hi = f64::from_bits((f - h).to_bits() & !0xffff_ffff);
    let lo = (f - hi) - h + r;
    let a = hi * 1.4426950407214463;
    let b = (lo + hi) * 1.6751713164886512e-10 + lo * 1.4426950407214463;
    let k = k as f64;
    let w = k + a;
    b + ((k - w) + a) + w
}
pub fn expm1(x: f64) -> f64 {
    let a = x.abs();
    if x.is_nan() || a < 5e-17 {
        return x;
    }
    if a > 38.9 {
        return if x > 0.0 { exp(x) - 1.0 } else { -1.0 };
    }
    let k = if a <= 0.5 * LN_2 { 0.0 } else if a < 1.5 * LN_2 { if x > 0.0 { 1.0 } else { -1.0 } } else { trunc(x / LN_2 + if x > 0.0 { 0.5 } else { -0.5 }) };
    let (hi, lo) = (x - k * LN2_HI, k * LN2_LO);
    let x = hi - lo;
    let c = (hi - x) - lo;
    let h = 0.5 * x;
    let z = x * h;
    let r = 1.0 + z * poly(z, &[-0.03333333333333313, 0.0015873015872548146, -7.93650757867488e-05, 4.008217827329362e-06, -2.0109921818362437e-07]);
    let t = 3.0 - r * h;
    let e = z * ((r - t) / (6.0 - x * t));
    if k == 0.0 {
        return x - (x * e - z);
    }
    let e = (x * (e - c) - c) - z;
    let n = k as i32;
    match n {
        -1 => 0.5 * (x - e) - 0.5,
        1 if x < -0.25 => -2.0 * (e - (x + 0.5)),
        1 => 1.0 + 2.0 * (x - e),
        _ if n <= -2 || n > 56 => scale(1.0 - (e - x), n) - 1.0,
        _ if n < 20 => scale((1.0 - scale(1.0, -n)) - (e - x), n),
        _ => scale((x - (e + scale(1.0, -n))) + 1.0, n),
    }
}
pub fn log1p(x: f64) -> f64 {
    if x.is_nan() || x < -1.0 {
        return f64::NAN;
    }
    if x == -1.0 {
        return f64::NEG_INFINITY;
    }
    if x.abs() < 5e-17 || x.is_infinite() {
        return x;
    }
    // `c`: quello che `1 + x` ha perso
    let (f, k, c) = if x > -0.2928932188134525 && x < 0.41421356237309503 {
        (x, 0, 0.0)
    } else {
        let u = 1.0 + x;
        let (m, k) = log_split(u);
        (m - 1.0, k, if u >= 2.0 { 1.0 - (u - x) } else { x - (u - 1.0) } / u)
    };
    let h = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * poly(z, &LG);
    if k == 0 {
        return f - (h - s * (h + r));
    }
    let k = k as f64;
    k * LN2_HI - ((h - (s * (h + r) + (k * LN2_LO + c))) - f)
}

/// Prodotto esatto in due pezzi (Dekker).
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let cut = |x: f64| {
        let t = 134217729.0 * x;
        let h = t - (t - x);
        (h, x - h)
    };
    let ((ah, al), (bh, bl), p) = (cut(a), cut(b), a * b);
    (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}
/// `m^n` in doppia precisione doppia, con l'esponente a parte.
fn powi(x: f64, mut n: u32) -> (f64, f64, i64) {
    let mul = |a: (f64, f64, i64), b: (f64, f64, i64)| {
        let (h, l) = two_prod(a.0, b.0);
        let l = l + (a.0 * b.1 + a.1 * b.0);
        let s = h + l;
        let (_, k) = log_split(s.abs());
        let p = f64::from_bits(((1023 - k) as u64) << 52);
        (s * p, (l - (s - h)) * p, a.2 + b.2 + k as i64)
    };
    let (m, k) = log_split(x.abs());
    let mut b = (m, 0.0, k as i64);
    let mut r = (1.0, 0.0, 0);
    while n > 0 {
        if n & 1 == 1 {
            r = mul(r, b);
        }
        n >>= 1;
        if n > 0 {
            b = mul(b, b);
        }
    }
    r
}
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if y == 1.0 {
        return x;
    }
    if x.is_nan() || y.is_nan() || (x.abs() == 1.0 && y.is_infinite()) {
        return f64::NAN;
    }
    let whole = trunc(y) == y;
    let odd = whole && y.abs() < 9007199254740992.0 && y.abs() as u64 & 1 == 1;
    let sign = if x.is_sign_negative() && odd { -1.0 } else { 1.0 };
    let a = x.abs();
    if a == 0.0 || a.is_infinite() || y.is_infinite() {
        return if (a > 1.0) == (y > 0.0) { sign * f64::INFINITY } else { sign * 0.0 };
    }
    if x < 0.0 && !whole {
        return f64::NAN;
    }
    if a == 1.0 {
        return sign;
    }
    if y.abs() == 0.5 {
        return if y > 0.0 { sqrt(x) } else { 1.0 / sqrt(x) };
    }
    if y.abs() >= 2147483648.0 {
        return sign * exp(y * ln(a));
    }
    // la parte intera si moltiplica, quella decimale passa dal logaritmo
    let n = round(y);
    let f = y - n;
    let (mut h, mut l, mut k) = powi(a, n.abs() as u32);
    if n < 0.0 {
        let q = 1.0 / h;
        let (p, e) = two_prod(q, h);
        (h, l, k) = (q, q * ((1.0 - p) - e - q * l), -k);
    }
    if f != 0.0 {
        let (m, e) = log_split(a);
        let (p, q) = two_prod(e as f64, f);
        let i = round(p);
        let z = ((p - i) + q) * LN_2 + f * ln(m);
        let t = expm1(z);
        (l, k) = (l + h * t, k + i as i64);
    }
    let r = h + l;
    sign * scale(r, k.clamp(-5000, 5000) as i32)
}
pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let a = x.abs();
    let r = exp(ln(a) / 3.0);
    // un passo di Newton con il cubo esatto
    let (p, e) = two_prod(r, r);
    let (q, g) = two_prod(p, r);
    let r = r - ((q - a) + g + e * r) / (3.0 * r * r);
    if x < 0.0 { -r } else { r }
}

/// 2/π in base 16: 1200 bit bastano per ogni `f64`.
const TWO_OVER_PI: &str = "a2f9836e4e441529fc2757d1f534ddc0db6295993c439041fe5163abdebbc561b7246e3a424dd2e006492eea09d1921cfe1deb1cb129a73ee88235f52ebb4484e99c7026b45f7e413991d639835339f49c845f8bbdf9283b1ff897ffde05980fef2f118b5a0a6d1f6d367ecf27cb09b74f463f669e5fea2d7527bac7ebe5f17b3d0739f78a5292ea6bfb5fb11f8d5d0856033046fc7b";
/// `x = n · π/2 + r`: gli ultimi due bit di `n` e `r` in due pezzi.
fn quarter(x: f64) -> (u32, f64, f64) {
    if x.abs() < FRAC_PI_4 {
        return (0, x, 0.0);
    }
    if x.abs() < 1e6 {
        let n = round(x / FRAC_PI_2);
        let a = x - n * 1.5707963267341256;
        let w = n * 6.077100506303966e-11;
        let r = a - w;
        let w = n * 2.0222662487959506e-21 - ((a - r) - w);
        let y = r - w;
        return (n as i32 as u32 & 3, y, (r - y) - w);
    }
    // numeri enormi: la parte decimale di x · 2/π si calcola esatta
    let (m, e) = split(x.abs());
    let sh = 1200 - e as i64;
    let p = Big::digits(TWO_OVER_PI, 16).and_then(|b| b.mul(&Big::from_u64(m))).unwrap_or_default();
    let by = Big::from_i64(sh);
    let q = p.shr(&by).unwrap_or_default();
    let mut f = p.sub(&q.shl(&by).unwrap_or_default());
    let mut n = q.low64() as u32;
    let one = Big::from_i64(1).shl(&by).unwrap_or_default();
    if f.add(&f) > one {
        f = f.sub(&one);
        n = n.wrapping_add(1);
    }
    // r = f · π/2 in due pezzi
    let part = |f: &Big, n: i64| f.shl(&Big::from_i64(n)).unwrap_or_default().shr(&by).unwrap_or_default();
    let top = part(&f, 60).to_f64();
    let bot = part(&f, 180).sub(&Big::from_f64(top).unwrap_or_default().shl(&Big::from_i64(120)).unwrap_or_default()).to_f64();
    let (h, e) = two_prod(scale(top, -60), FRAC_PI_2);
    let l = e + scale(top, -60) * (PI_LO / 2.0) + scale(bot, -180) * FRAC_PI_2;
    let (r, l) = (h + l, l - ((h + l) - h));
    if x < 0.0 { (n.wrapping_neg() & 3, -r, -l) } else { (n & 3, r, l) }
}
fn sin_part(x: f64, y: f64) -> f64 {
    let z = x * x;
    let v = z * x;
    let r = poly(z, &[0.00833333333332249, -0.0001984126982985795, 2.7557313707070068e-06, -2.5050760253406863e-08, 1.58969099521155e-10]);
    x - ((z * (0.5 * y - v * r) - y) - v * -0.16666666666666632)
}
fn cos_part(x: f64, y: f64) -> f64 {
    let z = x * x;
    let r = z * poly(z, &[0.0416666666666666, -0.001388888888887411, 2.480158728947673e-05, -2.7557314351390663e-07, 2.087572321298175e-09, -1.1359647557788195e-11]);
    let h = 0.5 * z;
    let w = 1.0 - h;
    w + (((1.0 - w) - h) + (z * r - x * y))
}
/// Seno con un quarto di giro in più ogni `add`.
fn wave(x: f64, add: u32) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let (n, r, e) = quarter(x);
    match (n + add) & 3 {
        0 => sin_part(r, e),
        1 => cos_part(r, e),
        2 => -sin_part(r, e),
        _ => -cos_part(r, e),
    }
}
pub fn sin(x: f64) -> f64 {
    if x == 0.0 { x } else { wave(x, 0) }
}
pub fn cos(x: f64) -> f64 {
    wave(x, 1)
}
pub fn tan(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return if x == 0.0 { x } else { f64::NAN };
    }
    let (n, mut x, mut y) = quarter(x);
    let one = if n & 1 == 0 { 1.0 } else { -1.0 };
    let (neg, big) = (x < 0.0, x.abs() >= 0.6744);
    if big {
        // vicino a π/4 si passa dalla distanza da lì
        x = (FRAC_PI_4 - x.abs()) + (PI_LO / 4.0 - if neg { -y } else { y });
        y = 0.0;
    }
    let z = x * x;
    let s = z * x;
    let r = poly(
        z,
        &[
            0.13333333333320124, 0.05396825397622605, 0.021869488294859542, 0.0088632398235993, 0.0035920791075913124, 0.0014562094543252903, 0.0005880412408202641,
            0.0002464631348184699, 7.817944429395571e-05, 7.140724913826082e-05, -1.8558637485527546e-05, 2.590730518636337e-05,
        ],
    );
    let r = y + z * (s * r + y) + 0.3333333333333341 * s;
    let w = x + r;
    if big {
        let v = one - 2.0 * (x - (w * w / (w + one) - r));
        return if neg { -v } else { v };
    }
    if one > 0.0 {
        return w;
    }
    // -1/w con le cifre che la divisione perde
    let z = high(w);
    let v = r - (z - x);
    let a = -1.0 / w;
    let t = high(a);
    t + a * (1.0 + t * z + t * v)
}
pub fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let a = x.abs();
    let (hi, lo, t) = if a < 0.4375 {
        (0.0, 0.0, a)
    } else if a < 0.6875 {
        (0.4636476090008061, 2.2698777452961687e-17, (2.0 * a - 1.0) / (2.0 + a))
    } else if a < 1.1875 {
        (FRAC_PI_4, 3.061616997868383e-17, (a - 1.0) / (a + 1.0))
    } else if a < 2.4375 {
        (0.982793723247329, 1.3903311031230998e-17, (a - 1.5) / (1.0 + 1.5 * a))
    } else {
        (FRAC_PI_2, 6.123233995736766e-17, -1.0 / a)
    };
    let z = t * t;
    let s = z * poly(
        z,
        &[
            0.3333333333333293, -0.19999999999876483, 0.14285714272503466, -0.11111110405462356, 0.09090887133436507, -0.0769187620504483, 0.06661073137387531,
            -0.058335701337905735, 0.049768779946159324, -0.036531572744216916, 0.016285820115365782,
        ],
    );
    let r = hi - ((t * s - lo) - t);
    if x.is_sign_negative() { -r } else { r }
}
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (a, b) = (y.abs(), x.abs());
    let left = x.is_sign_negative();
    let r = if a == 0.0 {
        if left { PI } else { 0.0 }
    } else if b == 0.0 {
        FRAC_PI_2
    } else if a.is_infinite() {
        if b.is_infinite() { if left { 3.0 * FRAC_PI_4 } else { FRAC_PI_4 } } else { FRAC_PI_2 }
    } else {
        let t = atan(a / b);
        if left { PI - (t - PI_LO) } else { t }
    };
    if y.is_sign_negative() { -r } else { r }
}
/// `(asin √t - √t) / √t` per `t` fino a ¼.
fn arc(t: f64) -> f64 {
    let p = t * poly(t, &[0.16666666666666666, -0.3255658186224009, 0.20121253213486293, -0.04005553450067941, 0.0007915349942898145, 3.479331075960212e-05]);
    p / poly(t, &[1.0, -2.403394911734414, 2.0209457602335057, -0.6882839716054533, 0.07703815055590194])
}
/// La metà alta delle cifre: il suo quadrato è esatto.
fn high(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & !0xffff_ffff)
}
fn asin(x: f64) -> f64 {
    let a = x.abs();
    if a > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    if a < 0.5 {
        return if a < 7e-9 { x } else { x + x * arc(x * x) };
    }
    let t = (1.0 - a) * 0.5;
    let (s, r) = (sqrt(t), arc(t));
    let v = if a >= 0.975 {
        FRAC_PI_2 - (2.0 * (s + s * r) - PI_LO / 2.0)
    } else {
        let w = high(s);
        let c = (t - w * w) / (s + w);
        FRAC_PI_4 - ((2.0 * s * r - (PI_LO / 2.0 - 2.0 * c)) - (FRAC_PI_4 - 2.0 * w))
    };
    if x < 0.0 { -v } else { v }
}
fn acos(x: f64) -> f64 {
    if x.abs() > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    if x.abs() < 0.5 {
        return FRAC_PI_2 - (x - (PI_LO / 2.0 - x * arc(x * x)));
    }
    let z = (1.0 - x.abs()) * 0.5;
    let (s, r) = (sqrt(z), arc(z));
    if x < 0.0 {
        return PI - 2.0 * (s + (r * s - PI_LO / 2.0));
    }
    let w = high(s);
    let c = if z > 0.0 { (z - w * w) / (s + w) } else { 0.0 };
    2.0 * (w + (r * s + c))
}
/// Una funzione dispari, calcolata su `|x|`.
fn odd(x: f64, f: impl Fn(f64) -> f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    let r = f(x.abs());
    if x < 0.0 { -r } else { r }
}

macro_rules! one {
    ($($n:ident $f:expr;)*) => { $(
        fn $n(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
            let x = it.to_num(arg(a, 0))?;
            let f: fn(f64) -> f64 = $f;
            Ok(Value::num(f(x)))
        }
    )* };
}
one!(
    m_abs f64::abs; m_floor floor; m_ceil ceil; m_trunc trunc; m_round round; m_sqrt sqrt; m_cbrt cbrt; m_exp exp; m_expm1 expm1; m_log ln; m_log1p log1p; m_sin sin; m_cos cos; m_tan tan; m_asin asin;
    m_acos acos; m_atan atan;
    m_log2 log2; m_log10 log10;
    m_sinh |x| odd(x, |a| if a > 700.0 { exp(a / 2.0) / 2.0 * exp(a / 2.0) } else if a > 22.0 { exp(a) / 2.0 } else { let t = expm1(a); if a < 1.0 { 0.5 * (2.0 * t - t * t / (t + 1.0)) } else { 0.5 * (t + t / (t + 1.0)) } });
    m_cosh |x| { let a = x.abs(); if a > 700.0 { exp(a / 2.0) / 2.0 * exp(a / 2.0) } else if a < 0.5 * LN_2 { let t = expm1(a); 1.0 + t * t / (2.0 * (1.0 + t)) } else { let t = exp(a); 0.5 * t + 0.5 / t } };
    m_tanh |x| odd(x, |a| if a > 22.0 { 1.0 } else if a < 1.0 { let t = expm1(-2.0 * a); -t / (t + 2.0) } else { 1.0 - 2.0 / (expm1(2.0 * a) + 2.0) });
    m_asinh |x| odd(x, |a| if a < 3.7e-9 { a } else if a > 268435456.0 { ln(a) + LN_2 } else if a > 2.0 { ln(2.0 * a + 1.0 / (sqrt(a * a + 1.0) + a)) } else { log1p(a + a * a / (1.0 + sqrt(1.0 + a * a))) });
    m_acosh |x| if x < 1.0 { f64::NAN } else if x > 268435456.0 { ln(x) + LN_2 } else if x > 2.0 { ln(2.0 * x - 1.0 / (x + sqrt(x * x - 1.0))) } else { log1p((x - 1.0) + sqrt(2.0 * (x - 1.0) + (x - 1.0) * (x - 1.0))) };
    m_atanh |x| odd(x, |a| if a > 1.0 { f64::NAN } else if a < 0.5 { 0.5 * log1p(2.0 * a + 2.0 * a * a / (1.0 - a)) } else { 0.5 * log1p(2.0 * a / (1.0 - a)) });
    m_sign |x| odd(x, |_| 1.0);
    m_fround |x| x as f32 as f64;
    m_f16round |x| from_half(to_half(x));
    m_clz32 |x| (to_i32(x) as u32).leading_zeros() as f64;
);

fn m_atan2(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (y, x) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?);
    Ok(Value::num(atan2(y, x)))
}
fn m_pow(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (x, y) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?);
    Ok(Value::num(pow(x, y)))
}
fn m_imul(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (x, y) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?);
    Ok(Value::Int(to_i32(x).wrapping_mul(to_i32(y))))
}
fn m_random(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    it.rng ^= it.rng << 13;
    it.rng ^= it.rng >> 7;
    it.rng ^= it.rng << 17;
    Ok(Value::Num((it.rng >> 11) as f64 / (1u64 << 53) as f64))
}
fn nums(it: &mut Interp, a: &[Value]) -> Result<Vec<f64>, Value> {
    a.iter().map(|v| it.to_num(v)).collect()
}
fn m_hypot(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let v = nums(it, a)?;
    let m = v.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if m.is_infinite() || v.iter().any(|x| x.is_nan()) || m == 0.0 {
        return Ok(Value::num(if m.is_infinite() || m == 0.0 && !v.iter().any(|x| x.is_nan()) { m } else { f64::NAN }));
    }
    // si divide per una potenza di due: niente traboccamenti né errori in più
    let (_, k) = log_split(m);
    let (mut s, mut c) = (0.0, 0.0);
    for x in v {
        let x = scale(x, -k);
        let y = x * x - c;
        let t = s + y;
        c = (t - s) - y;
        s = t;
    }
    Ok(Value::num(scale(sqrt(s), k)))
}
fn best(it: &mut Interp, a: &[Value], from: f64, more: fn(f64, f64) -> bool) -> Res {
    if let [Value::Int(x), Value::Int(y)] = a {
        return Ok(Value::Int(if more(*x as f64, *y as f64) { *x } else { *y }));
    }
    let v = nums(it, a)?;
    Ok(Value::num(if v.iter().any(|x| x.is_nan()) { f64::NAN } else { v.into_iter().fold(from, |m, x| if more(x, m) { x } else { m }) }))
}
fn m_max(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    best(it, a, f64::NEG_INFINITY, |x, m| x > m || (x == m && m.is_sign_negative()))
}
fn m_min(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    best(it, a, f64::INFINITY, |x, m| x < m || (x == m && x.is_sign_negative()))
}

pub static MATH: &[Def] = &[
    Def("abs", 1, m_abs), Def("acos", 1, m_acos), Def("acosh", 1, m_acosh), Def("asin", 1, m_asin), Def("asinh", 1, m_asinh), Def("atan", 1, m_atan), Def("atanh", 1, m_atanh), Def("atan2", 2, m_atan2),
    Def("ceil", 1, m_ceil), Def("cbrt", 1, m_cbrt), Def("expm1", 1, m_expm1), Def("clz32", 1, m_clz32), Def("cos", 1, m_cos), Def("cosh", 1, m_cosh), Def("exp", 1, m_exp), Def("floor", 1, m_floor),
    Def("fround", 1, m_fround), Def("f16round", 1, m_f16round), Def("hypot", 2, m_hypot), Def("imul", 2, m_imul), Def("log", 1, m_log), Def("log1p", 1, m_log1p), Def("log2", 1, m_log2), Def("log10", 1, m_log10), Def("max", 2, m_max),
    Def("min", 2, m_min), Def("pow", 2, m_pow), Def("random", 0, m_random), Def("round", 1, m_round), Def("sign", 1, m_sign), Def("sin", 1, m_sin), Def("sinh", 1, m_sinh), Def("sqrt", 1, m_sqrt),
    Def("tan", 1, m_tan), Def("tanh", 1, m_tanh), Def("trunc", 1, m_trunc),
];
pub static CONSTS: &[(&str, f64)] = &[
    ("E", core::f64::consts::E), ("LN10", core::f64::consts::LN_10), ("LN2", LN_2), ("LOG10E", core::f64::consts::LOG10_E), ("LOG2E", core::f64::consts::LOG2_E), ("PI", PI), ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
    ("SQRT2", core::f64::consts::SQRT_2),
];
