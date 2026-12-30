//! Frequenza e turbo della CPU (`cpu/src/pstate.rs`): ogni core regola sé stesso all'avvio, dopo la sospensione e
//! quando si stacca o si riattacca l'alimentatore. Mai provato su una CPU vera; sotto un ipervisore non fa nulla.
use core::arch::x86_64::__cpuid;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_cpu::pstate::{self, Msr, Set, Way};

use crate::console::{put_dec, puts};
use crate::{idt, microcode};

struct Here;

impl Msr for Here {
    fn cpuid(&mut self, leaf: u32) -> [u32; 4] {
        let r = __cpuid(leaf);
        [r.eax, r.ebx, r.ecx, r.edx]
    }
    fn read(&mut self, n: u32) -> u64 {
        // SAFETY: `pstate` legge solo registri che questa CPU dichiara.
        unsafe { microcode::rdmsr(n) }
    }
    fn write(&mut self, n: u32, v: u64) -> bool {
        // SAFETY: registri di frequenza, coi valori limitati a quelli dichiarati; un rifiuto torna come esito.
        unsafe { microcode::ucode_wrmsr(n, v) == 0 }
    }
}

/// Cosa si vuole: bit 0 = a batteria; il resto cresce a ogni richiesta. Parte da 2, diverso da ogni `SEEN`.
static WANT: AtomicU32 = AtomicU32::new(2);
static SEEN: [AtomicU32; idt::CPUS] = [const { AtomicU32::new(0) }; idt::CPUS];

/// Regola questo core da capo: all'accensione i registri sono quelli del firmware.
pub fn cpu_init() -> Set {
    let w = WANT.load(Relaxed);
    SEEN[idt::cpu()].store(w, Relaxed);
    pstate::apply(&mut Here, w & 1 != 0)
}

/// Prima di dormire: se nel frattempo è cambiata l'alimentazione, questo core si adegua.
pub fn poll() {
    if SEEN[idt::cpu()].load(Relaxed) != WANT.load(Relaxed) {
        cpu_init();
    }
}

/// L'alimentatore è stato staccato o riattaccato? Solo dal core di avvio.
pub fn power(battery: bool) {
    let w = WANT.load(Relaxed);
    if w & 1 != battery as u32 {
        WANT.store((w | 1).wrapping_add(1) | battery as u32, Relaxed);
        poll();
    }
}

/// Core di avvio, con una riga nel registro.
pub fn init() {
    let s = cpu_init();
    puts("[cpu] frequenza: ");
    puts(s.way.name());
    if s.way != Way::Firmware {
        for (t, v) in [(", da ", s.min), (" a ", s.max), (" (senza turbo ", s.base)] {
            puts(t);
            put_dec(v as u32);
        }
        puts(")");
    }
    puts("\n");
}
