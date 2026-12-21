//! Backend CPU: interprete della lingua. È il riferimento per gli altri backend e il ripiego
//! quando non c'è una GPU. Un filo alla volta, budget di operazioni per filo.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::{Code, Error, Op, Program, BUFS, DEPTH, REGS};

/// Operazioni massime per filo: un ciclo senza uscita non blocca il sistema.
pub const BUDGET: u32 = 1 << 24;

/// Esegue `threads` fili (arrotondati per eccesso al blocco) con i parametri e i buffer dati.
pub fn run<const N: usize>(p: &Program<N>, params: &[u32], bufs: &mut [&mut [u32]], threads: u32) -> Result<(), Error> {
    let mut b: [&[AtomicU32]; BUFS] = [&[]; BUFS];
    for (b, s) in b.iter_mut().zip(bufs) {
        // SAFETY: `AtomicU32` ha la forma di `u32` e il prestito resta esclusivo per tutta la chiamata.
        *b = unsafe { &*(&mut **s as *mut [u32] as *const [AtomicU32]) };
    }
    range(p.code()?, params, &b, 0, threads)
}

/// Esegue i fili `first .. first + threads`, arrotondati per eccesso al blocco. I buffer sono
/// atomici: più core possono fare tratti diversi dello stesso lancio.
pub fn range(p: Code<'_>, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
    let ops = p.ops;
    // Fine del ciclo o della condizione aperta in `i`.
    let end = |i: usize| {
        let mut d = 0;
        for (k, op) in ops.iter().enumerate().skip(i) {
            match op {
                Op::Loop | Op::If(_) => d += 1,
                Op::EndLoop | Op::EndIf => d -= 1,
                _ => {}
            }
            if d == 0 {
                return k;
            }
        }
        ops.len()
    };
    let total = threads.checked_next_multiple_of(p.block).ok_or(Error::TooBig)?;
    for gid in 0..total {
        let mut r = [0u32; REGS];
        let mut loops = [0usize; DEPTH]; // inizio dei cicli aperti
        let mut nl = 0;
        let (mut pc, mut budget) = (0, BUDGET);
        while pc < ops.len() {
            budget = budget.checked_sub(1).ok_or(Error::Budget)?;
            let g = |x: crate::R| r[x.0 as usize];
            let v = match ops[pc] {
                Op::Const(_, v) => v,
                Op::Param(_, i) => params.get(i as usize).copied().unwrap_or(0),
                Op::Gid(_) => first.wrapping_add(gid),
                Op::Mov(_, a) => g(a),
                Op::Add(_, a, b) => g(a).wrapping_add(g(b)),
                Op::FAdd(_, a, b) => (f32::from_bits(g(a)) + f32::from_bits(g(b))).to_bits(),
                Op::FMul(_, a, b) => (f32::from_bits(g(a)) * f32::from_bits(g(b))).to_bits(),
                Op::Sub(_, a, b) => g(a).wrapping_sub(g(b)),
                Op::Mul(_, a, b) => g(a).wrapping_mul(g(b)),
                Op::MulHi(_, a, b) => ((g(a) as u64 * g(b) as u64) >> 32) as u32,
                Op::Mad(_, a, b, c) => g(a).wrapping_mul(g(b)).wrapping_add(g(c)),
                Op::And(_, a, b) => g(a) & g(b),
                Op::Or(_, a, b) => g(a) | g(b),
                Op::Xor(_, a, b) => g(a) ^ g(b),
                Op::Shl(_, a, b) => g(a) << (g(b) & 31),
                Op::Shr(_, a, b) => g(a) >> (g(b) & 31),
                Op::Lt(_, a, b) => if g(a) < g(b) { !0 } else { 0 },
                Op::Ge(_, a, b) => if g(a) >= g(b) { !0 } else { 0 },
                Op::Div(_, a, b) => g(a).checked_div(g(b)).unwrap_or(!0),
                Op::IDiv(_, a, b) => if g(b) == 0 { !0 } else { (g(a) as i32).wrapping_div(g(b) as i32) as u32 },
                Op::ILt(_, a, b) => if (g(a) as i32) < g(b) as i32 { !0 } else { 0 },
                Op::IGe(_, a, b) => if g(a) as i32 >= g(b) as i32 { !0 } else { 0 },
                Op::IMin(_, a, b) => (g(a) as i32).min(g(b) as i32) as u32,
                Op::IMax(_, a, b) => (g(a) as i32).max(g(b) as i32) as u32,
                Op::Load(_, b, a) => word(bufs, b, g(a))?.load(Relaxed),
                Op::Store(b, a, v) => {
                    word(bufs, b, g(a))?.store(g(v), Relaxed);
                    pc += 1;
                    continue;
                }
                Op::Loop => {
                    loops[nl] = pc;
                    nl += 1;
                    pc += 1;
                    continue;
                }
                Op::EndLoop => {
                    pc = loops[nl - 1] + 1;
                    continue;
                }
                Op::BreakIf(c) => {
                    if g(c) != 0 {
                        nl -= 1;
                        pc = end(loops[nl]) + 1;
                    } else {
                        pc += 1;
                    }
                    continue;
                }
                Op::If(c) => {
                    pc = if g(c) != 0 { pc } else { end(pc) } + 1;
                    continue;
                }
                Op::EndIf => {
                    pc += 1;
                    continue;
                }
            };
            if let Op::Const(d, _) | Op::Param(d, _) | Op::Gid(d) | Op::Mov(d, _) | Op::Add(d, ..) | Op::Sub(d, ..)
            | Op::FAdd(d, ..) | Op::FMul(d, ..) | Op::Mul(d, ..) | Op::MulHi(d, ..) | Op::Mad(d, ..) | Op::And(d, ..) | Op::Or(d, ..) | Op::Xor(d, ..)
            | Op::Shl(d, ..) | Op::Shr(d, ..) | Op::Lt(d, ..) | Op::Ge(d, ..) | Op::Load(d, ..) | Op::Div(d, ..)
            | Op::IDiv(d, ..) | Op::ILt(d, ..) | Op::IGe(d, ..) | Op::IMin(d, ..) | Op::IMax(d, ..) = ops[pc]
            {
                r[d.0 as usize] = v;
            }
            pc += 1;
        }
    }
    Ok(())
}

