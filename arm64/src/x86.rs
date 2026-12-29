//! Carica l'app dei programmi x86 (`apps/x86arm`) e la esegue in EL0: è troppo grande per le pagine delle altre app, e ha
//! una sua regione di blocchi da 2 MB. Il kernel non traduce nulla. Solo con la feature `x86` (`scripts/test-x86.sh`).
use core::ptr::addr_of_mut;

use crate::{mmu, user};

static APP: &[u8] = include_bytes!(env!("X86ARM"));
const BLOCK: usize = 2 << 20;
const SIZE: usize = 64 << 20;
/// In fondo, la finestra del traduttore: i soli blocchi che l'app può rendere eseguibili (`svc` 101). La pila sta sotto.
pub const JIT: usize = 4 << 20;
#[repr(C, align(0x200000))]
struct Region([u8; SIZE]);
static mut REGION: Region = Region([0; SIZE]);

/// Vero se l'app esce con 0.
pub fn run() -> bool {
    // SAFETY: l'app non gira ancora, e la regione è solo sua.
    let mem = unsafe { &mut (*addr_of_mut!(REGION)).0 };
    let Ok(image) = haiku_elfload::parse64(APP, haiku_elfload::EM_AARCH64) else { return false };
    let mut code = 0;
    for s in image.segments() {
        let Ok(s) = s else { return false };
        let Some(at) = s.vaddr.checked_sub(mmu::USER_BASE).map(|a| a as usize).filter(|&a| a.saturating_add(s.memsz as usize) <= SIZE - JIT - BLOCK) else { return false };
        mem[at..at + s.file.len()].copy_from_slice(s.file);
        // I blocchi prima dei dati sono codice e sola lettura.
        if s.flags & 2 == 0 {
            code = code.max((at + s.memsz as usize).div_ceil(BLOCK));
        }
    }
    let pa = mem.as_ptr() as u64;
    mmu::sync_icache(pa, (code * BLOCK) as u64);
    let Some(ttbr) = mmu::big_space(pa, SIZE / BLOCK, code) else { return false };
    user::run_big(ttbr, image.entry, mmu::USER_BASE + (SIZE - JIT) as u64, mem) == 0
}
