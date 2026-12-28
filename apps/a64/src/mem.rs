//! Letture e scritture in memoria, comprese quelle che più thread si contendono.
use crate::int::extend;
use crate::{bits, sext, Cpu, Step, Stop};
use core::sync::atomic::{fence, AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering::SeqCst};

const NO: Step = Err(Stop::Undefined);

/// Legge o scrive 2^s byte.
pub unsafe fn load(a: u64, s: u32) -> u128 {
    match s {
        0 => (a as *const u8).read_volatile() as u128,
        1 => (a as *const u16).read_unaligned() as u128,
        2 => (a as *const u32).read_unaligned() as u128,
        3 => (a as *const u64).read_unaligned() as u128,
        _ => (a as *const u128).read_unaligned(),
    }
}
pub unsafe fn store(a: u64, s: u32, v: u128) {
    match s {
        0 => (a as *mut u8).write_volatile(v as u8),
        1 => (a as *mut u16).write_unaligned(v as u16),
        2 => (a as *mut u32).write_unaligned(v as u32),
        3 => (a as *mut u64).write_unaligned(v as u64),
        _ => (a as *mut u128).write_unaligned(v),
    }
}
/// Se lì c'è `old` ci mette `new`; dice che cosa c'era.
unsafe fn swap_if(a: u64, s: u32, old: u128, new: u128) -> u128 {
    macro_rules! one { ($t:ident, $u:ty) => { match (*(a as *const $t)).compare_exchange(old as $u, new as $u, SeqCst, SeqCst) { Ok(v) | Err(v) => v as u128 } }; }
    match s {
        0 => one!(AtomicU8, u8),
        1 => one!(AtomicU16, u16),
        2 => one!(AtomicU32, u32),
        3 => one!(AtomicU64, u64),
        _ => {
            let (mut lo, mut hi) = (old as u64, (old >> 64) as u64);
            // `rbx` è del compilatore: lo si presta e lo si rimette.
            core::arch::asm!("xchg {b}, rbx", "lock cmpxchg16b [{a}]", "mov rbx, {b}", a = in(reg) a, b = inout(reg) new as u64 => _, in("rcx") (new >> 64) as u64, inout("rax") lo, inout("rdx") hi);
            lo as u128 | (hi as u128) << 64
        }
    }
}
unsafe fn change(a: u64, s: u32, f: impl Fn(u64) -> u64) -> u64 {
    let mut was = load(a, s);
    loop {
        let now = swap_if(a, s, was, f(was as u64) as u128 & (u128::MAX >> (128 - (8 << s))));
        if now == was { return now as u64; }
        was = now;
    }
}

pub unsafe fn access(c: &mut Cpu, i: u32) -> Step {
    let (size, t, n) = (i >> 30, bits(i, 0, 5), bits(i, 5, 5));
    let fp = i >> 26 & 1 != 0;
    match (i >> 27 & 7, i >> 24 & 3) {
        (1, 0) if !fp => shared(c, i, size, t, n),
        (1, s) if fp && size & 2 == 0 && s < 2 => blocks(c, i, size, t, n),
        // Un valore vicino al codice.
        (3, 0) => {
            let a = c.pc.wrapping_sub(4).wrapping_add(sext(bits(i, 5, 19) as u64, 19) << 2);
            match (fp, size) {
                (true, 0..=2) => c.v[t as usize] = load(a, 2 + size),
                (false, 0 | 1) => c.set(t, true, load(a, 2 + size) as u64),
                (false, 2) => c.set(t, true, sext(load(a, 2) as u64, 32)),
                (false, _) => {}
                _ => return NO,
            }
            Ok(())
        }
        // `ldapur`, `stlur`.
        (3, 1) if !fp && i & 0x20_0C00 == 0 => {
            if i >> 22 & 3 == 0 { fence(SeqCst); }
            let r = one(c, false, size, bits(i, 22, 2), t, c.x[n as usize].wrapping_add(sext(bits(i, 12, 9) as u64, 9)));
            if i >> 22 & 3 == 0 { fence(SeqCst); }
            r
        }
        (5, h) => pair(c, i, size, t, n, (h << 1 | i >> 23 & 1) & 3, fp),
        (7, 1) => {
            let (op, k) = (bits(i, 22, 2), bits(i, 10, 12) as u64);
            let s = if fp { (op & 2) << 1 | size } else { size };
            if s > 4 { return NO; }
            one(c, fp, size, op, t, c.x[n as usize].wrapping_add(k << s))
        }
        (7, 0) => {
            let op = bits(i, 22, 2);
            let s = if fp { (op & 2) << 1 | size } else { size };
            if s > 4 { return NO; }
            let base = c.x[n as usize];
            if i >> 21 & 1 == 0 {
                let (off, how) = (sext(bits(i, 12, 9) as u64, 9), i >> 10 & 3);
                if how == 2 && fp || how & 1 != 0 && !fp && size == 3 && op == 2 { return NO; }
                let to = base.wrapping_add(off);
                one(c, fp, size, op, t, if how == 1 { base } else { to })?;
                if how & 1 != 0 { c.x[n as usize] = to; }
                return Ok(());
            }
            match i >> 10 & 3 {
                0 if !fp => atomic(c, i, size, t, n),
                2 => {
                    let how = bits(i, 13, 3);
                    if how & 2 == 0 { return NO; }
                    one(c, fp, size, op, t, base.wrapping_add(extend(c.r(bits(i, 16, 5)), how, if i >> 12 & 1 != 0 { s } else { 0 })))
                }
                _ => NO,
            }
        }
        _ => NO,
    }
}

