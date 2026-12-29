//! Le chiamate cifrate fra HaikuOS: Messaggi manda invito, accetto e chiudi su Trama e passa gli ordini qui
//! (`File` op 63, `desk/src/voce_dati.rs`). La voce va diretta fra i due sul flusso UDP 1: RTP G.711 dentro
//! XChaCha20-Poly1305 con la chiave di quella chiamata. Senza server: i due computer si devono raggiungere.
use super::linea::Audio;
use super::rete::{datagrammi, in_coda, Rete};
use alloc::string::String;
use alloc::vec::Vec;
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use haiku_sip::rtp;
use haiku_telefono::{Act, Event, Telefono};

/// Senza indirizzo dell'altro: serve solo a scegliere la scheda di rete e la porta.
const QUALUNQUE: &str = "192.0.2.1";

#[derive(Default)]
pub struct Cifrata {
    /// C'è una chiamata cifrata (chiesta, squillante o in corso).
    pub attiva: bool,
    cifra: Option<XChaCha20Poly1305>,
    /// La nostra metà del numero unico di ogni pacchetto, e il contatore; l'ultimo ricevuto.
    mio: u64,
    mandati: u64,
    ricevuti: u64,
    rtp: Option<rtp::Rtp>,
    chiesto: u64,
}

/// Numero unico (8 byte del lato, 8 di contatore) davanti, poi il pacchetto cifrato.
fn chiudi_in(c: &XChaCha20Poly1305, lato: u64, n: u64, p: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 24];
    nonce[..8].copy_from_slice(&lato.to_le_bytes());
    nonce[8..16].copy_from_slice(&n.to_le_bytes());
    let mut v = nonce[..16].to_vec();
    v.extend(c.encrypt(XNonce::from_slice(&nonce), p).unwrap_or_default());
    v
}

fn chiave(hex: &str) -> Option<[u8; 32]> {
    let mut k = [0; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(k)
}

impl Cifrata {
    fn indirizzo(rete: &mut Rete) {
        let qui = rete.udp(1, QUALUNQUE, 9).then(|| rete.locale(1)).flatten();
        rete.chiamata(&match qui {
            Some(([a, b, c, d], p)) => alloc::format!("P {a}.{b}.{c}.{d} {p}"),
            None => String::from("C"),
        });
    }

    fn fine(&mut self, audio: &mut Audio) {
        if core::mem::take(&mut self.attiva) {
            audio.zitta();
        }
        self.cifra = None;
    }

    fn ordine(&mut self, o: &str, t: &mut Telefono, rete: &mut Rete, audio: &mut Audio, seme: u64) {
        let resto = o.get(1..).unwrap_or("");
        match o.as_bytes().first() {
            Some(b'P' | b'S') => {
                let esce = o.starts_with('P');
                if !t.cifrata(resto, esce) {
                    rete.chiamata("C");
                    return;
                }
                *self = Cifrata { attiva: true, mio: seme.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, rtp: Some(rtp::Rtp::new(seme as u32)), chiesto: self.chiesto, ..Default::default() };
                if esce {
                    Self::indirizzo(rete);
                }
            }
            Some(b'A') if self.attiva => {
                let mut p = resto.split(' ');
                let (Some(k), Some(ip), Some(porta)) = (p.next().and_then(chiave), p.next(), p.next().and_then(|p| p.parse().ok())) else { return };
                rete.udp(1, ip, porta);
                self.cifra = Some(XChaCha20Poly1305::new(&k.into()));
                audio.apri();
                t.ph.modem.push(Event::Connected);
            }
            Some(b'C') if self.attiva => {
                self.fine(audio);
                t.ph.modem.push(Event::Ended);
            }
            _ => {}
        }
    }

    /// Un giro: ordini di Messaggi (ogni 300 ms), tasti del Telefono e voce. Vero se il Telefono è cambiato.
    pub fn giro(&mut self, t: &mut Telefono, rete: &mut Rete, audio: &mut Audio, dati: *mut u8, ora_ms: u64) -> bool {
        let mut cambiato = false;
        if ora_ms >= self.chiesto {
            self.chiesto = ora_ms + 300;
            let o = rete.chiamata("");
            if !o.is_empty() {
                self.ordine(&o, t, rete, audio, ora_ms);
                cambiato = true;
            }
        }
        if !self.attiva {
            return cambiato;
        }
        for a in core::mem::take(&mut t.ph.modem.acts) {
            match a {
                Act::Rispondi => Self::indirizzo(rete),
                Act::Chiudi => {
                    rete.chiamata("C");
                    self.fine(audio);
                }
                Act::Chiama(_) => {}
            }
        }
        // La chiamata è finita senza un tasto (nessuna risposta): si avvisa lo stesso.
        if self.attiva && t.cur.is_none() {
            rete.chiamata("C");
            self.fine(audio);
        }
        let (Some(c), Some(r)) = (&self.cifra, &mut self.rtp) else { return cambiato };
        let (muto, attesa) = t.cur.as_ref().map_or((true, true), |c| (c.muto, c.attesa));
        let mut via = Vec::new();
        let (mio, mandati) = (self.mio, &mut self.mandati);
        audio.parlato(dati, muto || attesa, |p| {
            *mandati += 1;
            in_coda(&mut via, &chiudi_in(c, mio, *mandati, &r.voce(p, true)));
        });
        if !via.is_empty() {
            rete.scrivi(1, &via);
        }
        let mut b = alloc::vec![0u8; 8192]; // non sulla pila: un thread ne ha 4 KB a testa
        let n = rete.leggi(1, &mut b).unwrap_or(0);
        for d in datagrammi(&b[..n.min(b.len())]).filter(|d| d.len() > 16) {
            let mut nonce = [0u8; 24];
            nonce[..16].copy_from_slice(&d[..16]);
            let (lato, num) = (u64::from_le_bytes(d[..8].try_into().unwrap_or_default()), u64::from_le_bytes(d[8..16].try_into().unwrap_or_default()));
            // I nostri rimandati indietro e i ripetuti non si ascoltano.
            if lato == self.mio || num <= self.ricevuti {
                continue;
            }
            let Ok(p) = c.decrypt(XNonce::from_slice(&nonce), &d[16..]) else { continue };
            self.ricevuti = num;
            if let (Some(voce), false) = (rtp::ascolta(&p), attesa) {
                audio.ascolta(dati, &voce);
            }
        }
        cambiato
    }
}
