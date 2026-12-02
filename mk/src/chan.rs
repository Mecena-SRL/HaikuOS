//! Canale verso un driver di risorsa: messaggi piccoli sulle code condivise, dati nei buffer di un pool.
//!
//! - I dati grandi (frame di rete, blocchi del disco, campioni audio) stanno in `N` buffer da `S` byte.
//!   Ogni buffer ha un proprietario: il driver tocca solo quelli che il monolite gli ha passato.
//!   Un messaggio con un buffer non suo è un guasto (`BadMsg`): è il controllo software del DMA.
//! - Messaggio (12 byte): [codice, buffer, lunghezza u16, argomento u64]. Risposta: [`DONE`, buffer,
//!   lunghezza u16, esito]. Dato spontaneo (rete in arrivo): [`RX`, buffer, lunghezza u16].
//! - Oggi driver e monolite girano nello stesso contesto: `pump` fa un giro del driver. Con ring 3
//!   il driver passa in un altro spazio di indirizzi senza cambiare il protocollo. **da verificare**.
//! - Guasti: messaggio non valido o driver fermo → `Supervisor`; dopo `max` riavvii il canale si ferma.

use crate::ring::Link;
use crate::supervisor::{Fault, Reason, Supervisor, Verdict};

/// Codici riservati dal canale. I driver usano i codici `1..=0xEF` per le proprie operazioni.
pub const POST: u8 = 0xF0;
pub const DONE: u8 = 0xF1;
pub const RX: u8 = 0xF2;

const EP: u8 = 1;
const NONE: u8 = 0xFF;

/// Il lato hardware del driver: vede solo il buffer che possiede in quel momento.
pub trait Device {
    /// Esegue `code` con `arg` su `buf` (i primi `len` byte sono l'ingresso). Ritorna i byte di uscita.
    fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], len: usize) -> Option<usize>;
    /// Dato in arrivo senza richiesta (rete, audio in ingresso).
    fn poll(&mut self, _buf: &mut [u8]) -> Option<usize> {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Free,
    Mono,
    Driver,
}

fn enc(code: u8, buf: u8, len: usize, arg: u64) -> [u8; 12] {
    let mut m = [0u8; 12];
    m[0] = code;
    m[1] = buf;
    m[2..4].copy_from_slice(&(len as u16).to_le_bytes());
    m[4..].copy_from_slice(&arg.to_le_bytes());
    m
}

fn dec(m: &[u8]) -> Option<(u8, u8, usize, u64)> {
    (m.len() == 12).then(|| {
        (m[0], m[1], u16::from_le_bytes([m[2], m[3]]) as usize, u64::from_le_bytes(m[4..].try_into().unwrap()))
    })
}

pub struct Chan<D, const S: usize, const N: usize> {
    pub dev: D,
    link: Link<16>,
    buf: [[u8; S]; N],
    owner: [Owner; N],
    /// Buffer vuoto prestato al driver per i dati in arrivo.
    posted: u8,
    /// Dato arrivato (buffer, lunghezza) non ancora letto da `poll`.
    ready: Option<(u8, usize)>,
    sup: Supervisor<2>,
    /// Ultimo guasto, per il monolite.
    pub fault: Option<Fault>,
}

impl<D: Device, const S: usize, const N: usize> Chan<D, S, N> {
    pub fn new(dev: D) -> Self {
        assert!(N < NONE as usize && S <= u16::MAX as usize);
        let mut sup = Supervisor::new(u32::MAX, 2);
        sup.watch(EP, 0);
        Self { dev, link: Link::new(), buf: [[0; S]; N], owner: [Owner::Free; N], posted: NONE, ready: None, sup, fault: None }
    }

    pub fn stopped(&self) -> bool {
        self.sup.is_stopped(EP)
    }

    fn alloc(&mut self) -> Option<u8> {
        let i = self.owner.iter().position(|o| *o == Owner::Free)?;
        self.owner[i] = Owner::Mono;
        Some(i as u8)
    }

    /// Lato monolite: passa un buffer al driver con un messaggio.
    fn give(&mut self, code: u8, b: u8, len: usize, arg: u64) -> bool {
        let ((mut tx, _), _) = self.link.split();
        if tx.send(&enc(code, b, len, arg)).is_err() {
            return false;
        }
        self.owner[b as usize] = Owner::Driver;
        true
    }

    /// Guasto: riavvio (code vuote, buffer al monolite) o stop.
    fn fail(&mut self, r: Reason) {
        self.fault = self.sup.report(EP, r);
        self.link.down.reset();
        self.link.up.reset();
        self.owner = [Owner::Free; N];
        self.posted = NONE;
        self.ready = None;
        if matches!(self.fault, Some(f) if f.verdict == Verdict::Stop) {
            self.owner = [Owner::Mono; N]; // nessun buffer più al driver
        }
    }

    /// Un giro del driver: serve i messaggi, poi i dati spontanei nel buffer prestato.
    pub fn pump(&mut self) {
        if self.stopped() {
            return;
        }
        let Self { dev, link, buf, owner, .. } = self;
        let (_, (mut rx, mut tx)) = link.split();
        let mut bad = false;
        let mut lend = NONE;
        rx.take_bell();
        while let Some(m) = rx.recv() {
            let Some((code, b, len, arg)) = dec(m.payload()) else { bad = true; break };
            // Il driver tocca solo buffer suoi, entro `S`.
            if b as usize >= N || owner[b as usize] != Owner::Driver || len > S {
                bad = true;
                break;
            }
            if code == POST {
                lend = b;
                continue;
            }
            let r = dev.call(code, arg, &mut buf[b as usize], len);
            let out = enc(DONE, b, r.unwrap_or(0).min(S), r.is_some() as u64);
            if tx.send(&out).is_err() {
                bad = true;
                break;
            }
        }
        if lend != NONE {
            match dev.poll(&mut buf[lend as usize]) {
                Some(n) if n <= S => bad |= tx.send(&enc(RX, lend, n, 0)).is_err(),
                Some(_) => bad = true,
                None => bad |= tx.send(&enc(POST, lend, 0, 0)).is_err(), // lo restituisce intatto
            }
        }
        if bad {
            self.fail(Reason::BadMsg);
        }
    }

