//! Le istruzioni vettoriali: lo stesso conto su tanti pezzi di un registro. `e` è la misura di un pezzo (0 byte … 3 otto byte).
use crate::fp::{self, sign};
use crate::{bits, crypto, sext, Cpu, Step, Stop};

const NO: Step = Err(Stop::Undefined);

fn top(e: u32) -> u64 { u64::MAX >> (64 - (8 << e)) }
pub fn get(v: u128, e: u32, k: u32) -> u64 { (v >> (k * (8 << e))) as u64 & top(e) }
fn signed(v: u128, e: u32, k: u32) -> i64 { sext(get(v, e, k), 8 << e) as i64 }
/// Il valore di un pezzo, col segno o senza.
fn num(v: u128, e: u32, k: u32, u: bool) -> i128 { if u { get(v, e, k) as i128 } else { signed(v, e, k) as i128 } }
/// Un registro fatto pezzo per pezzo.
pub fn make(n: u32, e: u32, mut f: impl FnMut(u32) -> u64) -> u128 { (0..n).fold(0, |v, k| v | ((f(k) & top(e)) as u128) << (k * (8 << e))) }
/// Il più vicino che ci sta.
fn fit(v: i128, e: u32, u: bool) -> u64 {
    let n = 8 << e;
    (if u { v.clamp(0, (1 << n) - 1) } else { v.clamp(-1 << (n - 1), (1 << (n - 1)) - 1) }) as u64
}
/// Il doppio del prodotto, metà alta, con o senza arrotondamento, più `add`.
fn high(a: i128, b: i128, e: u32, round: bool, add: i128) -> u64 {
    let n = 8 << e;
    fit((add * (1 << n) + 2 * a * b + if round { 1 << (n - 1) } else { 0 }) >> n, e, false)
}
fn clmul(a: u64, b: u64, n: u32) -> u128 { (0..n).filter(|k| b >> k & 1 != 0).fold(0, |r, k| r ^ (a as u128) << k) }
/// Spostamento deciso da un registro: a sinistra se positivo, a destra se negativo.
fn slide(v: i128, by: i64, e: u32, u: bool, fill: bool, round: bool) -> u64 {
    if by >= 0 {
        if !fill { return if by >= 64 { 0 } else { (v as u64) << by }; }
        if v == 0 { return 0; }
        return fit(if by >= 64 { v.signum() << 100 } else { v << by }, e, u);
    }
    let by = (-by).min(100) as u32;
    let r = (v + if round { 1 << (by - 1) } else { 0 }) >> by;
    if fill { fit(r, e, u) } else { r as u64 }
}

/// Il numero scritto dentro un'istruzione, sparso sui 64 bit.
pub fn spread(op: u32, mode: u32, v: u32) -> u64 {
    let b = v as u64;
    let rep = |v: u64, n: u32| (0..64 / n).fold(0, |a, k| a | v << (k * n));
    match mode >> 1 {
        k @ 0..=3 => rep(b << (8 * k), 32),
        k @ (4 | 5) => rep(b << (8 * (k - 4)), 16),
        6 => rep(if mode & 1 == 0 { b << 8 | 0xFF } else { b << 16 | 0xFFFF }, 32),
        _ => match (mode & 1, op) {
            (0, 0) => rep(b, 8),
            (0, _) => (0..8).fold(0, |a, k| a | if v >> k & 1 != 0 { 0xFF << (8 * k) } else { 0 }),
            (_, 0) => rep(fp::small(2, v), 32),
            _ => fp::small(3, v),
        },
    }
}

