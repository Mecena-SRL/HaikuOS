//! Formati dei campioni, da e verso il formato interno (`i32` Q31).

/// Formato di un campione, sempre little endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fmt {
    U8,
    S8,
    S16,
    /// 24 bit in 3 byte.
    S24,
    /// 24 bit nella parte bassa di 4 byte.
    S24Lo,
    /// 32 bit; anche 20 e 24 bit allineati in alto.
    S32,
    F32,
    F64,
}

impl Fmt {
    pub const ALL: [Fmt; 8] = [Fmt::U8, Fmt::S8, Fmt::S16, Fmt::S24, Fmt::S24Lo, Fmt::S32, Fmt::F32, Fmt::F64];

    pub const fn bytes(self) -> usize {
        match self {
            Fmt::U8 | Fmt::S8 => 1,
            Fmt::S16 => 2,
            Fmt::S24 => 3,
            Fmt::S24Lo | Fmt::S32 | Fmt::F32 => 4,
            Fmt::F64 => 8,
        }
    }

    /// Bit di precisione.
    pub const fn bits(self) -> u32 {
        match self {
            Fmt::U8 | Fmt::S8 => 8,
            Fmt::S16 => 16,
            Fmt::S24 | Fmt::S24Lo | Fmt::F32 => 24,
            Fmt::S32 => 32,
            Fmt::F64 => 53,
        }
    }

    /// Il bit di questo formato in una maschera di formati.
    pub const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// Campioni di `src` in `dst`, quanti ne entrano.
    pub fn read(self, src: &[u8], dst: &mut [i32]) {
        fn each<const N: usize>(src: &[u8], dst: &mut [i32], f: impl Fn([u8; N]) -> i32) {
            for (s, d) in src.chunks_exact(N).zip(dst) {
                *d = f(s.try_into().unwrap());
            }
        }
        match self {
            Fmt::U8 => each(src, dst, |[a]| ((a ^ 0x80) as i32) << 24),
            Fmt::S8 => each(src, dst, |[a]| (a as i32) << 24),
            Fmt::S16 => each(src, dst, |b| (i16::from_le_bytes(b) as i32) << 16),
            Fmt::S24 => each(src, dst, |[a, b, c]| i32::from_le_bytes([0, a, b, c])),
            Fmt::S24Lo => each(src, dst, |b| i32::from_le_bytes(b) << 8),
            Fmt::S32 => each(src, dst, i32::from_le_bytes),
            Fmt::F32 => each(src, dst, |b| {
                let v = u32::from_le_bytes(b);
                real(v >> 31 != 0, v >> 23 & 0xFF, (v & 0x7F_FFFF) as u64, 23, 127)
            }),
            Fmt::F64 => each(src, dst, |b| {
                let v = u64::from_le_bytes(b);
                real(v >> 63 != 0, (v >> 52) as u32 & 0x7FF, v & ((1 << 52) - 1), 52, 1023)
            }),
        }
    }

    /// Scrive `src` in `dst`, arrotondando. Sotto i 24 bit aggiunge il rumore di `d` (dither
    /// triangolare), ma solo dove ci sono bit da perdere: un suono a 16 bit su una scheda a 16 bit
    /// esce identico.
    pub fn write(self, src: &[i32], dst: &mut [u8], d: &mut Dither) {
        fn each<const N: usize>(src: &[i32], dst: &mut [u8], mut f: impl FnMut(i32) -> [u8; N]) {
            for (s, d) in src.iter().zip(dst.chunks_exact_mut(N)) {
                d.copy_from_slice(&f(*s));
            }
        }
        match self {
            Fmt::U8 => each(src, dst, |v| [d.cut(v, 24) as u8 ^ 0x80]),
            Fmt::S8 => each(src, dst, |v| [d.cut(v, 24) as u8]),
            Fmt::S16 => each(src, dst, |v| (d.cut(v, 16) as i16).to_le_bytes()),
            Fmt::S24 => each(src, dst, |v| {
                let b = round(v, 8).to_le_bytes();
                [b[0], b[1], b[2]]
            }),
            Fmt::S24Lo => each(src, dst, |v| round(v, 8).to_le_bytes()),
            Fmt::S32 => each(src, dst, i32::to_le_bytes),
            Fmt::F32 => each(src, dst, |v| (v as f32 / 2147483648.0).to_le_bytes()),
            Fmt::F64 => each(src, dst, |v| (v as f64 / 2147483648.0).to_le_bytes()),
        }
    }
}