    /// Lato monolite: esegue `code` sul driver. `input` va nel buffer, l'uscita torna in `out`.
    pub fn call(&mut self, code: u8, arg: u64, input: &[u8], out: &mut [u8]) -> Option<usize> {
        if self.stopped() || input.len() > S || code >= POST {
            return None;
        }
        let b = self.alloc()?;
        self.buf[b as usize][..input.len()].copy_from_slice(input);
        if !self.give(code, b, input.len(), arg) {
            self.owner[b as usize] = Owner::Free;
            return None;
        }
        self.pump();
        let mut res = None;
        self.drain(|me, c, rb, len, ok| {
            if c == DONE && rb == b && ok != 0 {
                let n = len.min(out.len());
                out[..n].copy_from_slice(&me.buf[b as usize][..n]);
                res = Some(n);
            }
        });
        res
    }

    /// Lato monolite: dato in arrivo dal driver, se c'è.
    pub fn poll(&mut self, out: &mut [u8]) -> Option<usize> {
        if self.stopped() {
            return None;
        }
        if self.ready.is_none() {
            if self.posted == NONE {
                let b = self.alloc()?;
                if !self.give(POST, b, 0, 0) {
                    self.owner[b as usize] = Owner::Free;
                    return None;
                }
                self.posted = b;
            }
            self.pump();
            self.drain(|_, _, _, _, _| {});
        }
        let (b, len) = self.ready.take()?;
        let n = len.min(out.len());
        out[..n].copy_from_slice(&self.buf[b as usize][..n]);
        self.owner[b as usize] = Owner::Free;
        self.posted = NONE;
        Some(n)
    }

    /// Legge le risposte del driver: ogni buffer restituito torna al monolite (o libero).
    fn drain(&mut self, mut f: impl FnMut(&mut Self, u8, u8, usize, u64)) {
        loop {
            let m = {
                let ((_, mut rx), _) = self.link.split();
                rx.recv()
            };
            let Some(m) = m else { return };
            let Some((c, b, len, arg)) = dec(m.payload()) else { return self.fail(Reason::BadMsg) };
            if b as usize >= N || self.owner[b as usize] != Owner::Driver || len > S {
                return self.fail(Reason::BadMsg);
            }
            self.owner[b as usize] = Owner::Mono;
            f(self, c, b, len, arg);
            if c == RX {
                self.ready = Some((b, len));
            } else if c == DONE {
                self.owner[b as usize] = Owner::Free;
            } else if c == POST {
                self.owner[b as usize] = Owner::Driver; // resta prestato
                let ((mut tx, _), _) = self.link.split();
                if tx.send(&enc(POST, b, 0, 0)).is_err() {
                    return self.fail(Reason::BadMsg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scheda finta: `1` = invia (salva), `2` = rompe il protocollo; riceve ciò che ha inviato.
    #[derive(Default)]
    struct Fake {
        sent: Option<([u8; 8], usize)>,
    }

    impl Device for Fake {
        fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], len: usize) -> Option<usize> {
            match code {
                1 => {
                    let mut s = [0; 8];
                    s[..len].copy_from_slice(&buf[..len]);
                    self.sent = Some((s, len));
                    Some(0)
                }
                3 => {
                    buf[..8].copy_from_slice(&arg.to_le_bytes());
                    Some(8)
                }
                _ => None,
            }
        }
        fn poll(&mut self, buf: &mut [u8]) -> Option<usize> {
            let (s, n) = self.sent.take()?;
            buf[..n].copy_from_slice(&s[..n]);
            Some(n)
        }
    }

    #[test]
    fn invio_ricezione_e_lettura() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        let mut out = [0u8; 8];
        assert_eq!(c.poll(&mut out), None); // niente in arrivo, buffer resta prestato
        assert_eq!(c.call(1, 0, b"ciao", &mut []), Some(0));
        assert_eq!(c.poll(&mut out), Some(4));
        assert_eq!(&out[..4], b"ciao");
        assert_eq!(c.call(3, 0x1122, &[], &mut out), Some(8));
        assert_eq!(out[..2], [0x22, 0x11]);
        assert_eq!(c.call(9, 0, &[], &mut out), None); // operazione sconosciuta: errore, non guasto
        assert!(c.fault.is_none() && c.owner.iter().filter(|o| **o == Owner::Free).count() >= 3);
    }

    #[test]
    fn buffer_non_suo_e_guasto_poi_stop() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        for k in 0..3 {
            // Messaggio forgiato: buffer 2 mai passato al driver.
            let ((mut tx, _), _) = c.link.split();
            tx.send(&enc(1, 2, 4, 0)).unwrap();
            c.pump();
            let f = c.fault.unwrap();
            assert_eq!(f.reason, Reason::BadMsg);
            assert_eq!(f.verdict, if k < 2 { Verdict::Restart } else { Verdict::Stop });
        }
        assert!(c.stopped());
        assert_eq!(c.call(1, 0, b"x", &mut []), None);
    }

    #[test]
    fn troppo_grande() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        assert_eq!(c.call(1, 0, &[0; 9], &mut []), None);
        assert!(c.fault.is_none());
    }
}