pub unsafe fn simd(c: &mut Cpu, i: u32) -> Step {
    // Decimali su un numero solo.
    if i >> 28 & 1 != 0 && i >> 30 & 1 == 0 { return fp::scalar(c, i); }
    if i >> 31 != 0 { return crypto::four(c, i); }
    let one = i >> 28 & 1 != 0;
    let (d, vn, vm) = (bits(i, 0, 5) as usize, c.v[bits(i, 5, 5) as usize], c.v[bits(i, 16, 5) as usize]);
    let (u, size) = (i >> 29 & 1 != 0, bits(i, 22, 2));
    // Un pezzo, mezzo registro o tutto.
    let q = i >> 30 & 1;
    let len = |e: u32| if one { 1 } else { (8 << q) >> e };
    let s = Shape { one, u, q, size };
    if i >> 24 & 1 != 0 {
        if i >> 10 & 1 != 0 {
            if size & 2 != 0 { return NO; }
            if i >> 19 & 15 == 0 { return if one { NO } else { constant(c, i, d, u, q) }; }
            return by_number(c, i, s, vn, d);
        }
        return by_element(c, i, s, vn, d);
    }
    if i >> 21 & 1 != 0 {
        if i >> 10 & 1 != 0 { return same(c, s, bits(i, 11, 5), size, vn, vm, d); }
        if i >> 11 & 1 == 0 { return longer(c, s, bits(i, 12, 4), vn, vm, d); }
        let op = bits(i, 12, 5);
        return match i >> 17 & 15 {
            0 => single(c, s, op, vn, d),
            8 => across(c, s, op, vn, d),
            // Gli stessi conti sui mezzi numeri.
            12 if size & 1 != 0 => halves(c, s, op, vn, d),
            4 if !u && size == 0 => crypto::two(c, i),
            _ => NO,
        };
    }
    // Da qui il bit 21 è zero.
    let op = bits(i, 11, 4);
    if i >> 15 & 1 != 0 && i >> 10 & 1 != 0 { return extra(c, s, op, vn, vm, d); }
    // Mezzi numeri, tre registri.
    if i >> 14 & 3 == 0 && i >> 10 & 1 != 0 && size & 1 != 0 {
        let k = op | 24;
        if k == 25 && u { return NO; }
        return float(c, s, k, 1, vn, vm, d);
    }
    if i >> 15 & 1 != 0 { return NO; }
    if i >> 10 & 1 != 0 {
        // `dup`, `ins`, `umov`, `smov`.
        if size != 0 { return NO; }
        let m = bits(i, 16, 5);
        let e = m.trailing_zeros();
        if e > 3 { return NO; }
        let k = m >> (e + 1);
        let from = bits(i, 5, 5);
        if one { return if u || op != 0 { NO } else { c.v[d] = get(vn, e, k) as u128; Ok(()) }; }
        if u {
            if q == 0 { return NO; }
            let v = get(vn, e, op >> e);
            c.v[d] = c.v[d] & !((top(e) as u128) << (k * (8 << e))) | (v as u128) << (k * (8 << e));
            return Ok(());
        }
        match op {
            0 | 1 => {
                if e == 3 && q == 0 { return NO; }
                let v = if op == 0 { get(vn, e, k) } else { c.r(from) };
                c.v[d] = make(len(e), e, |_| v);
            }
            3 if q == 1 => c.v[d] = c.v[d] & !((top(e) as u128) << (k * (8 << e))) | ((c.r(from) & top(e)) as u128) << (k * (8 << e)),
            5 if e < 2 || e == 2 && q == 1 => c.set(d as u32, q == 1, signed(vn, e, k) as u64),
            7 if (e == 3) == (q == 1) => c.set(d as u32, true, get(vn, e, k)),
            _ => return NO,
        }
        return Ok(());
    }
    if one { return if u { NO } else { crypto::three(c, i) }; }
    if u {
        // `ext`.
        let k = bits(i, 11, 4);
        if size != 0 || q == 0 && k > 7 { return NO; }
        c.v[d] = if q == 1 { if k == 0 { vn } else { vn >> (8 * k) | vm << (128 - 8 * k) } } else { ((vn as u64 as u128 | vm << 64) >> (8 * k)) as u64 as u128 };
        return Ok(());
    }
    if i >> 11 & 1 == 0 {
        // `tbl`, `tbx`: una tabella fino a quattro registri.
        if size != 0 { return NO; }
        let (n, regs) = (bits(i, 5, 5), bits(i, 13, 2) + 1);
        let old = c.v[d];
        c.v[d] = make(8 << q, 0, |k| {
            let at = get(vm, 0, k) as u32;
            if at < 16 * regs { get(c.v[((n + at / 16) % 32) as usize], 0, at % 16) } else if i >> 12 & 1 != 0 { get(old, 0, k) } else { 0 }
        });
        return Ok(());
    }
    // `uzp`, `trn`, `zip`.
    let (e, n) = (size, len(size));
    if e == 3 && q == 0 { return NO; }
    let p = i >> 14 & 1;
    c.v[d] = match i >> 12 & 3 {
        1 => make(n, e, |k| { let at = 2 * k + p; if at < n { get(vn, e, at) } else { get(vm, e, at - n) } }),
        2 => make(n, e, |k| get(if k & 1 == 0 { vn } else { vm }, e, (k & !1) + p)),
        3 => make(n, e, |k| get(if k & 1 == 0 { vn } else { vm }, e, k / 2 + p * n / 2)),
        _ => return NO,
    };
    Ok(())
}

#[derive(Clone, Copy)]
struct Shape { one: bool, u: bool, q: u32, size: u32 }
impl Shape {
    fn len(&self, e: u32) -> u32 { if self.one { 1 } else { (8 << self.q) >> e } }
    /// Otto byte in mezzo registro non sono una forma.
    fn odd(&self, e: u32) -> bool { !self.one && e == 3 && self.q == 0 }
}

unsafe fn constant(c: &mut Cpu, i: u32, d: usize, u: bool, q: u32) -> Step {
    let (mode, v) = (bits(i, 12, 4), bits(i, 16, 3) << 5 | bits(i, 5, 5));
    let whole = |v: u64| if q == 1 { v as u128 | (v as u128) << 64 } else { v as u128 };
    if i >> 11 & 1 != 0 {
        if mode != 15 || u { return NO; }
        c.v[d] = whole(fp::small(1, v) * 0x1_0001_0001_0001);
        return Ok(());
    }
    let k = whole(spread(u as u32, mode, v));
    let all = whole(!0);
    if mode < 12 && mode & 1 != 0 { c.v[d] = if u { c.v[d] & !k } else { c.v[d] | k } & all; } else if mode == 15 && u && q == 0 { return NO; } else { c.v[d] = if u && mode < 14 { !k & all } else { k }; }
    Ok(())
}

