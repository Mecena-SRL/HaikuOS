//! Numeri con la virgola. Un valore è i suoi bit, e `e` dice quanto è grande: 1 mezzo (16 bit), 2 semplice, 3 doppio.
//! I conti li fa il processore Intel; dove Arm risponde in un altro modo (NaN, zeri col segno, stime) ci si pensa qui.
use crate::{bits, sext, Cpu, Step, Stop, C, N, V, Z};
use core::arch::asm;

const NO: Step = Err(Stop::Undefined);

/// Bit della parte dopo la virgola, e più grande esponente.
const fn form(e: u32) -> (u32, u64) { match e { 1 => (10, 31), 2 => (23, 255), _ => (52, 2047) } }
pub const fn sign(e: u32) -> u64 { 1 << ((8 << e) - 1) }
const fn inf(e: u32) -> u64 { let (f, x) = form(e); x << f }
const fn quiet(e: u32) -> u64 { 1 << (form(e).0 - 1) }
/// Il NaN che Arm dà quando un conto non ha senso.
const fn none(e: u32) -> u64 { inf(e) | quiet(e) }
const fn abs(e: u32, v: u64) -> u64 { v & (sign(e) - 1) }
const fn nan(e: u32, v: u64) -> bool { abs(e, v) > inf(e) }
const fn loud(e: u32, v: u64) -> bool { nan(e, v) && v & quiet(e) == 0 }
const fn zero(e: u32, v: u64) -> bool { abs(e, v) == 0 }

/// Il NaN che esce, se ne entra uno: prima quelli che «gridano», poi gli altri, nell'ordine.
fn nans(c: &Cpu, e: u32, v: &[u64]) -> Option<u64> {
    let x = v.iter().find(|&&x| loud(e, x)).or_else(|| v.iter().find(|&&x| nan(e, x)))?;
    Some(if c.fpcr >> 25 & 1 != 0 { none(e) } else { x | quiet(e) })
}

/// Cambia come si arrotonda e che cosa si fa dei numeri piccolissimi, anche per il processore vero.
pub unsafe fn mode(c: &mut Cpu, v: u64) {
    c.fpcr = v;
    let way = [0, 2, 1, 3][(v >> 22 & 3) as usize];
    let m: u32 = 0x1F80 | way << 13 | if v >> 24 & 1 != 0 { 0x8040 } else { 0 };
    asm!("ldmxcsr [{}]", in(reg) &m);
}

