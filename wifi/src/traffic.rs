//! Dati su una rete collegata: Ethernet da e verso trame 802.11, cifratura, rinnovo delle chiavi, fine del
//! collegamento. Sans-io e uguale per ogni chip, come `mac::Link`, che continua a tenere le chiavi.
//!
//! Trame non QoS, un pezzo solo. In una rete protetta passa in chiaro solo il 4-way ripetuto dall'AP, che è
//! firmato. Con WPA3 (trame di gestione protette) un addio in chiaro non basta a staccarci: si chiede all'AP
//! se ci conosce ancora (SA Query, IEEE 802.11 §11.13).
use crate::ccmp;
use crate::mac::{Link, Mac, Security, Step};
use crate::wpa::Gtk;

const LLC: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];
const EAPOL: [u8; 2] = [0x88, 0x8e];
/// Trama Ethernet più lunga, senza FCS.
pub const ETH_MAX: usize = 1514;
/// Senza una trama dell'AP (nemmeno un beacon) per tanto, la rete non c'è più.
const SILENCE_MS: u64 = 10_000;
/// SA Query: ripetuta ogni tanto, e senza risposta entro tanto l'AP non ci conosce più.
const QUERY_MS: (u64, u64) = (200, 1_000);

/// Esito di una trama ricevuta o di un giro d'orologio.
#[derive(Debug, PartialEq, Eq)]
pub enum Got {
    Nothing,
    /// `n` byte Ethernet nel buffer dei dati.
    Ethernet(usize),
    /// Trama da mandare all'AP: `n` byte nel buffer d'uscita.
    Send(usize),
    /// Collegamento finito.
    Down,
}

pub struct Traffic {
    link: Link,
    own: Mac,
    bssid: Mac,
    tk: Option<[u8; 16]>,
    tx_pn: u64,
    /// Ultimo numero di pacchetto accettato: per priorità, poi senza priorità (16) e gestione (17).
    rx_pn: [u64; 18],
    /// Chiavi di gruppo per numero, con l'ultimo pacchetto accettato.
    gtk: [Option<([u8; 16], u64)>; 4],
    /// Ultima trama ricevuta (sequenza): una ripetuta dalla radio non passa due volte.
    last: Option<u16>,
    heard: u64,
    /// SA Query in corso: numero, inizio, ultimo invio.
    query: Option<(u16, u64, Option<u64>)>,
}