/// Tre registri della stessa misura.
fn same(c: &mut Cpu, s: Shape, op: u32, e: u32, a: u128, b: u128, d: usize) -> Step {
    if op >= 24 { return float(c, s, op | (e & 2) << 4, if e & 1 != 0 { 3 } else { 2 }, a, b, d); }
    let (u, n, old) = (s.u, s.len(e), c.v[d]);
    if s.one && !(matches!(op, 1 | 5 | 9 | 11) || matches!(op, 6 | 7 | 8 | 10 | 16 | 17) && e == 3 || op == 22) { return NO; }
    if op == 3 {
        let all = if s.q == 1 { !0 } else { u64::MAX as u128 };
        c.v[d] = match (u, e) { (false, 0) => a & b, (false, 1) => a & !b, (false, 2) => a | b, (false, _) => a | !b, (_, 0) => a ^ b, (_, 1) => b ^ (b ^ a) & old, (_, 2) => old ^ (old ^ a) & b, _ => old ^ (old ^ a) & !b } & all;
        return Ok(());
    }
    if s.odd(e) || e == 3 && matches!(op, 0 | 2 | 4 | 12..=15 | 18..=21) || matches!(op, 22) && (e == 0 || e == 3) || op == 19 && u && e != 0 || op == 23 && u { return NO; }
    let x = |k: u32| num(a, e, k, u);
    let y = |k: u32| num(b, e, k, u);
    let pick = |more: bool, p: i128, q: i128| if (p > q) == more { p } else { q };
    let pairs = |k: u32| { let v = if 2 * k < n { a } else { b }; let k = 2 * k % n; (num(v, e, k, u), num(v, e, k + 1, u)) };
    let yes = |t: bool| if t { !0 } else { 0 };
    c.v[d] = make(n, e, |k| match op {
        0 => (x(k) + y(k) >> 1) as u64,
        1 => fit(x(k) + y(k), e, u),
        2 => (x(k) + y(k) + 1 >> 1) as u64,
        4 => (x(k) - y(k) >> 1) as u64,
        5 => fit(x(k) - y(k), e, u),
        6 => yes(x(k) > y(k)),
        7 => yes(x(k) >= y(k)),
        8..=11 => slide(x(k), get(b, e, k) as i8 as i64, e, u, op & 1 != 0, op & 2 != 0),
        12 | 13 => pick(op == 12, x(k), y(k)) as u64,
        14 => (x(k) - y(k)).unsigned_abs() as u64,
        15 => get(old, e, k).wrapping_add((x(k) - y(k)).unsigned_abs() as u64),
        16 => (if u { x(k) - y(k) } else { x(k) + y(k) }) as u64,
        17 => yes(if u { x(k) == y(k) } else { get(a, e, k) & get(b, e, k) != 0 }),
        18 => { let p = get(a, e, k).wrapping_mul(get(b, e, k)); if u { get(old, e, k).wrapping_sub(p) } else { get(old, e, k).wrapping_add(p) } }
        19 => if u { clmul(get(a, 0, k), get(b, 0, k), 8) as u64 } else { get(a, e, k).wrapping_mul(get(b, e, k)) },
        20 | 21 => { let (p, q) = pairs(k); pick(op == 20, p, q) as u64 }
        22 => high(signed(a, e, k) as i128, signed(b, e, k) as i128, e, u, 0),
        _ => { let (p, q) = pairs(k); (p + q) as u64 }
    });
    Ok(())
}