fn word<'a>(bufs: &[&'a [AtomicU32]], b: u8, addr: u32) -> Result<&'a AtomicU32, Error> {
    if !addr.is_multiple_of(4) {
        return Err(Error::OutOfBounds);
    }
    bufs.get(b as usize).and_then(|s| s.get(addr as usize / 4)).ok_or(Error::OutOfBounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somma_dei_fili_e_condizioni() {
        // out[gid] = gid se pari, altrimenti 100 + somma 0..gid con un ciclo.
        let mut p = Program::<64>::new();
        p.block = 4;
        let gid = p.gid();
        let one = p.konst(1);
        let four = p.konst(4);
        let addr = p.mul(gid, four);
        let odd = p.and(gid, one);
        let zero = p.konst(0);
        let is_even = p.ge(zero, odd); // 0 >= odd ⇔ odd == 0
        p.begin_if(is_even);
        p.store(0, addr, gid);
        p.end_if();
        p.begin_if(odd);
        let acc = p.konst(100);
        let i = p.konst(0);
        p.begin_loop();
        let done = p.ge(i, gid);
        p.break_if(done);
        let s = p.add(acc, i);
        p.set(acc, s);
        let n = p.add(i, one);
        p.set(i, n);
        p.end_loop();
        p.store(0, addr, acc);
        p.end_if();
        let mut out = [0u32; 8];
        run(&p, &[], &mut [&mut out], 6).unwrap();
        assert_eq!(out, [0, 100, 2, 103, 4, 110, 6, 121]);
    }

    #[test]
    fn errori() {
        let mut p = Program::<8>::new();
        let a = p.konst(40);
        p.store(0, a, a);
        assert_eq!(run(&p, &[], &mut [&mut [0u32; 4]], 1), Err(Error::OutOfBounds));
        let mut p = Program::<8>::new();
        let a = p.konst(2);
        p.store(0, a, a);
        assert_eq!(run(&p, &[], &mut [&mut [0u32; 4]], 1), Err(Error::OutOfBounds));
        let mut p = Program::<8>::new();
        p.begin_loop();
        p.end_loop();
        assert_eq!(run(&p, &[], &mut [], 1), Err(Error::Budget));
    }

    #[test]
    fn parametri_e_aritmetica() {
        let mut p = Program::<32>::new();
        p.block = 1;
        let (a, b) = (p.param(0), p.param(1));
        let z = p.konst(0);
        let v = [p.sub(a, b), p.mul_hi(a, b), p.shr(a, b), p.shl(a, b), p.lt(a, b)];
        for (k, r) in v.into_iter().enumerate() {
            let at = p.konst(4 * k as u32);
            p.store(0, at, r);
        }
        let _ = z;
        let mut out = [0u32; 5];
        run(&p, &[3, 0xFFFF_FFFF], &mut [&mut out], 1).unwrap();
        assert_eq!(out, [4, 2, 3 >> 31, 3 << 31, !0]);
    }

    #[test]
    fn divisioni_e_segno() {
        let mut p = Program::<40>::new();
        p.block = 1;
        let (a, b, z) = (p.param(0), p.param(1), p.konst(0));
        let v = [p.div(a, b), p.idiv(a, b), p.ilt(a, b), p.ige(a, b), p.imin(a, b), p.imax(a, b), p.div(a, z), p.idiv(a, z)];
        for (k, r) in v.into_iter().enumerate() {
            let at = p.konst(4 * k as u32);
            p.store(0, at, r);
        }
        let mut out = [0u32; 8];
        run(&p, &[-7i32 as u32, 2], &mut [&mut out], 1).unwrap();
        assert_eq!(out, [(-7i32 as u32) / 2, -3i32 as u32, !0, 0, -7i32 as u32, 2, !0, !0]);
    }
}
