//! `math.h`, con le funzioni di `libm` (MIT). I numeri da 80 bit del processore passano da quelli a 64.
use crate::*;

macro_rules! one { ($($n:ident $f:ident)*) => { c! { $( fn $n(x: f64) -> f64 { libm::$n(x) } fn $f(x: f32) -> f32 { libm::$f(x) } )* } } }
macro_rules! two { ($($n:ident $f:ident)*) => { c! { $( fn $n(x: f64, y: f64) -> f64 { libm::$n(x, y) } fn $f(x: f32, y: f32) -> f32 { libm::$f(x, y) } )* } } }
one! {
    acos acosf acosh acoshf asin asinf asinh asinhf atan atanf atanh atanhf cbrt cbrtf ceil ceilf cos cosf cosh coshf erf erff erfc erfcf exp expf exp2 exp2f
    expm1 expm1f fabs fabsf floor floorf lgamma lgammaf log logf log10 log10f log1p log1pf log2 log2f rint rintf round roundf sin sinf sinh sinhf sqrt sqrtf
    tan tanf tanh tanhf tgamma tgammaf trunc truncf
}
two! { atan2 atan2f copysign copysignf fdim fdimf fmax fmaxf fmin fminf fmod fmodf hypot hypotf nextafter nextafterf pow powf remainder remainderf }

#[repr(C)]
pub struct Pair(f64, f64);
c! {
    fn nearbyint(x: f64) -> f64 { libm::rint(x) }
    fn nearbyintf(x: f32) -> f32 { libm::rintf(x) }
    fn fma(x: f64, y: f64, z: f64) -> f64 { libm::fma(x, y, z) }
    fn fmaf(x: f32, y: f32, z: f32) -> f32 { libm::fmaf(x, y, z) }
    fn j0(x: f64) -> f64 { libm::j0(x) }
    fn j1(x: f64) -> f64 { libm::j1(x) }
    fn jn(n: i32, x: f64) -> f64 { libm::jn(n, x) }
    fn y0(x: f64) -> f64 { libm::y0(x) }
    fn y1(x: f64) -> f64 { libm::y1(x) }
    fn yn(n: i32, x: f64) -> f64 { libm::yn(n, x) }
    fn frexp(x: f64, e: *mut i32) -> f64 { let (m, k) = libm::frexp(x); *e = k; m }
    fn frexpf(x: f32, e: *mut i32) -> f32 { let (m, k) = libm::frexpf(x); *e = k; m }
    fn modf(x: f64, i: *mut f64) -> f64 { let (f, w) = libm::modf(x); *i = w; f }
    fn modff(x: f32, i: *mut f32) -> f32 { let (f, w) = libm::modff(x); *i = w; f }
    fn ldexp(x: f64, e: i32) -> f64 { libm::ldexp(x, e) }
    fn ldexpf(x: f32, e: i32) -> f32 { libm::ldexpf(x, e) }
    fn scalbln(x: f64, e: i64) -> f64 { libm::ldexp(x, e.clamp(-9999, 9999) as i32) }
    fn scalb(x: f64, e: f64) -> f64 { libm::ldexp(x, e as i32) }
    fn ilogb(x: f64) -> i32 { libm::ilogb(x) }
    fn ilogbf(x: f32) -> i32 { libm::ilogbf(x) }
    fn logb(x: f64) -> f64 { if x == 0.0 { f64::NEG_INFINITY } else if !x.is_finite() { x * x } else { libm::ilogb(x) as f64 } }
    fn logbf(x: f32) -> f32 { logb(x as f64) as f32 }
    fn remquo(x: f64, y: f64, q: *mut i32) -> f64 { let (r, k) = libm::remquo(x, y); *q = k; r }
    fn lgamma_r(x: f64, s: *mut i32) -> f64 { let (r, k) = libm::lgamma_r(x); *s = k; r }
    fn lround(x: f64) -> i64 { libm::round(x) as i64 }
    fn lroundf(x: f32) -> i64 { libm::roundf(x) as i64 }
    fn lrint(x: f64) -> i64 { libm::rint(x) as i64 }
    fn lrintf(x: f32) -> i64 { libm::rintf(x) as i64 }
    fn nan(_t: *const u8) -> f64 { f64::NAN } fn nanf(_t: *const u8) -> f32 { f32::NAN }
    fn __exp10(x: f64) -> f64 { libm::exp10(x) }
    fn __exp10f(x: f32) -> f32 { libm::exp10f(x) }
    fn __sincos_stret(x: f64) -> Pair { let (s, c) = libm::sincos(x); Pair(s, c) }
    fn __sincosf_stret(x: f32) -> f64 { let (s, c) = libm::sincosf(x); f64::from_bits((c.to_bits() as u64) << 32 | s.to_bits() as u64) }
    fn __fpclassifyd(x: f64) -> i32 { use core::num::FpCategory::*; match x.classify() { Nan => 1, Infinite => 2, Zero => 3, Normal => 4, Subnormal => 5 } }
    fn __fpclassifyf(x: f32) -> i32 { __fpclassifyd(if x.is_subnormal() { f64::from_bits(1) } else { x as f64 }) }
    fn __isnand(x: f64) -> i32 { x.is_nan() as i32 }
    fn __isnanf(x: f32) -> i32 { x.is_nan() as i32 }
    fn __isinfd(x: f64) -> i32 { x.is_infinite() as i32 }
    fn __isinff(x: f32) -> i32 { x.is_infinite() as i32 }
    fn __isfinited(x: f64) -> i32 { x.is_finite() as i32 }
    fn __isfinitef(x: f32) -> i32 { x.is_finite() as i32 }
    fn __signbitd(x: f64) -> i32 { x.is_sign_negative() as i32 }
    fn __signbitf(x: f32) -> i32 { x.is_sign_negative() as i32 }
    fn fegetround() -> i32 { 0 }
    fn fesetround(m: i32) -> i32 { m }
    fn feclearexcept(_e: i32) -> i32 { 0 }
    fn fetestexcept(_e: i32) -> i32 { 0 }
    fn feraiseexcept(_e: i32) -> i32 { 0 }
    fn feholdexcept(_e: usize) -> i32 { 0 }
    fn fegetenv(_e: usize) -> i32 { 0 }
    fn fesetenv(_e: usize) -> i32 { 0 }
    fn feupdateenv(_e: usize) -> i32 { 0 }

    // Divisioni a 128 bit, che i compilatori chiedono per nome.
    fn __udivti3(a: u128, b: u128) -> u128 { a.checked_div(b).unwrap_or(0) }
    fn __umodti3(a: u128, b: u128) -> u128 { a.checked_rem(b).unwrap_or(0) }
    fn __divti3(a: i128, b: i128) -> i128 { if b == 0 { 0 } else { a.wrapping_div(b) } }
    fn __modti3(a: i128, b: i128) -> i128 { if b == 0 { 0 } else { a.wrapping_rem(b) } }
    fn __lshrti3(a: u128, n: u32) -> u128 { a.wrapping_shr(n) }
    fn __ashlti3(a: u128, n: u32) -> u128 { a.wrapping_shl(n) }
    fn __ashrti3(a: i128, n: u32) -> i128 { a.wrapping_shr(n) }
}
also! { "llround" lround; "llroundf" lroundf; "llrint" lrint; "llrintf" lrintf; "scalbn" ldexp; "scalbnf" ldexpf; "gamma" lgamma; "drem" remainder; }

