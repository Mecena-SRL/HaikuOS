//! Conti sugli interi, salti, registri di sistema.
use crate::{bits, sext, Cpu, Step, Stop, C, N, V, Z};

const NO: Step = Err(Stop::Undefined);

/// a + b + riporto, e i segni N Z C V.
pub fn add(a: u64, b: u64, carry: bool, wide: bool) -> (u64, u64) {
    let (a, b, top) = if wide { (a, b, 63) } else { (a as u32 as u64, b as u32 as u64, 31) };
    let s = a as u128 + b as u128 + carry as u128;
    let r = if wide { s as u64 } else { s as u32 as u64 };
    let mut f = if s >> (top + 1) != 0 { C } else { 0 };
    if r >> top != 0 { f |= N; }
    if r == 0 { f |= Z; }
    if (a ^ r) & (b ^ r) & 1 << top != 0 { f |= V; }
    (r, f)
}
fn logic(r: u64, wide: bool) -> u64 {
    let r = if wide { r } else { (r as u32 as i32) as u64 };
    if r == 0 { Z } else if r >> 63 != 0 { N } else { 0 }
}
/// La maschera delle istruzioni logiche con un numero dentro: un pezzo di uni, girato e ripetuto. E la maschera di `bfm`.
pub fn mask(n: u32, imms: u32, immr: u32, whole: bool) -> Option<(u64, u64)> {
    let len = 31u32.checked_sub((n << 6 | !imms & 63).leading_zeros())?;
    if len == 0 { return None; }
    let size = 1 << len;
    let (s, r) = (imms & (size - 1), immr & (size - 1));
    if whole && s == size - 1 { return None; }
    let ones = |k: u32| if k >= 64 { !0 } else { (1u64 << k) - 1 };
    let fill = |v: u64| (0..64 / size).fold(0, |a, k| a | v << (k * size));
    let e = ones(s + 1);
    let w = if r == 0 { e } else { (e >> r | e << (size - r)) & ones(size) };
    Some((fill(w), fill(ones((s.wrapping_sub(r) & (size - 1)) + 1))))
}
pub fn shift(v: u64, kind: u32, by: u32, wide: bool) -> u64 {
    if wide {
        match kind { 0 => v << by, 1 => v >> by, 2 => (v as i64 >> by) as u64, _ => v.rotate_right(by) }
    } else {
        let v = v as u32;
        (match kind { 0 => v << by, 1 => v >> by, 2 => (v as i32 >> by) as u32, _ => v.rotate_right(by) }) as u64
    }
}
/// Un registro allargato (`uxtb`…`sxtx`) e spostato.
pub fn extend(v: u64, how: u32, by: u32) -> u64 {
    let n = 8 << (how & 3);
    (if how & 4 != 0 { sext(v, n) } else if n == 64 { v } else { v & ((1 << n) - 1) }) << by
}

