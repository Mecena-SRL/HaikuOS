//! Interprete della lingua. È il riferimento per gli altri backend e il ripiego quando non c'è
//! una GPU. Un filo alla volta, budget di operazioni per filo; con una barriera i fili del blocco
//! si alternano a ogni barriera.

use crate::{Code, Error, Mem, Op, Program, Sys, BUFS};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Operazioni massime per filo: un ciclo senza uscita non blocca il sistema.
pub const BUDGET: u32 = 1 << 24;

/// Esegue `threads` fili (arrotondati per eccesso al blocco) con i parametri e i buffer dati.
pub fn run<const N: usize>(p: &Program<N>, params: &[u32], bufs: &mut [&mut [u32]], threads: u32) -> Result<(), Error> {
    run_code(p.code()?, params, bufs, threads)
}

pub fn run_code(p: Code<'_>, params: &[u32], bufs: &mut [&mut [u32]], threads: u32) -> Result<(), Error> {
    let mut b: [&[AtomicU32]; BUFS] = [&[]; BUFS];
    b.iter_mut().zip(bufs).for_each(|(b, s)| *b = atoms(s));
    range(p, params, &b, 0, threads)
}

/// Le stesse parole, viste come le vogliono i lanci divisi tra più core.
pub fn atoms(s: &mut [u32]) -> &[AtomicU32] {
    // SAFETY: `AtomicU32` ha la forma di `u32`, e il prestito esclusivo dura quanto quello che esce.
    unsafe { &*(s as *mut [u32] as *const [AtomicU32]) }
}

/// Esegue i fili `first .. first + threads`, arrotondati per eccesso al blocco (`first` ne è
/// multiplo). I buffer sono atomici: più core possono fare tratti diversi dello stesso lancio.
pub fn range(p: Code<'_>, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
    let block = p.block();
    // Con una barriera i fili del blocco vanno avanti insieme, ognuno coi suoi registri.
    let lanes = if p.ops().contains(&Op::Barrier) { block } else { 1 };
    let mut regs = alloc::vec![0u32; p.regs() * lanes as usize];
    let mut budget = alloc::vec![0; lanes as usize];
    let shared: Vec<AtomicU32> = (0..p.group()).map(|_| AtomicU32::new(0)).collect();
    let run = Run { ops: p.ops(), jump: &p.jumps(), params, bufs, shared: &shared };
    for g in 0..threads.div_ceil(block) {
        shared.iter().for_each(|w| w.store(0, Relaxed));
        for lid in (0..block).step_by(lanes as usize) {
            regs.fill(0);
            budget.fill(BUDGET);
            let mut at = 0;
            while at < p.ops().len() {
                let from = at;
                for l in 0..lanes {
                    let r = &mut regs[l as usize * p.regs()..][..p.regs()];
                    let sys = [first.wrapping_add(g * block + lid + l), lid + l, first / block + g];
                    at = run.thread(r, sys, from, &mut budget[l as usize])?;
                }
            }
        }
    }
    Ok(())
}

struct Run<'a> {
    ops: &'a [Op],
    jump: &'a [u32],
    params: &'a [u32],
    bufs: &'a [&'a [AtomicU32]],
    shared: &'a [AtomicU32],
}