/// num / 2^48 arrotondato a mezzo numero, al più vicino.
fn pack(num: i128) -> u64 {
    let (s, v) = ((num < 0) as u64, num.unsigned_abs());
    if v == 0 { return s << 15; }
    // Il più piccolo che si scrive è 2^-24, che qui è il bit 24.
    let top = 127 - v.leading_zeros();
    let cut = top.saturating_sub(10).max(24);
    let (q, rest, half) = (v >> cut, v & ((1 << cut) - 1), 1u128 << (cut - 1));
    let q = q + (rest > half || rest == half && q & 1 != 0) as u128;
    let r = ((cut - 24) as u64) * 1024 + q as u64;
    s << 15 | r.min(0x7C00)
}
/// Un mezzo numero finito, per 2^24.
fn fixed(v: u64) -> i128 {
    let (x, f) = (v >> 10 & 31, (v & 1023) as i128);
    let m = if x == 0 { f } else { (f | 1024) << (x - 1) };
    if v >> 15 & 1 != 0 { -m } else { m }
}
pub fn single(e: u32, v: u64) -> f32 {
    match e {
        1 if v & 0x7C00 == 0x7C00 => f32::from_bits(((v & 0x8000) << 16 | 0x7F80_0000 | (v & 1023) << 13) as u32),
        1 => { let m = fixed(v & 0x7FFF) as f32 / 16777216.0; if v & 0x8000 != 0 { -m } else { m } }
        2 => f32::from_bits(v as u32),
        _ => f64::from_bits(v) as f32,
    }
}
/// In doppio, senza perdere niente. Non per i NaN.
fn wide(e: u32, v: u64) -> f64 { if e == 3 { f64::from_bits(v) } else { single(e, v) as f64 } }
fn narrow(e: u32, v: f64) -> u64 {
    match e {
        3 => v.to_bits(),
        2 => (v as f32).to_bits() as u64,
        _ => half(v.to_bits()),
    }
}
/// Da doppio a mezzo, con un arrotondamento solo.
fn half(v: u64) -> u64 {
    let (s, x, f) = (v >> 63 << 15, (v >> 52 & 2047) as i32, v & ((1 << 52) - 1));
    if x == 2047 { return if f == 0 { s | 0x7C00 } else { s | 0x7E00 | f >> 42 }; }
    let x = x - 1023;
    if x > 16 { return s | 0x7C00; }
    if x < -26 { return s; }
    // I bit che non ci stanno contano solo per dire «un po' di più».
    let m = (f | 1 << 52) as i128;
    let k = x - 52 + 48;
    let n = if k >= 0 { m << k } else { m >> -k | (m & ((1 << -k) - 1) != 0) as i128 };
    s | pack(n)
}
pub fn convert(c: &Cpu, from: u32, to: u32, v: u64) -> u64 {
    if nan(from, v) {
        if c.fpcr >> 25 & 1 != 0 { return none(to); }
        let (a, b) = (form(from).0, form(to).0);
        let f = v & ((1 << a) - 1);
        return (if v & sign(from) != 0 { sign(to) } else { 0 }) | none(to) | if b > a { f << (b - a) } else { f >> (a - b) };
    }
    if to == 3 { wide(from, v).to_bits() } else if to == 2 { single(from, v).to_bits() as u64 } else { half(wide(from, v).to_bits()) }
}
/// Da doppio a semplice «a dispari» (`fcvtxn`): chi arrotonda dopo non sbaglia.
pub fn odd(c: &Cpu, v: u64) -> u64 {
    if nan(3, v) || v & !(1 << 63) == inf(3) { return convert(c, 3, 2, v); }
    let d = f64::from_bits(v);
    let near = d as f32;
    if near as f64 == d { return near.to_bits() as u64; }
    // Verso lo zero, poi l'ultimo bit a uno.
    let b = near.to_bits();
    let b = if libm::fabs(near as f64) > libm::fabs(d) { b - 1 } else { b };
    (b | 1) as u64
}