/// Tre registri di decimali. Il bit 5 di `op` è la seconda metà dell'elenco.
fn float(c: &mut Cpu, s: Shape, op: u32, e: u32, a: u128, b: u128, d: usize) -> Step {
    let op = if e == 1 { op & 31 | (s.size & 2) << 4 } else { op };
    let (n, old, more) = (s.len(e), c.v[d], op >> 5);
    // `fmlal`, `fmlsl`: mezzi numeri che si sommano in semplice.
    if e != 1 && s.size & 1 == 0 && (!s.u && op & 31 == 29 || s.u && op & 31 == 25) {
        if s.one { return NO; }
        let high = if s.u { s.len(2) } else { 0 };
        c.v[d] = make(s.len(2), 2, |k| long(c, get(old, 2, k), get(a, 1, k + high), get(b, 1, k + high), more != 0));
        return Ok(());
    }
    if s.odd(e) { return NO; }
    let k = (s.u as u32) << 1 | more;
    let pairs = |k: u32| { let v = if 2 * k < n { a } else { b }; let k = 2 * k % n; (get(v, e, k), get(v, e, k + 1)) };
    let (single, f): (bool, &dyn Fn(u64, u64, u64) -> u64) = match (op & 31, k) {
        (24, 0) => (false, &|x, y, _| fp::two(c, 6, e, x, y)),
        (24, 1) => (false, &|x, y, _| fp::two(c, 7, e, x, y)),
        (25, 0) => (false, &|x, y, z| fp::fused(c, e, z, x, y)),
        (25, 1) => (false, &|x, y, z| fp::fused(c, e, z, x ^ sign(e), y)),
        (26, 0) => (false, &|x, y, _| fp::two(c, 0, e, x, y)),
        (26, 1) => (false, &|x, y, _| fp::two(c, 1, e, x, y)),
        (26, 3) => (true, &|x, y, _| fp::two(c, 9, e, x, y)),
        (27, 0) => (true, &|x, y, _| fp::two(c, 8, e, x, y)),
        (27, 2) => (false, &|x, y, _| fp::two(c, 2, e, x, y)),
        (28, 0) => (true, &|x, y, _| all(fp::test(e, x, y, 0))),
        (28, 2) => (true, &|x, y, _| all(fp::test(e, x, y, 1))),
        (28, 3) => (true, &|x, y, _| all(fp::test(e, x, y, 2))),
        (29, 2) => (true, &|x, y, _| all(fp::test(e, x, y, 3))),
        (29, 3) => (true, &|x, y, _| all(fp::test(e, x, y, 4))),
        (30, 0) => (false, &|x, y, _| fp::two(c, 4, e, x, y)),
        (30, 1) => (false, &|x, y, _| fp::two(c, 5, e, x, y)),
        (31, 0) => (true, &|x, y, _| fp::improve(c, e, x, y, false)),
        (31, 1) => (true, &|x, y, _| fp::improve(c, e, x, y, true)),
        (31, 2) => (false, &|x, y, _| fp::two(c, 3, e, x, y)),
        // A coppie vicine.
        (o @ (24 | 26 | 30), k) if !s.one && (o != 26 || k == 2) => {
            let how = match o { 24 => 6 + more, 26 => 0, _ => 4 + more };
            let r = make(n, e, |k| { let (x, y) = pairs(k); fp::two(c, how, e, x, y) });
            c.v[d] = r;
            return Ok(());
        }
        _ => return NO,
    };
    if s.one && !single { return NO; }
    let r = make(n, e, |k| f(get(a, e, k), get(b, e, k), get(old, e, k)));
    c.v[d] = r;
    Ok(())
}
fn all(t: bool) -> u64 { if t { !0 } else { 0 } }
fn long(c: &Cpu, z: u64, x: u64, y: u64, less: bool) -> u64 {
    let x = if less { x ^ 0x8000 } else { x };
    // Un NaN che grida deve arrivare gridando.
    let up = |v: u64| if v & 0x7FFF > 0x7C00 { (v & 0x8000) << 16 | 0x7F80_0000 | (v & 1023) << 13 } else { fp::convert(c, 1, 2, v) };
    fp::fused(c, 2, z, up(x), up(y))
}

/// Due registri, risultato di misura doppia (o metà alta di uno di misura doppia).
fn longer(c: &mut Cpu, s: Shape, op: u32, a: u128, b: u128, d: usize) -> Step {
    let (e, u, old) = (s.size, s.u, c.v[d]);
    if s.one && (!matches!(op, 9 | 11 | 13) || u) || matches!(op, 9 | 11 | 13) && (u || e == 0) || op == 15 { return NO; }
    if op == 14 {
        if u { return NO; }
        let (x, y) = if s.q == 1 { (a >> 64, b >> 64) } else { (a, b) };
        c.v[d] = match e { 0 => make(8, 1, |k| clmul(get(x, 0, k), get(y, 0, k), 8) as u64), 3 => clmul(x as u64, y as u64, 64), _ => return NO };
        return Ok(());
    }
    if e == 3 { return NO; }
    let n = if s.one { 1 } else { 8 >> e };
    let up = if s.one { 0 } else { s.q * n };
    let x = |k: u32| num(a, e, k + up, u);
    let y = |k: u32| num(b, e, k + up, u);
    if op == 4 || op == 6 {
        let half = |k: u32| {
            let (p, q) = (get(a, e + 1, k), get(b, e + 1, k));
            let r = if op == 4 { p.wrapping_add(q) } else { p.wrapping_sub(q) };
            r.wrapping_add(if u { 1 << ((8 << e) - 1) } else { 0 }) >> (8 << e)
        };
        let r = make(n, e, half);
        c.v[d] = if s.q == 1 { old as u64 as u128 | r << 64 } else { r };
        return Ok(());
    }
    let w = |k: u32| num(a, e + 1, k, u);
    let z = |k: u32| num(old, e + 1, k, u);
    let sz = |k: u32| signed(old, e + 1, k) as i128;
    let twice = |k: u32| fit(2 * x(k) * y(k), e + 1, false) as i64 as i128;
    c.v[d] = make(n, e + 1, |k| match op {
        0 => (x(k) + y(k)) as u64,
        1 => (w(k) + y(k)) as u64,
        2 => (x(k) - y(k)) as u64,
        3 => (w(k) - y(k)) as u64,
        5 => (z(k) + (x(k) - y(k)).abs()) as u64,
        7 => (x(k) - y(k)).unsigned_abs() as u64,
        8 => (z(k) + x(k) * y(k)) as u64,
        9 => fit(sz(k) + twice(k), e + 1, false),
        10 => (z(k) - x(k) * y(k)) as u64,
        11 => fit(sz(k) - twice(k), e + 1, false),
        12 => (x(k) * y(k)) as u64,
        _ => twice(k) as u64,
    });
    Ok(())
}