/// Un registro solo: `op` dice se scrivere, leggere, o leggere col segno in 64 o in 32 bit.
unsafe fn one(c: &mut Cpu, fp: bool, size: u32, op: u32, t: u32, a: u64) -> Step {
    if fp {
        let s = (op & 2) << 1 | size;
        if op & 1 != 0 { c.v[t as usize] = load(a, s); } else { store(a, s, c.v[t as usize]); }
        return Ok(());
    }
    match (op, size) {
        (0, _) => store(a, size, c.r(t) as u128),
        (1, _) => c.set(t, true, load(a, size) as u64),
        // `prfm`: un consiglio al processore.
        (2, 3) => {}
        (2, _) => c.set(t, true, sext(load(a, size) as u64, 8 << size)),
        (_, 0 | 1) => c.set(t, false, sext(load(a, size) as u64, 8 << size)),
        _ => return NO,
    }
    Ok(())
}

unsafe fn pair(c: &mut Cpu, i: u32, size: u32, t: u32, n: u32, how: u32, fp: bool) -> Step {
    let (get, u) = (i >> 22 & 1 != 0, bits(i, 10, 5));
    if size == 3 || !fp && size == 1 && (!get || how == 0) { return NO; }
    let s = if fp { 2 + size } else { 2 + (size >> 1) };
    let base = c.x[n as usize];
    let to = base.wrapping_add(sext(bits(i, 15, 7) as u64, 7) << s);
    let a = if how == 1 { base } else { to };
    let b = a.wrapping_add(1 << s);
    if get {
        let (x, y) = (load(a, s), load(b, s));
        if fp {
            c.v[t as usize] = x;
            c.v[u as usize] = y;
        } else {
            let f = |v: u128| if size == 1 { sext(v as u64, 32) } else { v as u64 };
            c.set(t, true, f(x));
            c.set(u, true, f(y));
        }
    } else if fp {
        store(a, s, c.v[t as usize]);
        store(b, s, c.v[u as usize]);
    } else {
        store(a, s, c.r(t) as u128);
        store(b, s, c.r(u) as u128);
    }
    if how & 1 != 0 { c.x[n as usize] = to; }
    Ok(())
}

/// Letture e scritture esclusive, ordinate, e «cambia se è ancora così».
unsafe fn shared(c: &mut Cpu, i: u32, size: u32, t: u32, n: u32) -> Step {
    let (m, u) = (bits(i, 16, 5), bits(i, 10, 5));
    let a = c.x[n as usize];
    let get = i >> 22 & 1 != 0;
    let two = |c: &Cpu, r: u32, s: u32| if s == 2 { c.r(r) as u32 as u128 | (c.r(r + 1) as u32 as u128) << 32 } else { c.r(r) as u128 | (c.r(r + 1) as u128) << 64 };
    match (i >> 23 & 1, i >> 21 & 1) {
        (0, p) if p == 0 || size & 2 != 0 => {
            let s = size + p;
            if get {
                let v = load(a, s);
                c.hold = (a, v);
                if p == 0 { c.set(t, true, v as u64); } else if s == 3 { c.set(t, true, v as u32 as u64); c.set(u, true, v as u64 >> 32); } else { c.set(t, true, v as u64); c.set(u, true, (v >> 64) as u64); }
            } else {
                let new = if p == 0 { c.r(t) as u128 } else if s == 3 { c.r(t) as u32 as u128 | (c.r(u) as u32 as u128) << 32 } else { c.r(t) as u128 | (c.r(u) as u128) << 64 };
                let old = c.hold.1 & (u128::MAX >> (128 - (8 << s)));
                let ok = c.hold.0 == a && swap_if(a, s, old, new) == old;
                c.hold.0 = 0;
                c.set(m, true, !ok as u64);
            }
        }
        // `casp`.
        (0, _) if u == 31 && (m | t) & 1 == 0 => {
            let s = 2 + size;
            let v = swap_if(a, s + 1, two(c, m, s), two(c, t, s));
            if s == 2 { c.set(m, true, v as u32 as u64); c.set(m + 1, true, v as u64 >> 32); } else { c.set(m, true, v as u64); c.set(m + 1, true, (v >> 64) as u64); }
        }
        (1, 0) => if get { c.set(t, true, load(a, size) as u64); } else { store(a, size, c.r(t) as u128); fence(SeqCst); },
        (1, _) if u == 31 => { let v = swap_if(a, size, c.r(m) as u128, c.r(t) as u128); c.set(m, true, v as u64); }
        _ => return NO,
    }
    Ok(())
}

