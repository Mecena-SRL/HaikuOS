//! Matematica della lingua senza libreria: scritta una volta sopra `Calc`, la esegue chi conta
//! (`Conto`, per l'interprete) o la scrive chi traduce (`Program`, per le schede che non hanno
//! l'istruzione). Stesse operazioni di base, quindi stessi bit.

use crate::op::{BinOp as B, TriOp as T, UnOp as U};

pub const SIGN: u32 = 1 << 31;
const INF: u32 = 0x7f80_0000;
const NAN: u32 = 0x7fc0_0000;

/// Chi sa fare le operazioni della lingua: le esegue oppure le scrive in un programma.
pub trait Calc {
    type V: Copy;
    fn k(&mut self, v: u32) -> Self::V;
    fn un(&mut self, o: U, a: Self::V) -> Self::V;
    fn bin(&mut self, o: B, a: Self::V, b: Self::V) -> Self::V;
    fn tri(&mut self, o: T, a: Self::V, b: Self::V, c: Self::V) -> Self::V;

    fn kf(&mut self, v: f32) -> Self::V {
        self.k(v.to_bits())
    }
    /// `bin` con una costante a destra, intera o float.
    fn bk(&mut self, o: B, a: Self::V, k: u32) -> Self::V {
        let k = self.k(k);
        self.bin(o, a, k)
    }
    fn bf(&mut self, o: B, a: Self::V, k: f32) -> Self::V {
        self.bk(o, a, k.to_bits())
    }
    fn sel(&mut self, c: Self::V, a: Self::V, b: Self::V) -> Self::V {
        self.tri(T::Sel, c, a, b)
    }
    /// `cs[0] + x·(cs[1] + x·(…))`.
    fn poly(&mut self, x: Self::V, cs: &[f32]) -> Self::V {
        let mut acc = self.kf(cs[cs.len() - 1]);
        for &c in cs[..cs.len() - 1].iter().rev() {
            acc = self.bin(B::FMul, acc, x);
            acc = self.bf(B::FAdd, acc, c);
        }
        acc
    }
}

/// Esegue subito, sui bit.
pub struct Conto;

impl Calc for Conto {
    type V = u32;
    fn k(&mut self, v: u32) -> u32 {
        v
    }
    fn un(&mut self, o: U, a: u32) -> u32 {
        o.eval(a)
    }
    fn bin(&mut self, o: B, a: u32, b: u32) -> u32 {
        o.eval(a, b)
    }
    fn tri(&mut self, o: T, a: u32, b: u32, c: u32) -> u32 {
        o.eval(a, b, c)
    }
}

/// Toglie i decimali lavorando sui bit.
pub fn trunc(x: u32) -> u32 {
    match x >> 23 & 255 {
        0..=126 => x & SIGN,
        e @ 127..=149 => x & !(0x7f_ffff >> (e - 127)),
        _ => x,
    }
}

/// Radice quadrata arrotondata bene: radice intera della mantissa con un bit in più.
pub fn sqrt(x: u32) -> u32 {
    if x << 1 == 0 || x == INF {
        return x;
    }
    if x > INF {
        return NAN;
    }
    let (mut e, mut m) = ((x >> 23) as i32, (x & 0x7f_ffff) as u64);
    if e == 0 {
        let s = m.leading_zeros() - 40;
        m <<= s;
        e = 1 - s as i32;
    } else {
        m |= 1 << 23;
    }
    // x = m × 2^(e - 150); m va in [2^24, 2^26) con esponente pari.
    let s = 2 - (e & 1);
    let e = (e - 150 - s) / 2;
    let q = (m << (24 + s)).isqrt() as u32;
    (((e + 138) as u32) << 23) + ((q + 1) >> 1)
}

/// a × b + c arrotondato una volta sola. In doppia precisione il prodotto è esatto; la somma si arrotonda al dispari, così il
/// passaggio a 32 bit non sbaglia per averne già fatto uno.
pub fn fma(a: f32, b: f32, c: f32) -> f32 {
    let (p, c) = (a as f64 * b as f64, c as f64);
    let s = p + c;
    let t = s - p;
    // Quello che la somma ha perso.
    let e = (p - (s - t)) + (c - t);
    let k = s.to_bits();
    if e == 0.0 || k & 1 != 0 || !s.is_finite() {
        return s as f32;
    }
    f64::from_bits(if (e > 0.0) == (s > 0.0) { k + 1 } else { k - 1 }) as f32
}

