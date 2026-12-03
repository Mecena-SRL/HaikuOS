//! Guasti dei driver: watchdog, riavvio con limite, poi stop. Lo usa il monolite.
//!
//! - Ogni driver dà un battito (`beat`) a ogni giro. Senza battiti per `timeout` tick → guasto.
//! - Un guasto (watchdog o segnalato: panic, messaggio non valido, DMA fuori zona) dà un `Fault`.
//! - Fino a `max` riavvii il verdetto è `Restart`; poi `Stop` e il driver resta fermo.
//! - Il guasto di un driver non tocca gli altri: stato per endpoint, nessun campo condiviso.
//! Il formato del messaggio di guasto (tag 0xFF) lo definisce `proto.rs` del monolite.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    Timeout = 1,
    Panic = 2,
    BadMsg = 3,
    /// Accesso DMA fuori dalla zona concessa (IOMMU o controllo software).
    Dma = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Restart,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub ep: u8,
    pub reason: Reason,
    pub restarts: u8,
    pub verdict: Verdict,
}

impl Fault {
    /// Payload di guasto per il monolite: [0xFF, ep, motivo, riavvii].
    pub fn encode(&self) -> [u8; 4] {
        [0xFF, self.ep, self.reason as u8, self.restarts]
    }
}

/// Watchdog per `E` endpoint.
pub struct Supervisor<const E: usize> {
    last: [u32; E],
    restarts: [u8; E],
    watched: [bool; E],
    stopped: [bool; E],
    timeout: u32,
    max: u8,
}

impl<const E: usize> Supervisor<E> {
    pub const fn new(timeout: u32, max: u8) -> Self {
        Self { last: [0; E], restarts: [0; E], watched: [false; E], stopped: [false; E], timeout, max }
    }

    /// Inizia a sorvegliare `ep` dal tick `now`.
    pub fn watch(&mut self, ep: u8, now: u32) {
        if let Some(w) = self.watched.get_mut(ep as usize) {
            *w = true;
            self.last[ep as usize] = now;
        }
    }

    pub fn beat(&mut self, ep: u8, now: u32) {
        if let Some(l) = self.last.get_mut(ep as usize) {
            *l = now;
        }
    }

    pub fn is_stopped(&self, ep: u8) -> bool {
        self.stopped.get(ep as usize).copied().unwrap_or(true)
    }

    /// Registra un guasto e decide. Dopo `Restart` il chiamante riavvia il driver e richiama `watch`.
    pub fn report(&mut self, ep: u8, reason: Reason) -> Option<Fault> {
        let e = ep as usize;
        if e >= E || self.stopped[e] {
            return None;
        }
        let verdict = if self.restarts[e] < self.max {
            self.restarts[e] += 1;
            Verdict::Restart
        } else {
            self.stopped[e] = true;
            self.watched[e] = false;
            Verdict::Stop
        };
        Some(Fault { ep, reason, restarts: self.restarts[e], verdict })
    }

    /// Primo endpoint senza battito da più di `timeout` tick: lo segnala come guasto.
    pub fn check(&mut self, now: u32) -> Option<Fault> {
        let e = (0..E).find(|&e| self.watched[e] && now.wrapping_sub(self.last[e]) > self.timeout)?;
        self.last[e] = now;
        self.report(e as u8, Reason::Timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riavvio_poi_stop_e_isolamento() {
        let mut s = Supervisor::<3>::new(5, 2);
        s.watch(1, 0);
        s.watch(2, 0);
        assert_eq!(s.report(1, Reason::Panic).unwrap().verdict, Verdict::Restart);
        assert_eq!(s.report(1, Reason::Panic).unwrap().verdict, Verdict::Restart);
        let f = s.report(1, Reason::Dma).unwrap();
        assert_eq!((f.verdict, f.encode()), (Verdict::Stop, [0xFF, 1, 4, 2]));
        assert!(s.is_stopped(1) && !s.is_stopped(2));
        assert!(s.report(9, Reason::Panic).is_none());
    }

    #[test]
    fn watchdog() {
        let mut s = Supervisor::<2>::new(3, 0);
        s.watch(1, 0);
        s.beat(1, 3);
        assert!(s.check(6).is_none());
        let f = s.check(7).unwrap();
        assert_eq!((f.ep, f.reason, f.verdict), (1, Reason::Timeout, Verdict::Stop));
        assert!(s.check(100).is_none());
    }
}