unsafe fn atomic(c: &mut Cpu, i: u32, size: u32, t: u32, n: u32) -> Step {
    let (a, v, op) = (c.x[n as usize], c.r(bits(i, 16, 5)), bits(i, 12, 4));
    if op == 12 && i >> 22 & 3 == 2 && bits(i, 16, 5) == 31 { c.set(t, true, load(a, size) as u64); return Ok(()); }
    if op > 8 { return NO; }
    let k = 8 << size;
    let s = |v: u64| sext(v, k) as i64;
    let m = v & (u64::MAX >> (64 - k));
    let was = change(a, size, |x| match op {
        0 => x.wrapping_add(v),
        1 => x & !v,
        2 => x ^ v,
        3 => x | v,
        4 => if s(x) >= s(v) { x } else { v },
        5 => if s(x) <= s(v) { x } else { v },
        6 => x.max(m),
        7 => x.min(m),
        _ => v,
    });
    c.set(t, true, was);
    Ok(())
}

/// `ld1`…`ld4`, `st1`…`st4`: registri interi, un elemento per registro, o lo stesso in tutti i posti.
unsafe fn blocks(c: &mut Cpu, i: u32, q: u32, t: u32, n: u32) -> Step {
    let (get, post, m, op, s) = (i >> 22 & 1 != 0, i >> 23 & 1 != 0, bits(i, 16, 5), bits(i, 12, 4), bits(i, 10, 2));
    let base = c.x[n as usize];
    let mut a = base;
    let reg = |k: u32| (t + k) as usize % 32;
    let part = |v: &mut u128, k: u32, s: u32, a: u64, get: bool| {
        let (by, m) = (k * (8 << s), u128::MAX >> (128 - (8 << s)));
        if get { *v = *v & !(m << by) | load(a, s) << by; } else { store(a, s, *v >> by & m); }
    };
    if i >> 24 & 1 == 0 {
        if i >> 21 & 1 != 0 || !post && m != 0 { return NO; }
        let (regs, mix) = match op { 0 => (4, 4), 2 => (4, 1), 4 => (3, 3), 6 => (3, 1), 7 => (1, 1), 8 => (2, 2), 10 => (2, 1), _ => return NO };
        if mix > 1 && s == 3 && q == 0 { return NO; }
        let lanes = (8 << q) >> s;
        if get { for r in 0..regs { c.v[reg(r)] = 0; } }
        for r in 0..regs / mix {
            for k in 0..lanes {
                for e in 0..mix {
                    part(&mut c.v[reg(r + e)], k, s, a, get);
                    a = a.wrapping_add(1 << s);
                }
            }
        }
    } else {
        let many = ((op >> 1 & 1) << 1 | i >> 21 & 1) + 1;
        let index = q << 3 | (op & 1) << 2 | s;
        if !post && m != 0 { return NO; }
        let (s, k) = match op >> 2 {
            0 => (0, index),
            1 if s & 1 == 0 => (1, index >> 1),
            2 if s & 3 == 0 => (2, index >> 2),
            2 if s == 1 && op & 1 == 0 => (3, index >> 3),
            3 if get && op & 1 == 0 => {
                for r in 0..many {
                    let v = load(a, s);
                    c.v[reg(r)] = (0..(8 << q) >> s).fold(0, |x, k| x | v << (k * (8 << s)));
                    a = a.wrapping_add(1 << s);
                }
                if post { c.x[n as usize] = if m == 31 { a } else { base.wrapping_add(c.r(m)) }; }
                return Ok(());
            }
            _ => return NO,
        };
        for r in 0..many {
            part(&mut c.v[reg(r)], k, s, a, get);
            a = a.wrapping_add(1 << s);
        }
    }
    if post { c.x[n as usize] = if m == 31 { a } else { base.wrapping_add(c.r(m)) }; }
    Ok(())
}
