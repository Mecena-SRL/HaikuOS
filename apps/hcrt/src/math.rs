//! `math.h` e `float.h`, con le funzioni di `libm` (MIT).

macro_rules! one { ($($n:ident $f:ident)*) => { c! { $( fn $n(x: f64) -> f64 { libm::$n(x) } fn $f(x: f32) -> f32 { libm::$f(x) } )* } } }
macro_rules! two { ($($n:ident $f:ident)*) => { c! { $( fn $n(x: f64, y: f64) -> f64 { libm::$n(x, y) } fn $f(x: f32, y: f32) -> f32 { libm::$f(x, y) } )* } } }
one! {
    acos acosf acosh acoshf asin asinf asinh asinhf atan atanf atanh atanhf cbrt cbrtf ceil ceilf cos cosf cosh coshf erf erff erfc erfcf exp expf exp2 exp2f
    expm1 expm1f fabs fabsf floor floorf lgamma lgammaf log logf log10 log10f log1p log1pf log2 log2f rint rintf round roundf sin sinf sinh sinhf sqrt sqrtf
    tan tanf tanh tanhf tgamma tgammaf trunc truncf
}
two! { atan2 atan2f copysign copysignf fdim fdimf fmax fmaxf fmin fminf fmod fmodf hypot hypotf nextafter nextafterf pow powf remainder remainderf }

c! {
    fn nearbyint(x: f64) -> f64 { libm::rint(x) }
    fn nearbyintf(x: f32) -> f32 { libm::rintf(x) }
    fn fma(x: f64, y: f64, z: f64) -> f64 { libm::fma(x, y, z) }
    fn fmaf(x: f32, y: f32, z: f32) -> f32 { libm::fmaf(x, y, z) }
    fn _j0(x: f64) -> f64 { libm::j0(x) }
    fn _j1(x: f64) -> f64 { libm::j1(x) }
    fn _jn(n: i32, x: f64) -> f64 { libm::jn(n, x) }
    fn _y0(x: f64) -> f64 { libm::y0(x) }
    fn _y1(x: f64) -> f64 { libm::y1(x) }
    fn _yn(n: i32, x: f64) -> f64 { libm::yn(n, x) }
    fn _hypot(x: f64, y: f64) -> f64 { libm::hypot(x, y) }
    fn _hypotf(x: f32, y: f32) -> f32 { libm::hypotf(x, y) }
    fn _copysign(x: f64, y: f64) -> f64 { libm::copysign(x, y) }
    fn _nextafter(x: f64, y: f64) -> f64 { libm::nextafter(x, y) }
    fn _chgsign(x: f64) -> f64 { -x }
    fn frexp(x: f64, e: *mut i32) -> f64 { let (m, k) = libm::frexp(x); *e = k; m }
    fn frexpf(x: f32, e: *mut i32) -> f32 { let (m, k) = libm::frexpf(x); *e = k; m }
    fn modf(x: f64, i: *mut f64) -> f64 { let (f, w) = libm::modf(x); *i = w; f }
    fn modff(x: f32, i: *mut f32) -> f32 { let (f, w) = libm::modff(x); *i = w; f }
    fn ldexp(x: f64, e: i32) -> f64 { libm::ldexp(x, e) }
    fn scalbn(x: f64, e: i32) -> f64 { libm::ldexp(x, e) }
    fn scalbln(x: f64, e: i32) -> f64 { libm::ldexp(x, e) }
    fn scalbnf(x: f32, e: i32) -> f32 { libm::scalbnf(x, e) }
    fn scalblnf(x: f32, e: i32) -> f32 { libm::scalbnf(x, e) }
    fn _scalb(x: f64, e: i32) -> f64 { libm::ldexp(x, e) }
    fn ilogb(x: f64) -> i32 { libm::ilogb(x) }
    fn ilogbf(x: f32) -> i32 { libm::ilogbf(x) }
    fn logb(x: f64) -> f64 { if x == 0.0 { f64::NEG_INFINITY } else if !x.is_finite() { x * x } else { libm::ilogb(x) as f64 } }
    fn logbf(x: f32) -> f32 { logb(x as f64) as f32 }
    fn _logb(x: f64) -> f64 { logb(x) }
    fn remquo(x: f64, y: f64, q: *mut i32) -> f64 { let (r, k) = libm::remquo(x, y); *q = k; r }
    fn lround(x: f64) -> i32 { libm::round(x) as i32 }
    fn lroundf(x: f32) -> i32 { libm::roundf(x) as i32 }
    fn llround(x: f64) -> i64 { libm::round(x) as i64 }
    fn llroundf(x: f32) -> i64 { libm::roundf(x) as i64 }
    fn lrint(x: f64) -> i32 { libm::rint(x) as i32 }
    fn lrintf(x: f32) -> i32 { libm::rintf(x) as i32 }
    fn llrint(x: f64) -> i64 { libm::rint(x) as i64 }
    fn llrintf(x: f32) -> i64 { libm::rintf(x) as i64 }
    fn nan(_t: *const u8) -> f64 { f64::NAN }
    fn _finite(x: f64) -> i32 { x.is_finite() as i32 }
    fn _isnan(x: f64) -> i32 { x.is_nan() as i32 }
    // Infinito 1, non un numero 2, normale -1, quasi zero -2, zero 0.
    fn _dclass(x: f64) -> i16 { use core::num::FpCategory::*; match x.classify() { Infinite => 1, Nan => 2, Normal => -1, Subnormal => -2, Zero => 0 } }
    fn _fdclass(x: f32) -> i16 { use core::num::FpCategory::*; match x.classify() { Infinite => 1, Nan => 2, Normal => -1, Subnormal => -2, Zero => 0 } }
    fn _ldclass(x: f64) -> i16 { _dclass(x) }
    fn _dtest(x: *const f64) -> i16 { _dclass(*x) }
    fn _fdtest(x: *const f32) -> i16 { _fdclass(*x) }
    fn _dsign(x: f64) -> i32 { (x.is_sign_negative() as i32) << 15 }
    fn _fdsign(x: f32) -> i32 { (x.is_sign_negative() as i32) << 15 }
    fn _fpclass(x: f64) -> i32 {
        let k = match _dclass(x) { 2 => return 2, 1 => 0x200, -1 => 0x100, -2 => 0x80, _ => 0x40 };
        // Le classi negative sono speculari: 4 (-inf), 8, 16, 32 (-0).
        if x.is_sign_negative() { 0x800 / k } else { k }
    }
    fn _controlfp(_n: u32, _m: u32) -> u32 { 0x9001F }
    fn _control87(_n: u32, _m: u32) -> u32 { 0x9001F }
    fn _controlfp_s(o: *mut u32, _n: u32, _m: u32) -> i32 { if !o.is_null() { *o = 0x9001F; } 0 }
    fn _clearfp() -> u32 { 0 }
    fn _statusfp() -> u32 { 0 }
    fn _fpreset() {}
    fn fegetround() -> i32 { 0 }
    fn fesetround(m: i32) -> i32 { m }
    fn feclearexcept(_e: i32) -> i32 { 0 }
    fn fetestexcept(_e: i32) -> i32 { 0 }
    fn feraiseexcept(_e: i32) -> i32 { 0 }
    fn __setusermatherr(_f: usize) {}
}
#[no_mangle]
pub static _HUGE: f64 = f64::INFINITY;
