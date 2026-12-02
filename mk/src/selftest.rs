//! Prova del canale all'avvio, uguale su x86-64 e ARM64: code condivise, campanello, guasti.
//! Due driver di prova: `eco` (risponde) e `rotto` (risponde male). Nessun hardware coinvolto.

use crate::ring::Link;
use crate::supervisor::{Reason, Supervisor, Verdict};

const ECO: u8 = 1;
const ROTTO: u8 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Risposte corrette di `eco` su 4 richieste.
    pub echoed: u8,
    /// `rotto`: riavviato una volta, poi fermato.
    pub restart_then_stop: bool,
    /// `eco` senza battito → guasto per timeout.
    pub watchdog: bool,
    /// `eco` risponde ancora dopo il fermo di `rotto`.
    pub isolated: bool,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.echoed == 4 && self.restart_then_stop && self.watchdog && self.isolated
    }
}

/// Un giro del driver `eco`: rimanda ogni richiesta con il primo byte = 1 (tag risposta).
fn eco(link: &mut Link<8>) -> u8 {
    let ((_, _), (mut rx, mut tx)) = link.split();
    let mut n = 0;
    if rx.take_bell() {
        while let Some(s) = rx.recv() {
            let mut out = s;
            out.data[0] = 1;
            if tx.send(out.payload()).is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// Lato monolite: conta le risposte valide in coda.
fn replies(link: &mut Link<8>) -> usize {
    let ((_, mut rx), _) = link.split();
    let _ = rx.take_bell();
    let mut good = 0;
    while let Some(s) = rx.recv() {
        if s.len == 2 && s.data[0] == 1 {
            good += 1;
        }
    }
    good
}

pub fn run() -> Report {
    let mut r = Report::default();
    let mut eco_link = Link::<8>::new();
    let mut sup = Supervisor::<3>::new(2, 1);
    sup.watch(ECO, 0);
    sup.watch(ROTTO, 0);

    // 1. Richieste a `eco` sulla coda condivisa.
    {
        let ((mut tx, _), _) = eco_link.split();
        for i in 0..4u8 {
            let _ = tx.send(&[0, i]);
        }
    }
    eco(&mut eco_link);
    sup.beat(ECO, 1);
    r.echoed = replies(&mut eco_link) as u8;

    // 2. `rotto` manda un messaggio non valido due volte: riavvio, poi stop.
    let a = sup.report(ROTTO, Reason::BadMsg);
    let b = sup.report(ROTTO, Reason::BadMsg);
    r.restart_then_stop = matches!(a, Some(f) if f.verdict == Verdict::Restart)
        && matches!(b, Some(f) if f.verdict == Verdict::Stop)
        && sup.is_stopped(ROTTO)
        && sup.report(ROTTO, Reason::BadMsg).is_none();

    // 3. `eco` lavora ancora (isolamento), poi smette di battere → watchdog.
    {
        let ((mut tx, _), _) = eco_link.split();
        let _ = tx.send(&[0, 9]);
    }
    let n = eco(&mut eco_link);
    sup.beat(ECO, 2);
    r.isolated = n == 1 && replies(&mut eco_link) == 1 && !sup.is_stopped(ECO);
    r.watchdog = sup.check(3).is_none() && matches!(sup.check(5), Some(f) if f.ep == ECO && f.reason == Reason::Timeout);
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn prova_avvio_passa() {
        assert!(super::run().ok(), "{:?}", super::run());
    }
}
