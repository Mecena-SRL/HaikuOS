//! Accesso alla schermata di blocco: password con hash Argon2id (crate `haiku-setup`) e attesa
//! crescente dopo gli errori. Senza password impostata si entra con Invio (come oggi).
//! Puro: il tempo arriva dal chiamante in millisecondi.
use alloc::string::String;
use haiku_setup::password::{Hash, COST, SALT_LEN};

/// Tentativi liberi prima dell'attesa.
const FREE: u32 = 3;
/// Attesa massima tra due tentativi: 5 minuti.
const MAX_WAIT_MS: u32 = 300_000;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Password sbagliata.
    Wrong,
    /// Troppi errori: riprovare tra questi millisecondi.
    Wait(u32),
}

#[derive(Default)]
pub struct Guard {
    hash: Option<Hash>,
    fails: u32,
    until: u32,
}

impl Guard {
    pub fn has_password(&self) -> bool {
        self.hash.is_some()
    }

    /// Imposta (o toglie, con `None`) la password. `salt` deve essere casuale.
    pub fn set(&mut self, pw: Option<&str>, salt: &[u8; SALT_LEN]) {
        self.set_with(pw, salt, COST);
    }

    pub fn set_with(&mut self, pw: Option<&str>, salt: &[u8; SALT_LEN], iterations: u32) {
        self.hash = pw.filter(|p| !p.is_empty()).map(|p| Hash::new(p.as_bytes(), salt, iterations));
        self.fails = 0;
    }

    /// Carica l'hash salvato (`argon2id$...`). Falso se il testo non è valido.
    pub fn load(&mut self, enc: &str) -> bool {
        self.hash = Hash::decode(enc);
        self.hash.is_some()
    }

    /// Hash da salvare su disco (mai la password in chiaro).
    pub fn encoded(&self) -> Option<String> {
        self.hash.map(|h| String::from(h.encode().as_str()))
    }

    /// Millisecondi da attendere prima del prossimo tentativo.
    pub fn wait(&self, now: u32) -> u32 {
        let left = self.until.wrapping_sub(now) as i32;
        left.max(0) as u32
    }

    /// Prova a sbloccare. Durante l'attesa la password non viene nemmeno controllata.
    pub fn try_unlock(&mut self, pw: &str, now: u32) -> Result<(), Refused> {
        let Some(h) = self.hash else { return Ok(()) };
        let w = self.wait(now);
        if w > 0 {
            return Err(Refused::Wait(w));
        }
        if h.verify(pw.as_bytes()) {
            self.fails = 0;
            if h.outdated(COST) {
                self.hash = Some(Hash::new(pw.as_bytes(), &h.salt, COST));
            }
            return Ok(());
        }
        self.fails += 1;
        if self.fails >= FREE {
            // 1 s, 2 s, 4 s ... fino a 5 minuti.
            let ms = 1000u32.checked_shl(self.fails - FREE).unwrap_or(MAX_WAIT_MS).min(MAX_WAIT_MS);
            self.until = now.wrapping_add(ms);
        }
        Err(Refused::Wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(pw: &str) -> Guard {
        let mut g = Guard::default();
        g.set_with(Some(pw), &[3; SALT_LEN], 10);
        g
    }

    #[test]
    fn senza_password_si_entra() {
        assert_eq!(Guard::default().try_unlock("", 0), Ok(()));
        let mut g = Guard::default();
        g.set_with(Some(""), &[1; SALT_LEN], 10);
        assert!(!g.has_password(), "password vuota = nessuna password");
    }

    #[test]
    fn giusta_e_sbagliata() {
        let mut g = guard("fudino");
        assert_eq!(g.try_unlock("fudin", 0), Err(Refused::Wrong));
        assert_eq!(g.try_unlock("fudino", 0), Ok(()));
    }

    #[test]
    fn attesa_crescente_dopo_tre_errori() {
        let mut g = guard("x");
        for _ in 0..2 {
            assert_eq!(g.try_unlock("no", 0), Err(Refused::Wrong));
        }
        assert_eq!(g.wait(0), 0);
        assert_eq!(g.try_unlock("no", 0), Err(Refused::Wrong));
        assert_eq!(g.wait(0), 1000);
        // Anche la password giusta aspetta.
        assert_eq!(g.try_unlock("x", 500), Err(Refused::Wait(500)));
        assert_eq!(g.try_unlock("no", 1000), Err(Refused::Wrong));
        assert_eq!(g.wait(1000), 2000);
        assert_eq!(g.try_unlock("x", 3000), Ok(()));
        assert_eq!(g.wait(3000), 0);
    }

    #[test]
    fn attesa_massima() {
        let mut g = guard("x");
        let mut now = 0u32;
        for _ in 0..40 {
            let _ = g.try_unlock("no", now);
            now = now.wrapping_add(g.wait(now));
        }
        assert_eq!(g.wait(now.wrapping_sub(1)), 1);
        let _ = g.try_unlock("no", now);
        assert_eq!(g.wait(now), MAX_WAIT_MS);
    }

    #[test]
    fn salva_e_ricarica_senza_testo_in_chiaro() {
        let g = guard("segreta");
        let enc = g.encoded().unwrap();
        assert!(enc.starts_with("argon2id$10$") && !enc.contains("segreta"));
        let mut h = Guard::default();
        assert!(h.load(&enc));
        assert_eq!(h.try_unlock("segreta", 0), Ok(()));
        assert!(!h.load("pbkdf2-sha256$10$zz$00"));
    }

    #[test]
    fn hash_pbkdf2_rifatto_allo_sblocco() {
        let mut g = Guard::default();
        assert!(g.load("pbkdf2-sha256$10$03030303030303030303030303030303$0000000000000000000000000000000000000000000000000000000000000000"));
        g.hash = Some(Hash::with(haiku_setup::password::Alg::Pbkdf2(10), b"x", &[3; SALT_LEN]));
        assert_eq!(g.try_unlock("x", 0), Ok(()));
        assert!(g.encoded().unwrap().starts_with("argon2id$"));
    }
}
