//! Cosa fare quando un'operazione fallisce. Regola di sicurezza: non si torna mai al chiamante con
//! richieste ancora in volo, perché il controller potrebbe scrivere in memoria già liberata, e un
//! completamento in ritardo potrebbe sembrare quello di una richiesta nuova con lo stesso tag.
//!
//! - errore del disco, niente in volo: si riporta e basta;
//! - errore con richieste in volo: si azzera il controller, poi si riporta;
//! - disco muto o controller guasto: si azzera e si riprova **una** volta;
//! - ha perso corrente (sospensione): si rimette in servizio prima di usarlo;
//! - di nuovo muto, o azzeramento fallito: disco fuori servizio, ogni chiamata torna subito.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Riportare l'errore.
    Return,
    /// Azzerare il controller, poi riportare l'errore.
    Reset,
    /// Azzerare il controller e riprovare l'operazione.
    ResetRetry,
    /// Spegnere il disco: fuori servizio fino al riavvio.
    Offline,
}

/// Decisione dopo il tentativo numero `attempt` (da 0) finito con `e`. `in_flight`: il controller
/// ha ancora richieste non completate.
pub fn action(e: Error, in_flight: bool, attempt: u32) -> Action {
    match e {
        Error::Timeout | Error::Controller | Error::BadTag if attempt == 0 => Action::ResetRetry,
        Error::Timeout | Error::Controller | Error::BadTag => Action::Offline,
        _ if in_flight => Action::Reset,
        _ => Action::Return,
    }
}

/// Un disco che si può azzerare e spegnere.
pub trait Recover {
    fn offline(&self) -> bool;
    fn in_flight(&self) -> bool;
    /// Il disco ha perso corrente o è stato addormentato dall'ultimo `reset`: i suoi registri non
    /// valgono più, e un comando mandato così può sembrare riuscito senza aver fatto nulla.
    fn stale(&self) -> bool;
    /// Ferma ogni DMA e rimette il disco in servizio. `false`: non riuscito.
    fn reset(&mut self) -> bool;
    /// Ferma ogni DMA e segna il disco fuori servizio.
    fn shut(&mut self);
}

/// Esegue `op` con la regola qui sopra.
pub fn guarded<D: Recover>(d: &mut D, mut op: impl FnMut(&mut D) -> Result<(), Error>) -> Result<(), Error> {
    if d.offline() {
        return Err(Error::Controller);
    }
    if d.stale() && !d.reset() {
        d.shut();
        return Err(Error::Controller);
    }
    let mut attempt = 0;
    loop {
        let Err(e) = op(d) else { return Ok(()) };
        let a = action(e, d.in_flight(), attempt);
        let shut = a == Action::Offline || (a != Action::Return && !d.reset());
        if shut {
            d.shut();
        }
        if shut || a != Action::ResetRetry {
            return Err(e);
        }
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Disco finto: `script` dà l'esito di ogni tentativo e se lascia richieste in volo.
    struct Fake {
        script: Vec<(Result<(), Error>, bool)>,
        reset_ok: bool,
        flying: bool,
        stale: bool,
        off: bool,
        resets: u32,
        calls: u32,
    }

    impl Recover for Fake {
        fn offline(&self) -> bool {
            self.off
        }
        fn in_flight(&self) -> bool {
            self.flying
        }
        fn stale(&self) -> bool {
            self.stale
        }
        fn reset(&mut self) -> bool {
            self.resets += 1;
            if self.reset_ok {
                self.stale = false;
                self.flying = false;
            }
            self.reset_ok
        }
        fn shut(&mut self) {
            self.off = true;
            self.flying = false;
        }
    }

    extern crate std;
    use std::{vec, vec::Vec};

    fn go(script: Vec<(Result<(), Error>, bool)>, reset_ok: bool) -> (Result<(), Error>, Fake) {
        let mut f = Fake { script, reset_ok, flying: false, stale: false, off: false, resets: 0, calls: 0 };
        let r = guarded(&mut f, |d| {
            assert!(!d.flying, "nuovo tentativo con richieste vecchie in volo");
            let (r, fl) = d.script.remove(0);
            d.calls += 1;
            d.flying = fl;
            r
        });
        assert!(!f.flying, "tornato al chiamante con richieste in volo");
        (r, f)
    }

    #[test]
    fn riuscita_ed_errore_semplice() {
        let (r, f) = go(vec![(Ok(()), false)], true);
        assert_eq!((r, f.resets), (Ok(()), 0));
        let (r, f) = go(vec![(Err(Error::Device(0x81)), false)], true);
        assert_eq!((r, f.resets, f.calls, f.off), (Err(Error::Device(0x81)), 0, 1, false));
    }

    #[test]
    fn errore_con_richieste_in_volo_azzera_ma_non_riprova() {
        let (r, f) = go(vec![(Err(Error::Device(1)), true)], true);
        assert_eq!((r, f.resets, f.calls, f.off), (Err(Error::Device(1)), 1, 1, false));
    }

    #[test]
    fn muto_una_volta_poi_riprende() {
        let (r, f) = go(vec![(Err(Error::Timeout), true), (Ok(()), false)], true);
        assert_eq!((r, f.resets, f.calls, f.off), (Ok(()), 1, 2, false));
    }

    #[test]
    fn muto_due_volte_fuori_servizio() {
        let (r, mut f) = go(vec![(Err(Error::Timeout), true), (Err(Error::Timeout), true)], true);
        assert_eq!((r, f.calls, f.off), (Err(Error::Timeout), 2, true));
        // Da qui ogni chiamata torna subito, senza toccare il disco.
        assert_eq!(guarded(&mut f, |_| panic!("disco spento")), Err(Error::Controller));
    }

    #[test]
    fn dopo_la_sospensione_si_riaccende_prima_di_usarlo() {
        let fake = |reset_ok| Fake { script: vec![], reset_ok, flying: false, stale: true, off: false, resets: 0, calls: 0 };
        let mut f = fake(true);
        let op = |d: &mut Fake| {
            assert!(!d.stale, "comando a un disco non riacceso");
            Ok(())
        };
        assert_eq!(guarded(&mut f, op), Ok(()));
        assert_eq!(guarded(&mut f, op), Ok(()));
        assert_eq!(f.resets, 1);
        let mut f = fake(false);
        assert_eq!(guarded(&mut f, op), Err(Error::Controller));
        assert!(f.off);
    }

    #[test]
    fn azzeramento_fallito_fuori_servizio() {
        let (r, f) = go(vec![(Err(Error::Timeout), true)], false);
        assert_eq!((r, f.calls, f.off), (Err(Error::Timeout), 1, true));
        let (r, f) = go(vec![(Err(Error::Device(1)), true)], false);
        assert_eq!((r, f.off), (Err(Error::Device(1)), true));
    }
}