macro_rules! sse {
    ($e:expr, $a:expr, $b:expr, $s:literal, $d:literal) => {{
        // SAFETY: solo registri.
        unsafe {
            if $e == 3 { let mut x = f64::from_bits($a); asm!(concat!($d, " {}, {}"), inout(xmm_reg) x, in(xmm_reg) f64::from_bits($b)); x.to_bits() } else { let mut x = single($e, $a); asm!(concat!($s, " {}, {}"), inout(xmm_reg) x, in(xmm_reg) single($e, $b)); x.to_bits() as u64 }
        }
    }};
}
/// Un conto con due numeri: 0 somma, 1 differenza, 2 prodotto, 3 divisione, 4 più grande, 5 più piccolo, 6 e 7 gli stessi
/// preferendo un numero a un NaN, 8 `fmulx`, 9 distanza.
pub fn two(c: &Cpu, op: u32, e: u32, mut a: u64, mut b: u64) -> u64 {
    if op & !1 == 6 && !loud(e, a) && !loud(e, b) {
        // Un NaN muto vale come il peggiore.
        let worst = if op == 6 { inf(e) | sign(e) } else { inf(e) };
        match (nan(e, a), nan(e, b)) { (true, false) => a = worst, (false, true) => b = worst, _ => {} }
    }
    if let Some(n) = nans(c, e, &[a, b]) { return if op == 9 { n & !sign(e) } else { n }; }
    if (4..8).contains(&op) {
        let less = |a: u64, b: u64| if zero(e, a) && zero(e, b) { a & sign(e) != 0 } else { wide(e, a) < wide(e, b) };
        return if less(a, b) == (op & 1 != 0) { a } else { b };
    }
    if op == 8 && (zero(e, a) && abs(e, b) == inf(e) || zero(e, b) && abs(e, a) == inf(e)) {
        return (a ^ b) & sign(e) | narrow(e, 2.0);
    }
    let r = match op {
        0 => sse!(e, a, b, "addss", "addsd"),
        1 | 9 => sse!(e, a, b, "subss", "subsd"),
        2 | 8 => sse!(e, a, b, "mulss", "mulsd"),
        _ => sse!(e, a, b, "divss", "divsd"),
    };
    let r = tidy(e, r);
    if op == 9 { r & !sign(e) } else { r }
}
/// Il risultato di un conto in semplice (o doppio) torna alla sua misura; un NaN nato adesso è quello di Arm.
fn tidy(e: u32, r: u64) -> u64 {
    let big = e.max(2);
    if nan(big, r) { return none(e); }
    if e == 1 { half((f32::from_bits(r as u32) as f64).to_bits()) } else { r }
}
pub fn root(c: &Cpu, e: u32, a: u64) -> u64 {
    if let Some(n) = nans(c, e, &[a]) { return n; }
    tidy(e, sse!(e, 0, a, "sqrtss", "sqrtsd"))
}
/// a + n × m con un arrotondamento solo.
pub fn fused(c: &Cpu, e: u32, a: u64, n: u64, m: u64) -> u64 {
    let never = zero(e, n) && abs(e, m) == inf(e) || zero(e, m) && abs(e, n) == inf(e);
    if never && nan(e, a) && !loud(e, a) { return none(e); }
    if let Some(v) = nans(c, e, &[a, n, m]) { return v; }
    let r = match e {
        3 => libm::fma(f64::from_bits(n), f64::from_bits(m), f64::from_bits(a)).to_bits(),
        2 => libm::fmaf(f32::from_bits(n as u32), f32::from_bits(m as u32), f32::from_bits(a as u32)).to_bits() as u64,
        _ => {
            if [a, n, m].iter().any(|&v| v & 0x7C00 == 0x7C00) { return tidy(1, (single(1, n) * single(1, m) + single(1, a)).to_bits() as u64); }
            let s = fixed(n) * fixed(m) + (fixed(a) << 24);
            if s == 0 { return if (n ^ m) & 0x8000 == a & 0x8000 { a & 0x8000 } else { 0 }; }
            return pack(s);
        }
    };
    if nan(e, r) { none(e) } else { r }
}
/// `frecps` (2 − ab) e `frsqrts` ((3 − ab) / 2): un passo per migliorare una stima.
pub fn improve(c: &Cpu, e: u32, a: u64, b: u64, root: bool) -> u64 {
    let a = a ^ sign(e);
    if let Some(v) = nans(c, e, &[a, b]) { return v; }
    let k = if root { 3.0 } else { 2.0 };
    if zero(e, a) && abs(e, b) == inf(e) || zero(e, b) && abs(e, a) == inf(e) { return narrow(e, if root { 1.5 } else { 2.0 }); }
    if !root { return fused(c, e, narrow(e, k), a, b); }
    // Si dimezza il più grande dei due prima di moltiplicare: così non esce dal bordo un risultato che ci sta.
    let (a, b) = if abs(e, a) < abs(e, b) { (b, a) } else { (a, b) };
    match e {
        1 if [a, b].iter().all(|&v| v & 0x7C00 != 0x7C00) => { let s = fixed(a) * fixed(b) + (3 << 48); pack(s >> 1 | s & 1) }
        1 => narrow(1, wide(1, a) * wide(1, b)),
        _ => fused(c, e, narrow(e, 1.5), narrow(e, wide(e, a) / 2.0), b),
    }
}