pub fn immediate(c: &mut Cpu, i: u32) -> Step {
    let (wide, d, n) = (i >> 31 != 0, bits(i, 0, 5), bits(i, 5, 5));
    match i >> 23 & 7 {
        0 | 1 => {
            let off = sext((bits(i, 5, 19) << 2 | bits(i, 29, 2)) as u64, 21);
            let at = c.pc.wrapping_sub(4);
            c.set(d, true, if wide { (at & !4095).wrapping_add(off << 12) } else { at.wrapping_add(off) });
        }
        2 => {
            let b = (bits(i, 10, 12) as u64) << (12 * bits(i, 22, 1));
            let (r, f) = if i >> 30 & 1 != 0 { add(c.x[n as usize], !b, true, wide) } else { add(c.x[n as usize], b, false, wide) };
            if i >> 29 & 1 != 0 { c.flags = f; c.set(d, wide, r); } else { c.x[d as usize] = r; }
        }
        4 => {
            let (k, imms) = (bits(i, 22, 1), bits(i, 10, 6));
            if !wide && k != 0 { return NO; }
            let Some((m, _)) = mask(k, imms, bits(i, 16, 6), true) else { return NO };
            let a = c.r(n);
            let r = match bits(i, 29, 2) { 1 => a | m, 2 => a ^ m, _ => a & m };
            let r = if wide { r } else { r as u32 as u64 };
            if bits(i, 29, 2) == 3 { c.flags = logic(r, wide); c.set(d, wide, r); } else { c.x[d as usize] = r; }
        }
        5 => {
            let (by, v) = (16 * bits(i, 21, 2), bits(i, 5, 16) as u64);
            if !wide && by > 16 { return NO; }
            let r = match bits(i, 29, 2) { 0 => !(v << by), 2 => v << by, 3 => c.r(d) & !(0xFFFF << by) | v << by, _ => return NO };
            c.set(d, wide, r);
        }
        6 => {
            let (k, r, s) = (bits(i, 22, 1), bits(i, 16, 6), bits(i, 10, 6));
            if (k != 0) != wide || !wide && (r | s) > 31 { return NO; }
            let Some((w, t)) = mask(k, s, r, false) else { return NO };
            let a = c.r(n);
            let bot = shift(a, 3, r, wide) & w;
            let top = |v: u64| if a >> s & 1 != 0 { v } else { 0 };
            let v = match bits(i, 29, 2) { 0 => top(!t) | bot & t, 1 => c.r(d) & !(w & t) | bot & t, 2 => bot & t, _ => return NO };
            c.set(d, wide, v);
        }
        7 => {
            let s = bits(i, 10, 6);
            if bits(i, 29, 2) != 0 || bits(i, 21, 1) != 0 || (bits(i, 22, 1) != 0) != wide || !wide && s > 31 { return NO; }
            let (a, b) = (c.r(n), c.r(bits(i, 16, 5)));
            c.set(d, wide, if wide { ((a as u128) << 64 | b as u128) >> s } else { ((a as u32 as u64) << 32 | b as u32 as u64) as u128 >> s } as u64);
        }
        _ => return NO,
    }
    Ok(())
}

