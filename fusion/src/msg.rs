//! Messaggi tra il coordinatore e i microkernel di risorsa, fence, lavoro di prova.
//!
//! Ogni microkernel di risorsa (una GPU, la CPU) ha la propria coda fissa. Il coordinatore manda
//! `ToDevice` e legge `FromDevice`; non tocca mai la memoria o i registri del dispositivo.
//! Il dispositivo esegue il lavoro nel **proprio** linguaggio (comandi NVIDIA, AMD, Intel, codice
//! CPU): il messaggio dice solo quale intervallo di unità fare.

use haiku_mk::Error as MkError;

use crate::model::Measure;

/// Dal coordinatore al microkernel di risorsa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToDevice {
    /// Esegui il lavoro di prova e rispondi con le misure (`FromDevice::Measured`).
    Probe,
    /// Esegui le unità `start..end` del lavoro con seme `seed`. `seq` è il numero di fence.
    Run { seq: u64, seed: u64, start: u64, end: u64, bytes_per_unit: u32 },
}

/// Dal microkernel di risorsa al coordinatore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromDevice {
    Measured(Measure),
    /// Parte completata: somma dei risultati e istanti (ns) di inizio e fine sul dispositivo.
    Done { seq: u64, sum: u64, start_ns: u64, end_ns: u64 },
    /// Il dispositivo ha segnalato un errore su questa parte.
    Failed { seq: u64 },
}

/// Lato coordinatore di un microkernel di risorsa.
///
/// Nel simulatore il tempo è esplicito (`now_ns`) e `next_event` dice quando arriva il prossimo
/// completamento. Su hardware vero il tempo è l'orologio di sistema e l'evento è l'interrupt o
/// la fence della GPU: **da verificare** con i driver reali (virtio-gpu, Intel).
pub trait Backend {
    /// Mette un messaggio nella coda del dispositivo. `Full` = coda piena, `Stopped` = sparito.
    fn send(&mut self, now_ns: u64, msg: ToDevice) -> Result<(), MkError>;
    /// Prossima risposta pronta entro `now_ns`, se c'è.
    fn poll(&mut self, now_ns: u64) -> Option<FromDevice>;
    /// Istante della prossima risposta in coda (solo simulazione).
    fn next_event(&self) -> Option<u64>;
}

/// Fence a contatore monotono (come `sim/src/fence.rs`, senza heap).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fence {
    next: u64,
    done: u64,
}

impl Fence {
    pub const fn new() -> Fence {
        Fence { next: 0, done: 0 }
    }

    /// Numero per il prossimo invio (da 1; 0 = nulla in attesa).
    pub fn next_seq(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Completamento fino a `seq`. Non torna mai indietro e non supera gli invii.
    pub fn signal(&mut self, seq: u64) {
        self.done = self.done.max(seq.min(self.next));
    }

    pub fn is_done(&self, seq: u64) -> bool {
        seq != 0 && seq <= self.done
    }

    pub fn completed(&self) -> u64 {
        self.done
    }
}

/// Lavoro di prova: risultato dell'unità `u` (splitmix64). Serve a verificare che ogni unità sia
/// fatta una volta sola: la somma di tutte le parti deve uguagliare `range_sum(seed, 0, units)`.
pub fn unit_value(seed: u64, u: u64) -> u64 {
    let mut z = seed ^ u.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Somma (con avvolgimento) dei risultati delle unità `start..end`.
pub fn range_sum(seed: u64, start: u64, end: u64) -> u64 {
    (start..end).fold(0u64, |a, u| a.wrapping_add(unit_value(seed, u)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fence_monotona() {
        let mut f = Fence::new();
        let a = f.next_seq();
        let b = f.next_seq();
        assert!(!f.is_done(a) && !f.is_done(0));
        f.signal(99); // oltre gli invii: si ferma a b
        assert_eq!(f.completed(), b);
        f.signal(a); // non torna indietro
        assert!(f.is_done(b));
    }

    #[test]
    fn somme_si_compongono() {
        let all = range_sum(7, 0, 1000);
        let parts = range_sum(7, 0, 333).wrapping_add(range_sum(7, 333, 900)).wrapping_add(range_sum(7, 900, 1000));
        assert_eq!(all, parts);
        // Una unità fatta due volte cambia la somma.
        assert_ne!(all, parts.wrapping_add(unit_value(7, 5)));
    }
}
