//! Canale verso un driver di risorsa: messaggi piccoli sulle code condivise, dati nei buffer di un pool.
//!
//! - I dati grandi (frame di rete, blocchi del disco, campioni audio) stanno in `N` buffer da `S` byte.
//!   Ogni buffer ha un proprietario: il driver tocca solo quelli che il monolite gli ha passato.
//!   Un messaggio con un buffer non suo è un guasto (`BadMsg`): è il controllo software del DMA.
//! - Messaggio (12 byte): [codice, buffer, lunghezza u16, argomento u64]. Risposta: [`DONE`, buffer,
//!   lunghezza u16, esito]. Dato spontaneo (rete in arrivo): [`RX`, buffer, lunghezza u16].
//! - Dati molto grandi (blocchi del disco da centinaia di KB): **concessione** (`call_rw`, `call_ro`).
//!   Il buffer del chiamante è prestato al driver solo per la durata della chiamata; il messaggio
//!   porta `GRANT` al posto del numero di buffer. Una concessione in sola lettura resta tale.
//! - Esito: `Ok(byte)` o `Err(codice)` del driver; `CHAN_ERR` = canale fermo, pieno o messaggio rotto.
//! - Oggi driver e monolite girano nello stesso contesto: `pump` fa un giro del driver. Con ring 3
//!   il driver passa in un altro spazio di indirizzi senza cambiare il protocollo. **da verificare**.
//! - Guasti: messaggio non valido o driver fermo → `Supervisor`; dopo `max` riavvii il canale si ferma.

use crate::ring::Link;
use crate::supervisor::{Fault, Reason, Supervisor, Verdict};
use crate::Stats;

/// Codici riservati dal canale. I driver usano i codici `1..=0xEF` per le proprie operazioni.
pub const POST: u8 = 0xF0;
pub const DONE: u8 = 0xF1;
pub const RX: u8 = 0xF2;

/// Errore del canale (non del dispositivo).
pub const CHAN_ERR: u32 = u32::MAX;
/// Quota di banda del periodo finita: il monolite l'ha ridotta (`Revoke`) o il driver l'ha consumata.
pub const QUOTA_ERR: u32 = u32::MAX - 1;

const EP: u8 = 1;
const NONE: u8 = 0xFF;
const GRANT: u8 = 0xFE;

/// Buffer del chiamante prestato per una sola chiamata.
#[derive(Clone, Copy)]
enum Grant {
    None,
    Rw(*mut u8, usize),
    Ro(*const u8, usize),
}

/// Il lato hardware del driver: vede solo il buffer che possiede in quel momento.
pub trait Device {
    /// Esegue `code` con `arg` su `buf` (i primi `len` byte sono l'ingresso). Ritorna i byte di uscita.
    fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], len: usize) -> Result<usize, u32>;
    /// Come `call`, su un buffer concesso in sola lettura (es. scrittura su disco).
    fn call_ro(&mut self, _code: u8, _arg: u64, _buf: &[u8]) -> Result<usize, u32> {
        Err(CHAN_ERR)
    }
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
    grant: Grant,
    sup: Supervisor<2>,
    /// Ultimo guasto, per il monolite.
    pub fault: Option<Fault>,
    /// Uso per il monolite (`Usage`): chiamate e byte del periodo, rifiuti.
    pub stats: Stats,
    pub bytes: u64,
    /// Byte concessi per periodo (`None` = senza limite). Lo decide solo il monolite.
    budget: Option<u64>,
}

impl<D: Device, const S: usize, const N: usize> Chan<D, S, N> {
    pub fn new(dev: D) -> Self {
        assert!(N < GRANT as usize && S <= u16::MAX as usize);
        let mut sup = Supervisor::new(u32::MAX, 2);
        sup.watch(EP, 0);
        Self { dev, link: Link::new(), buf: [[0; S]; N], owner: [Owner::Free; N], posted: NONE, ready: None, grant: Grant::None, sup, fault: None, stats: Stats::default(), bytes: 0, budget: None }
    }

    /// Monolite: quota di banda per periodo (`Revoke` la abbassa, `Grant` la alza).
    pub fn set_budget(&mut self, bytes: Option<u64>) {
        self.budget = bytes;
    }

    /// Monolite: nuovo periodo, i contatori ripartono.
    pub fn new_period(&mut self) {
        self.bytes = 0;
        self.stats = Stats::default();
    }

    /// Conta `n` byte; `false` se oltre la quota del periodo.
    fn spend(&mut self, n: usize) -> bool {
        if self.budget.is_some_and(|b| self.bytes + n as u64 > b) {
            self.stats.rejected += 1;
            return false;
        }
        self.bytes += n as u64;
        self.stats.accepted += 1;
        true
    }

