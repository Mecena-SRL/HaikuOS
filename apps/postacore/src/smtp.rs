//! Invio con SMTP (RFC 5321, AUTH RFC 4954, STARTTLS RFC 3207) senza rete, come `imap`.
use super::mime::{b64, indirizzo};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(PartialEq, Debug)]
pub enum Esito {
    Ancora,
    /// Passare a TLS, poi `cifrato`.
    Cifra,
    Inviato,
    Errore(String),
}

pub struct Smtp {
    utente: String,
    segreto: String,
    oauth: bool,
    starttls: bool,
    da: String,
    a: Vec<String>,
    dati: Vec<u8>,
    ent: Vec<u8>,
    passo: u8,
    k: usize,
}

impl Smtp {
    /// `a`: gli elenchi dei destinatari (A, Cc, Ccn) separati da virgole.
    pub fn new(utente: &str, segreto: &str, oauth: bool, starttls: bool, da: &str, a: &[&str], dati: Vec<u8>) -> Smtp {
        let pulito = |s: &str| indirizzo(s).chars().filter(|c| !c.is_whitespace() && !c.is_control() && !"<>".contains(*c)).collect::<String>();
        let a = a.iter().flat_map(|l| l.split(',')).map(pulito).filter(|s| s.contains('@')).collect();
        Smtp { utente: utente.into(), segreto: segreto.into(), oauth, starttls, da: pulito(da), a, dati, ent: Vec::new(), passo: 0, k: 0 }
    }

    pub fn cifrato(&mut self, out: &mut Vec<u8>) {
        self.starttls = false;
        self.ent.clear();
        self.passo = 1;
        out.extend_from_slice(b"EHLO haiku.local\r\n");
    }

    pub fn feed(&mut self, d: &[u8], out: &mut Vec<u8>) -> Esito {
        self.ent.extend_from_slice(d);
        loop {
            // Una risposta finisce con «250 testo»; «250-testo» continua.
            let Some(z) = self.ent.iter().position(|&c| c == b'\n') else { return if self.ent.len() > 4096 { Esito::Errore("risposta troppo lunga".into()) } else { Esito::Ancora } };
            let r: Vec<u8> = self.ent.drain(..=z).collect();
            let r = String::from_utf8_lossy(&r);
            let r = r.trim_end();
            if r.as_bytes().get(3) == Some(&b'-') {
                continue;
            }
            let codice: u16 = r.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
            let atteso = match self.passo {
                0 => 220,
                2 => 220,
                6 => 354,
                _ => 250,
            };
            let buono = match self.passo {
                3 => codice == 235,
                _ => codice == atteso || self.passo == 5 && codice == 251,
            };
            if !buono {
                return Esito::Errore(String::from(r));
            }
            let c = match self.passo {
                0 => {
                    self.passo = 1;
                    "EHLO haiku.local".into()
                }
                1 if self.starttls => {
                    self.passo = 2;
                    "STARTTLS".into()
                }
                1 => {
                    self.passo = 3;
                    if self.oauth {
                        format!("AUTH XOAUTH2 {}", b64(format!("user={}\x01auth=Bearer {}\x01\x01", self.utente, self.segreto).as_bytes()))
                    } else {
                        format!("AUTH PLAIN {}", b64(format!("\0{}\0{}", self.utente, self.segreto).as_bytes()))
                    }
                }
                2 => return Esito::Cifra,
                3 => {
                    self.passo = 4;
                    format!("MAIL FROM:<{}>", self.da)
                }
                4 | 5 if self.k < self.a.len() => {
                    self.passo = 5;
                    self.k += 1;
                    format!("RCPT TO:<{}>", self.a[self.k - 1])
                }
                4 => return Esito::Errore("Nessun destinatario".into()),
                5 => {
                    self.passo = 6;
                    "DATA".into()
                }
                6 => {
                    self.passo = 7;
                    // Il punto in testa a una riga si raddoppia.
                    for riga in self.dati.split_inclusive(|&c| c == b'\n') {
                        if riga.starts_with(b".") {
                            out.push(b'.');
                        }
                        out.extend_from_slice(riga);
                    }
                    if !self.dati.ends_with(b"\n") {
                        out.extend_from_slice(b"\r\n");
                    }
                    ".".into()
                }
                _ => {
                    out.extend_from_slice(b"QUIT\r\n");
                    return Esito::Inviato;
                }
            };
            out.extend_from_slice(c.as_bytes());
            out.extend_from_slice(b"\r\n");
        }
    }
}