pub fn register(c: &mut Cpu, i: u32) -> Step {
    let (wide, d, n, m) = (i >> 31 != 0, bits(i, 0, 5), bits(i, 5, 5), bits(i, 16, 5));
    let (minus, keep) = (i >> 30 & 1 != 0, i >> 29 & 1 != 0);
    let (a, mut b) = (c.r(n), c.r(m));
    if i >> 28 & 1 == 0 {
        let (kind, by) = (bits(i, 22, 2), bits(i, 10, 6));
        if i >> 24 & 1 == 0 {
            if !wide && by > 31 { return NO; }
            b = shift(b, kind, by, wide);
            if i >> 21 & 1 != 0 { b = !b; }
            let r = match bits(i, 29, 2) { 1 => a | b, 2 => a ^ b, _ => a & b };
            if bits(i, 29, 2) == 3 { c.flags = logic(r, wide); }
            c.set(d, wide, r);
            return Ok(());
        }
        let long = i >> 21 & 1 != 0;
        let a = if long { c.x[n as usize] } else { a };
        if long {
            if kind != 0 || by & 7 > 4 { return NO; }
            b = extend(b, by >> 3, by & 7);
        } else {
            if kind == 3 || !wide && by > 31 { return NO; }
            b = shift(b, kind, by, wide);
        }
        let (r, f) = if minus { add(a, !b, true, wide) } else { add(a, b, false, wide) };
        if keep { c.flags = f; }
        if long && !keep { c.x[d as usize] = r; } else { c.set(d, wide, r); }
        return Ok(());
    }
    let op = bits(i, 10, 6);
    match i >> 21 & 15 {
        0 if op == 0 => {
            let (r, f) = add(a, if minus { !b } else { b }, c.flags & C != 0, wide);
            if keep { c.flags = f; }
            c.set(d, wide, r);
        }
        // `rmif`, `setf8`, `setf16`.
        0 if keep && wide && !minus && op & 31 == 1 && i & 16 == 0 => {
            let (v, k) = (a.rotate_right(i >> 15 & 63) as u32 & 15, i & 15);
            let f = c.nzcv();
            c.set_nzcv(f & !k | v & k);
        }
        0 if keep && !wide && !minus && op & 15 == 2 && m == 0 && i & 31 == 13 => {
            let top = if op & 16 != 0 { 15 } else { 7 };
            c.flags = c.flags & C | if a >> top & 1 != 0 { N } else { 0 } | if a << (63 - top) == 0 { Z } else { 0 } | if (a >> top ^ a >> (top + 1)) & 1 != 0 { V } else { 0 };
        }
        2 if keep && i & 0x410 == 0 => {
            if !c.cond(bits(i, 12, 4)) { c.set_nzcv(i & 15); return Ok(()); }
            if i >> 11 & 1 != 0 { b = m as u64; }
            c.flags = if minus { add(a, !b, true, wide) } else { add(a, b, false, wide) }.1;
        }
        4 if !keep && i >> 11 & 1 == 0 => {
            let r = if c.cond(bits(i, 12, 4)) { a } else {
                let b = if minus { !b } else { b };
                b.wrapping_add((i >> 10 & 1) as u64)
            };
            c.set(d, wide, r);
        }
        6 if !keep && !minus => {
            let by = b as u32 & if wide { 63 } else { 31 };
            let (x, y) = (a as u32, b as u32);
            let r = match op {
                2 => if wide { a.checked_div(b).unwrap_or(0) } else { x.checked_div(y).unwrap_or(0) as u64 },
                3 => if wide { if b == 0 { 0 } else { (a as i64).wrapping_div(b as i64) as u64 } } else if y == 0 { 0 } else { (x as i32).wrapping_div(y as i32) as u64 },
                8..=11 => shift(a, op - 8, by, wide),
                12 if wide => return NO,
                16..=23 => {
                    if (op & 3 == 3) != wide { return NO; }
                    let p = if op & 4 != 0 { 0x82F6_3B78 } else { 0xEDB8_8320u32 };
                    (0..8 << (op & 3)).fold(x, |r, k| { let r = r ^ (b >> k) as u32 & 1; r >> 1 ^ if r & 1 != 0 { p } else { 0 } }) as u64
                }
                _ => return NO,
            };
            c.set(d, wide, r);
        }
        6 if !keep => {
            let x = a as u32;
            let r = match (m, op) {
                (0, 0) => if wide { a.reverse_bits() } else { x.reverse_bits() as u64 },
                (0, 1) => (a & 0x00FF_00FF_00FF_00FF) << 8 | a >> 8 & 0x00FF_00FF_00FF_00FF,
                (0, 2) => if wide { a.swap_bytes().rotate_right(32) } else { x.swap_bytes() as u64 },
                (0, 3) if wide => a.swap_bytes(),
                (0, 4) => (if wide { a.leading_zeros() } else { x.leading_zeros() }) as u64,
                (0, 5) => (if wide { (a ^ (a as i64 >> 63) as u64).leading_zeros() } else { (x ^ (x as i32 >> 31) as u32).leading_zeros() } - 1) as u64,
                // Le firme sui puntatori: un programma `arm64` le trova spente, e il puntatore resta com'è.
                (1, 0..=17) if wide => c.r(d),
                _ => return NO,
            };
            c.set(d, wide, r);
        }
        8..=15 if !minus && !keep => {
            let e = c.r(bits(i, 10, 5));
            let less = i >> 15 & 1 != 0;
            let sum = |p: u64| if less { e.wrapping_sub(p) } else { e.wrapping_add(p) };
            let r = match (i >> 21 & 7, wide) {
                (0, _) => sum(a.wrapping_mul(b)),
                (1, true) => sum((a as i32 as i64 * b as i32 as i64) as u64),
                (2, true) if !less => (a as i64 as i128 * b as i64 as i128 >> 64) as u64,
                (5, true) => sum(a as u32 as u64 * b as u32 as u64),
                (6, true) if !less => (a as u128 * b as u128 >> 64) as u64,
                _ => return NO,
            };
            c.set(d, wide, r);
        }
        _ => return NO,
    }
    Ok(())
}

