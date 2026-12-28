//! Account di rete, uno per indirizzo, per Posta e (poi) Calendario e Contatti. Il testo di `salva` sta intero,
//! password compresa, nel cassetto cifrato del sistema: nessuna app ne tiene copie su disco.
#![no_std]
extern crate alloc;

use alloc::format;
use alloc::string::String;

pub mod oauth;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Conto {
    pub indirizzo: String,
    /// Password, password per le app o gettone OAuth.
    pub segreto: String,
    /// `server:porta`; IMAP è sempre cifrato da subito.
    pub imap: String,
    /// `server:porta`; con la porta 587 o 25 si passa a TLS con STARTTLS.
    pub smtp: String,
}

/// `server:porta` (porta predefinita se manca).
pub fn capo(s: &str, porta: u16) -> (&str, u16) {
    match s.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().unwrap_or(porta)),
        None => (s, porta),
    }
}

impl Conto {
    /// I server dei fornitori più comuni; per gli altri `imap.` e `smtp.` del dominio.
    pub fn consigliati(indirizzo: &str) -> (String, String) {
        let d = indirizzo.rsplit_once('@').map_or("", |x| x.1).to_ascii_lowercase();
        let (i, s) = match d.as_str() {
            "gmail.com" | "googlemail.com" => ("imap.gmail.com:993", "smtp.gmail.com:465"),
            "outlook.com" | "outlook.it" | "hotmail.com" | "hotmail.it" | "live.com" | "live.it" => ("outlook.office365.com:993", "smtp-mail.outlook.com:587"),
            "icloud.com" | "me.com" | "mac.com" => ("imap.mail.me.com:993", "smtp.mail.me.com:587"),
            "yahoo.com" | "yahoo.it" => ("imap.mail.yahoo.com:993", "smtp.mail.yahoo.com:465"),
            "libero.it" => ("imapmail.libero.it:993", "smtp.libero.it:465"),
            "virgilio.it" => ("in.virgilio.it:993", "out.virgilio.it:465"),
            "" => return Default::default(),
            _ => return (format!("imap.{d}:993"), format!("smtp.{d}:465")),
        };
        (i.into(), s.into())
    }

    /// Il server salva da sé la copia di quel che si manda (Gmail): niente doppione in Inviata.
    pub fn salva_da_se(&self) -> bool {
        capo(&self.smtp, 0).0 == "smtp.gmail.com"
    }

    pub fn starttls(&self) -> bool {
        matches!(capo(&self.smtp, 465).1, 587 | 25)
    }

    pub fn salva(&self) -> String {
        [&self.indirizzo, &self.segreto, &self.imap, &self.smtp].map(|s| s.replace(['\x1d', '\x1e'], "")).join("\x1d")
    }

    pub fn leggi(s: &str) -> Option<Conto> {
        let mut f = s.split('\x1d').map(String::from);
        Some(Conto { indirizzo: f.next().filter(|a| a.contains('@'))?, segreto: f.next()?, imap: f.next()?, smtp: f.next()? })
    }
}