/// Le stime di 1/a e 1/√a sono scritte nel manuale fino all'ultimo bit.
fn guess(a: u32) -> u32 { ((1 << 19) / (a * 2 + 1) + 1) / 2 }
fn guess_root(a: u32) -> u32 {
    let a = if a < 256 { a * 2 + 1 } else { ((a >> 1 << 1) + 1) * 2 };
    let mut b = 512;
    while a * (b + 1) * (b + 1) < 1 << 28 { b += 1; }
    (b + 1) / 2
}
pub fn estimate(c: &Cpu, e: u32, a: u64, root: bool) -> u64 {
    if let Some(n) = nans(c, e, &[a]) { return n; }
    let (f, top) = form(e);
    let s = a & sign(e);
    if zero(e, a) { return s | inf(e); }
    if root && s != 0 { return none(e); }
    if abs(e, a) == inf(e) { return s; }
    let mut x = (abs(e, a) >> f) as i64;
    let mut m = (a & ((1 << f) - 1)) << (52 - f);
    let last = (1u64 << 52) - 1;
    if root {
        if x == 0 {
            while m >> 51 == 0 { m = m << 1 & last; x -= 1; }
            m = m << 1 & last;
        }
        let k = if x & 1 == 0 { 256 | m >> 44 } else { 128 | m >> 45 } as u32;
        let x = (match e { 1 => 44, 2 => 380, _ => 3068 } - x) >> 1;
        return (x as u64) << f | (guess_root(k) as u64 & 255) << (f - 8);
    }
    // Troppo piccolo: il suo contrario non ci sta.
    if x == 0 && m >> 50 == 0 { return if matches!(c.fpcr >> 22 & 3, 3) || c.fpcr >> 22 & 3 == 1 && s != 0 || c.fpcr >> 22 & 3 == 2 && s == 0 { s | (inf(e) - 1) } else { s | inf(e) }; }
    if x == 0 { if m >> 51 == 0 { x = -1; m = m << 2 & last; } else { m = m << 1 & last; } }
    let mut x = 2 * (top as i64 / 2) - 1 - x;
    let mut m = (guess(256 | (m >> 44) as u32) as u64 & 255) << 44;
    if x == 0 { m = 1 << 51 | m >> 1; } else if x == -1 { m = 1 << 50 | m >> 2; x = 0; }
    s | (x as u64) << f | m >> (52 - f)
}
pub fn estimate_int(a: u32, root: bool) -> u32 {
    if root { if a >> 30 == 0 { !0 } else { guess_root(a >> 23) << 23 } } else if a >> 31 == 0 { !0 } else { guess(a >> 23) << 23 }
}
/// `frecpx`: l'esponente rovesciato.
pub fn flip(c: &Cpu, e: u32, a: u64) -> u64 {
    if let Some(n) = nans(c, e, &[a]) { return n; }
    let (f, top) = form(e);
    let x = abs(e, a) >> f;
    a & sign(e) | (if x == 0 { top - 1 } else { !x & top }) << f
}

