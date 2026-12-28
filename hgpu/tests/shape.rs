//! Le forme dei valori, confrontate con ciò che i fili calcolano davvero.
mod caso;
use caso::{caso, numeri::numeri, Taste};
use haiku_gpu::shape::{self, Near, Same, Uso};
use haiku_gpu::typed::{Shader, Writer};
use haiku_gpu::{cpu, AtomOp, Mem, Op, Program, UnOp, R};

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

/// Ciò che si legge dalla memoria del blocco è uguale per tutti solo se in quel tratto, fra due barriere, nessuno ci scrive.
#[test]
fn memoria_del_blocco_ferma() {
    fn prova(f: impl for<'a> Fn(&'a Writer, &dyn Fn(), &dyn Fn(), &dyn Fn(u32))) -> bool {
        fn corpo<'a>(g: &'a Writer, f: &dyn for<'b> Fn(&'b Writer, &dyn Fn(), &dyn Fn(), &dyn Fn(u32))) {
            let (m, out) = (g.shared(1), g.buf(1));
            let scrivi = || _ = m.atom(AtomOp::Add, 0u32, 1u32);
            let leggi = || out.put(g.gid(), m.at(0u32));
            // Un giro di ciclo in più finché un numero uguale per tutti non basta.
            let [n] = g.params();
            let giri = g.var(0u32);
            let conta = |k: u32| {
                g.stop_if(giri.get().ge(n + k));
                giri.set(giri.get() + 1);
            };
            f(g, &scrivi, &leggi, &conta);
        }
        let s = Shader::write(16, |g| corpo(g, &f));
        let code = s.code().unwrap();
        let shapes = shape::of(code, Near::Block);
        let read = code.ops().iter().find_map(|o| if let Op::Load(d, Mem::Group, _) = o { Some(*d) } else { None }).unwrap();
        shapes.regs[read.0 as usize].flat() != Same::No
    }
    assert!(!prova(|_, scrivi, leggi, _| (scrivi(), leggi()).0), "nello stesso tratto");
    assert!(!prova(|_, scrivi, leggi, _| (leggi(), scrivi()).0), "un altro filo può aver già scritto");
    assert!(prova(|g, scrivi, leggi, _| (scrivi(), g.barrier(), leggi()).0), "dopo una barriera");
    let giro = |ultima: bool| prova(move |g, scrivi, leggi, conta| g.repeat(|| {
        conta(0);
        leggi();
        g.barrier();
        scrivi();
        if ultima {
            g.barrier();
        }
    }));
    assert!(giro(true) && !giro(false), "il giro dopo comincia dove finisce questo");
    let forse = |anche: bool| prova(move |g, scrivi, leggi, _| {
        scrivi();
        g.when(g.params::<1>()[0].ne(0), || g.barrier());
        if anche {
            g.barrier();
        }
        leggi();
    });
    assert!(forse(true) && !forse(false), "chi salta la condizione salta la barriera");
    let esce = |prima: bool| prova(move |g, scrivi, leggi, conta| {
        g.repeat(|| {
            scrivi();
            if prima {
                g.barrier();
            }
            conta(1);
            g.barrier();
        });
        leggi();
    });
    assert!(esce(true) && !esce(false), "chi esce porta fuori il suo tratto");
    let salta = |scrive: bool| prova(move |g, scrivi, leggi, conta| {
        g.when(g.params::<1>()[0].ne(0), || {
            scrivi();
            g.repeat(|| {
                g.barrier();
                leggi();
                conta(0);
                g.barrier();
                scrivi();
            });
        });
        if scrive {
            scrivi();
        }
    });
    assert!(salta(false) && !salta(true), "due strade che si incontrano dopo non si toccano prima");
    let avanti = |prima: bool| prova(move |g, scrivi, leggi, conta| g.repeat(|| {
        conta(0);
        leggi();
        g.barrier();
        scrivi();
        if prima {
            g.barrier();
        }
        g.next_if(g.params::<1>()[0].ne(7));
        g.barrier();
    }));
    assert!(avanti(true) && !avanti(false), "chi va al prossimo giro porta con sé il suo tratto");
    let altrimenti = |prima: bool| prova(move |g, scrivi, leggi, _| {
        scrivi();
        if prima {
            g.barrier();
        }
        let ferma = || (g.barrier(), g.k(0u32)).1;
        g.either(g.params::<1>()[0].ne(0), ferma, || (leggi(), g.k(0u32)).1);
    });
    assert!(altrimenti(true) && !altrimenti(false), "la barriera di una metà non vale per l'altra");
}

/// Un vettore sta tutto in un gruppo di 8 fili, o di un suo multiplo: il posto nel gruppo cresce di uno, il numero del gruppo è lo stesso.
#[test]
fn un_vettore_in_un_gruppo() {
    use haiku_gpu::BinOp::{And, Div, Rem, Shr};
    let conti = [(And, 63, true), (And, 7, true), (Shr, 6, true), (Shr, 3, true), (Rem, 24, true), (Div, 24, true), (And, 3, false), (And, 40, false), (Shr, 2, false), (Rem, 12, false), (Div, 20, false)];
    let mut p = Program::<64>::new();
    let g = p.gid();
    let fatti = conti.map(|(o, k, _)| (p.konst(k), o)).map(|(k, o)| p.bin(o, g, k));
    let s = shape::of(p.code().unwrap(), Near::Vector(None));
    for ((o, k, bene), r) in conti.into_iter().zip(fatti) {
        let f = s.regs[r.0 as usize];
        assert_eq!(f.same == Same::Near, bene, "{o:?} {k}: {f:?}");
        for g in 0..256u32 {
            let resto = |g: u32| o.eval(g, k).wrapping_sub(f.step.wrapping_mul(g));
            assert!(o.eval(g, k) <= f.top && (!bene || resto(g) == resto(g & !7)), "{o:?} {k}, filo {g}: {f:?}");
        }
    }
}

/// Prende un programma a caso, ne scrive in memoria un registro e controlla che la forma non menta.
#[test]
fn le_forme_non_mentono() {
    let (mut uniform, mut steps, mut seen) = (0, 0, 0);
    for seed in 0..1200 {
        let c = if seed % 3 > 0 { numeri(seed) } else { caso(seed, Taste { wild: true, loose: true, div: true, group: true, rows: false }) };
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
                let (x, r) = (f32::from_bits(got[g]), f.real);
                assert!(if x.is_nan() { r.nan } else { r.lo.total_cmp(&x).is_le() && x.total_cmp(&r.hi).is_le() }, "seme {seed} {v:?} filo {g}: {x:?} {r:?}");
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
