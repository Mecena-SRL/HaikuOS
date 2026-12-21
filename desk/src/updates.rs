//! Aggiornamenti di sistema da GitHub, atomici con due slot A/B (docs/aggiornamenti.md).
//! Il lavoro vero (rete, firma, disco, `grubenv`) lo fa il kernel con gli `Hooks`: qui c'è
//! solo lo stato che le Impostazioni mostrano. Senza kernel lo stato è `Unconfigured`.
use alloc::format;
use alloc::string::{String, ToString};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Build di questo sistema: `HAIKU_BUILD` a compilazione (la CI la imposta), se no 1.
pub fn build() -> u32 {
    option_env!("HAIKU_BUILD").and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// Cartella della release per canale (`manifest.txt` e `slot.tar`).
pub fn base(anteprima: bool) -> &'static str {
    if anteprima {
        "https://github.com/Mecena-SRL/HaikuOS/releases/download/anteprima"
    } else {
        "https://github.com/Mecena-SRL/HaikuOS/releases/latest/download"
    }
}

/// Servizi del kernel.
pub struct Hooks {
    /// Slot in uso (`b'a'`/`b'b'`) e build dell'altro; `None` se il disco non ha gli slot.
    pub slots: fn() -> Option<(u8, Option<u32>)>,
    /// Build pubblicata sul canale (firma già verificata).
    pub check: fn(bool) -> Result<u32, String>,
    /// Scarica, verifica e scrive lo slot libero, poi lo prova al prossimo avvio.
    pub install: fn(bool) -> Result<u32, String>,
    /// Prossimo avvio dall'altro slot.
    pub rollback: fn() -> bool,
    pub reboot: fn(),
}

static HOOKS: AtomicPtr<Hooks> = AtomicPtr::new(null_mut());

pub fn set_hooks(h: &'static Hooks) {
    HOOKS.store(h as *const Hooks as *mut Hooks, Ordering::Relaxed);
}

fn hooks() -> Option<&'static Hooks> {
    // SAFETY: arriva solo da `set_hooks`, con un riferimento `'static`.
    unsafe { HOOKS.load(Ordering::Relaxed).as_ref() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    UpToDate,
    Available(u32),
    /// Scaricamento chiesto: vero quando lo stato è già sullo schermo (il lavoro blocca).
    Working(bool),
    /// Build pronta nello slot libero: serve un riavvio.
    Ready(u32),
    Failed(String),
    /// Chiavetta o disco senza slot: non si aggiorna da qui.
    NoSlots,
    /// Nessun kernel collegato (anteprime, prove).
    Unconfigured,
}

pub fn describe(s: &Status) -> String {
    match s {
        Status::Idle => "Nessun controllo ancora fatto".to_string(),
        Status::UpToDate => "Il sistema è aggiornato".to_string(),
        Status::Available(b) => format!("Disponibile la build {b}"),
        Status::Working(_) => "Scaricamento e verifica: lo schermo resta fermo finché non finisce".to_string(),
        Status::Ready(b) => format!("Build {b} pronta: riavvia per applicarla"),
        Status::Failed(e) => format!("Non riuscito, niente è cambiato: {e}"),
        Status::NoSlots => "Da chiavetta o vecchia installazione: reinstalla per gli aggiornamenti".to_string(),
        Status::Unconfigured => "Aggiornamenti non disponibili qui".to_string(),
    }
}

pub struct Updates {
    pub status: Status,
}

impl Default for Updates {
    fn default() -> Self {
        Self::new()
    }
}

impl Updates {
    pub fn new() -> Updates {
        Updates { status: Status::Idle }
    }

    /// Slot in uso e build dell'altro (per «Torna alla versione precedente»).
    pub fn slots(&self) -> Option<(u8, Option<u32>)> {
        (hooks()?.slots)()
    }

    pub fn check(&mut self, anteprima: bool) -> &Status {
        self.status = match hooks() {
            None => Status::Unconfigured,
            Some(h) if (h.slots)().is_none() => Status::NoSlots,
            Some(h) => match (h.check)(anteprima) {
                Ok(b) if b > build() => Status::Available(b),
                Ok(_) => Status::UpToDate,
                Err(e) => Status::Failed(e),
            },
        };
        &self.status
    }

    /// Scrive la build nello slot libero; lo slot in uso resta com'è finché non si riavvia.
    pub fn install(&mut self, anteprima: bool) -> &Status {
        if let (Some(h), Status::Available(_) | Status::Working(_)) = (hooks(), &self.status) {
            self.status = match (h.install)(anteprima) {
                Ok(b) => Status::Ready(b),
                Err(e) => Status::Failed(e),
            };
        }
        &self.status
    }

    pub fn rollback(&mut self) -> bool {
        let ok = hooks().is_some_and(|h| (h.rollback)());
        if ok {
            self.status = Status::Ready(self.slots().and_then(|s| s.1).unwrap_or(0));
        }
        ok
    }

    pub fn reboot(&self) {
        if let Some(h) = hooks() {
            (h.reboot)()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controllo_installazione_e_ritorno() {
        static H: Hooks = Hooks {
            slots: || Some((b'a', Some(1))),
            check: |ant| Ok(if ant { 9 } else { 1 }),
            install: |_| Ok(9),
            rollback: || true,
            reboot: || {},
        };
        let mut u = Updates::new();
        assert_eq!(*u.check(false), Status::Unconfigured, "senza kernel");
        assert!(!u.rollback());
        set_hooks(&H);
        assert_eq!(*u.check(false), Status::UpToDate);
        assert_eq!(*u.install(false), Status::UpToDate, "niente da installare");
        assert_eq!(*u.check(true), Status::Available(9));
        assert_eq!(*u.install(true), Status::Ready(9));
        assert!(u.rollback());
        assert_eq!(u.status, Status::Ready(1));
    }
}