    /// Monolite: il driver è ripartito da capo (`dev` già pronto). Code e buffer vuoti, guasti azzerati.
    pub fn restart(&mut self) {
        self.sup = Supervisor::new(u32::MAX, 2);
        self.sup.watch(EP, 0);
        self.link.down.reset();
        self.link.up.reset();
        self.owner = [Owner::Free; N];
        self.posted = NONE;
        self.ready = None;
        self.fault = None;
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
        let Self { dev, link, buf, owner, grant, .. } = self;
        let (_, (mut rx, mut tx)) = link.split();
        let mut bad = false;
        let mut lend = NONE;
        rx.take_bell();
        while let Some(m) = rx.recv() {
            let Some((code, b, len, arg)) = dec(m.payload()) else { bad = true; break };
            let mut cap = S;
            let r = if b == GRANT {
                // SAFETY: la concessione vale finché `call_rw`/`call_ro` non torna; un solo uso.
                match core::mem::replace(grant, Grant::None) {
                    Grant::Rw(p, n) if { cap = n; true } => dev.call(code, arg, unsafe { core::slice::from_raw_parts_mut(p, n) }, n),
                    Grant::Ro(p, n) if { cap = n; true } => dev.call_ro(code, arg, unsafe { core::slice::from_raw_parts(p, n) }),
                    _ => {
                        bad = true;
                        break;
                    }
                }
            // Il driver tocca solo buffer suoi, entro `S`.
            } else if b as usize >= N || owner[b as usize] != Owner::Driver || len > S {
                bad = true;
                break;
            } else if code == POST {
                lend = b;
                continue;
            } else {
                dev.call(code, arg, &mut buf[b as usize], len)
            };
            let out = match r {
                Ok(n) => enc(DONE, b, n.min(cap).min(u16::MAX as usize), 0),
                Err(e) => enc(DONE, b, 0, 1 << 32 | e as u64),
            };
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
    pub fn call(&mut self, code: u8, arg: u64, input: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        if self.stopped() || input.len() > S || code >= POST {
            return Err(CHAN_ERR);
        }
        if !self.spend(input.len().max(out.len())) {
            return Err(QUOTA_ERR);
        }
        let b = self.alloc().ok_or(CHAN_ERR)?;
        self.buf[b as usize][..input.len()].copy_from_slice(input);
        if !self.give(code, b, input.len(), arg) {
            self.owner[b as usize] = Owner::Free;
            return Err(CHAN_ERR);
        }
        self.pump();
        let mut res = Err(CHAN_ERR);
        self.drain(|me, c, rb, len, st| {
            if c == DONE && rb == b {
                res = done(st, len);
                if let Ok(n) = res {
                    let n = n.min(out.len());
                    out[..n].copy_from_slice(&me.buf[b as usize][..n]);
                    res = Ok(n);
                }
            }
        });
        res
    }

    /// Lato monolite: presta `data` al driver per questa sola chiamata.
    pub fn call_rw(&mut self, code: u8, arg: u64, data: &mut [u8]) -> Result<usize, u32> {
        self.granted(code, arg, Grant::Rw(data.as_mut_ptr(), data.len()))
    }

    /// Come `call_rw`, ma il driver può solo leggere `data`.
    pub fn call_ro(&mut self, code: u8, arg: u64, data: &[u8]) -> Result<usize, u32> {
        self.granted(code, arg, Grant::Ro(data.as_ptr(), data.len()))
    }

    fn granted(&mut self, code: u8, arg: u64, g: Grant) -> Result<usize, u32> {
        if self.stopped() || code >= POST {
            return Err(CHAN_ERR);
        }
        let n = match g {
            Grant::Rw(_, n) | Grant::Ro(_, n) => n,
            Grant::None => 0,
        };
        if !self.spend(n) {
            return Err(QUOTA_ERR);
        }
        let sent = {
            let ((mut tx, _), _) = self.link.split();
            tx.send(&enc(code, GRANT, 0, arg)).is_ok()
        };
        if !sent {
            return Err(CHAN_ERR);
        }
        self.grant = g;
        self.pump();
        self.grant = Grant::None; // la concessione finisce qui, comunque sia andata
        let mut res = Err(CHAN_ERR);
        self.drain(|_, c, b, len, st| {
            if c == DONE && b == GRANT {
                res = done(st, len);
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
            if b == GRANT && c == DONE {
                f(self, c, b, len, arg);
                continue;
            }
            if b as usize >= N || self.owner[b as usize] != Owner::Driver || len > S {
                return self.fail(Reason::BadMsg);
            }
            self.owner[b as usize] = Owner::Mono;
            f(self, c, b, len, arg);
            if c == RX && self.ready.is_none() {
                self.ready = Some((b, len));
            } else if c == DONE {
                self.owner[b as usize] = Owner::Free;
            } else if c == POST {
                self.owner[b as usize] = Owner::Driver; // resta prestato
                let ((mut tx, _), _) = self.link.split();
                if tx.send(&enc(POST, b, 0, 0)).is_err() {
                    return self.fail(Reason::BadMsg);
                }
            } else {
                // Codice sconosciuto o secondo RX: il buffer resterebbe del monolite per sempre.
                return self.fail(Reason::BadMsg);
            }
        }
    }
}

fn done(st: u64, len: usize) -> Result<usize, u32> {
    if st >> 32 == 0 { Ok(len) } else { Err(st as u32) }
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
        fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], len: usize) -> Result<usize, u32> {
            match code {
                1 => {
                    let mut s = [0; 8];
                    s[..len].copy_from_slice(&buf[..len]);
                    self.sent = Some((s, len));
                    Ok(0)
                }
                3 => {
                    buf[..8].copy_from_slice(&arg.to_le_bytes());
                    Ok(8)
                }
                4 => {
                    buf.fill(arg as u8);
                    Ok(buf.len())
                }
                _ => Err(7),
            }
        }
        fn call_ro(&mut self, _: u8, _: u64, buf: &[u8]) -> Result<usize, u32> {
            Ok(buf.iter().map(|b| *b as usize).sum())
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
        assert_eq!(c.call(1, 0, b"ciao", &mut []), Ok(0));
        assert_eq!(c.poll(&mut out), Some(4));
        assert_eq!(&out[..4], b"ciao");
        assert_eq!(c.call(3, 0x1122, &[], &mut out), Ok(8));
        assert_eq!(out[..2], [0x22, 0x11]);
        assert_eq!(c.call(9, 0, &[], &mut out), Err(7)); // errore del driver, non guasto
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
        assert_eq!(c.call(1, 0, b"x", &mut []), Err(CHAN_ERR));
        assert_eq!(c.call_rw(4, 1, &mut [0; 4]), Err(CHAN_ERR));
    }

    #[test]
    fn troppo_grande() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        assert_eq!(c.call(1, 0, &[0; 9], &mut []), Err(CHAN_ERR));
        assert!(c.fault.is_none());
    }

    /// `cargo test --release -- --ignored --nocapture banda`: copia nel pool contro concessione.
    #[test]
    #[ignore]
    fn banda_copia_contro_concessione() {
        extern crate std;
        /// Stesso lavoro nei due casi: legge l'ultimo byte del frame.
        struct Nic;
        impl Device for Nic {
            fn call(&mut self, _: u8, _: u64, b: &mut [u8], n: usize) -> Result<usize, u32> {
                Ok(b[n - 1] as usize)
            }
            fn call_ro(&mut self, _: u8, _: u64, b: &[u8]) -> Result<usize, u32> {
                Ok(b[b.len() - 1] as usize)
            }
        }
        let mut c = Chan::<Nic, 1514, 4>::new(Nic);
        let f = [7u8; 1514];
        let t = std::time::Instant::now();
        for _ in 0..200_000 {
            let _ = c.call(5, 0, &f, &mut []);
        }
        let copy = t.elapsed();
        let t = std::time::Instant::now();
        for _ in 0..200_000 {
            let _ = c.call_ro(5, 0, &f);
        }
        std::println!("200k frame da 1514 B: copia {:?}, concessione {:?}", copy, t.elapsed());
    }

    #[test]
    fn quota_di_banda() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        c.set_budget(Some(6000));
        assert_eq!(c.call_rw(4, 1, &mut [0; 4096]), Ok(4096));
        assert_eq!(c.call_rw(4, 1, &mut [0; 4096]), Err(QUOTA_ERR)); // revoca: niente oltre la quota
        assert_eq!((c.stats.accepted, c.stats.rejected, c.bytes), (1, 1, 4096));
        c.new_period();
        assert_eq!(c.call_rw(4, 1, &mut [0; 4096]), Ok(4096));
        assert!(c.fault.is_none());
    }

    #[test]
    fn concessione_grande_senza_copia() {
        let mut c = Chan::<Fake, 8, 4>::new(Fake::default());
        let mut big = [0u8; 4096];
        assert_eq!(c.call_rw(4, 9, &mut big), Ok(4096));
        assert!(big.iter().all(|b| *b == 9));
        assert_eq!(c.call_ro(4, 0, &[1, 2, 3]), Ok(3)); // il driver dice 6: tagliato alla concessione
        // Concessione forgiata (nessuna in corso): guasto.
        let ((mut tx, _), _) = c.link.split();
        tx.send(&enc(4, GRANT, 0, 0)).unwrap();
        c.pump();
        assert_eq!(c.fault.unwrap().reason, Reason::BadMsg);
    }
}