pub unsafe fn branch(c: &mut Cpu, i: u32) -> Step {
    let (at, t) = (c.pc.wrapping_sub(4), bits(i, 0, 5));
    let to = |n: u32, lo: u32| at.wrapping_add(sext(bits(i, lo, n) as u64, n) << 2);
    match i >> 29 {
        0 | 4 => {
            if i >> 31 != 0 { c.x[30] = c.pc; }
            c.pc = at.wrapping_add(sext((i & 0x3FF_FFFF) as u64, 26) << 2);
        }
        1 | 5 if i >> 25 & 1 == 0 => {
            let v = if i >> 31 != 0 { c.r(t) } else { c.r(t) as u32 as u64 };
            if (v == 0) != (i >> 24 & 1 != 0) { c.pc = to(19, 5); }
        }
        1 | 5 => {
            let k = i >> 31 << 5 | bits(i, 19, 5);
            if c.r(t) >> k & 1 == (i >> 24 & 1) as u64 { c.pc = to(14, 5); }
        }
        2 if i >> 24 & 3 == 0 => if i & 15 >= 14 || c.cond(i & 15) { c.pc = to(19, 5); },
        6 if i >> 25 & 1 != 0 => {
            // `br`, `blr`, `ret`, anche nella forma con la firma, che qui è spenta.
            let (op, k) = (i >> 21 & 15, bits(i, 10, 6));
            if bits(i, 16, 5) != 31 || !(k == 0 && i & 31 == 0 && op < 3 || k & !1 == 2 && matches!(op, 0 | 1 | 2 | 8 | 9)) { return NO; }
            let to = c.x[if op == 2 && k != 0 { 30 } else { bits(i, 5, 5) as usize }];
            if op & 7 == 1 { c.x[30] = c.pc; }
            c.pc = to;
        }
        6 if i >> 24 & 1 == 0 => return Err(match (i >> 21 & 7, i & 31) {
            (0, 1) => Stop::Svc(bits(i, 5, 16) as u16),
            (1, 0) => Stop::Brk(bits(i, 5, 16) as u16),
            _ => Stop::Undefined,
        }),
        6 => return system(c, i, t),
        _ => return NO,
    }
    Ok(())
}

/// Registri di sistema, a quindici bit: op0 (il basso), op1, CRn, CRm, op2.
const fn name(op1: u32, n: u32, m: u32, op2: u32) -> u32 { 1 << 14 | op1 << 11 | n << 7 | m << 3 | op2 }
const NZCV: u32 = name(3, 4, 2, 0);
const DIT: u32 = name(3, 4, 2, 5);
const FPCR: u32 = name(3, 4, 4, 0);
const FPSR: u32 = name(3, 4, 4, 1);

unsafe fn system(c: &mut Cpu, i: u32, t: u32) -> Step {
    let k = i >> 5 & 0x7FFF;
    match i >> 20 & 0xFFF {
        0xD53 => {
            let v = match k {
                NZCV => (c.nzcv() as u64) << 28,
                FPCR => c.fpcr,
                FPSR | DIT => 0,
                0x5E82 => c.tls[0],
                0x5E83 => c.tls[1],
                // Grandezza delle righe di memoria: 64 byte, come per `dc zva`.
                0x5807 => 4,
                0x5801 => 0x8444_C004,
                0x5F00 => 1_000_000_000,
                0x5F01 | 0x5F02 | 0x5F05 | 0x5F06 => (c.clock)(),
                _ => return NO,
            };
            c.set(t, true, v);
        }
        0xD51 => {
            let v = c.r(t);
            match k {
                NZCV => c.set_nzcv((v >> 28) as u32),
                FPCR => crate::fp::mode(c, v & 0x07C0_0000),
                FPSR | DIT => {}
                0x5E82 => c.tls[0] = v,
                _ => return NO,
            }
        }
        0xD50 => match (k >> 11 & 7 | (k >> 14) << 3, k >> 7 & 15) {
            // Suggerimenti: non cambiano niente.
            (3, 2) if t == 31 => {}
            // `clrex`, barriere. Intel riordina solo una scrittura con le letture dopo.
            (3, 3) if t == 31 => match k & 7 { 2 => c.hold.0 = 0, 1 | 3 => return NO, _ => core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst) },
            (0, 4) if t == 31 && k & 0x78 == 0 => match k & 7 {
                0 => c.flags ^= C,
                // `xaflag`, `axflag`: i segni di un confronto fra decimali, nei due modi di scriverli.
                1 => { let (z, k) = (c.flags & Z != 0, c.flags & C != 0); c.flags = if !k && !z { N } else { 0 } | if z && k { Z } else { 0 } | if k || z { C } else { 0 } | if !k && z { V } else { 0 }; }
                2 => { let (z, k, v) = (c.flags & Z != 0, c.flags & C != 0, c.flags & V != 0); c.flags = if z || v { Z } else { 0 } | if k && !v { C } else { 0 }; }
                _ => return NO,
            },
            (3, 4) if t == 31 => {}
            // `dc zva` azzera una riga; le altre cure della memoria non servono, tranne `ic ivau` che riguarda `jit`.
            (11, 7) => if k & 0x7FF == 0x3A1 { core::ptr::write_bytes((c.r(t) & !63) as *mut u8, 0, 64); },
            _ => return NO,
        },
        _ => return NO,
    }
    Ok(())
}