/// Come arrotondare a un intero: 0 al più vicino (pari), 1 in su, 2 in giù, 3 verso lo zero, 4 al più vicino (lontano da zero).
pub fn whole(v: f64, how: u32) -> f64 {
    match how { 0 => libm::rint(v), 1 => libm::ceil(v), 2 => libm::floor(v), 3 => libm::trunc(v), _ => libm::round(v) }
}
pub fn current(c: &Cpu) -> u32 { (c.fpcr >> 22 & 3) as u32 }
pub fn rounded(c: &Cpu, e: u32, a: u64, how: u32) -> u64 {
    if let Some(n) = nans(c, e, &[a]) { return n; }
    if abs(e, a) == inf(e) || zero(e, a) { return a; }
    narrow(e, whole(wide(e, a), how)) | a & sign(e)
}
/// `frint32`, `frint64`: se non sta in un intero, il più piccolo.
pub fn rounded_in(c: &Cpu, e: u32, a: u64, how: u32, n: u32) -> u64 {
    let edge = if n == 32 { 2147483648.0 } else { 9223372036854775808.0 };
    let r = if nan(e, a) { f64::INFINITY } else { whole(wide(e, a), how) };
    if (-edge..edge).contains(&r) { rounded(c, e, a, how) } else { narrow(e, -edge) }
}
/// A intero, con `frac` cifre binarie dopo la virgola; chi non ci sta si ferma al bordo.
pub fn to_int(e: u32, a: u64, how: u32, frac: u32, n: u32, signed: bool) -> u64 {
    if nan(e, a) { return 0; }
    let v = whole(libm::ldexp(wide(e, a), frac as i32), how);
    match (n, signed) {
        (64, true) => v as i64 as u64,
        (64, _) => v as u64,
        (32, true) => v as i32 as u32 as u64,
        (32, _) => v as u32 as u64,
        (_, true) => v as i16 as u16 as u64,
        _ => v as u16 as u64,
    }
}
pub fn from_int(e: u32, v: u64, n: u32, frac: u32, signed: bool) -> u64 {
    let v = if n == 64 { v } else if signed { sext(v, n) } else { v & ((1 << n) - 1) };
    let num = if signed { v as i64 as i128 } else { v as i128 };
    let k = |x: f64| libm::ldexp(x, -(frac as i32));
    match e {
        3 => k(if signed { v as i64 as f64 } else { v as f64 }).to_bits(),
        2 => (k(if signed { v as i64 as f32 } else { v as f32 } as f64) as f32).to_bits() as u64,
        _ if frac <= 48 => pack(num << (48 - frac)),
        _ => pack(num >> (frac - 48) | (num & ((1 << (frac - 48)) - 1) != 0) as i128),
    }
}
/// Confronti: 0 uguale, 1 maggiore o uguale, 2 maggiore, poi 3 e 4 gli stessi senza segno.
pub fn test(e: u32, a: u64, b: u64, how: u32) -> bool {
    if nan(e, a) || nan(e, b) { return false; }
    let (a, b) = if how > 2 { (abs(e, a), abs(e, b)) } else { (a, b) };
    let (a, b) = (wide(e, a), wide(e, b));
    match how { 0 => a == b, 1 | 3 => a >= b, _ => a > b }
}
fn compare(e: u32, a: u64, b: u64) -> u64 {
    if nan(e, a) || nan(e, b) { return C | V; }
    let (a, b) = (wide(e, a), wide(e, b));
    if a == b { Z | C } else if a < b { N } else { C }
}
/// Gli otto bit con cui si scrivono i numeri più comuni dentro un'istruzione.
pub fn small(e: u32, v: u32) -> u64 {
    let (f, _) = form(e);
    let v = v as u64;
    let k = match e { 1 => 2, 2 => 5, _ => 8 };
    let b = v >> 6 & 1;
    (v >> 7) << ((8 << e) - 1) | (b ^ 1) << ((8 << e) - 2) | (if b != 0 { (1 << k) - 1 } else { 0 }) << (f + 2) | (v & 63) << (f - 4)
}
fn lane(v: u128, e: u32) -> u64 { v as u64 & (u64::MAX >> (64 - (8 << e))) }