/// Il segno di `x` sopra `v` positivo o nullo.
fn signed<C: Calc>(c: &mut C, v: C::V, x: C::V) -> C::V {
    let s = c.bk(B::And, x, SIGN);
    c.bin(B::Or, v, s)
}

pub fn floor<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let t = c.un(U::FTrunc, x);
    let less = c.bin(B::FLt, x, t);
    let m = c.bf(B::FSub, t, 1.0);
    c.sel(less, m, t)
}

pub fn ceil<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let n = c.un(U::FNeg, x);
    let n = floor(c, n);
    c.un(U::FNeg, n)
}

/// |x| + 2^23 butta i decimali arrotondando al pari; da 2^23 in su x è già intero.
pub fn round<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let a = c.un(U::FAbs, x);
    let r = c.bf(B::FAdd, a, 8_388_608.0);
    let r = c.bf(B::FSub, r, 8_388_608.0);
    let small = c.bf(B::FLt, a, 8_388_608.0);
    let r = c.sel(small, r, a);
    signed(c, r, x)
}

/// 2^x: parte intera nell'esponente, il resto (al più ½) con otto termini della serie.
pub fn exp2<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let i = c.un(U::FRound, x);
    let f = c.bin(B::FSub, x, i);
    let p = c.poly(f, &[1.0, 0.693_147_2, 0.240_226_5, 0.055_504_11, 0.009_618_129, 0.001_333_355_8, 0.000_154_035_3, 0.000_015_252_734]);
    let n = c.un(U::FToI, i);
    let n = c.bk(B::Shl, n, 23);
    let y = c.bin(B::Add, p, n);
    let low = c.bf(B::FLt, x, -126.0);
    let zero = c.k(0);
    let y = c.sel(low, zero, y);
    let high = c.bf(B::FGe, x, 128.0);
    let inf = c.k(INF);
    let y = c.sel(high, inf, y);
    let nan = c.bin(B::FNe, x, x);
    c.sel(nan, x, y)
}

/// log₂ x: esponente, e mantissa in [√½, √2) con la serie dell'arcotangente iperbolica.
pub fn log2<C: Calc>(c: &mut C, x: C::V) -> C::V {
    const HALF_SQRT: u32 = 0x3f35_04f3; // √½
    let t = c.bk(B::Sub, x, HALF_SQRT);
    let e = c.bk(B::Sar, t, 23);
    let m = c.bk(B::And, t, 0x7f_ffff);
    let m = c.bk(B::Add, m, HALF_SQRT);
    let n = c.bf(B::FSub, m, 1.0);
    let d = c.bf(B::FAdd, m, 1.0);
    let s = c.bin(B::FDiv, n, d);
    let z = c.bin(B::FMul, s, s);
    let p = c.poly(z, &[2.885_390_1, 0.961_796_7, 0.577_078, 0.412_198_6, 0.320_598_9]);
    let p = c.bin(B::FMul, p, s);
    let e = c.un(U::IToF, e);
    let y = c.bin(B::FAdd, e, p);
    // Zero e subnormali: -∞; negativi e NaN: NaN; +∞ resta.
    let tiny = c.bf(B::FLt, x, f32::MIN_POSITIVE);
    let ninf = c.k(INF | SIGN);
    let y = c.sel(tiny, ninf, y);
    let a = c.un(U::FAbs, x);
    let zero = c.bk(B::FLt, a, f32::MIN_POSITIVE.to_bits());
    let neg = c.bk(B::FLt, x, 0);
    let zero = c.un(U::Not, zero);
    let neg = c.bin(B::And, neg, zero);
    let nan = c.bin(B::FNe, x, x);
    let bad = c.bin(B::Or, neg, nan);
    let q = c.k(NAN);
    let y = c.sel(bad, q, y);
    let inf = c.bk(B::Eq, x, INF);
    c.sel(inf, x, y)
}

