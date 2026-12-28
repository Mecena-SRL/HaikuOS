//! I conti con la virgola che `core` non ha, scritti senza salti così il compilatore li fa a otto alla volta.

/// e^x, errore relativo sotto 2e-7. Fuori da ±87 si ferma lì.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    let x = x.clamp(-87.0, 88.0);
    // La parte intera di x / ln 2, tolta in due pezzi per non perdere cifre.
    let k = x * core::f32::consts::LOG2_E + 12_582_912.0;
    let n = k - 12_582_912.0;
    let r = x - n * 0.693_359_4 + n * 2.121_944_4e-4;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (0.166_666_57 + r * (0.041_666_35 + r * (0.008_333_69 + r * 0.001_394_9)))));
    f32::from_bits((p.to_bits() as i32).wrapping_add((k.to_bits() as i32) << 23) as u32)
}

pub fn sqrt(x: f32) -> f32 {
    libm::sqrtf(x)
}

/// Da mezzo float a float.
#[inline(always)]
pub fn half(h: u16) -> f32 {
    let mag = f32::from_bits((h as u32 & 0x7FFF) << 13) * f32::from_bits((254 - 15) << 23);
    let inf = if h & 0x7C00 == 0x7C00 { 0xFF << 23 } else { 0 };
    f32::from_bits(mag.to_bits() | inf | (h as u32 & 0x8000) << 16)
}

/// Da float a mezzo float, al più vicino.
pub fn to_half(x: f32) -> u16 {
    let b = x.to_bits();
    let (sign, a) = ((b >> 16 & 0x8000) as u16, x.abs());
    if a >= 65520.0 || x.is_nan() {
        return sign | 0x7C00 | (x.is_nan() as u16) << 9;
    }
    if a < 6.103_515_6e-5 {
        // Sotto il più piccolo normale: a passi di 2^-24.
        return sign | libm::rintf(a * 16_777_216.0) as u16;
    }
    let m = a.to_bits() - ((127 - 15) << 23);
    let (q, r) = (m >> 13, m & 0x1FFF);
    sign | (q + (r > 0x1000 || r == 0x1000 && q & 1 == 1) as u32) as u16
}

/// Prodotto scalare, a sedici alla volta.
#[inline(always)]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 16];
    let (ca, cb) = (a.chunks_exact(16), b.chunks_exact(16));
    let rest: f32 = ca.remainder().iter().zip(cb.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in ca.zip(cb) {
        for i in 0..16 {
            s[i] += a[i] * b[i];
        }
    }
    s.iter().sum::<f32>() + rest
}

/// `y += a * x`.
#[inline(always)]
pub fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
    y.iter_mut().zip(x).for_each(|(y, x)| *y += a * x);
}

/// Pesi che sommano a uno.
#[inline(always)]
pub fn softmax(v: &mut [f32]) {
    let top = v.iter().fold(f32::NEG_INFINITY, |a, &b| if b > a { b } else { a });
    v.iter_mut().for_each(|x| *x = exp(*x - top));
    let k = 1.0 / v.iter().sum::<f32>();
    v.iter_mut().for_each(|x| *x *= k);
}

/// `f` con AVX2 e FMA se ci sono: il compilatore usa le istruzioni larghe anche dentro `f`.
#[inline(always)]
pub fn wide<R>(avx2: bool, f: impl FnOnce() -> R) -> R {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2")]
        fn run<R>(f: impl FnOnce() -> R) -> R {
            f()
        }
        if avx2 {
            // SAFETY: chi chiama ha controllato il processore.
            return unsafe { run(f) };
        }
    }
    let _ = avx2;
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esponenziale() {
        for i in -8700..8800 {
            let x = i as f32 / 100.0;
            let (a, b) = (exp(x) as f64, (x as f64).exp());
            assert!((a - b).abs() <= b * 3e-7, "{x}: {a} {b}");
        }
    }

    #[test]
    fn mezzi_float() {
        for h in 0..=u16::MAX {
            let x = half(h);
            if h & 0x7C00 == 0x7C00 && h & 0x3FF != 0 {
                assert!(x.is_nan());
            } else {
                assert_eq!(to_half(x), h);
            }
        }
        assert_eq!((half(0x3C00), half(0xC000), half(1), half(0x7C00)), (1.0, -2.0, 5.960_464_5e-8, f32::INFINITY));
        assert_eq!((to_half(1.0004883), to_half(1.0014648), to_half(1e9)), (0x3C00, 0x3C02, 0x7C00));
    }
}