pub unsafe fn scalar(c: &mut Cpu, i: u32) -> Step {
    let (d, n, m) = (bits(i, 0, 5) as usize, bits(i, 5, 5), bits(i, 16, 5) as usize);
    let e = match i >> 22 & 3 { 0 => 2, 1 => 3, 3 => 1, _ => 0 };
    if i >> 29 & 1 != 0 { return NO; }
    let (x, y) = (lane(c.v[n as usize], e.max(1)), lane(c.v[m], e.max(1)));
    if i >> 24 & 1 != 0 {
        if e == 0 || i >> 31 != 0 { return NO; }
        let a = lane(c.v[bits(i, 10, 5) as usize], e);
        let (less, neg) = (i >> 15 & 1 != 0, i >> 21 & 1 != 0);
        let s = sign(e);
        let x = if less != neg { x ^ s } else { x };
        c.v[d] = fused(c, e, if neg { a ^ s } else { a }, x, y) as u128;
        return Ok(());
    }
    let big = i >> 31 != 0;
    if i >> 21 & 1 == 0 {
        let (rm, op, k) = (bits(i, 19, 2), bits(i, 16, 3), 64 - bits(i, 10, 6));
        if e == 0 || !big && k > 32 { return NO; }
        let w = if big { 64 } else { 32 };
        match (rm, op) {
            (0, 2 | 3) => c.v[d] = from_int(e, c.r(n), w, k, op == 2) as u128,
            (3, 0 | 1) => c.set(d as u32, big, to_int(e, x, 3, k, w, op == 0)),
            _ => return NO,
        }
        return Ok(());
    }
    if i >> 10 & 63 == 0 {
        let (rm, op) = (bits(i, 19, 2), bits(i, 16, 3));
        let w = if big { 64 } else { 32 };
        match (rm, op) {
            // La metà alta di un registro.
            (1, 6) if big && i >> 22 & 3 == 2 => c.set(d as u32, true, (c.v[n as usize] >> 64) as u64),
            (1, 7) if big && i >> 22 & 3 == 2 => c.v[d] = c.v[d] as u64 as u128 | (c.r(n) as u128) << 64,
            _ if e == 0 => return NO,
            (_, 0 | 1) => c.set(d as u32, big, to_int(e, x, rm, 0, w, op == 0)),
            (0, 4 | 5) => c.set(d as u32, big, to_int(e, x, 4, 0, w, op == 4)),
            (0, 2 | 3) => c.v[d] = from_int(e, c.r(n), w, 0, op == 2) as u128,
            (0, 6) if e == 1 || big == (e == 3) => c.set(d as u32, big, x),
            (0, 7) if e == 1 || big == (e == 3) => c.v[d] = lane(c.r(n) as u128, e) as u128,
            // `fjcvtzs`: come fa JavaScript, i 32 bit bassi, e Z se non si è perso niente.
            (3, 6) if e == 3 && !big => {
                let v = f64::from_bits(x);
                let t = libm::trunc(v);
                let r = if nan(3, x) || abs(3, x) == inf(3) { 0 } else { libm::fmod(t, 4294967296.0) as i64 as u32 };
                c.flags = if v == t && r as i32 as f64 == v && x != 1 << 63 { Z } else { 0 };
                c.set(d as u32, false, r as u64);
            }
            _ => return NO,
        }
        return Ok(());
    }
    if big || e == 0 && !(i >> 10 & 31 == 16) { return NO; }
    let cond = bits(i, 12, 4);
    let r = match i >> 10 & 3 {
        1 => { c.flags = if c.cond(cond) { compare(e, x, y) } else { c.set_nzcv(i & 15); c.flags }; return Ok(()); }
        3 => if c.cond(cond) { x } else { y },
        2 => {
            let op = bits(i, 12, 4);
            match op {
                0 => two(c, 2, e, x, y),
                1 => two(c, 3, e, x, y),
                2 | 3 => two(c, op - 2, e, x, y),
                4..=7 => two(c, op, e, x, y),
                8 => two(c, 2, e, x, y) ^ sign(e),
                _ => return NO,
            }
        }
        _ if i >> 12 & 1 != 0 => { if n != 0 { return NO; } small(e, bits(i, 13, 8)) }
        _ if i >> 13 & 1 != 0 => {
            if i & 7 != 0 || i >> 14 & 3 != 0 { return NO; }
            c.flags = compare(e, x, if i & 8 != 0 { 0 } else { y });
            return Ok(());
        }
        _ if i >> 14 & 1 != 0 => match bits(i, 15, 6) {
            _ if e == 0 => return NO,
            0 => x,
            1 => x & !sign(e),
            2 => x ^ sign(e),
            3 => root(c, e, x),
            k @ (4 | 5 | 7) if [2, 3, 0, 1][k as usize - 4] != e => convert(c, e, [2, 3, 0, 1][k as usize - 4], x),
            k @ 8..=12 => rounded(c, e, x, k - 8),
            14 | 15 => rounded(c, e, x, current(c)),
            k @ 16..=19 if e > 1 => rounded_in(c, e, x, if k & 1 == 0 { 3 } else { current(c) }, if k < 18 { 32 } else { 64 }),
            _ => return NO,
        },
        _ => return NO,
    };
    c.v[d] = r as u128;
    Ok(())
}
