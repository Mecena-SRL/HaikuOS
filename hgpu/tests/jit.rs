//! Il compilatore per il processore dà gli stessi bit dell'interprete, a ogni livello.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod caso;
use caso::{caso, Taste};
use haiku_gpu::jit::{Level, Native};
use haiku_gpu::{cpu, AtomOp, Code, Error, Mem, Program};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Codice in memoria eseguibile.
struct Exec(Native, *mut u8);

unsafe extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(at: *mut u8, len: usize, prot: i32) -> i32;
    fn munmap(at: *mut u8, len: usize) -> i32;
}

impl Exec {
    fn new(p: Code<'_>, level: Level) -> Self {
        let n = Native::new(p, level).unwrap();
        // SAFETY: pagine nuove e nostre, scritte prima di renderle eseguibili.
        unsafe {
            let at = mmap(std::ptr::null_mut(), n.code.len(), 3, 0x22, -1, 0);
            assert!(at as isize != -1);
            at.copy_from(n.code.as_ptr(), n.code.len());
            assert_eq!(mprotect(at, n.code.len(), 5), 0);
            Exec(n, at)
        }
    }
    fn run(&self, params: &[u32], bufs: &mut [&mut [u32]], first: u32, threads: u32) -> Result<(), Error> {
        let b: Vec<&[AtomicU32]> = bufs.iter_mut().map(|b| cpu::atoms(b)).collect();
        // SAFETY: il codice di `new`, su un processore che ha il livello scelto.
        unsafe { self.0.range(self.1, params, &b, first, threads) }
    }
}

impl Drop for Exec {
    fn drop(&mut self) {
        // SAFETY: le pagine di `new`.
        unsafe { munmap(self.1, self.0.code.len()) };
    }
}

fn levels() -> impl Iterator<Item = Level> {
    [(Level::Sse2, true), (Level::Sse41, is_x86_feature_detected!("sse4.1")), (Level::Avx2, is_x86_feature_detected!("avx2"))].into_iter().filter(|l| l.1).map(|l| l.0)
}

#[test]
fn programmi_a_caso_come_l_interprete() {
    let one = std::env::var("SEME").ok().map(|s| s.parse::<u64>().unwrap());
    let mut bad = 0;
    for seed in one.map_or(0..900, |s| s..s + 1) {
        let c = caso(seed, Taste { wild: true, loose: true, div: true, group: seed % 3 == 0, rows: seed % 4 != 0 });
        for threads in [64, 192] {
            let want = c.want(threads);
            for level in levels() {
                let e = Exec::new(c.p.code().unwrap(), level);
                let [mut out, mut all] = c.start(threads);
                // In due pezzi, come farebbero due core.
                let r = [(64, threads - 64), (0, 64)].map(|(first, n)| e.run(&c.params(threads), &mut [&mut c.input.clone(), &mut out, &mut all], first, n));
                let d = c.differ(&want, &[out, all], 0.0);
                if r != [Ok(()); 2] || d.is_some() {
                    bad += 1;
                    eprintln!("seme {seed}, {threads} fili, {level:?}: {r:?} {d:?}");
                }
            }
        }
    }
    assert_eq!(bad, 0);
}