/// Numero in virgola mobile dai suoi pezzi a Q31, senza virgola mobile. Oltre ±1 si ferma al
/// massimo; ciò che non è un numero vale silenzio.
fn real(neg: bool, exp: u32, frac: u64, mant: u32, bias: u32) -> i32 {
    let top = (1u64 << 31) - !neg as u64;
    let v = if exp >= bias {
        if exp == 2 * bias + 1 && frac != 0 { 0 } else { top }
    } else {
        // valore = (1.frac) · 2^(exp - bias), in Q31.
        let (m, sh) = (1 << mant | frac, mant as i32 - 31 + (bias - exp) as i32);
        match sh {
            ..=0 => m << -sh,
            1..=62 => ((m >> (sh - 1)) + 1) >> 1,
            _ => 0,
        }
        .min(top)
    };
    (if neg { -(v as i64) } else { v as i64 }) as i32
}

/// Toglie `sh` bit arrotondando, senza uscire dal formato.
fn round(v: i32, sh: u32) -> i32 {
    v.saturating_add(1 << (sh - 1)) >> sh
}

/// Rumore che copre l'arrotondamento verso 16 e 8 bit.
pub struct Dither(u32);

impl Dither {
    pub const fn new() -> Dither {
        Dither(0x9E37_79B9)
    }

    fn cut(&mut self, v: i32, sh: u32) -> i32 {
        if v & ((1 << sh) - 1) == 0 {
            return v >> sh;
        }
        let mut r = || {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 >> (32 - sh)) as i32
        };
        round(v.saturating_add(r() - r()), sh)
    }
}

impl Default for Dither {
    fn default() -> Self {
        Dither::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(f: Fmt, v: &[i32]) -> Vec<i32> {
        let mut b = vec![0; v.len() * f.bytes()];
        f.write(v, &mut b, &mut Dither::new());
        let mut out = vec![0; v.len()];
        f.read(&b, &mut out);
        out
    }

    #[test]
    fn ogni_formato_torna_intatto_alla_sua_precisione() {
        let mut x = 1u32;
        let raw: Vec<i32> = (0..5000)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                x as i32
            })
            .chain([i32::MIN, i32::MAX, 0, -1, 1])
            .collect();
        for f in Fmt::ALL {
            let keep = f.bits().min(32);
            let v: Vec<i32> = raw.iter().map(|v| (*v as i64 >> (32 - keep) << (32 - keep)) as i32).collect();
            assert_eq!(there_and_back(f, &v), v, "{f:?}");
        }
    }

    #[test]
    fn virgola_mobile_come_la_fa_il_processore() {
        let cases = [0.0, -0.0, 0.5, -0.25, 1.0, -1.0, 1.5, -7.0, 1e-9, -1e-9, 3e-10, 1e-30, 0.999_999_99, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1.0 / 3.0];
        for x in cases {
            let want = |x: f64| (x * 2147483648.0).round() as i32;
            let mut o = [0];
            Fmt::F64.read(&x.to_le_bytes(), &mut o);
            assert_eq!(o[0], want(x), "f64 {x}");
            Fmt::F32.read(&(x as f32).to_le_bytes(), &mut o);
            assert_eq!(o[0], want(x as f32 as f64), "f32 {x}");
        }
    }

    #[test]
    fn il_dither_salva_i_suoni_sotto_un_bit() {
        // Un terzo di gradino a 16 bit: arrotondando sparirebbe, col rumore la media resta.
        let v = vec![21845; 100_000];
        let mean = there_and_back(Fmt::S16, &v).iter().map(|&x| x as i64).sum::<i64>() / v.len() as i64;
        assert!((mean - 21845).abs() < 500, "{mean}");
    }

    #[test]
    fn ai_bordi_non_gira() {
        for f in Fmt::ALL {
            let o = there_and_back(f, &[i32::MAX, i32::MIN]);
            assert!(o[0] > i32::MAX / 100 * 99 && o[1] < i32::MIN / 100 * 99, "{f:?} {o:?}");
        }
    }
}