/// Un registro solo.
fn single(c: &mut Cpu, s: Shape, op: u32, a: u128, d: usize) -> Step {
    let (e, u, old, w) = (s.size, s.u, c.v[d], 8 << s.size);
    if op >= 12 && !(18..=20).contains(&op) { return single_float(c, s, op, a, d); }
    if s.one && !(matches!(op, 3 | 7 | 20) || op == 18 && u || matches!(op, 8 | 9 | 11) && e == 3 || op == 10 && e == 3 && !u) { return NO; }
    let n = s.len(e);
    if op >= 18 {
        if e == 3 { return NO; }
        if op == 19 {
            // `shll`.
            if !u { return NO; }
            let n = 8 >> e;
            c.v[d] = make(n, e + 1, |k| get(a, e, k + s.q * n) << w);
            return Ok(());
        }
        let n = if s.one { 1 } else { 8 >> e };
        let r = make(n, e, |k| match (op, u) { (18, false) => get(a, e + 1, k), (18, _) => fit(signed(a, e + 1, k) as i128, e, true), _ => fit(num(a, e + 1, k, u), e, u) });
        c.v[d] = if s.q == 1 && !s.one { old as u64 as u128 | r << 64 } else { r };
        return Ok(());
    }
    if s.odd(e) { return NO; }
    let whole = |g: u32| { let m = (1 << (g - e)) - 1; make(n, e, |k| get(a, e, k ^ m)) };
    let v = |k: u32| signed(a, e, k) as i128;
    c.v[d] = match op {
        0 if u && e < 2 => whole(2),
        0 if !u && e < 3 => whole(3),
        1 if !u && e == 0 => whole(1),
        2 | 6 if e < 3 => make(n / 2, e + 1, |k| (num(a, e, 2 * k, u) + num(a, e, 2 * k + 1, u)) as u64 + if op == 6 { get(old, e + 1, k) } else { 0 }),
        3 => make(n, e, |k| fit(num(a, e, k, !u) + num(old, e, k, u), e, u)),
        4 if e < 3 => make(n, e, |k| { let x = get(a, e, k); let x = if u { x } else { x ^ (signed(a, e, k) >> 63) as u64 & top(e) }; (x << (64 - w)).leading_zeros().min(w) as u64 - !u as u64 }),
        5 if !u && e == 0 => make(n, 0, |k| get(a, 0, k).count_ones() as u64),
        5 if u && e == 0 => make(n, 0, |k| !get(a, 0, k)),
        5 if u && e == 1 => make(s.len(0), 0, |k| (get(a, 0, k) as u8).reverse_bits() as u64),
        7 => make(n, e, |k| fit(if u { -v(k) } else { v(k).abs() }, e, false)),
        8 => make(n, e, |k| all(if u { v(k) >= 0 } else { v(k) > 0 })),
        9 => make(n, e, |k| all(if u { v(k) <= 0 } else { v(k) == 0 })),
        10 if !u => make(n, e, |k| all(v(k) < 0)),
        11 => make(n, e, |k| if u { -v(k) } else { v(k).abs() } as u64),
        _ => return NO,
    };
    Ok(())
}