/// Ogni filo legge una parola e la riscrive, in fila, tutti la stessa o ognuno la sua, anche fuori
/// dal buffer: lì legge zero, non scrive niente e il lancio lo dice.
#[test]
fn fuori_dai_buffer() {
    const N: u32 = 13;
    for (level, shape, half) in levels().flat_map(|l| (0..6).map(move |k| (l, k / 2, k % 2 == 1))) {
        let mut p = Program::<32>::new();
        p.block = 1;
        let (g, two, one, from, none) = (p.gid(), p.konst(2), p.konst(1), p.param(0), p.param(1));
        let i = match shape {
            0 => g,
            1 => p.konst(0),
            _ => p.xor(g, none), // chi compila non sa che è `g`
        };
        let at = p.shl(i, two);
        let at = p.add(at, from);
        let (own, v) = (p.shl(g, two), p.add(g, one));
        let odd = p.and(g, one);
        if half {
            p.begin_if(odd);
        }
        let r = p.load(0, at);
        p.store(1, own, r);
        p.store(0, at, v);
        if half {
            p.end_if();
        }
        let e = Exec::new(p.code().unwrap(), level);
        let lanes = if level == Level::Avx2 { 8 } else { 4 };
        for from in [0u32, 4, 8, 12, 16, 30, 40, 56, 60, 1, 2, !0 - 7] {
            let mut mem: Vec<u32> = (0..15).map(|i| 1000 + i).collect();
            let mut out = vec![7u32; N as usize];
            let (mut mem2, mut out2, mut fault) = (mem.clone(), out.clone(), false);
            // Il gruppo legge tutto insieme, poi scrive: tra scritture uguali vince l'ultimo filo.
            for first in (0..N).step_by(lanes) {
                let group = || (first..N.min(first + lanes as u32)).filter(|g| !half || g % 2 == 1);
                let place = |g: u32| {
                    let a = if shape == 1 { from } else { (g << 2).wrapping_add(from) };
                    (a % 4 == 0 && a < 60).then_some(a as usize / 4)
                };
                for g in group() {
                    fault |= place(g).is_none();
                    out2[g as usize] = place(g).map_or(0, |a| mem2[a]);
                }
                group().for_each(|g| if let Some(a) = place(g) { mem2[a] = g + 1 });
            }
            let r = e.run(&[from, 0], &mut [&mut mem, &mut out], 0, N);
            assert_eq!((mem, out, r), (mem2, out2, if fault { Err(Error::OutOfBounds) } else { Ok(()) }), "{level:?} forma {shape}, metà {half}, da {from}");
        }
    }
}

#[test]
fn cicli_senza_uscita() {
    // Uguale per tutti, o diverso da un filo all'altro; con e senza barriere.
    for (level, k) in levels().flat_map(|l| (0..4).map(move |k| (l, k))) {
        let mut p = Program::<16>::new();
        p.block = 4;
        let (g, never) = (p.gid(), p.param(0));
        let c = if k % 2 == 0 { never } else { p.lt(g, never) };
        if k > 1 {
            p.barrier();
        }
        p.begin_loop();
        p.break_if(c);
        p.end_loop();
        assert_eq!(Exec::new(p.code().unwrap(), level).run(&[0], &mut [], 0, 9), Err(Error::Budget), "{level:?} {k}");
    }
    // Un ciclo senza uscita dove nessun filo arriva mai, ma chi compila non può saperlo: tutti
    // passano al giro dopo, da dentro una condizione, e chi non c'è entrato è già uscito.
    let mut p = Program::<64>::new();
    p.block = 1;
    let (g, never, all, one) = (p.gid(), p.param(0), p.param(1), p.konst(1));
    let (i, n, half) = (p.konst(0), p.konst(3), p.and(g, one));
    p.begin_loop();
    let next = p.add(i, one);
    p.set(i, next);
    let stop = p.ge(i, n);
    p.break_if(stop);
    let c = p.lt(g, all);
    p.begin_if(half);
    p.next_if(c);
    p.begin_else();
    p.break_if(c);
    p.end_if();
    p.begin_loop();
    p.break_if(never);
    p.end_loop();
    p.end_loop();
    let two = p.konst(2);
    let at = p.shl(g, two);
    p.store(0, at, i);
    for level in levels() {
        let mut out = [0; 13];
        assert_eq!(Exec::new(p.code().unwrap(), level).run(&[0, !0], &mut [&mut out], 0, 13), Ok(()), "{level:?}");
        assert_eq!(out, core::array::from_fn(|g| if g % 2 == 1 { 3 } else { 1 }), "{level:?}");
    }
}

