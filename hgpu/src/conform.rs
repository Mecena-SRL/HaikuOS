//! Prova di conformità a `hal`: la stessa per tutti i driver, sull'host, in QEMU e sulla scheda
//! vera. Pochi KB di memoria e niente heap: si può fare a ogni avvio.

use crate::hal::{Cmd, Error, Gpu, Heap, Lines, Mem, Point, Span, Work};
use crate::{cpu, kernels, Program};

const WORDS: usize = 256;
const BYTES: u64 = WORDS as u64 * 4;
const LIMIT_US: u64 = 2_000_000;

/// Ciò che non è andato: quale prova e, se c'è, l'errore del driver.
pub type Failure = (&'static str, Option<Error>);

fn word(g: &mut dyn Gpu, m: Mem, i: usize) -> Option<u32> {
    g.map(m)?.get(4 * i..4 * i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn pattern(i: usize) -> u32 {
    (i as u32 + 1).wrapping_mul(0x9e37_79b9)
}

/// Aspetta un punto, per la prova: il motore vero non aspetta mai così.
pub fn wait(g: &mut dyn Gpu, lines: &Lines, p: Point, now_us: &dyn Fn() -> u64) -> Result<(), Error> {
    let end = now_us() + LIMIT_US;
    while !lines.reached(p) {
        g.poll()?;
        if now_us() > end {
            return Err(Error::Lost);
        }
        core::hint::spin_loop();
    }
    Ok(())
}

/// Aspetta che la coda 0 abbia finito tutto ciò che le è stato dato.
pub fn settle(g: &mut dyn Gpu, lines: &Lines, line: u8, now_us: &dyn Fn() -> u64) -> Result<(), Error> {
    let p = lines.next(line);
    g.submit(0, &[Cmd::Barrier { after: Work::ALL, before: Work::ALL }], &[], p)?;
    wait(g, lines, p, now_us)
}

/// Tutte le prove, sulla coda 0. `line` è una linea del tempo libera.
pub fn run(g: &mut dyn Gpu, lines: &Lines, line: u8, now_us: &dyn Fn() -> u64) -> Result<(), Failure> {
    let e = |what: &'static str| move |e: Error| (what, Some(e));
    let (a, b) = (g.alloc(BYTES, Heap::Shared).map_err(e("memoria"))?, g.alloc(BYTES, Heap::Shared).map_err(e("memoria"))?);
    let l = g.alloc(BYTES, Heap::Local).map_err(e("memoria"))?;
    let s = |mem: Mem, from: usize, n: usize| Span { mem, off: 4 * from as u64, len: 4 * n as u64 };
    let all = |m: Mem| s(m, 0, WORDS);
    let after = |after: Work| Cmd::Barrier { after, before: Work::ALL };

    // Copie: RAM, memoria della scheda, RAM; poi righe con passi diversi sopra un riempimento.
    for (i, w) in g.map(a).ok_or(("mappa", None))?.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&pattern(i).to_le_bytes());
    }
    let p = lines.next(line);
    let cmds = [Cmd::Copy { src: all(a), dst: all(l) }, after(Work::COPY), Cmd::Copy { src: all(l), dst: all(b) }];
    g.submit(0, &cmds, &[], p).map_err(e("copia"))?;
    wait(g, lines, p, now_us).map_err(e("copia"))?;
    if (0..WORDS).any(|i| word(g, b, i) != Some(pattern(i))) {
        return Err(("copia", None));
    }
    let p = lines.next(line);
    let cmds = [
        Cmd::Fill { dst: all(b), value: 7 },
        after(Work::COPY),
        Cmd::CopyRect { src: s(l, 3, WORDS - 3), sp: 32, dst: s(b, 1, WORDS - 1), dp: 64, line: 20, rows: 4 },
    ];
    g.submit(0, &cmds, &[], p).map_err(e("righe"))?;
    wait(g, lines, p, now_us).map_err(e("righe"))?;
    let want = |i: usize| match (i.wrapping_sub(1) / 16, i.wrapping_sub(1) % 16) {
        (y @ 0..4, x @ 0..5) => pattern(3 + y * 8 + x),
        _ => 7,
    };
    if (0..WORDS).any(|i| word(g, b, i) != Some(want(i))) {
        return Err(("righe", None));
    }

    // Calcolo in due lanci: il secondo comincia dove finisce il primo. Il confronto è l'interprete.
    let mut prog = Program::<128>::new();
    prog.block = 32;
    kernels::splitmix_sum(&mut prog);
    let code = prog.code().map_err(|x| ("programma", Some(Error::Program(x))))?;
    let pipe = g.pipeline(code).map_err(e("programma"))?;
    let params = [0x1234_5678, 0x9abc_def0, 1000, 5, 1000 + 5 * 60];
    let mut want = [0u32; 128];
    cpu::run(&prog, &params, &mut [&mut want], 64).map_err(|x| ("interprete", Some(Error::Program(x))))?;
    let (t0, t1, bufs) = (s(a, 0, 2), s(a, 2, 2), [s(b, 0, 128)]);
    let half = |first| Cmd::Dispatch { pipe, params: &params, bufs: &bufs, first, threads: 32 };
    let clock = g.info().tick_ps != 0;
    let stamp = |dst| if clock { Cmd::Timestamp { dst } } else { after(Work::ALL) };
    let p = lines.next(line);
    let cmds = [Cmd::Fill { dst: all(b), value: 7 }, after(Work::COPY), stamp(t0), half(32), half(0), after(Work::COMPUTE), stamp(t1)];
    g.submit(0, &cmds, &[], p).map_err(e("calcolo"))?;
    wait(g, lines, p, now_us).map_err(e("calcolo"))?;
    if (0..WORDS).any(|i| word(g, b, i) != Some(*want.get(i).unwrap_or(&7))) {
        return Err(("calcolo", None));
    }
    let t = |g: &mut dyn Gpu, i| Some(word(g, a, i)? as u64 | (word(g, a, i + 1)? as u64) << 32);
    if clock && t(g, 0) >= t(g, 2) {
        return Err(("orologio", None));
    }

    // Attesa: un punto non ancora arrivato ferma l'invio, qui o dentro la scheda.
    let (gate, p) = (Point { line, value: p.value + 1 }, Point { line, value: p.value + 2 });
    let cmds = [Cmd::Fill { dst: all(b), value: 9 }];
    let early = g.submit(0, &cmds, &[gate], p);
    if early != if g.info().waits { Ok(()) } else { Err(Error::Busy) } || lines.reached(p) {
        return Err(("attesa", early.err()));
    }
    lines.signal(gate);
    if early.is_err() {
        g.submit(0, &cmds, &[gate], p).map_err(e("attesa"))?;
    }
    wait(g, lines, p, now_us).map_err(e("attesa"))?;
    if word(g, b, WORDS - 1) != Some(9) {
        return Err(("attesa", None));
    }

    // Errori: fuori dalla memoria e riferimenti scaduti non fanno partire niente.
    let p = Point { line, value: p.value + 1 };
    let bad = Cmd::Fill { dst: Span { mem: b, off: 4, len: BYTES }, value: 0 };
    if g.submit(0, &[bad], &[], p) != Err(Error::Range) {
        return Err(("limiti", None));
    }
    g.free(l).map_err(e("memoria"))?;
    if g.submit(0, &[Cmd::Fill { dst: all(l), value: 0 }], &[], p) != Err(Error::Handle) || g.free(l) != Err(Error::Handle) {
        return Err(("riferimenti", None));
    }
    // La memoria nuova è a zero anche dove prima c'era altro.
    let l = g.alloc(BYTES, Heap::Local).map_err(e("memoria"))?;
    let dirty = [Cmd::Fill { dst: all(l), value: 7 }];
    g.submit(0, &dirty, &[], p).and_then(|_| wait(g, lines, p, now_us)).and_then(|_| g.free(l)).map_err(e("memoria"))?;
    let l = g.alloc(BYTES, Heap::Local).map_err(e("memoria"))?;
    let p = lines.next(line);
    g.submit(0, &[Cmd::Copy { src: all(l), dst: all(b) }], &[], p).and_then(|_| wait(g, lines, p, now_us)).map_err(e("memoria"))?;
    if (0..WORDS).any(|i| word(g, b, i) != Some(0)) {
        return Err(("memoria nuova", None));
    }
    g.drop_pipeline(pipe).map_err(e("programma"))?;
    g.free(a).and_then(|_| g.free(b)).and_then(|_| g.free(l)).map_err(e("memoria"))
}