/// Le stesse con numeri da 80 bit: l'argomento arriva sullo stack e il risultato va in cima al coprocessore.
macro_rules! long {
    ($($n:ident $k:literal $f:path;)*) => { $(
        #[unsafe(naked)] pub unsafe extern "C" fn $n() {
            naked_asm!("sub rsp, 24", "fld tbyte ptr [rsp+32]", "fstp qword ptr [rsp]", "movsd xmm0, [rsp]",
                concat!(".if ", $k), "fld tbyte ptr [rsp+48]", "fstp qword ptr [rsp]", "movsd xmm1, [rsp]", ".endif",
                "call {}", "movsd [rsp], xmm0", "fld qword ptr [rsp]", "add rsp, 24", "ret", sym $f)
        }
        export!($n);
        instead!($n, 0, $f);
    )* };
}
long! { ldexpl 0 ldexp; frexpl 0 frexp; fabsl 0 fabs; floorl 0 floor; ceill 0 ceil; roundl 0 round; truncl 0 trunc; sqrtl 0 sqrt; expl 0 exp; log1pl 0 log1p; atanl 0 atan; logl 0 log; log10l 0 log10; log2l 0 log2; sinl 0 sin; cosl 0 cos; powl 1 pow; fmodl 1 fmod; fmaxl 1 fmax; fminl 1 fmin; copysignl 1 copysign; }
/// Il più vicino intero di un numero da 80 bit; e il numero subito dopo `x` andando verso un numero da 80 bit.
#[unsafe(naked)]
unsafe extern "C" fn whole() { naked_asm!("sub rsp, 24", "fld tbyte ptr [rsp+32]", "fstp qword ptr [rsp]", "movsd xmm0, [rsp]", "call {}", "add rsp, 24", "ret", sym lround) }
#[unsafe(naked)]
unsafe extern "C" fn even() { naked_asm!("fld tbyte ptr [rsp+8]", "fistp qword ptr [rsp-8]", "mov rax, [rsp-8]", "ret") }
#[unsafe(naked)]
unsafe extern "C" fn nexttoward() { naked_asm!("movsd [rsp-8], xmm0", "fld tbyte ptr [rsp+8]", "fsub qword ptr [rsp-8]", "fstp qword ptr [rsp-16]", "movsd xmm1, [rsp-16]", "jmp {}", sym towards) }
unsafe extern "C" fn towards(x: f64, way: f64) -> f64 { if way == 0.0 { x } else if way > 0.0 { nextafter(x, f64::INFINITY) } else if way < 0.0 { nextafter(x, f64::NEG_INFINITY) } else { way } }
instead!(whole, 0, lround);
instead!(even, 0, lrint);
instead!(nexttoward, 0, nextafter);
also! { "lroundl" whole; "llroundl" whole; "lrintl" even; "llrintl" even; "nexttoward" nexttoward; }
/// Da 80 a 64 bit.
pub unsafe fn short(p: *const u8) -> f64 {
    let mut v = 0f64;
    asm!("fld tbyte ptr [{}]", "fstp qword ptr [{}]", in(reg) p, in(reg) &mut v, options(nostack));
    v
}
