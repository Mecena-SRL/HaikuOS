//! Le forme dei valori, confrontate con ciò che i fili calcolano davvero.
mod caso;
use caso::{caso, Taste};
use haiku_gpu::shape::{self, Near, Same, Uso};
use haiku_gpu::{cpu, Op, Program, UnOp, R};

#[test]
fn chi_scrive_dove() {
    let mut p = Program::<64>::new();
    let (g, two, three, one, four) = (p.gid(), p.konst(2), p.konst(3), p.konst(1), p.konst(4));
    let at = p.shl(g, two);
    let x = p.load(0, at);
    // Buffer 1: otto byte per filo. Buffer 2: a una parola che viene dai dati. Buffer 3: il posto
    // dentro il pezzo viene dai dati ma resta nel pezzo.
    let own = p.shl(g, three);
    p.store(1, own, x);
    let hi = p.or(own, four);
    p.store(1, hi, x);
    p.store(2, x, x);
    let k = p.and(x, one);
    let k = p.shl(k, two);
    let own = p.add(own, k);
    p.store(3, own, x);
    let next = p.add(at, four);
    p.store(4, next, x);
    // Buffer 5: scritto solo da alcuni. Buffer 6: letto e riscritto.
    p.begin_if(x);
    p.store(5, at, x);
    p.end_if();
    let old = p.load(6, at);
    p.store(6, at, old);
    let code = p.code().unwrap();
    let suo = |passo| Uso::Suo { passo };
    assert_eq!(shape::uses(code), [Uso::Legge, suo(8), Uso::Ovunque, suo(8), Uso::Ovunque, suo(4), suo(4), Uso::Nessuno]);
    assert_eq!(shape::fills(code), 1 << 1);
}

/// Prende un programma a caso, ne scrive in memoria un registro e controlla che la forma non menta.
#[test]
fn le_forme_non_mentono() {
    let (mut uniform, mut steps, mut seen) = (0, 0, 0);
    for seed in 0..400 {
        let c = caso(seed, Taste { wild: true, loose: true, div: true, group: true, rows: false });
        let code = c.p.code().unwrap();
        let s = shape::of(code, Near::Block);
        // Registri scritti una volta al primo livello: alla fine valgono ancora ciò che valevano.
        let mut depth = 0;
        let mut top: Vec<R> = Vec::new();
        for o in code.ops() {
            match o {
                Op::If(_) | Op::Loop => depth += 1,
                Op::EndIf | Op::EndLoop => depth -= 1,
                _ => top.extend(o.dst().filter(|_| depth == 0)),
            }
        }
        for v in (0..8).map(|k| top[(seed as usize * 13 + k * 37) % top.len()]) {
            let mut p = c.p.clone();
            let (g, two) = (p.gid(), p.konst(2));
            let at = p.shl(g, two);
            let v2 = p.un(UnOp::Mov, v);
            p.store(3, at, v2);
            let [mut out, mut all] = c.start(128);
            let mut got = vec![0u32; 128];
            cpu::run(&p, &c.params(128), &mut [&mut c.input.clone(), &mut out, &mut all, &mut got], 128).unwrap();
            let f = s.regs[v.0 as usize];
            let block = p.block as usize;
            let rest = |g: usize| got[g].wrapping_sub(f.step.wrapping_mul(g as u32));
            for g in 0..128 {
                assert!(got[g] <= f.top && got[g].trailing_zeros() >= f.zeros, "seme {seed} {v:?} filo {g}: {:#x} {f:?}", got[g]);
                assert!((f.lo..=f.hi).contains(&rest(g)), "seme {seed} {v:?} filo {g}: resto {:#x} {f:?}", rest(g));
                let with = match f.same {
                    Same::No => g,
                    Same::Near => g / block * block,
                    Same::All => 0,
                };
                assert_eq!(rest(g), rest(with), "seme {seed} {v:?} fili {g} e {with}: {f:?}");
            }
            seen += 1;
            uniform += (f.flat() == Same::All) as usize;
            steps += (f.step != 0) as usize;
        }
    }
    eprintln!("{seen} valori: {uniform} uguali per tutti, {steps} a passo");
    assert!(uniform > 100 && steps > 50);
}
