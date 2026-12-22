//! Matematica f32 senza libm per il motore audio: approssimazioni polinomiali
//! con errore relativo intorno a 1e-7 (seno, coseno, tangente, esponenziale,
//! logaritmo, potenza, radice, tanh), conversioni dB/MIDI e un generatore di
//! rumore deterministico.
use core::f32::consts::{FRAC_PI_2, LN_2, LOG10_E, LOG2_E};

pub fn floor(x: f32) -> f32 {
    if x.is_nan() || x.abs() >= 8_388_608.0 {
        return x; // già intero, infinito o NaN
    }
    let i = x as i32 as f32;
    if i > x { i - 1.0 } else { i }
}

pub fn round(x: f32) -> f32 {
    floor(x + 0.5)
}

/// e^x, coseno (fra 0 e π) e radice a 64 bit, per i coefficienti dei filtri bassi.
pub(crate) fn exp64(x: f64) -> f64 {
    let k = floor((x * core::f64::consts::LOG2_E) as f32 + 0.5);
    let r = x - k as f64 * core::f64::consts::LN_2;
    let p = (1..18).rev().fold(1.0, |p, n| 1.0 + p * r / n as f64);
    p * f64::from_bits(((k as i64 + 1023).clamp(0, 2046) as u64) << 52)
}

pub(crate) fn cos64(x: f64) -> f64 {
    let h = x * x / 16.0;
    let c = (1..11).rev().fold(1.0, |p, n| 1.0 - p * h / ((2 * n - 1) * (2 * n)) as f64);
    let c = 2.0 * c * c - 1.0;
    2.0 * c * c - 1.0
}

pub(crate) fn sqrt64(x: f64) -> f64 {
    let y = sqrt(x as f32) as f64;
    if y > 0.0 { (0..2).fold(y, |y, _| 0.5 * (y + x / y)) } else { 0.0 }
}

/// Parte frazionaria in [0, 1).
pub fn fract(x: f32) -> f32 {
    x - floor(x)
}

/// Radice quadrata: dove il processore la sa fare, la fa lui.
#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
#[inline]
pub fn sqrt(x: f32) -> f32 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;
    // SAFETY: SSE2 c'è, lo dice la condizione qui sopra.
    #[allow(unused_unsafe)]
    unsafe {
        _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x)))
    }
}

#[cfg(not(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2")))]
pub fn sqrt(x: f32) -> f32 {
    if x == 0.0 || x == f32::INFINITY {
        return x;
    }
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..3 {
        y = 0.5 * (y + x / y);
    }
    y
}

/// 2^x.
pub fn exp2(x: f32) -> f32 {
    if x.is_nan() {
        return x;
    }
    if x < -126.0 {
        return 0.0;
    }
    if x >= 128.0 {
        return f32::INFINITY;
    }
    let k = round(x);
    let f = (x - k) * LN_2; // |f| ≤ ln2/2
    let p = 1.0 + f * (1.0 + f * (0.5 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f / 720.0)))));
    // k = 128 (x appena sotto 128 arrotondato in su) non è un esponente valido: si divide in due.
    let k = k as i32;
    let h = k / 2;
    p * f32::from_bits(((h + 127) as u32) << 23) * f32::from_bits(((k - h + 127) as u32) << 23)
}

pub fn exp(x: f32) -> f32 {
    // Cody-Waite: x = k·ln2 + r, così l'errore non cresce con |x|.
    if x.is_nan() || x.abs() >= 88.8 {
        return if x.is_nan() { x } else if x > 0.0 { f32::INFINITY } else { 0.0 };
    }
    let k = round(x * LOG2_E);
    let r = (x - k * 0.693_145_75) - k * 1.428_606_8e-6;
    exp2(r * LOG2_E) * exp2(k)
}

