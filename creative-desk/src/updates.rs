//! Aggiornamenti di sistema da GitHub, con installazione atomica a due slot (A/B).
//! La build nuova viene scritta nello slot inattivo e verificata (SHA-256 nel manifest,
//! controllo fatto dalla `Source`). Solo se è intera si cambia lo slot di avvio, con una
//! sola scrittura atomica del puntatore. Se qualcosa fallisce, resta lo slot attuale.
//! Senza una `Source` collegata lo stato è `Unconfigured`: nessuna rete viene simulata.
use alloc::format;
use alloc::string::{String, ToString};

/// Build di questo sistema (da verificare: schema di numerazione delle build).
pub const BUILD: u32 = 1;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Manifest pubblicato con ogni release GitHub (`build = N` e `sha256 = hex`, una riga per chiave).
pub const MANIFEST_URL: &str = "https://github.com/Mecena-SRL/HaikuOS/releases/latest/download/manifest.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub build: u32,
    pub sha256: String,
}

/// Legge il manifest della release. `None` se manca una chiave o il numero non è valido.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let (mut build, mut sha256) = (None, None);
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "build" => build = v.trim().parse().ok(),
                "sha256" => sha256 = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    Some(Manifest { build: build?, sha256: sha256? })
}

/// Slot di avvio. Il sistema parte sempre dallo slot indicato dal puntatore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    pub fn other(self) -> Slot {
        match self {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }
}

/// Sorgente degli aggiornamenti (GitHub Releases, da collegare).
pub trait Source {
    /// Build più recente nel manifest; `None` se la sorgente non risponde.
    fn latest(&mut self) -> Option<u32>;
    /// Scarica la build nello slot `into` e ne verifica il digest. `true` solo se intera.
    fn stage(&mut self, build: u32, into: Slot) -> bool;
    /// Scrive il puntatore di avvio in modo atomico (un solo rename). `true` se riuscito.
    fn set_boot(&mut self, slot: Slot) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    UpToDate,
    Available(u32),
    /// Nuova build pronta nello slot inattivo: serve un riavvio.
    Reboot,
    Failed,
    /// Nessuna sorgente collegata.
    Unconfigured,
}

/// Testo di stato per l'utente.
pub fn describe(s: Status) -> String {
    match s {
        Status::Idle => "Nessun controllo ancora fatto".to_string(),
        Status::UpToDate => format!("Aggiornato (build {BUILD})"),
        Status::Available(b) => format!("Disponibile la build {b}"),
        Status::Reboot => "Pronto: riavvia per completare".to_string(),
        Status::Failed => "Errore: nessuna modifica applicata".to_string(),
        Status::Unconfigured => "Nessuna sorgente di aggiornamento collegata".to_string(),
    }
}

pub struct Updates {
    pub status: Status,
    /// Controllo automatico in background (da verificare: intervallo).
    pub auto: bool,
    /// Slot da cui si avvia ora.
    pub boot: Slot,
}

impl Default for Updates {
    fn default() -> Self {
        Self::new()
    }
}

impl Updates {
    pub fn new() -> Updates {
        Updates { status: Status::Idle, auto: true, boot: Slot::A }
    }

    /// Controlla il manifest e aggiorna lo stato.
    pub fn check(&mut self, src: Option<&mut dyn Source>) -> Status {
        self.status = match src {
            None => Status::Unconfigured,
            Some(s) => match s.latest() {
                None => Status::Failed,
                Some(b) if b > BUILD => Status::Available(b),
                Some(_) => Status::UpToDate,
            },
        };
        self.status
    }

    /// Installa in modo atomico: stage nello slot inattivo, poi cambio puntatore.
    /// Se un passo fallisce, il puntatore non cambia e lo slot attuale resta valido.
    pub fn install(&mut self, src: Option<&mut dyn Source>) -> Status {
        self.status = match (src, self.status) {
            (None, _) => Status::Unconfigured,
            (Some(s), Status::Available(b)) => {
                let target = self.boot.other();
                if s.stage(b, target) && s.set_boot(target) {
                    self.boot = target;
                    Status::Reboot
                } else {
                    Status::Failed
                }
            }
            (Some(_), _) => self.status,
        };
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    struct Fake {
        latest: Option<u32>,
        stage_ok: bool,
        boot_ok: bool,
        staged: Vec<Slot>,
        booted: Vec<Slot>,
    }
    impl Fake {
        fn new(latest: Option<u32>, stage_ok: bool, boot_ok: bool) -> Fake {
            Fake { latest, stage_ok, boot_ok, staged: Vec::new(), booted: Vec::new() }
        }
    }
    impl Source for Fake {
        fn latest(&mut self) -> Option<u32> {
            self.latest
        }
        fn stage(&mut self, _b: u32, into: Slot) -> bool {
            self.staged.push(into);
            self.stage_ok
        }
        fn set_boot(&mut self, slot: Slot) -> bool {
            self.booted.push(slot);
            self.boot_ok
        }
    }

    #[test]
    fn manifest_round_trip() {
        let m = parse_manifest("# release\nbuild = 7\nsha256 = ab12\n").unwrap();
        assert_eq!(m, Manifest { build: 7, sha256: "ab12".to_string() });
        assert!(parse_manifest("build = 7\n").is_none(), "manca sha256");
        assert!(parse_manifest("build = x\nsha256 = ab\n").is_none());
    }

    #[test]
    fn unconfigured_without_source() {
        let mut u = Updates::new();
        assert_eq!(u.check(None), Status::Unconfigured);
        assert_eq!(u.install(None), Status::Unconfigured);
    }

    #[test]
    fn atomic_install_switches_inactive_slot() {
        let mut u = Updates::new();
        let mut f = Fake::new(Some(BUILD + 1), true, true);
        assert_eq!(u.check(Some(&mut f)), Status::Available(BUILD + 1));
        assert_eq!(u.install(Some(&mut f)), Status::Reboot);
        assert_eq!(f.staged, [Slot::B]);
        assert_eq!(f.booted, [Slot::B]);
        assert_eq!(u.boot, Slot::B);
    }

    #[test]
    fn failed_stage_keeps_current_slot() {
        let mut u = Updates::new();
        let mut f = Fake::new(Some(BUILD + 1), false, true);
        u.check(Some(&mut f));
        assert_eq!(u.install(Some(&mut f)), Status::Failed);
        assert!(f.booted.is_empty(), "il puntatore non deve cambiare");
        assert_eq!(u.boot, Slot::A);
    }

    #[test]
    fn failed_pointer_switch_keeps_current_slot() {
        let mut u = Updates::new();
        let mut f = Fake::new(Some(BUILD + 1), true, false);
        u.check(Some(&mut f));
        assert_eq!(u.install(Some(&mut f)), Status::Failed);
        assert_eq!(u.boot, Slot::A);
    }

    #[test]
    fn install_needs_available() {
        let mut u = Updates::new();
        let mut f = Fake::new(Some(BUILD), true, true);
        assert_eq!(u.check(Some(&mut f)), Status::UpToDate);
        assert_eq!(u.install(Some(&mut f)), Status::UpToDate);
        assert!(f.staged.is_empty());
    }
}