/// Prodotti di valori che si sa quanto sono grandi: a metà strada tra le due istruzioni.
#[test]
fn prodotti_corti() {
    let masks = [0xffu32, 0x7fff, 0x8000, 0xffff, 0x1_0000, !0];
    for level in levels() {
        for (ma, mb) in masks.iter().flat_map(|a| masks.iter().map(move |b| (*a, *b))) {
            let mut p = Program::<32>::new();
            p.block = 1;
            let (g, two, ma, mb) = (p.gid(), p.konst(2), p.konst(ma), p.konst(mb));
            let at = p.shl(g, two);
            let v = p.load(0, at);
            let (a, b) = (p.and(v, ma), p.not(v));
            let b = p.and(b, mb);
            let r = p.mul(a, b);
            p.store(1, at, r);
            let mut rng = caso::Rng(3);
            let mut x: Vec<u32> = (0..64).map(|_| rng.int()).collect();
            let mut out = [vec![0u32; 64], vec![0u32; 64]];
            cpu::run(&p, &[], &mut [&mut x, &mut out[0]], 64).unwrap();
            Exec::new(p.code().unwrap(), level).run(&[], &mut [&mut x, &mut out[1]], 0, 64).unwrap();
            assert_eq!(out[0], out[1], "{level:?}");
        }
    }
}

/// Una riga che finisce in mezzo a un gruppo di fili, larghezze da niente a oltre il lancio, primo
/// pixel vicino alla fine dei numeri a 32 bit; tabelle lette una volta per riga e per lancio.
#[test]
fn righe() {
    let mut p = Program::<64>::new();
    p.block = 1;
    let (g, two, w, base, z) = (p.gid(), p.konst(2), p.param(0), p.param(1), p.konst(0));
    let i = p.add(g, base);
    let y = p.div(i, w);
    let yw = p.mul(y, w);
    let x = p.sub(i, yw);
    let seven = p.konst(7);
    let slot = p.and(y, seven);
    let slot = p.shl(slot, two);
    let (row, all) = (p.load(1, slot), p.load(1, z));
    let v = p.mad(x, row, all);
    let v = p.xor(v, y);
    let at = p.shl(g, two);
    p.store(0, at, v);
    let table: Vec<u32> = (0..8).map(|i| 0x9e37_79b9u32.wrapping_mul(i + 1)).collect();
    for level in levels() {
        let e = Exec::new(p.code().unwrap(), level);
        for w in (0..20).chain([99, 100, 101, 5000, !0]) {
            for base in [0, 1, 17, 1 << 31, !0, !0 - 50, !0 - 99] {
                let mut got = [vec![0u32; 200], vec![0u32; 200]];
                cpu::run(&p, &[w, base], &mut [&mut got[0], &mut table.clone()], 200).unwrap();
                e.run(&[w, base], &mut [&mut got[1], &mut table.clone()], 0, 200).unwrap();
                assert_eq!(got[0], got[1], "{level:?} larghezza {w} da {base}");
            }
        }
    }
}

/// Atomiche da tanti core insieme: niente si perde.
#[test]
fn atomiche_tra_core() {
    let mut p = Program::<16>::new();
    p.block = 1;
    let (z, one, g) = (p.konst(0), p.konst(1), p.gid());
    p.atom(AtomOp::Add, Mem::Buf(0), z, one);
    let four = p.konst(4);
    p.atom(AtomOp::Max, Mem::Buf(0), four, g);
    for level in levels() {
        let e = Exec::new(p.code().unwrap(), level);
        let mem = [AtomicU32::new(0), AtomicU32::new(0)];
        std::thread::scope(|s| {
            for k in 0..4 {
                let (e, mem, at) = (&e.0, &mem, e.1 as usize);
                // SAFETY: il codice di `new`.
                s.spawn(move || unsafe { e.range(at as *const u8, &[], &[mem], k * 10_000, 10_000) }.unwrap());
            }
        });
        assert_eq!(mem.map(|m| m.load(Relaxed)), [40_000, 39_999]);
    }
}