fn single_float(c: &mut Cpu, s: Shape, op: u32, a: u128, d: usize) -> Step {
    let (e, u, old) = (2 + (s.size & 1), s.u, c.v[d]);
    let more = s.size >> 1;
    match (op, more) {
        // `fcvtn`, `fcvtxn`, `fcvtl`: cambiano misura.
        (22, 0) => {
            if u && e == 2 || s.one && !u { return NO; }
            let r = make(if s.one { 1 } else { 8 >> (e - 1) }, e - 1, |k| if u { fp::odd(c, get(a, 3, k)) } else { fp::convert(c, e, e - 1, get(a, e, k)) });
            c.v[d] = if s.q == 1 && !s.one { old as u64 as u128 | r << 64 } else { r };
            return Ok(());
        }
        (23, 0) if !u && !s.one => {
            let n = 8 >> (e - 1);
            c.v[d] = make(n, e, |k| fp::convert(c, e - 1, e, get(a, e - 1, k + s.q * n)));
            return Ok(());
        }
        (28, 1) => {
            if s.one || e == 3 { return NO; }
            c.v[d] = make(s.len(2), 2, |k| fp::estimate_int(get(a, 2, k) as u32, u) as u64);
            return Ok(());
        }
        _ => {}
    }
    unary(c, s, op, more, e, a, d)
}
fn halves(c: &mut Cpu, s: Shape, op: u32, a: u128, d: usize) -> Step {
    if matches!(op, 22 | 23 | 30) || op == 31 && s.size & 2 == 0 || op == 28 && s.size & 2 != 0 { return NO; }
    unary(c, s, op, s.size >> 1, 1, a, d)
}
/// I conti su un decimale, uguali per le tre misure.
fn unary(c: &mut Cpu, s: Shape, op: u32, more: u32, e: u32, a: u128, d: usize) -> Step {
    if s.odd(e) { return NO; }
    let u = s.u;
    let n = 8 << e;
    let (single, f): (bool, &dyn Fn(u64) -> u64) = match (op, more, u) {
        (12, 1, false) => (true, &|x| all(fp::test(e, x, 0, 2))),
        (12, 1, _) => (true, &|x| all(fp::test(e, x, 0, 1))),
        (13, 1, false) => (true, &|x| all(fp::test(e, x, 0, 0))),
        (13, 1, _) => (true, &|x| all(fp::test(e, 0, x, 1))),
        (14, 1, false) => (true, &|x| all(fp::test(e, 0, x, 2))),
        (15, 1, false) => (false, &|x| x & !sign(e)),
        (15, 1, _) => (false, &|x| x ^ sign(e)),
        (24, 0, false) => (false, &|x| fp::rounded(c, e, x, 0)),
        (24, 0, _) => (false, &|x| fp::rounded(c, e, x, 4)),
        (24, 1, false) => (false, &|x| fp::rounded(c, e, x, 1)),
        (25, 0, false) => (false, &|x| fp::rounded(c, e, x, 2)),
        (25, 1, false) => (false, &|x| fp::rounded(c, e, x, 3)),
        (25, _, true) => (false, &|x| fp::rounded(c, e, x, fp::current(c))),
        (26, 0, _) => (true, &|x| fp::to_int(e, x, 0, 0, n, !u)),
        (26, _, _) => (true, &|x| fp::to_int(e, x, 1, 0, n, !u)),
        (27, 0, _) => (true, &|x| fp::to_int(e, x, 2, 0, n, !u)),
        (27, _, _) => (true, &|x| fp::to_int(e, x, 3, 0, n, !u)),
        (28, 0, _) => (true, &|x| fp::to_int(e, x, 4, 0, n, !u)),
        (29, 0, _) => (true, &|x| fp::from_int(e, x, n, 0, !u)),
        (29, 1, _) => (true, &|x| fp::estimate(c, e, x, u)),
        (30 | 31, 0, _) => (false, &|x| fp::rounded_in(c, e, x, if u { fp::current(c) } else { 3 }, if op == 30 { 32 } else { 64 })),
        (31, 1, true) => (false, &|x| fp::root(c, e, x)),
        (31, 1, false) if s.one => (true, &|x| fp::flip(c, e, x)),
        _ => return NO,
    };
    if s.one && !single { return NO; }
    let r = make(s.len(e), e, |k| f(get(a, e, k)));
    c.v[d] = r;
    Ok(())
}

/// Tutti i pezzi in uno (o, da `one`, due in uno).
fn across(c: &mut Cpu, s: Shape, op: u32, a: u128, d: usize) -> Step {
    let (e, u) = (s.size, s.u);
    if s.one {
        if op == 27 { if u || e != 3 { return NO; } c.v[d] = (a as u64).wrapping_add((a >> 64) as u64) as u128; return Ok(()); }
        let e = if u { 2 + (e & 1) } else if e & 1 == 0 { 1 } else { return NO };
        let more = s.size >> 1;
        let how = match (op, more) { (12, k) => 6 + k, (13, 0) => 0, (15, k) => 4 + k, _ => return NO };
        c.v[d] = fp::two(c, how, e, get(a, e, 0), get(a, e, 1)) as u128;
        return Ok(());
    }
    if op == 12 || op == 15 {
        let more = e >> 1;
        let (e, n) = if u { if e & 1 != 0 || s.q == 0 { return NO; } (2, 4) } else { if e & 1 != 0 { return NO; } (1, 4 << s.q) };
        let how = if op == 12 { 6 } else { 4 } + more;
        // A coppie, come fa il processore: con i NaN l'ordine si vede.
        let mut v = [0; 8];
        for k in 0..n { v[k as usize] = get(a, e, k); }
        let mut n = n as usize;
        while n > 1 { n /= 2; for k in 0..n { v[k] = fp::two(c, how, e, v[2 * k], v[2 * k + 1]); } }
        c.v[d] = v[0] as u128;
        return Ok(());
    }
    if e == 3 || e == 2 && s.q == 0 { return NO; }
    let v = (0..s.len(e)).map(|k| num(a, e, k, u));
    let (r, e) = match (op, u) { (3, _) => (v.sum::<i128>(), e + 1), (10, _) => (v.max().unwrap_or(0), e), (26, _) => (v.min().unwrap_or(0), e), (27, false) => (v.sum(), e), _ => return NO };
    c.v[d] = (r as u64 & top(e)) as u128;
    Ok(())
}

