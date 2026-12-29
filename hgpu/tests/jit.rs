//! Il compilatore per il processore dà gli stessi bit dell'interprete, a ogni livello.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod caso;
mod exec;
use caso::{blocchi, caso, numeri::numeri, Caso, Taste, DUE, UNO};
use exec::{levels, Exec, Quattro};
use haiku_gpu::jit::{Level, Prog};
use haiku_gpu::opt::tune;
use haiku_gpu::{cpu, AtomOp, Error, Mem, Program, UnOp};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

#[test]
fn programmi_a_caso_come_l_interprete() {
    let one = std::env::var("SEME").ok().map(|s| s.parse::<u64>().unwrap());
    let mut bad = 0;
    for seed in one.map_or(0..900, |s| s..s + 1) {
        let c = caso(seed, Taste { wild: true, loose: true, div: true, group: seed % 3 == 0, rows: seed % 4 != 0 });
        for threads in [64, 192] {
            let want = [c.want_as(DUE, &c.params(threads), threads), Some(c.want(threads))];
            // Anche coi registri riusati: lì ogni operazione può scrivere in uno che ai fili spenti serve ancora.
            let corto = tune(c.p.code().unwrap(), UNO).unwrap();
            let codes = [Some(c.p.code().unwrap()), Some(corto.code()).filter(|_| seed % 3 == 1)];
            for (level, code) in levels().flat_map(|l| codes.into_iter().flatten().map(move |c| (l, c))) {
                let e = Exec::new(code, level);
                let [mut out, mut all] = c.start(threads);
                // In due pezzi, come farebbero due core.
                let r = [(64, threads - 64), (0, 64)].map(|(first, n)| e.run(&c.params(threads), &mut [&mut c.input.clone(), &mut out, &mut all], first, n));
                let d = c.differ(come(&want, level).as_ref().unwrap(), &[out, all], 0.0);
                if r != [Ok(()); 2] || d.is_some() {
                    bad += 1;
                    eprintln!("seme {seed}, {threads} fili, {level:?}: {r:?} {d:?}");
                }
            }
        }
    }
    assert_eq!(bad, 0);
}

/// Programmi a blocchi, e a righe col perno: gli stessi bit, e chi legge fuori posto si nota solo se qualcuno ci passa davvero.
#[test]
fn blocchi_a_caso_come_l_interprete() {
    a_caso(blocchi::blocchi);
}
#[test]
fn perni_a_caso_come_l_interprete() {
    a_caso(blocchi::perno);
}
#[test]
fn numeri_a_caso_come_l_interprete() {
    a_caso(numeri);
}
/// Quello che ci si aspetta da chi fa `FMad` in due conti, o in uno solo.
fn come<T>(want: &[T; 2], level: Level) -> &T {
    &want[(level >= Level::Avx2) as usize]
}
fn a_caso(fai: fn(u64) -> Caso) {
    let one = std::env::var("SEME").ok().map(|s| s.parse::<u64>().unwrap());
    let (mut bad, mut out_of) = (0, 0u64);
    let seeds = std::env::var("SEMI").ok().map_or(1500, |s| s.parse().unwrap());
    for seed in one.map_or(0..seeds, |s| s..s + 1) {
        let c = fai(seed);
        let (block, threads) = (c.p.block, 3 * c.p.block);
        // Sul programma senza le letture che nessuno usa: niente se un filo legge fuori posto.
        let want = [DUE, UNO].map(|t| c.want_as(t, &c.params, threads));
        out_of += want[0].is_none() as u64;
        for level in levels() {
            let want = come(&want, level);
            let e = Exec::new(c.p.code().unwrap(), level);
            let [mut out, mut all] = c.start(threads);
            let r = [(block, 2 * block), (0, block)].map(|(first, n)| e.run(&c.params, &mut [&mut c.input.clone(), &mut out, &mut all], first, n));
            let d = want.as_ref().and_then(|w| c.differ(w, &[out, all], 0.0));
            let r = r[0].and(r[1]);
            if r != if want.is_some() { Ok(()) } else { Err(Error::OutOfBounds) } || d.is_some() {
                bad += 1;
                eprintln!("seme {seed}, blocco {block}, {level:?}: {r:?} {d:?}");
            }
        }
    }
    assert_eq!(bad, 0);
    assert!(one.is_some() || out_of == 0 || (seeds / 50..seeds / 2).contains(&out_of), "{out_of} fuori posto");
}

