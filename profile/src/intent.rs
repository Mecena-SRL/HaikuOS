//! Intento dichiarato dal programma (stile classi QoS di Apple, docs/machine-profile.md §4).
//! Il programma dice cosa vuole; qui si decide su quale tipo di core e con quanti thread.
//! Il programma non può chiedere un core preciso o una frequenza. Le quote restano del monolite.

use crate::hw::{CoreClass, Hw};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Interfaccia e input: bassa latenza.
    Interactive,
    /// Compilazione, rendering: throughput.
    Compute,
    /// Indicizzazione, backup: quando la macchina è libera.
    Background,
    /// Risparmio energetico.
    Saving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub class: CoreClass,
    /// Thread consigliati: almeno 1, mai più dei core.
    pub threads: u16,
}

/// Dove far girare un programma con questo intento. `on_battery` riduce i thread.
pub fn place(intent: Intent, hw: &Hw, on_battery: bool) -> Placement {
    let (p, e) = (hw.perf_cores, hw.eff_cores);
    let fast = if p > 0 { CoreClass::Performance } else { CoreClass::Efficiency };
    let slow = if e > 0 { CoreClass::Efficiency } else { CoreClass::Performance };
    let (class, threads) = match intent {
        Intent::Interactive => (fast, 1),
        Intent::Compute if on_battery => (fast, (p.max(e) / 2).max(1)),
        Intent::Compute => (fast, hw.cores()),
        Intent::Background if on_battery => (slow, 1),
        Intent::Background => (slow, (e / 2).max(1)),
        Intent::Saving => (slow, 1),
    };
    Placement { class, threads: threads.clamp(1, hw.cores()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::Arch;

    fn ibrida() -> Hw {
        let mut h = Hw::new(Arch::X86_64);
        h.perf_cores = 8;
        h.eff_cores = 16;
        h
    }

    #[test]
    fn cpu_ibrida() {
        let h = ibrida();
        assert_eq!(place(Intent::Interactive, &h, false), Placement { class: CoreClass::Performance, threads: 1 });
        assert_eq!(place(Intent::Compute, &h, false), Placement { class: CoreClass::Performance, threads: 24 });
        assert_eq!(place(Intent::Compute, &h, true).threads, 8);
        assert_eq!(place(Intent::Background, &h, false), Placement { class: CoreClass::Efficiency, threads: 8 });
        assert_eq!(place(Intent::Background, &h, true).threads, 1);
        assert_eq!(place(Intent::Saving, &h, false), Placement { class: CoreClass::Efficiency, threads: 1 });
    }

    #[test]
    fn un_solo_core() {
        let h = Hw::new(Arch::X86_64);
        for i in [Intent::Interactive, Intent::Compute, Intent::Background, Intent::Saving] {
            for b in [false, true] {
                assert_eq!(place(i, &h, b), Placement { class: CoreClass::Performance, threads: 1 });
            }
        }
    }

    #[test]
    fn gba() {
        assert_eq!(place(Intent::Compute, &Hw::gba(), false).threads, 1);
    }
}
