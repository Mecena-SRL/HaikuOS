//! Traduttore NVIDIA per Maxwell di seconda generazione e Pascal.
mod caso;
mod nv;
mod warp;

use haiku_gpu::nv::{emit as to, Arch, Kernel};
use haiku_gpu::{Code, Error};
use nv::{field, Sheet, ARGS};
use warp::{Ins, Ram, Warp};

/// Dove comincia il programma nella regione dei programmi.
const AT: u64 = 0x1234_5678;

/// Metà programmi per un Pascal, metà per un Maxwell.
fn emit(p: Code) -> Result<Kernel, Error> {
    let k = to(p, Arch::Pascal)?;
    if k.code.len() / 8 % 2 == 0 { Ok(k) } else { to(p, Arch::Maxwell) }
}

fn decode(k: &Kernel) -> Vec<Ins> {
    warp::decode(&k.code)
}

fn sheet(q: &[u32; 64]) -> Sheet {
    let old = field(q, 576, 4) == 7;
    // Dove sta ciò che cambia: versione, profondità, argomenti con la loro misura, attese, registri, pila.
    let (version, deep, addr, len, bars, regs, stack) = if old {
        (0x17, 432, (928, 960, 8), field(q, 975, 17), 1467, 1496, 1504)
    } else {
        (0x21, 448, (1024, 1056, 17), 16 * field(q, 1075, 13), 955, 984, 992)
    };
    // Il programma, gli argomenti, i gruppi in fila, una pila sola.
    assert_eq!((field(q, 256, 32), field(q, addr.0, 32), field(q, addr.1, addr.2), field(q, 640, 8)), (AT as u32, ARGS as u32, 7, 1));
    assert_eq!((field(q, 416, 16), field(q, deep, 16), field(q, 608, 32), field(q, 576, 8)), (1, 1, 1 << 16 | 1, version));
    let shared = field(q, 544, 18);
    assert!(!old || field(q, 669, 3) * (16 << 10) >= shared, "la memoria del blocco non ci sta");
    Sheet { groups: field(q, 384, 32), width: field(q, 592, 16), shared, regs: field(q, regs, 8), len, bars: field(q, bars, 5), stack: field(q, stack, 24) }
}

fn group(code: &[Ins], s: &Sheet, g: u32, on: impl Iterator<Item = [u32; 2]>, m: &mut Ram) -> usize {
    let mut all: Vec<Warp> = on.map(|[w, on]| Warp::new(s.regs as usize, on, [w, g], s.stack as usize / 16 - 32)).collect();
    warp::group(code, &mut all, m);
    all.iter().map(|w| w.count).sum()
}