/// Seno (`q` = 0) o coseno (`q` = 1): quarto di giro più vicino, π/2 in tre pezzi, due serie.
fn wave<C: Calc>(c: &mut C, x: C::V, q: u32) -> C::V {
    let t = c.bf(B::FMul, x, core::f32::consts::FRAC_2_PI);
    let j = c.un(U::FRound, t);
    let mut r = x;
    for k in [-1.570_312_5, -4.837_512_97e-4, -7.549_789_95e-8] {
        let m = c.bf(B::FMul, j, k);
        r = c.bin(B::FAdd, r, m);
    }
    // Coi numeri enormi il resto si perde: l'onda sta comunque fra -1 e 1.
    let r = c.bf(B::FMax, r, -1.0);
    let r = c.bf(B::FMin, r, 1.0);
    let z = c.bin(B::FMul, r, r);
    let s = c.poly(z, &[1.0, -0.166_666_55, 0.008_332_161, -0.000_195_152_95]);
    let s = c.bin(B::FMul, s, r);
    let k = c.poly(z, &[1.0, -0.5, 0.041_666_646, -0.001_388_731_6, 0.000_024_433_157]);
    let n = c.un(U::FToI, j);
    let n = c.bk(B::Add, n, q);
    let odd = c.bk(B::And, n, 1);
    let y = c.sel(odd, k, s);
    let f = c.bk(B::And, n, 2);
    let f = c.bk(B::Shl, f, 30);
    c.bin(B::Xor, y, f)
}

pub fn sin<C: Calc>(c: &mut C, x: C::V) -> C::V {
    wave(c, x, 0)
}

pub fn cos<C: Calc>(c: &mut C, x: C::V) -> C::V {
    wave(c, x, 1)
}

/// Parte intera senza l'istruzione: passa dagli interi, da 2^23 in su x è già intero.
pub fn trunc_int<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let a = c.un(U::FAbs, x);
    let t = c.un(U::FToI, a);
    let t = c.un(U::IToF, t);
    let small = c.bf(B::FLt, a, 8_388_608.0);
    let r = c.sel(small, t, a);
    signed(c, r, x)
}

/// Da intero senza segno a float: due metà esatte, un arrotondamento solo.
pub fn utof<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let h = c.bk(B::Shr, x, 16);
    let h = c.un(U::IToF, h);
    let h = c.bf(B::FMul, h, 65536.0);
    let l = c.bk(B::And, x, 0xffff);
    let l = c.un(U::IToF, l);
    c.bin(B::FAdd, h, l)
}

/// Da float a intero senza segno con la sola conversione con segno: da 2^31 in su si toglie 2^31.
pub fn ftou<C: Calc>(c: &mut C, x: C::V) -> C::V {
    const TOP: f32 = 2_147_483_648.0;
    let high = c.bf(B::FSub, x, TOP);
    let high = c.un(U::FToI, high);
    let high = c.bk(B::Xor, high, SIGN);
    let low = c.bf(B::FMax, x, 0.0);
    let low = c.un(U::FToI, low);
    let big = c.bf(B::FGe, x, TOP);
    c.sel(big, high, low)
}

/// Radice quadrata intera, esatta per ogni valore: quella in virgola mobile sbaglia al più di uno.
pub fn isqrt<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let f = c.un(U::UToF, x);
    let f = c.un(U::FSqrt, f);
    let r = c.un(U::FToI, f);
    let r = c.bk(B::Min, r, 0xffff);
    let q = c.bin(B::Mul, r, r);
    let rest = c.bin(B::Sub, x, q);
    let low = c.bk(B::Sar, rest, 31);
    let twice = c.bk(B::Shl, r, 1);
    let high = c.bin(B::ILt, twice, rest);
    let r = c.bin(B::Add, r, low);
    c.bin(B::Sub, r, high)
}

/// Metà alta del prodotto con segno, da quella senza.
pub fn imul_hi<C: Calc>(c: &mut C, a: C::V, b: C::V) -> C::V {
    let mut h = c.bin(B::MulHi, a, b);
    for (x, y) in [(a, b), (b, a)] {
        let s = c.bk(B::Sar, x, 31);
        let s = c.bin(B::And, s, y);
        h = c.bin(B::Sub, h, s);
    }
    h
}

