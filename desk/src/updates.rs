//! Aggiornamenti di sistema: stato, controllo, installazione e comandi via WhatsApp.
//! Le operazioni reali passano dal trait `Source` (rete o disco). Finché non c'è una sorgente
//! collegata, lo stato è `Unconfigured`: nessuna API esterna viene simulata.
//! Il monolite non decide nulla qui: l'autorizzazione è solo una lista fissa di mittenti.
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Build di questo sistema (da verificare: schema di numerazione delle build).
pub const BUILD: u32 = 1;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Numero massimo di mittenti WhatsApp autorizzati (limite fisso).
pub const MAX_SENDERS: usize = 4;

/// Sorgente degli aggiornamenti. Implementata dal sistema reale quando esisterà.
pub trait Source {
    /// Build più recente disponibile; `None` se la sorgente non risponde.
    fn latest(&mut self) -> Option<u32>;
    /// Installa la build indicata; `true` se riuscito.
    fn install(&mut self, build: u32) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    UpToDate,
    Available(u32),
    /// Installato: serve un riavvio.
    Reboot,
    Failed,
    /// Nessuna sorgente collegata.
    Unconfigured,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Status,
    Check,
    Install,
}

/// Riconosce un comando in italiano: "stato", "controlla", "installa".
pub fn parse(msg: &str) -> Option<Cmd> {
    match msg.trim().to_lowercase().as_str() {
        "stato" => Some(Cmd::Status),
        "controlla" => Some(Cmd::Check),
        "installa" => Some(Cmd::Install),
        _ => None,
    }
}

/// Testo di stato per l'utente (pannello e risposte WhatsApp).
pub fn describe(s: Status) -> String {
    match s {
        Status::Idle => "Nessun controllo ancora fatto".to_string(),
        Status::UpToDate => format!("Aggiornato (build {BUILD})"),
        Status::Available(b) => format!("Disponibile la build {b}"),
        Status::Reboot => "Installato: riavvia per completare".to_string(),
        Status::Failed => "Errore durante il controllo o l'installazione".to_string(),
        Status::Unconfigured => "Nessuna sorgente di aggiornamento collegata".to_string(),
    }
}

pub struct Updates {
    pub status: Status,
    /// Controllo automatico in background (da verificare: intervallo).
    pub auto: bool,
    /// Comandi da WhatsApp attivi. Spenti di default.
    pub whatsapp: bool,
    senders: Vec<String>,
}

impl Default for Updates {
    fn default() -> Self {
        Self::new()
    }
}

impl Updates {
    pub fn new() -> Updates {
        Updates { status: Status::Idle, auto: true, whatsapp: false, senders: Vec::new() }
    }

    /// Controlla la sorgente e aggiorna lo stato.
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

    /// Installa la build disponibile. Senza `Available` non fa nulla.
    pub fn install(&mut self, src: Option<&mut dyn Source>) -> Status {
        self.status = match (src, self.status) {
            (None, _) => Status::Unconfigured,
            (Some(s), Status::Available(b)) => {
                if s.install(b) {
                    Status::Reboot
                } else {
                    Status::Failed
                }
            }
            (Some(_), _) => self.status,
        };
        self.status
    }

    /// Autorizza un mittente WhatsApp. `false` se la lista è piena o il numero c'è già.
    pub fn allow(&mut self, sender: &str) -> bool {
        if self.senders.len() >= MAX_SENDERS || self.is_listed(sender) {
            return false;
        }
        self.senders.push(sender.to_string());
        true
    }

    pub fn revoke(&mut self, sender: &str) {
        self.senders.retain(|s| s != sender);
    }

    pub fn senders(&self) -> usize {
        self.senders.len()
    }

    fn is_listed(&self, sender: &str) -> bool {
        self.senders.iter().any(|s| s == sender)
    }

    /// Gestisce un messaggio WhatsApp in arrivo. Ritorna il testo di risposta da inviare.
    /// Ignora tutto se i comandi sono spenti o il mittente non è autorizzato.
    pub fn handle(&mut self, sender: &str, msg: &str, src: Option<&mut dyn Source>) -> Option<String> {
        if !self.whatsapp || !self.is_listed(sender) {
            return None;
        }
        match parse(msg)? {
            Cmd::Status => {}
            Cmd::Check => {
                self.check(src);
            }
            Cmd::Install => {
                self.install(src);
            }
        }
        Some(describe(self.status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Option<u32>, bool);
    impl Source for Fake {
        fn latest(&mut self) -> Option<u32> {
            self.0
        }
        fn install(&mut self, _b: u32) -> bool {
            self.1
        }
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse("  Controlla "), Some(Cmd::Check));
        assert_eq!(parse("installa"), Some(Cmd::Install));
        assert_eq!(parse("ciao"), None);
    }

    #[test]
    fn unconfigured_without_source() {
        let mut u = Updates::new();
        assert_eq!(u.check(None), Status::Unconfigured);
        assert_eq!(u.install(None), Status::Unconfigured);
    }

    #[test]
    fn check_then_install() {
        let mut u = Updates::new();
        let mut f = Fake(Some(BUILD + 1), true);
        assert_eq!(u.check(Some(&mut f)), Status::Available(BUILD + 1));
        assert_eq!(u.install(Some(&mut f)), Status::Reboot);
    }

    #[test]
    fn install_needs_available() {
        let mut u = Updates::new();
        let mut f = Fake(Some(BUILD), true);
        assert_eq!(u.check(Some(&mut f)), Status::UpToDate);
        assert_eq!(u.install(Some(&mut f)), Status::UpToDate);
    }

    #[test]
    fn whatsapp_only_for_allowed_senders() {
        let mut u = Updates::new();
        assert!(u.allow("+390000"));
        assert_eq!(u.handle("+390000", "stato", None), None, "comandi spenti");
        u.whatsapp = true;
        assert!(u.handle("+391111", "stato", None).is_none(), "mittente non autorizzato");
        assert!(u.handle("+390000", "stato", None).is_some());
        u.revoke("+390000");
        assert!(u.handle("+390000", "stato", None).is_none());
    }

    #[test]
    fn sender_list_is_bounded() {
        let mut u = Updates::new();
        for i in 0..MAX_SENDERS {
            assert!(u.allow(&format!("+39{i}")));
        }
        assert!(!u.allow("+39999"));
        assert!(!u.allow("+390"), "duplicato");
    }
}
