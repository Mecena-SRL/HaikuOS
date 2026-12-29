//! Il contratto dei driver sulla scheda di riferimento.
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Part, Span, Work};
use haiku_gpu::soft::Soft;
use haiku_gpu::{conform, Op, Program};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn clock() -> u64 {
    static T: AtomicU64 = AtomicU64::new(0);
    T.fetch_add(10, Relaxed)
}

/// out[g] = in[g] + g × 3
fn sum() -> Program<16> {
    let mut p = Program::new();
    p.block = 4;
    let g = p.gid();
    let (three, four) = (p.konst(3), p.konst(4));
    let at = p.mul(g, four);
    let v = p.load(0, at);
    let v = p.mad(g, three, v);
    p.store(1, at, v);
    p
}

#[test]
fn scheda_di_riferimento_conforme() {
    let (mut ram, mut ops, lines) = ([0u32; 2048], [Op::Loop; 256], Lines::new());
    let mut g = Soft::<8, 4>::new("cpu", &mut ram, &mut ops, &lines, clock);
    // Due volte: tutto ciò che la prova prende torna libero.
    for _ in 0..2 {
        assert_eq!(conform::run(&mut g, &lines, 0, &clock), Ok(()));
    }
}

#[test]
fn due_schede_un_lancio() {
    // La stessa RAM vista da due schede: ognuna fa metà fili, una terza cosa parte quando
    // sono finite tutte e due.
    let lines = Lines::new();
    let (mut r1, mut r2, mut o1, mut o2) = ([0u32; 64], [0u32; 64], [Op::Loop; 32], [Op::Loop; 32]);
    let mut a = Soft::<4, 2>::new("a", &mut r1, &mut o1, &lines, clock);
    let mut b = Soft::<4, 2>::new("b", &mut r2, &mut o2, &lines, clock);
    let mut data = [100u32; 32];
    let part = Part { addr: data.as_mut_ptr() as usize, len: 128 };
    let p = sum();
    let code = p.code().unwrap();
    let mut out = [0u32; 32];
    let po = Part { addr: out.as_mut_ptr() as usize, len: 128 };
    let (pa, pb) = (lines.next(1), lines.next(2));
    let g: [&mut dyn Gpu; 2] = [&mut a, &mut b];
    for (k, g) in g.into_iter().enumerate() {
        // SAFETY: `data` e `out` vivono più delle schede e nessun altro le usa intanto.
        let (i, o) = unsafe { (g.import(&[part]).unwrap(), g.import(&[po]).unwrap()) };
        let pipe = g.pipeline(code).unwrap();
        let bufs = [i, o].map(|mem| Span { mem, off: 0, len: 128 });
        let run = |first, threads| Cmd::Dispatch { pipe, params: &[], bufs: &bufs, first, threads };
        if k == 0 {
            g.submit(0, &[run(0, 20)], &[], pa).unwrap();
        } else {
            // Non parte finché la prima non ha segnalato il punto di un'altra linea.
            assert_eq!(g.submit(0, &[run(20, 12)], &[lines.next(3)], pb), Err(Error::Busy));
            g.submit(0, &[run(20, 12)], &[pa], pb).unwrap();
        }
    }
    assert!(lines.all(&[pa, pb]));
    assert!(out.iter().enumerate().all(|(i, &v)| v == 100 + 3 * i as u32));
}

#[test]
fn programma_fuori_dai_buffer() {
    let (mut ram, mut ops, lines) = ([0u32; 64], [Op::Loop; 32], Lines::new());
    let mut g = Soft::<4, 2>::new("cpu", &mut ram, &mut ops, &lines, clock);
    let m = g.alloc(64, Heap::Shared).unwrap();
    let p = sum();
    let pipe = g.pipeline(p.code().unwrap()).unwrap();
    let s = Span { mem: m, off: 0, len: 64 };
    let (at, bufs) = (lines.next(0), [s, s]);
    let run = |first, threads| Cmd::Dispatch { pipe, params: &[], bufs: &bufs, first, threads };
    g.submit(0, &[run(0, 32)], &[], at).unwrap();
    assert_eq!(g.poll(), Err(Error::Program(haiku_gpu::Error::OutOfBounds)));
    assert!(g.poll().is_ok() && lines.reached(at)); // detto una volta, e la scheda va avanti
    let at = lines.next(0);
    g.submit(0, &[run(0, 16), Cmd::Barrier { after: Work::COMPUTE, before: Work::ALL }], &[], at).unwrap();
    assert!(g.poll().is_ok() && lines.reached(at));
    assert_eq!(g.submit(0, &[run(2, 4)], &[], at), Err(Error::Range)); // non multiplo del blocco
    assert_eq!(g.submit(1, &[], &[], at), Err(Error::Unsupported));
}

#[test]
fn blocchi_letti_da_una_memoria() {
    let (mut ram, mut ops, lines) = ([0u32; 512], [Op::Loop; 32], Lines::new());
    let mut g = Soft::<4, 4>::new("cpu", &mut ram, &mut ops, &lines, clock);
    let m = g.alloc(1536, Heap::Shared).unwrap();
    // m[64 + g] += 1, con blocchi di 64 e di 4 fili.
    let pipes = [64, 4].map(|block| {
        let mut p = Program::<16>::new();
        p.block = block;
        let (g1, four, one) = (p.gid(), p.konst(4), p.konst(1));
        let at = p.mul(g1, four);
        let v = p.load(0, at);
        let v = p.add(v, one);
        p.store(0, at, v);
        g.pipeline(p.code().unwrap()).unwrap()
    });
    let bufs = [Span { mem: m, off: 256, len: 1280 }];
    let run = |pipe, threads, off, len| Cmd::DispatchUpTo { pipe, params: &[], bufs: &bufs, threads, count: Span { mem: m, off, len } };
    let mut go = |c: Cmd<'_>| {
        let at = lines.next(0);
        g.submit(0, &[c], &[], at)?;
        g.poll()?;
        let v = g.map(m).unwrap()[256..].chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<_>>();
        g.map(m).unwrap()[256..].fill(0);
        assert!(v.iter().all(|v| *v < 2) && v.is_sorted_by(|a, b| a >= b));
        Ok(v.iter().sum::<u32>())
    };
    let quanti = |n: u32| Cmd::Fill { dst: Span { mem: m, off: 32, len: 4 }, value: n };
    // Senza le altre due parole una scheda vera non lancia niente.
    go(quanti(5)).unwrap();
    assert_eq!(go(run(pipes[0], 320, 32, 12)), Ok(0));
    go(Cmd::Fill { dst: Span { mem: m, off: 36, len: 8 }, value: 1 }).unwrap();
    for (scritti, fili, attesi) in [(0, 320, 0), (2, 320, 128), (5, 320, 320), (9, 320, 320), (3, 128, 128)] {
        go(quanti(scritti)).unwrap();
        assert_eq!(go(run(pipes[0], fili, 32, 12)), Ok(attesi));
        // Chi non sa leggerlo li lancia tutti.
        assert_eq!(go(run(pipes[0], fili, 32, 12).plain()), Ok(fili));
    }
    // Tre parole a un multiplo di 32 byte, e blocchi di almeno 64 fili.
    for (pipe, off, len) in [(pipes[0], 36, 12), (pipes[0], 32, 4), (pipes[1], 32, 12), (pipes[0], 1536, 12)] {
        assert_eq!(go(run(pipe, 128, off, len)), Err(Error::Range));
    }
}