/// Quoziente con segno, da quello senza: per zero `!0`.
pub fn idiv<C: Calc>(c: &mut C, a: C::V, b: C::V) -> C::V {
    let mut abs = |x: C::V| {
        let s = c.bk(B::Sar, x, 31);
        let y = c.bin(B::Xor, x, s);
        (c.bin(B::Sub, y, s), s)
    };
    let ((x, sa), (y, sb)) = (abs(a), abs(b));
    let q = c.bin(B::Div, x, y);
    let s = c.bin(B::Xor, sa, sb);
    let q = c.bin(B::Xor, q, s);
    let q = c.bin(B::Sub, q, s);
    let zero = c.bk(B::Eq, b, 0);
    let bad = c.k(!0);
    c.sel(zero, bad, q)
}

/// Bit a uno, sommati a coppie, a quattro, a otto.
pub fn ones<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let h = c.bk(B::Shr, x, 1);
    let h = c.bk(B::And, h, 0x5555_5555);
    let x = c.bin(B::Sub, x, h);
    let h = c.bk(B::Shr, x, 2);
    let h = c.bk(B::And, h, 0x3333_3333);
    let x = c.bk(B::And, x, 0x3333_3333);
    let x = c.bin(B::Add, x, h);
    let h = c.bk(B::Shr, x, 4);
    let x = c.bin(B::Add, x, h);
    let x = c.bk(B::And, x, 0x0f0f_0f0f);
    let x = c.bk(B::Mul, x, 0x0101_0101);
    c.bk(B::Shr, x, 24)
}

/// Dove sta l'unico bit acceso di `x`, o il più alto se quello subito sotto è spento: è l'esponente del numero in virgola mobile, che
/// l'arrotondamento non fa salire. Zero dà `!0`.
fn exponent<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let f = c.un(U::IToF, x);
    let e = c.bk(B::Shr, f, 23);
    let e = c.bk(B::And, e, 255);
    let e = c.bk(B::Sub, e, 127);
    c.bk(B::IMax, e, !0)
}

pub fn msb<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let h = c.bk(B::Shr, x, 1);
    let h = c.un(U::Not, h);
    let y = c.bin(B::And, x, h);
    let e = exponent(c, y);
    // Col segno acceso il numero sarebbe negativo.
    let top = c.bk(B::ILt, x, 0);
    let last = c.k(31);
    c.sel(top, last, e)
}

pub fn lsb<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let z = c.k(0);
    let n = c.bin(B::Sub, z, x);
    let low = c.bin(B::And, x, n);
    exponent(c, low)
}

pub fn rev<C: Calc>(c: &mut C, mut x: C::V) -> C::V {
    for (s, m) in [(1, 0x5555_5555), (2, 0x3333_3333), (4, 0x0f0f_0f0f), (8, 0x00ff_00ff), (16, 0xffff)] {
        let a = c.bk(B::Shr, x, s);
        let a = c.bk(B::And, a, m);
        let b = c.bk(B::And, x, m);
        let b = c.bk(B::Shl, b, s);
        x = c.bin(B::Or, a, b);
    }
    x
}

/// Mezzo float nei 16 bit bassi, arrotondato al più vicino pari.
pub fn to_half<C: Calc>(c: &mut C, x: C::V) -> C::V {
    let a = c.un(U::FAbs, x);
    // Normali: sposta l'esponente e arrotonda sui 13 bit tolti.
    let t = c.bk(B::Sub, a, 112 << 23);
    let odd = c.bk(B::Shr, t, 13);
    let odd = c.bk(B::And, odd, 1);
    let r = c.bk(B::Add, t, 0xfff);
    let r = c.bin(B::Add, r, odd);
    let r = c.bk(B::Shr, r, 13);
    // Piccoli: sommare ½ porta i bit in fondo alla mantissa, già arrotondati.
    let s = c.bf(B::FAdd, a, 0.5);
    let s = c.bk(B::Sub, s, 0.5f32.to_bits());
    let small = c.bk(B::Lt, a, 113 << 23);
    let r = c.sel(small, s, r);
    let big = c.bk(B::Ge, a, 0x477f_f000); // da 65520 in su è infinito
    let inf = c.k(0x7c00);
    let r = c.sel(big, inf, r);
    let s = c.bk(B::Shr, x, 16);
    let s = c.bk(B::And, s, 0x8000);
    let r = c.bin(B::Or, r, s);
    // Un solo NaN, senza segno: quello di un NaN cambia da un processore all'altro.
    let nan = c.bk(B::Ge, a, INF + 1);
    let q = c.k(0x7e00);
    c.sel(nan, q, r)
}