/// Spostamenti di quanto dice l'istruzione, e numeri con la virgola fissa.
fn by_number(c: &mut Cpu, i: u32, s: Shape, a: u128, d: usize) -> Step {
    let (op, by, u, old) = (bits(i, 11, 5), bits(i, 16, 7), s.u, c.v[d]);
    let e = 31 - (by >> 3).leading_zeros();
    let w = 8 << e;
    let (right, left) = (2 * w - by, by - w);
    let n = s.len(e);
    if s.one && !(matches!(op, 0 | 2 | 4 | 6 | 8 | 10) && e == 3 || matches!(op, 12 | 14 | 16..=19 | 28 | 31)) { return NO; }
    if op == 28 || op == 31 {
        if e == 0 || s.odd(e) { return NO; }
        let r = make(n, e, |k| if op == 28 { fp::from_int(e, get(a, e, k), w, right, !u) } else { fp::to_int(e, get(a, e, k), 3, right, w, !u) });
        c.v[d] = r;
        return Ok(());
    }
    if (16..=19).contains(&op) {
        if e == 3 || s.one && op < 18 && !u { return NO; }
        let n = if s.one { 1 } else { 8 >> e };
        let r = make(n, e, |k| {
            // Da due volte la misura: senza segno solo `uqshrn`.
            let v = num(a, e + 1, k, u && op >= 18) + if op & 1 != 0 { 1 << (right - 1) } else { 0 } >> right;
            if op < 18 && !u { v as u64 } else { fit(v, e, u) }
        });
        c.v[d] = if s.q == 1 && !s.one { old as u64 as u128 | r << 64 } else { r };
        return Ok(());
    }
    if op == 20 {
        if e == 3 { return NO; }
        let n = 8 >> e;
        c.v[d] = make(n, e + 1, |k| (num(a, e, k + s.q * n, u) << left) as u64);
        return Ok(());
    }
    if s.odd(e) { return NO; }
    let x = |k: u32| num(a, e, k, u);
    let shr = |k: u32| (x(k) + if op & 4 != 0 { 1 << (right - 1) } else { 0 } >> right) as u64;
    c.v[d] = match (op, u) {
        (0 | 4, _) => make(n, e, shr),
        (2 | 6, _) => make(n, e, |k| get(old, e, k).wrapping_add(shr(k))),
        // Il resto del registro com'era.
        (8, true) => make(n, e, |k| { let m = if right == 64 { 0 } else { top(e) >> right }; get(old, e, k) & !m | if right == 64 { 0 } else { get(a, e, k) >> right } }),
        (10, false) => make(n, e, |k| get(a, e, k) << left),
        (10, true) => make(n, e, |k| get(old, e, k) & ((1 << left) - 1) | get(a, e, k) << left),
        (12, true) => make(n, e, |k| fit((signed(a, e, k) as i128) << left, e, true)),
        (14, _) => make(n, e, |k| fit(x(k) << left, e, u)),
        _ => return NO,
    };
    Ok(())
}

/// Un registro per un solo pezzo di un altro.
fn by_element(c: &mut Cpu, i: u32, s: Shape, a: u128, d: usize) -> Step {
    let (op, u, size, old) = (bits(i, 12, 4), s.u, s.size, c.v[d]);
    let (h, l, m, rm) = (i >> 11 & 1, i >> 21 & 1, i >> 20 & 1, bits(i, 16, 4));
    let few = |k: u32| c.v[rm as usize].wrapping_shr(16 * k) as u16 as u64;
    let more = |c: &Cpu| c.v[(m << 4 | rm) as usize];
    let hlm = h << 2 | l << 1 | m;
    // Decimali.
    if matches!(op, 1 | 5 | 9) && !(u && op != 9 && size != 0 && size != 3) {
        let (e, y) = match size { 0 => (1, few(hlm)), 2 => (2, get(more(c), 2, h << 1 | l)), 3 if l == 0 => (3, get(more(c), 3, h)), _ => return NO };
        if s.odd(e) || u && op != 9 { return NO; }
        let r = make(s.len(e), e, |k| { let x = get(a, e, k); match op { 1 => fp::fused(c, e, get(old, e, k), x, y), 5 => fp::fused(c, e, get(old, e, k), x ^ sign(e), y), _ => fp::two(c, if u { 8 } else { 2 }, e, x, y) } });
        c.v[d] = r;
        return Ok(());
    }
    if s.one && !(matches!(op, 3 | 7 | 11) && !u || op == 12 && !u || op == 13 || op == 15 && u) { return NO; }
    // `fcmla`: numeri complessi.
    if u && matches!(op, 1 | 3 | 5 | 7) {
        let (e, at) = match size { 1 if h == 0 || s.q == 1 => (1, h << 1 | l), 2 if l == 0 && s.q == 1 => (2, h), _ => return NO };
        let b = more(c);
        let r = turn(c, s, e, op >> 1, a, |_, k| get(b, e, 2 * at + k), old);
        c.v[d] = r;
        return Ok(());
    }
    // `sdot`, `udot`, `usdot`, `sudot`; `fmlal`.
    if op == 14 && size == 2 || op == 15 && !u && size & 1 == 0 {
        let b = get(more(c), 2, h << 1 | l) as u128;
        let (ua, ub) = if op == 14 { (u, u) } else { (size == 2, size == 0) };
        c.v[d] = make(s.len(2), 2, |k| dot(a, b, k, 0, ua, ub, get(old, 2, k)));
        return Ok(());
    }
    if size == 2 && matches!((u, op), (false, 0 | 4) | (true, 8 | 12)) {
        let y = few(hlm);
        let high = if u { s.len(2) } else { 0 };
        c.v[d] = make(s.len(2), 2, |k| long(c, get(old, 2, k), get(a, 1, k + high), y, op & 4 != 0));
        return Ok(());
    }
    let (e, b) = match size { 1 => (1, few(hlm)), 2 => (2, get(more(c), 2, h << 1 | l)), _ => return NO };
    let n = s.len(e);
    let y = if u && matches!(op, 2 | 6 | 10) { b as i128 } else { sext(b, 8 << e) as i64 as i128 };
    if matches!(op, 2 | 3 | 6 | 7 | 10 | 11) {
        if op & 1 != 0 && u { return NO; }
        let n = if s.one { 1 } else { 8 >> e };
        let up = if s.one { 0 } else { s.q * n };
        let p = |k: u32| num(a, e, k + up, u) * y;
        let z = |k: u32| signed(old, e + 1, k) as i128;
        let t = |k: u32| fit(2 * p(k), e + 1, false) as i64 as i128;
        c.v[d] = make(n, e + 1, |k| match op { 2 => (z(k) + p(k)) as u64, 6 => (z(k) - p(k)) as u64, 10 => p(k) as u64, 3 => fit(z(k) + t(k), e + 1, false), 7 => fit(z(k) - t(k), e + 1, false), _ => t(k) as u64 });
        return Ok(());
    }
    let x = |k: u32| signed(a, e, k) as i128;
    let z = |k: u32| signed(old, e, k) as i128;
    c.v[d] = make(n, e, |k| match (op, u) {
        (8, false) => (x(k) * y) as u64,
        (0, true) => (z(k) + x(k) * y) as u64,
        (4, true) => (z(k) - x(k) * y) as u64,
        (12, false) => high(x(k), y, e, false, 0),
        (13, false) => high(x(k), y, e, true, 0),
        (13, true) => high(x(k), y, e, true, z(k)),
        _ => high(-x(k), y, e, true, z(k)),
    });
    if !matches!((op, u), (8 | 12 | 13, false) | (0 | 4 | 13 | 15, true)) { c.v[d] = old; return NO; }
    Ok(())
}

