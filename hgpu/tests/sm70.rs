//! Traduttore NVIDIA per Turing e Ampere.
mod caso;
mod nv;
mod warp;

use haiku_gpu::nv::{emit as to, Arch, Kernel};
use haiku_gpu::{Code, Error};
use nv::{field, Sheet, ARGS};
use warp::sm70::{self, Ins, Warp};
use warp::Ram;

/// Dove comincia il programma.
const AT: u64 = 0x1_8765_4300_1280;

/// Metà programmi per un Turing, metà per un Ampere.
fn emit(p: Code) -> Result<Kernel, Error> {
    let k = to(p, Arch::Turing)?;
    if k.code.len() / 4 % 2 == 0 { Ok(k) } else { to(p, Arch::Ampere) }
}

fn decode(k: &Kernel) -> Vec<Ins> {
    sm70::decode(&k.code, field(&k.launch(AT, ARGS, 1), 576, 8) == 0x30)
}

fn sheet(q: &[u32; 64]) -> Sheet {
    let new = field(q, 576, 8) == 0x30;
    // Il programma, gli argomenti, i gruppi in fila.
    assert_eq!((field(q, 1536, 32), field(q, 1568, 17), field(q, 256, 32)), (AT as u32, (AT >> 32) as u32, 0));
    assert_eq!((field(q, 1024, 32), field(q, 1056, 17), field(q, 640, 8)), (ARGS as u32, 7, 1));
    assert_eq!((field(q, 416, 16), field(q, 448, 16), field(q, 608, 32), field(q, 576, 8)), (1, 1, 1 << 16 | 1, if new { 0x30 } else { 0x22 }));
    let (shared, width, regs) = (field(q, 544, 18), field(q, 592, 16), field(q, 648, 9));
    // Quanta memoria del blocco dà un'unità: basta a un gruppo, meglio se a tutti quelli che ci stanno insieme.
    let bits = if new { 6 } else { 7 };
    let size = |at| (field(q, at, bits) - 1) * 4 << 10;
    let (least, most, want) = (size(562), size(569), size(657));
    assert!(shared <= least && least <= want && want <= most && most == if new { 100 << 10 } else { 64 << 10 });
    let warps = (2048 / regs.next_multiple_of(8) & !3).min(32);
    assert!(want == most || want >= shared * (warps / width.div_ceil(32)));
    let bars = field(q, if new { 763 } else { 955 }, 5);
    Sheet { groups: field(q, 384, 32), width, shared, regs, len: 16 * field(q, 1075, 13), bars, stack: 0 }
}

fn group(code: &[Ins], s: &Sheet, g: u32, on: impl Iterator<Item = [u32; 2]>, m: &mut Ram) -> usize {
    let mut all: Vec<Warp> = on.map(|[w, on]| Warp::new(s.regs as usize, on, [w, g])).collect();
    sm70::group(code, &mut all, m);
    all.iter().map(|w| w.count).sum()
}
