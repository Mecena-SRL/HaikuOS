//! Matematica in virgola mobile senza libreria standard.

use core::f32::consts::{FRAC_2_PI, FRAC_PI_2, LN_2, LOG2_E, PI, SQRT_2};

pub fn floor(v: f32) -> f32 {
    let t = v as i64 as f32;
    if t > v { t - 1.0 } else { t }
}

pub fn ceil(v: f32) -> f32 {
    -floor(-v)
}

pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    // Metà dell'esponente come prima stima, poi Newton.
    let mut g = f32::from_bits((x.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..3 {
        g = 0.5 * (g + x / g);
    }
    g
}

pub fn hypot(x: f32, y: f32) -> f32 {
    sqrt(x * x + y * y)
}

/// `x` positivo elevato a `y`.
pub fn pow(x: f32, y: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    // Logaritmo in base 2: esponente, più la serie sulla parte fra 0,7 e 1,4.
    let mut e = (x.to_bits() >> 23) as i32 - 127;
    let mut m = f32::from_bits(x.to_bits() & 0x7f_ffff | 0x3f80_0000);
    if m > SQRT_2 {
        (m, e) = (m / 2.0, e + 1);
    }
    let t = (m - 1.0) / (m + 1.0);
    let q = t * t;
    let p = y * (e as f32 + 2.0 * t * (1.0 + q * (1.0 / 3.0 + q * (0.2 + q * (1.0 / 7.0 + q / 9.0)))) * LOG2_E);
    let k = floor(p);
    let f = (p - k) * LN_2;
    let x = 1.0 + f * (1.0 + f / 2.0 * (1.0 + f / 3.0 * (1.0 + f / 4.0 * (1.0 + f / 5.0 * (1.0 + f / 6.0)))));
    x * f32::from_bits(((k as i32 + 127).clamp(0, 254) as u32) << 23)
}

/// Seno e coseno di `a` radianti.
pub fn sincos(a: f32) -> (f32, f32) {
    let k = floor(a * FRAC_2_PI + 0.5);
    let r = a - k * FRAC_PI_2;
    let q = r * r;
    let s = r * (1.0 + q * (-1.0 / 6.0 + q * (1.0 / 120.0 + q * (-1.0 / 5040.0 + q / 362880.0))));
    let c = 1.0 + q * (-0.5 + q * (1.0 / 24.0 + q * (-1.0 / 720.0 + q / 40320.0)));
    match k as i64 & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

pub fn sin(a: f32) -> f32 {
    sincos(a).0
}

pub fn cos(a: f32) -> f32 {
    sincos(a).1
}

/// Angolo del vettore in radianti, fra -π e π.
pub fn atan2(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    if ax + ay == 0.0 {
        return 0.0;
    }
    let k = ax.min(ay) / ax.max(ay);
    // Due dimezzamenti dell'angolo, poi pochi termini della serie bastano.
    let half = |v: f32| v / (1.0 + sqrt(1.0 + v * v));
    let h = half(half(k));
    let q = h * h;
    let mut a = 4.0 * h * (1.0 - q * (1.0 / 3.0 - q * (0.2 - q / 7.0)));
    if ay > ax {
        a = FRAC_PI_2 - a;
    }
    if x < 0.0 {
        a = PI - a;
    }
    if y < 0.0 { -a } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_the_standard_library() {
        for i in -2000..2000 {
            let v = i as f32 * 0.0137;
            assert!((sin(v) - v.sin()).abs() < 1e-5 && (cos(v) - v.cos()).abs() < 1e-5, "{v}");
            assert_eq!((floor(v), ceil(v)), (v.floor(), v.ceil()));
            let w = (i % 37) as f32 - 18.0;
            assert!((atan2(v, w) - v.atan2(w)).abs() < 1e-5, "{v} {w}");
            let e = v.abs().powf(2.4);
            assert!((pow(v.abs(), 2.4) - e).abs() <= e * 2e-5, "{v}");
            let p = v.abs() * 1000.0;
            assert!((sqrt(p) - p.sqrt()).abs() <= p.sqrt() * 1e-6);
        }
    }
}