impl Traffic {
    /// Dal collegamento riuscito (`Step::Up`): chiavi, e l'ora in ms.
    pub fn new(link: Link, tk: Option<[u8; 16]>, gtk: Option<Gtk>, now: u64) -> Traffic {
        let (own, bssid) = (link.own(), link.bss().0.bssid);
        let mut t = Traffic { link, own, bssid, tk, tx_pn: 0, rx_pn: [0; 18], gtk: [None; 4], last: None, heard: now, query: None };
        t.group(gtk);
        t
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    /// La radio è stata altrove: il silenzio si conta da adesso.
    pub fn back(&mut self, now: u64) {
        self.heard = now;
    }

    /// Una chiave già in uso non si reinstalla: il suo contatore ripartirebbe (KRACK).
    fn group(&mut self, g: Option<Gtk>) {
        if let Some(g) = g {
            let k = &mut self.gtk[g.id as usize & 3];
            if k.is_none_or(|k| k.0 != g.key) {
                *k = Some((g.key, g.rsc));
            }
        }
    }

    fn header(&mut self, out: &mut [u8], fc: [u8; 2], to: Mac) {
        out[..4].copy_from_slice(&[fc[0], fc[1], 0, 0]);
        out[4..10].copy_from_slice(&self.bssid);
        out[10..16].copy_from_slice(&self.own);
        out[16..22].copy_from_slice(&to);
        out[22..24].copy_from_slice(&(self.link.next() << 4).to_le_bytes());
    }

    /// Cifra la trama in chiaro `out[..n]` (intestazione di 24 byte).
    fn seal(&mut self, out: &mut [u8], n: usize) -> Option<usize> {
        let Some(tk) = self.tk else { return Some(n) };
        if out.len() < n + ccmp::HDR + ccmp::MIC {
            return None;
        }
        out.copy_within(24..n, 24 + ccmp::HDR);
        self.tx_pn += 1;
        ccmp::encrypt(&tk, 0, self.tx_pn, out, n + ccmp::HDR).ok()
    }

    /// Trama Ethernet `eth` pronta per la radio in `out`.
    pub fn send(&mut self, eth: &[u8], out: &mut [u8]) -> Option<usize> {
        // Sotto 0x600 è una lunghezza (802.3), non un protocollo.
        if !(15..=ETH_MAX).contains(&eth.len()) || eth[12] < 6 {
            return None;
        }
        let n = 24 + LLC.len() + eth.len() - 12;
        out.get(..n)?;
        self.header(out, [0x08, 0x01], eth[..6].try_into().ok()?);
        out[24..30].copy_from_slice(&LLC);
        out[30..n].copy_from_slice(&eth[12..]);
        self.seal(out, n)
    }

    /// Trama vuota: la scheda si assenta (`true`, l'AP tiene da parte le trame) o è tornata.
    pub fn away(&mut self, away: bool, out: &mut [u8]) -> usize {
        let to = self.bssid;
        self.header(out, [0x48, 0x01 | (away as u8) << 4], to);
        24
    }

    /// Ce ne andiamo (motivo 3); firmata se la rete vuole le trame di gestione protette.
    pub fn bye(&mut self, out: &mut [u8]) -> Option<usize> {
        let to = self.bssid;
        self.header(out, [0xc0, 0], to);
        out[24..26].copy_from_slice(&3u16.to_le_bytes());
        if self.link.bss().0.security == Security::Wpa3 { self.seal(out, 26) } else { Some(26) }
    }

    /// Trama di SA Query (`action` 0 domanda, 1 risposta) col numero `id`.
    fn sa_query(&mut self, action: u8, id: u16, out: &mut [u8]) -> Got {
        let to = self.bssid;
        self.header(out, [0xd0, 0], to);
        out[24..26].copy_from_slice(&[8, action]);
        out[26..28].copy_from_slice(&id.to_le_bytes());
        self.seal(out, 28).map_or(Got::Nothing, Got::Send)
    }

    /// Da chiamare spesso: rete sparita, domanda rimasta senza risposta.
    pub fn tick(&mut self, now: u64, out: &mut [u8]) -> Got {
        if now.saturating_sub(self.heard) > SILENCE_MS {
            return Got::Down;
        }
        match self.query {
            Some((_, start, _)) if now.saturating_sub(start) > QUERY_MS.1 => Got::Down,
            Some((id, start, last)) if last.is_none_or(|t| now.saturating_sub(t) >= QUERY_MS.0) => {
                self.query = Some((id, start, Some(now)));
                self.sa_query(0, id, out)
            }
            _ => Got::Nothing,
        }
    }

    /// Trama 802.11 `f` dalla radio (senza FCS), decifrata sul posto. Dati in `eth`, risposte in `out`.
    pub fn receive(&mut self, f: &mut [u8], eth: &mut [u8], out: &mut [u8], now: u64) -> Got {
        if f.len() < 24 || f[10..16] != self.bssid {
            return Got::Nothing;
        }
        self.heard = now;
        let (kind, sub, sealed) = (f[0] >> 2 & 3, f[0] >> 4, f[1] & 0x40 != 0);
        let ours = f[4..10] == self.own;
        if !ours && f[4] & 1 == 0 {
            return Got::Nothing;
        }
        // I pezzi di una trama divisa non passano (FragAttacks).
        if f[1] & 4 != 0 || f[22] & 0xF != 0 {
            return Got::Nothing;
        }
        let seq = u16::from_le_bytes([f[22], f[23]]);
        if ours && matches!(kind, 0 | 2) && self.last.replace(seq) == Some(seq) && f[1] & 8 != 0 {
            return Got::Nothing;
        }
        match kind {
            0 if matches!(sub, 10 | 12 | 13) => self.manage(f, sub, ours, sealed, out, now),
            2 if sub & 4 == 0 && f[1] & 3 == 2 => self.data(f, ours, sealed, eth, out),
            _ => Got::Nothing,
        }
    }

    fn manage(&mut self, f: &mut [u8], sub: u8, ours: bool, sealed: bool, out: &mut [u8], now: u64) -> Got {
        // Trame di gestione protette: le chiede sempre WPA3.
        if self.link.bss().0.security != Security::Wpa3 {
            return if sub == 13 { Got::Nothing } else { Got::Down };
        }
        if !sealed {
            if sub != 13 && self.query.is_none() {
                self.query = Some((now as u16, now, None));
            }
            return Got::Nothing;
        }
        let Some(tk) = self.tk.filter(|_| ours) else { return Got::Nothing };
        let Ok(((a, b), pn)) = ccmp::decrypt(&tk, Some(self.rx_pn[17]), f) else { return Got::Nothing };
        self.rx_pn[17] = pn;
        match (sub, &f[a..b]) {
            (13, &[8, 0, x, y, ..]) => self.sa_query(1, u16::from_le_bytes([x, y]), out),
            (13, &[8, 1, x, y, ..]) => {
                self.query = self.query.filter(|q| q.0 != u16::from_le_bytes([x, y]));
                Got::Nothing
            }
            (13, _) => Got::Nothing,
            _ => Got::Down,
        }
    }

    fn data(&mut self, f: &mut [u8], ours: bool, sealed: bool, eth: &mut [u8], out: &mut [u8]) -> Got {
        let Some(h) = ccmp::mac_header_len(f) else { return Got::Nothing };
        let tid = if h > 24 { f[24] } else { 16 };
        // La nostra trama a tutti che torna indietro; più trame in una (solo con 802.11n).
        if f[16..22] == self.own || h > 24 && tid & 0x80 != 0 {
            return Got::Nothing;
        }
        let (a, b) = match (self.tk, sealed) {
            (None, false) => (h, f.len()),
            (None, true) => return Got::Nothing,
            (Some(_), false) => {
                // Il messaggio 3 ripetuto se il nostro 4 si è perso; il primo non è firmato e non passa.
                let e = h + 8;
                let signed = f.len() > e + 6 && f[h..h + 6] == LLC && f[h + 6..e] == EAPOL && f[e + 5] & 1 != 0;
                return if ours && signed { self.keys(f, h, f.len(), false, out) } else { Got::Nothing };
            }
            (Some(tk), true) => {
                let Some(id) = f.get(h + 3).map(|x| x >> 6) else { return Got::Nothing };
                let slot = if tid == 16 { 16 } else { tid as usize & 0xF };
                let (key, last) = match self.gtk[id as usize] {
                    _ if ours && id == 0 => (tk, self.rx_pn[slot]),
                    Some(g) if !ours => g,
                    _ => return Got::Nothing,
                };
                let Ok((body, pn)) = ccmp::decrypt(&key, Some(last), f) else { return Got::Nothing };
                match &mut self.gtk[id as usize] {
                    Some(g) if !ours => g.1 = pn,
                    _ => self.rx_pn[slot] = pn,
                }
                body
            }
        };
        if b < a + 9 || f[a..a + 3] != LLC[..3] {
            return Got::Nothing;
        }
        if f[a + 6..a + 8] == EAPOL {
            return if ours && self.tk.is_some() { self.keys(f, a, b, true, out) } else { Got::Nothing };
        }
        let n = 12 + b - a - 6;
        if n > ETH_MAX || eth.len() < n {
            return Got::Nothing;
        }
        eth[..6].copy_from_slice(&f[4..10]);
        eth[6..12].copy_from_slice(&f[16..22]);
        eth[12..n].copy_from_slice(&f[a + 6..b]);
        Got::Ethernet(n)
    }

    /// EAPOL in `f[a..b]`: rinnovo delle chiavi. La risposta parte come è arrivata la domanda, con la
    /// chiave di prima.
    fn keys(&mut self, f: &[u8], a: usize, b: usize, sealed: bool, out: &mut [u8]) -> Got {
        let mut m = [0u8; 512];
        let n = 24 + b - a;
        if n > m.len() {
            return Got::Nothing;
        }
        m[..24].copy_from_slice(&f[..24]);
        m[..2].copy_from_slice(&[0x08, 0x02]);
        m[24..n].copy_from_slice(&f[a..b]);
        let (send, new, group) = match self.link.receive(&m[..n], out) {
            Step::Send(n) => (n, None, None),
            Step::Group { send, gtk } => (send, None, Some(gtk)),
            Step::Up { send, tk, gtk } => (send, tk, gtk),
            // Una firma sbagliata qui non è la password: è una trama falsa.
            _ => return Got::Nothing,
        };
        let sent = if sealed { self.seal(out, send) } else { Some(send) };
        self.group(group);
        if new.is_some() && new != self.tk {
            (self.tk, self.tx_pn, self.rx_pn) = (new, 0, [0; 18]);
        }
        sent.filter(|&n| n > 0).map_or(Got::Nothing, Got::Send)
    }
}