/// Il float del mezzo float nei 16 bit bassi, esatto.
pub fn from_half<C: Calc>(c: &mut C, h: C::V) -> C::V {
    let a = c.bk(B::And, h, 0x7fff);
    let n = c.bk(B::Shl, a, 13);
    let n = c.bk(B::Add, n, 112 << 23);
    let top = c.bk(B::Add, n, 112 << 23);
    let special = c.bk(B::Ge, a, 0x7c00);
    let n = c.sel(special, top, n);
    // Subnormali: il numero intero per 2^-24.
    let s = c.un(U::UToF, a);
    let s = c.bf(B::FMul, s, 1.0 / 16_777_216.0);
    let small = c.bk(B::Lt, a, 0x400);
    let n = c.sel(small, s, n);
    let sg = c.bk(B::And, h, 0x8000);
    let sg = c.bk(B::Shl, sg, 16);
    c.bin(B::Or, n, sg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valori scomodi più una passata su tutti gli esponenti.
    fn samples() -> impl Iterator<Item = u32> {
        let odd = [0, 1, SIGN, SIGN | 1, INF, INF | SIGN, NAN, 0x7f_ffff, 0x80_0000, 0x3f80_0000, 0xbf80_0000, 0x3f00_0000, 0x3eff_ffff, 0x3fc0_0000, 0x4020_0000, 0x4b00_0000, 0x4aff_ffff, 0x7f7f_ffff];
        odd.into_iter().chain((0..2_000_000u32).map(|i| i.wrapping_mul(2_654_435_761)))
    }

    fn same(a: u32, b: f32) -> bool {
        a == b.to_bits() || f32::from_bits(a).is_nan() && b.is_nan()
    }

    #[test]
    fn arrotondamenti_e_radice_come_la_libreria() {
        for x in samples() {
            let f = f32::from_bits(x);
            for (o, want) in [(U::FTrunc, f.trunc()), (U::FFloor, f.floor()), (U::FCeil, f.ceil()), (U::FRound, f.round_ties_even()), (U::FSqrt, f.sqrt())] {
                assert!(same(o.eval(x), want), "{o:?}({f:e}) = {:e}, atteso {want:e}", f32::from_bits(o.eval(x)));
            }
        }
    }

    /// Somme che cadono a metà fra due float, che si annullano, che vanno sotto il più piccolo; e valori qualsiasi.
    #[test]
    fn moltiplica_e_somma_come_la_libreria() {
        let v: Vec<f32> = samples().map(f32::from_bits).collect();
        let mut n = 0usize;
        let mut prova = |a: f32, b: f32, c: f32| {
            let (x, y) = (fma(a, b, c), a.mul_add(b, c));
            assert!(x.to_bits() == y.to_bits() || x.is_nan() && y.is_nan(), "{a:e} × {b:e} + {c:e}: {x:e}, non {y:e}");
            n += (x != a * b + c) as usize;
        };
        for (k, &a) in v.iter().enumerate() {
            let (b, c) = (v[(k * 7919 + 13) % v.len()], v[(k * 104_729 + 5) % v.len()]);
            prova(a, b, c);
            // Il terzo vicino a meno il prodotto, o tanto più grande da pesare solo per mezzo gradino.
            let p = a * b;
            for d in [0, 1, 2, 3u32] {
                prova(a, b, -f32::from_bits(p.to_bits().wrapping_add(d)));
                prova(a, b, f32::from_bits(p.to_bits().wrapping_add((23 + d) << 23)));
                prova(a, b, -f32::from_bits(p.to_bits().wrapping_add((23 + d) << 23)));
            }
        }
        assert!(n > v.len() / 2, "i casi difficili sono solo {n}");
    }

    #[test]
    fn ripieghi_sugli_interi() {
        let c = &mut Conto;
        for x in samples().take(200_000) {
            let want = [U::FTrunc, U::Ones, U::Msb, U::Lsb, U::Rev].map(|o| o.eval(x));
            let got = [trunc_int(c, x), ones(c, x), msb(c, x), lsb(c, x), rev(c, x)];
            for y in [x.rotate_left(7), x >> 20, 0, 1, !0, 7] {
                assert_eq!([imul_hi(c, x, y), idiv(c, x, y)], [B::IMulHi, B::IDiv].map(|o| o.eval(x, y)), "{x:#x} {y:#x}");
            }
            assert_eq!([utof(c, x), ftou(c, x)], [U::UToF, U::FToU].map(|o| o.eval(x)), "{x:#x}");
            // Numeri di ogni lunghezza, anche fatti di soli uni.
            for v in [x >> (x & 31), x << (x >> 27), !0 >> (x & 31), !(!0 >> (x & 31)), x | !0 >> (x & 31)] {
                assert_eq!([msb(c, v), lsb(c, v), ones(c, v)], [U::Msb, U::Lsb, U::Ones].map(|o| o.eval(v)), "{v:#x}");
            }
            let q = (x >> 16) * (x >> 16); // e intorno ai quadrati esatti
            for v in [x, q, q.wrapping_sub(1), q + 1] {
                assert_eq!(isqrt(c, v), v.isqrt(), "{v}");
            }
            assert!(got == want || f32::from_bits(x).is_nan() && got[1..] == want[1..], "{x:#x}: {got:x?} {want:x?}");
        }
    }

    #[test]
    fn mezzi_float() {
        for h in 0..=0xffffu32 {
            let f = f32::from_bits(U::HToF.eval(h));
            let (s, e, m) = (if h >> 15 == 1 { -1.0 } else { 1.0 }, h >> 10 & 31, (h & 1023) as f32);
            match e {
                0 => assert_eq!(f, s * m / 16_777_216.0),
                31 if m == 0.0 => assert_eq!(f, s * f32::INFINITY),
                31 => assert!(f.is_nan()),
                _ => assert_eq!(f, s * (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15)),
            }
            if !f.is_nan() {
                assert_eq!(U::FToH.eval(f.to_bits()), h);
            }
        }
        // Metà strada tra due mezzi float: vince il pari. Oltre il massimo: infinito.
        for (f, h) in [(1.0 + 1.0 / 2048.0, 0x3c00), (1.0 + 3.0 / 2048.0, 0x3c02), (65519.0, 0x7bff), (65520.0, 0x7c00), (2f32.powi(-25), 0), (1.5 * 2f32.powi(-25), 1), (-1e9, 0xfc00)] {
            assert_eq!(U::FToH.eval(f32::to_bits(f)), h, "{f}");
        }
    }

    #[test]
    fn esponenziale_logaritmo_e_onde() {
        let e = |o: U, x: f32| f32::from_bits(o.eval(x.to_bits()));
        let mut worst = [0f64; 4];
        for i in 0..400_000 {
            let x = -125.0 + i as f32 * 0.000_63;
            let (got, want) = (e(U::FExp2, x) as f64, (x as f64).exp2());
            worst[0] = worst[0].max(((got - want) / want).abs());
            let x = f32::from_bits(0x0080_0000 + i * 5000);
            let (got, want) = (e(U::FLog2, x) as f64, (x as f64).log2());
            worst[1] = worst[1].max((got - want).abs() / want.abs().max(1.0));
            let x = (i as f32 - 200_000.0) * 0.01;
            worst[2] = worst[2].max((e(U::FSin, x) as f64 - (x as f64).sin()).abs());
            worst[3] = worst[3].max((e(U::FCos, x) as f64 - (x as f64).cos()).abs());
        }
        eprintln!("errori: 2^x {:.1e}, log2 {:.1e}, seno {:.1e}, coseno {:.1e}", worst[0], worst[1], worst[2], worst[3]);
        assert!(worst[0] < 2.5e-7 && worst[1] < 2.5e-7 && worst[2] < 4e-7 && worst[3] < 4e-7, "{worst:?}");
        for (o, x, y) in [(U::FExp2, 128.0, f32::INFINITY), (U::FExp2, -200.0, 0.0), (U::FExp2, 0.0, 1.0), (U::FExp2, 10.0, 1024.0), (U::FLog2, 0.0, f32::NEG_INFINITY), (U::FLog2, f32::INFINITY, f32::INFINITY), (U::FLog2, 1.0, 0.0), (U::FLog2, 8.0, 3.0), (U::FSin, 0.0, 0.0), (U::FCos, 0.0, 1.0)] {
            assert_eq!(e(o, x), y, "{o:?}({x})");
        }
        assert!(e(U::FLog2, -1.0).is_nan() && e(U::FLog2, f32::NAN).is_nan() && e(U::FExp2, f32::NAN).is_nan());
    }
}