pub fn ln(x: f32) -> f32 {
    if x == 0.0 {
        return f32::NEG_INFINITY;
    }
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    if x == f32::INFINITY {
        return x;
    }
    let (x, e0) = if x < f32::MIN_POSITIVE { (x * 8_388_608.0, -23) } else { (x, 0) };
    let b = x.to_bits();
    let mut e = ((b >> 23) & 255) as i32 - 127 + e0;
    let mut m = f32::from_bits(b & 0x7F_FFFF | 0x3F80_0000);
    if m > core::f32::consts::SQRT_2 {
        m *= 0.5;
        e += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    2.0 * s * (1.0 + s2 * (1.0 / 3.0 + s2 * (0.2 + s2 * (1.0 / 7.0 + s2 / 9.0)))) + e as f32 * LN_2
}

pub fn log2(x: f32) -> f32 {
    ln(x) * LOG2_E
}

pub fn log10(x: f32) -> f32 {
    ln(x) * LOG10_E
}

/// x^y; per x < 0 solo con esponente intero.
pub fn pow(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 {
        return if y > 0.0 { 0.0 } else { f32::INFINITY };
    }
    if x < 0.0 {
        if floor(y) != y {
            return f32::NAN;
        }
        let r = exp2(y * log2(-x));
        return if (y * 0.5) != floor(y * 0.5) { -r } else { r };
    }
    exp2(y * log2(x))
}

/// Seno e coseno insieme (riduzione a [-π/4, π/4] e quadrante).
pub fn sincos(x: f32) -> (f32, f32) {
    if !x.is_finite() {
        return (f32::NAN, f32::NAN);
    }
    let q = round(x * (2.0 / core::f32::consts::PI));
    let r = (x - q * FRAC_PI_2) + q * 4.371_139e-8;
    let r2 = r * r;
    let s = r * (1.0 - r2 / 6.0 * (1.0 - r2 / 20.0 * (1.0 - r2 / 42.0 * (1.0 - r2 / 72.0))));
    let c = 1.0 - r2 / 2.0 * (1.0 - r2 / 12.0 * (1.0 - r2 / 30.0 * (1.0 - r2 / 56.0 * (1.0 - r2 / 90.0))));
    match (q as i64) & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

pub fn sin(x: f32) -> f32 {
    sincos(x).0
}

pub fn cos(x: f32) -> f32 {
    sincos(x).1
}

pub fn tan(x: f32) -> f32 {
    let (s, c) = sincos(x);
    s / c
}

pub fn tanh(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.4 {
        let x2 = x * x;
        return x * (1.0 + x2 * (-1.0 / 3.0 + x2 * (2.0 / 15.0 + x2 * (-17.0 / 315.0 + x2 * (62.0 / 2835.0 - x2 * (1382.0 / 155_925.0))))));
    }
    if a > 9.5 {
        return 1f32.copysign(x);
    }
    (1.0 - 2.0 / (exp(2.0 * a) + 1.0)).copysign(x)
}

/// Decibel → guadagno lineare.
pub fn db(d: f32) -> f32 {
    exp2(d * 0.166_096_4)
}

/// Guadagno lineare → decibel (minimo -200).
pub fn to_db(g: f32) -> f32 {
    if g <= 1e-10 { -200.0 } else { 20.0 * log10(g) }
}

/// Nota MIDI (anche frazionaria) → Hz, La4 = 69 = 440 Hz.
pub fn midi_hz(p: f32) -> f32 {
    440.0 * exp2((p - 69.0) / 12.0)
}

/// Rumore deterministico (xorshift32).
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    pub fn bits(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniforme in [-1, 1).
    pub fn f(&mut self) -> f32 {
        (self.bits() >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
}

impl Default for Rng {
    fn default() -> Self {
        Rng(0x9E37_79B9)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn sweep(lo: f32, hi: f32, n: usize) -> impl Iterator<Item = f32> {
        (0..=n).map(move |i| lo + (hi - lo) * i as f32 / n as f32)
    }

    fn rel(a: f32, b: f32) -> f32 {
        (a - b).abs() / b.abs().max(1e-30)
    }

    #[test]
    fn trig() {
        let mut e: f32 = 0.0;
        for x in sweep(-200.0, 200.0, 400_000) {
            let (s, c) = sincos(x);
            e = e.max((s - x.sin()).abs()).max((c - x.cos()).abs());
        }
        assert!(e < 2e-5, "{e}"); // dominato dall'arrotondamento di x grandi
        let mut e: f32 = 0.0;
        for x in sweep(-7.0, 7.0, 100_000) {
            e = e.max((sin(x) - x.sin()).abs()).max((cos(x) - x.cos()).abs());
        }
        assert!(e < 3e-7, "{e}");
        for x in sweep(-1.5, 1.5, 10_000) {
            assert!(rel(tan(x), x.tan()) < 1e-5, "{x}");
        }
    }

    #[test]
    fn exp_log() {
        for x in sweep(-87.0, 88.0, 200_000) {
            assert!(rel(exp(x), x.exp()) < 1e-6, "exp {x}: {} {}", exp(x), x.exp());
        }
        for x in sweep(-125.0, 127.0, 100_000) {
            assert!(rel(exp2(x), x.exp2()) < 1e-6, "exp2 {x}");
        }
        for k in -126..120 {
            for m in sweep(1.0, 2.0, 500) {
                let x = m * 2f32.powi(k);
                assert!((ln(x) - x.ln()).abs() < 2e-6 * x.ln().abs().max(1.0), "ln {x}");
            }
        }
        assert!(rel(pow(2.5, 3.3), 2.5f32.powf(3.3)) < 2e-6);
        assert!(rel(pow(-2.0, 3.0), -8.0) < 1e-6);
        assert!(pow(-2.0, 0.5).is_nan());
        assert!((ln(1e-40) - 1e-40f32.ln()).abs() < 1e-4);
        assert_eq!((ln(0.0), ln(-1.0).is_nan(), exp(-100.0), exp(100.0)), (f32::NEG_INFINITY, true, 0.0, f32::INFINITY));
    }

    #[test]
    fn misc() {
        for x in sweep(-12.0, 12.0, 100_000) {
            assert!((tanh(x) - x.tanh()).abs() < 3e-7, "tanh {x}");
        }
        for x in sweep(0.0, 1e6, 100_000) {
            assert!(rel(sqrt(x), x.sqrt()) < 1e-6 || x == 0.0, "sqrt {x}");
        }
        for x in sweep(-1e5, 1e5, 100_000) {
            assert_eq!(floor(x), x.floor());
        }
        assert_eq!(floor(-0.5), -1.0);
        assert!((db(-6.0) - 0.501_187).abs() < 1e-6 && (to_db(0.5) + 6.020_6).abs() < 1e-4);
        assert!((midi_hz(60.0) - 261.625_57).abs() < 1e-3);
        let mut r = Rng::default();
        let (mut lo, mut hi, mut sum) = (1f32, -1f32, 0f64);
        for _ in 0..100_000 {
            let v = r.f();
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v as f64;
        }
        assert!(lo >= -1.0 && hi < 1.0 && lo < -0.999 && hi > 0.999 && (sum / 1e5).abs() < 0.01);
    }
}