/// Quattro prodotti di byte sommati in una parola.
fn dot(a: u128, b: u128, k: u32, bk: u32, ua: bool, ub: bool, z: u64) -> u64 {
    (0..4).fold(z, |z, j| z.wrapping_add((num(a, 0, 4 * k + j, ua) * num(b, 0, 4 * bk + j, ub)) as u64))
}
/// `fcmla`: metà di un prodotto fra numeri complessi, girato di `rot` quarti.
fn turn(c: &Cpu, s: Shape, e: u32, rot: u32, a: u128, b: impl Fn(u32, u32) -> u64, old: u128) -> u128 {
    make(s.len(e), e, |k| {
        let base = k & !1;
        let x = get(a, e, base + (rot & 1));
        let y = b(base, (k & 1) ^ (rot & 1));
        let minus = match rot { 0 => false, 1 => k & 1 == 0, 2 => true, _ => k & 1 != 0 };
        fp::fused(c, e, get(old, e, k), x, if minus { y ^ sign(e) } else { y })
    })
}

/// Le aggiunte: `sqrdmlah`, `sdot`, `smmla`, `fcmla`, `fcadd`.
fn extra(c: &mut Cpu, s: Shape, op: u32, a: u128, b: u128, d: usize) -> Step {
    let (e, u, old) = (s.size, s.u, c.v[d]);
    c.v[d] = match (op, u) {
        (0 | 1, true) if e == 1 || e == 2 => make(s.len(e), e, |k| {
            let x = signed(a, e, k) as i128;
            high(if op == 0 { x } else { -x }, signed(b, e, k) as i128, e, true, signed(old, e, k) as i128)
        }),
        _ if s.one => return NO,
        (2, _) if e == 2 => make(s.len(2), 2, |k| dot(a, b, k, k, u, u, get(old, 2, k))),
        (3, false) if e == 2 => make(s.len(2), 2, |k| dot(a, b, k, k, true, false, get(old, 2, k))),
        (4, _) | (5, false) if e == 2 && s.q == 1 => make(4, 2, |k| {
            let (ua, ub) = (u || op == 5, u);
            (0..8).fold(get(old, 2, k), |z, j| z.wrapping_add((num(a, 0, 8 * (k / 2) + j, ua) * num(b, 0, 8 * (k % 2) + j, ub)) as u64))
        }),
        (8..=11, true) if e > 0 && !s.odd(e) => turn(c, s, e, op & 3, a, |base, k| get(b, e, base + k), old),
        (12 | 14, true) if e > 0 && !s.odd(e) => make(s.len(e), e, |k| {
            let y = get(b, e, k ^ 1);
            fp::two(c, 0, e, get(a, e, k), if (k & 1 == 0) == (op == 12) { y ^ sign(e) } else { y })
        }),
        _ => return NO,
    };
    Ok(())
}