impl Run<'_> {
    /// Un filo da `pc` fino dopo la prossima barriera, o alla fine.
    fn thread(&self, r: &mut [u32], sys: [u32; 3], mut pc: usize, budget: &mut u32) -> Result<usize, Error> {
        while let Some(op) = self.ops.get(pc) {
            *budget = budget.checked_sub(1).ok_or(Error::Budget)?;
            let g = |x: crate::R| r[x.0 as usize];
            let to = self.jump[pc] as usize;
            pc += 1;
            let v = match *op {
                Op::Const(_, v) => v,
                Op::Param(_, i) => self.params.get(i as usize).copied().unwrap_or(0),
                Op::Sys(_, Sys::Gid) => sys[0],
                Op::Sys(_, Sys::Lid) => sys[1],
                Op::Sys(_, Sys::Group) => sys[2],
                Op::Un(o, _, a) => o.eval(g(a)),
                Op::Bin(o, _, a, b) => o.eval(g(a), g(b)),
                Op::Tri(o, _, a, b, c) => o.eval(g(a), g(b), g(c)),
                Op::Load(_, m, a) => self.word(m, g(a))?.load(Relaxed),
                Op::Store(m, a, v) => {
                    self.word(m, g(a))?.store(g(v), Relaxed);
                    continue;
                }
                Op::Atom(o, _, m, a, v) => match self.word(m, g(a))?.fetch_update(Relaxed, Relaxed, |old| Some(o.eval(old, g(v)))) {
                    Ok(old) | Err(old) => old,
                },
                Op::Cas(_, m, a, old, new) => match self.word(m, g(a))?.compare_exchange(g(old), g(new), Relaxed, Relaxed) {
                    Ok(was) | Err(was) => was,
                },
                Op::Barrier => return Ok(pc),
                Op::Loop | Op::EndIf => continue,
                Op::EndLoop => {
                    pc = to + 1;
                    continue;
                }
                Op::BreakIf(c) => {
                    if g(c) != 0 {
                        pc = self.jump[to] as usize + 1;
                    }
                    continue;
                }
                Op::NextIf(c) => {
                    if g(c) != 0 {
                        pc = to + 1;
                    }
                    continue;
                }
                Op::If(c) => {
                    if g(c) == 0 {
                        pc = to + 1;
                    }
                    continue;
                }
                Op::Else => {
                    pc = to + 1;
                    continue;
                }
            };
            if let Some(d) = op.dst() {
                r[d.0 as usize] = v;
            }
        }
        Ok(pc)
    }

    fn word(&self, m: Mem, addr: u32) -> Result<&AtomicU32, Error> {
        let s = match m {
            Mem::Buf(b) => self.bufs.get(b as usize).copied(),
            Mem::Group => Some(self.shared),
        };
        s.filter(|_| addr.is_multiple_of(4)).and_then(|s| s.get(addr as usize / 4)).ok_or(Error::OutOfBounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AtomOp, UnOp};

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
        p.begin_else();
        p.store(0, addr, gid);
        p.end_if();
        let mut out = [0u32; 8];
        run(&p, &[], &mut [&mut out], 6).unwrap();
        assert_eq!(out, [0, 100, 2, 103, 4, 110, 6, 121]);
        // Due pezzi come un pezzo solo.
        let mut two = [0u32; 8];
        for (first, want) in [(4, [0, 0, 0, 0, 4, 110, 6, 121]), (0, out)] {
            let b: Vec<AtomicU32> = two.iter().map(|&v| AtomicU32::new(v)).collect();
            range(p.code().unwrap(), &[], &[&b], first, 4).unwrap();
            two = core::array::from_fn(|i| b[i].load(Relaxed));
            assert_eq!(two, want);
        }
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
        let mut p = Program::<64>::new();
        p.block = 1;
        let (a, b, z) = (p.param(0), p.param(1), p.konst(0));
        let v = [
            p.sub(a, b), p.mul_hi(a, b), p.shr(a, b), p.shl(a, b), p.lt(a, b), p.div(b, a), p.idiv(b, a), p.ilt(b, a), p.ige(b, a),
            p.imin(a, b), p.imax(a, b), p.div(a, z), p.idiv(a, z), p.rem(b, a), p.irem(b, a), p.sar(b, a), p.sel(z, a, b), p.min(a, b),
        ];
        for (k, r) in v.into_iter().enumerate() {
            let at = p.konst(4 * k as u32);
            p.store(0, at, r);
        }
        let mut out = [0u32; 18];
        run(&p, &[3, -7i32 as u32], &mut [&mut out], 1).unwrap();
        let (m7, s7) = (-7i32 as u32, (-7i32 as u32) & 31);
        assert_eq!(out, [10, 2, 3 >> s7, 3 << s7, !0, m7 / 3, -2i32 as u32, !0, 0, m7, 3, !0, !0, m7 % 3, -1i32 as u32, -1i32 as u32, m7, 3]);
    }

    #[test]
    fn gruppo_barriera_e_atomiche() {
        // Ogni filo mette il suo quadrato nella memoria del blocco; dopo la barriera legge quello
        // del vicino. Un contatore comune dà a ogni filo un posto diverso.
        let mut p = Program::<64>::new();
        (p.block, p.group) = (8, 8);
        let (g, l, b) = (p.gid(), p.lid(), p.group());
        let (one, two, mask, z) = (p.konst(1), p.konst(2), p.konst(7), p.konst(0));
        let sq = p.mul(l, l);
        let at = p.shl(l, two);
        p.gstore(at, sq);
        p.barrier();
        let n = p.add(l, one);
        let n = p.and(n, mask);
        let n = p.shl(n, two);
        let v = p.gload(n);
        let v = p.add(v, b);
        let at = p.shl(g, two);
        p.store(0, at, v);
        let slot = p.atom(AtomOp::Add, Mem::Buf(1), z, one);
        let slot = p.add(slot, one);
        let slot = p.shl(slot, two);
        p.store(1, slot, g);
        let top = p.konst(4 * 17);
        p.atom(AtomOp::Max, Mem::Buf(1), top, g);
        p.cas(Mem::Buf(1), top, z, one);
        let (mut out, mut seen) = ([0u32; 16], [0u32; 18]);
        run(&p, &[], &mut [&mut out, &mut seen], 16).unwrap();
        assert_eq!(out, core::array::from_fn(|i| { let n = (i as u32 % 8 + 1) % 8; n * n + i as u32 / 8 }));
        assert_eq!(seen[0], 16);
        let mut who = seen[1..17].to_vec();
        who.sort();
        assert_eq!(who, (0..16).collect::<Vec<_>>());
        assert_eq!(seen[17], 15);
    }

    #[test]
    fn cicli_con_salto_al_giro_dopo() {
        // Somma dei dispari sotto 10, con un'uscita in un «se».
        let mut p = Program::<32>::new();
        p.block = 1;
        let (i, s, one, ten) = (p.konst(0), p.konst(0), p.konst(1), p.konst(10));
        p.begin_loop();
        let n = p.add(i, one);
        p.set(i, n);
        let stop = p.ge(i, ten);
        p.begin_if(stop);
        p.break_if(stop);
        p.end_if();
        let odd = p.and(i, one);
        let even = p.un(UnOp::Not, odd);
        let even = p.and(even, one);
        p.next_if(even);
        let n = p.add(s, i);
        p.set(s, n);
        p.end_loop();
        let z = p.konst(0);
        p.store(0, z, s);
        let mut out = [0u32; 1];
        run(&p, &[], &mut [&mut out], 1).unwrap();
        assert_eq!(out, [25]);
    }
}