/// Ogni filo legge una parola e la riscrive, in fila, tutti la stessa, ognuno la sua o una sì e una no, o quasi in fila, anche fuori
/// dal buffer: lì legge zero, non scrive niente e il lancio lo dice. Lavorano tutti, o solo i dispari; gli altri intanto tengono il loro.
#[test]
fn fuori_dai_buffer() {
    const N: u32 = 13;
    const PAROLE: u32 = 35;
    for (level, shape, half) in levels().flat_map(|l| (0..12).map(move |k| (l, k / 2, k % 2 == 1))) {
        let mut p = Program::<32>::new();
        p.block = 1;
        let (g, two, one, from, none) = (p.gid(), p.konst(2), p.konst(1), p.param(0), p.param(1));
        let i = match shape {
            0 => g,
            1 => p.konst(0),
            2 => p.xor(g, none), // chi compila non sa che è `g`
            _ => {
                let i = if shape == 4 { g } else { p.shl(g, one) };
                let (x, o) = (p.xor(g, none), p.and(g, one));
                let o = p.and(x, o); // il passo c'è, ma ognuno è spostato a modo suo
                if shape == 3 { i } else { p.add(i, o) }
            }
        };
        let at = p.shl(i, two);
        let at = p.add(at, from);
        let (own, v) = (p.shl(g, two), p.add(g, one));
        let odd = p.and(g, one);
        let keep = p.reg();
        p.set(keep, own);
        if half {
            p.begin_if(odd);
        }
        let r = p.load(0, at);
        p.set(keep, r);
        p.store(0, at, v);
        if half {
            p.end_if();
        }
        p.store(1, own, keep);
        let e = Exec::new(p.code().unwrap(), level);
        let lanes = if level >= Level::Avx2 { 8 } else { 4 };
        for from in (0..4 * PAROLE + 8).step_by(4).chain([1, 2, 30, !0 - 3, !0 - 7, !0 - 31, !0 - 63]) {
            let mut mem: Vec<u32> = (0..PAROLE).map(|i| 1000 + i).collect();
            let mut out: Vec<u32> = (0..N).map(|g| g << 2).collect();
            let (mut mem2, mut out2, mut fault) = (mem.clone(), out.clone(), false);
            // Il gruppo legge tutto insieme, poi scrive: tra scritture uguali vince l'ultimo filo.
            for first in (0..N).step_by(lanes) {
                let group = || (first..N.min(first + lanes as u32)).filter(|g| !half || g % 2 == 1);
                let place = |g: u32| {
                    let a = [g << 2, 0, g << 2, g << 3, (g + g % 2) << 2, (2 * g + g % 2) << 2][shape].wrapping_add(from);
                    (a % 4 == 0 && a < 4 * PAROLE).then_some(a as usize / 4)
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

/// Una variabile che vale sempre zero, riscritta quando il primo filo è già uscito dal ciclo: chi la guarda non deve trovare lì
/// ciò che un altro valore ha lasciato nel registro.
#[test]
fn variabili_sempre_uguali() {
    for many in 1..14 {
        let mut p = Program::<128>::new();
        p.block = 1;
        let (g, zero, one, two) = (p.gid(), p.konst(0), p.konst(1), p.konst(2));
        let (i, sum, odd, at) = (p.konst(0), p.konst(9), p.and(g, one), p.shl(g, two));
        p.begin_loop();
        // Una copia dell'altra: chi semplifica non arriva fino in fondo.
        let mut from = zero;
        for _ in 0..4 {
            let v = p.un(UnOp::Mov, from);
            p.begin_if(odd);
            p.set(v, from);
            p.end_if();
            from = v;
        }
        p.begin_if(from);
        p.set(sum, one);
        p.end_if();
        // Tanti valori diversi da zero, vivi tutti insieme: occupano i registri appena liberati.
        let full: Vec<_> = (0..many).map(|_| p.load(0, at)).collect();
        for v in full {
            let s = p.add(sum, v);
            p.set(sum, s);
        }
        let next = p.add(i, one);
        p.set(i, next);
        let out = p.ge(i, g);
        p.break_if(out);
        p.end_loop();
        p.store(0, at, sum);
        let mut want = [7; 40];
        cpu::run(&p, &[], &mut [&mut want], 40).unwrap();
        for level in levels() {
            let mut got = [7; 40];
            Exec::new(p.code().unwrap(), level).run(&[], &mut [&mut got], 0, 40).unwrap();
            assert_eq!(got, want, "{level:?} {many}");
        }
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

/// Fra tanti core un programma dà gli stessi numeri, e basta un filo che sbaglia in un tratto qualsiasi perché si sappia.
#[test]
fn un_programma_diviso_fra_i_core() {
    static CASA: Quattro = Quattro(Mutex::new(Vec::new()));
    for (block, first, threads) in [(1u32, 0, 5u32), (1, 3, 9001), (48, 96, 30_000), (64, 0, 1 << 19)] {
        // Il filo `param(0)` scrive fuori posto, il filo `param(1)` non finisce mai.
        let mut p = Program::<64>::new();
        p.block = block;
        let (g, l, two) = (p.gid(), p.lid(), p.konst(2));
        let v = p.mad(g, g, l);
        let (a, bad) = (p.shl(g, two), p.param(0));
        let out = p.eq(g, bad);
        let at = p.or(a, out);
        p.store(0, at, v);
        let k = p.param(1);
        let go = p.ne(g, k);
        p.begin_loop();
        p.break_if(go);
        p.end_loop();
        let prog = Prog::new(p.code().unwrap(), &CASA).unwrap();
        assert_eq!(CASA.0.lock().unwrap().len(), 1);
        let n = (first + threads.next_multiple_of(block)) as usize;
        let want = |i: u32| if i < first { 7 } else { i.wrapping_mul(i).wrapping_add(i % block) };
        for (params, r) in [([!0, !0], Ok(())), ([n as u32 - 1, !0], Err(Error::OutOfBounds)), ([first, n as u32 - 1], Err(Error::Budget)), ([n as u32 - 1, first], Err(Error::Budget))] {
            let mut mem = vec![7u32; n];
            assert_eq!(prog.run(&params, &[cpu::atoms(&mut mem)], first, threads), r, "blocco {block}, {params:?}");
            assert!(r.is_err() || mem.iter().zip(0..).all(|(v, i)| *v == want(i)), "blocco {block}");
        }
        drop(prog);
        assert_eq!(CASA.0.lock().unwrap().len(), 0);
    }
}
