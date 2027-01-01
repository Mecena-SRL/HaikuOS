//! Schede di rete su USB: CDC-ECM, CDC-NCM (adattatori USB-C, dock, telefoni recenti) e RNDIS (tethering
//! di Android). Dalle specifiche pubbliche USB-IF (CDC 1.2, ECM 1.2, NCM 1.0) e Microsoft [MS-RNDIS].
//! Qui: quale configurazione usare, l'apertura (solo richieste di controllo) e come i frame stanno nei
//! trasferimenti. I trasferimenti bulk li fa la piattaforma. Tutto ciò che arriva dal dispositivo è
//! ostile: lunghezze e posizioni si controllano, un blocco storto si butta.

use crate::desc;
use crate::pipe::{Pipes, XferError};
use crate::setup::{Setup, CLASS, DEVICE, GET_DESCRIPTOR, IN, INTERFACE, SET_INTERFACE};

/// Il trasferimento più lungo che la piattaforma deve saper ricevere.
pub const RX_MAX: usize = 16 * 1024;
/// Spazio che basta per un frame in uscita, con le intestazioni.
pub const TX_MAX: usize = 2048;
/// Frame Ethernet più lungo (senza FCS).
const FRAME: usize = 1514;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Ecm,
    Ncm,
    Rndis,
}

impl Proto {
    pub fn name(self) -> &'static str {
        match self {
            Proto::Ecm => "CDC-ECM",
            Proto::Ncm => "CDC-NCM",
            Proto::Rndis => "RNDIS",
        }
    }
}

/// Una funzione di rete in una configurazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eth {
    pub proto: Proto,
    pub config: u8,
    pub ctrl_iface: u8,
    pub data_iface: u8,
    /// Impostazione dell'interfaccia dati che ha gli endpoint.
    pub data_alt: u8,
    /// Stringa col MAC (ECM e NCM).
    pub mac_string: u8,
    pub ep_in: u8,
    pub ep_out: u8,
    pub mps_in: u16,
    pub mps_out: u16,
    /// Endpoint che avvisa del cavo (ECM e NCM): indirizzo, pacchetto, intervallo. Indirizzo 0 = non c'è.
    pub notify: (u8, u16, u8),
}

/// La prima funzione di rete completa di una configurazione.
pub fn parse(cfg: &[u8]) -> Option<Eth> {
    let config = *cfg.get(5)?;
    // Interfacce di controllo: classe, e dai descrittori funzionali l'interfaccia dati e il MAC.
    let mut found = [None::<Eth>; 4];
    let (mut n, mut open) = (0, false);
    for d in desc::iter(cfg).map_while(Result::ok) {
        let x = d.bytes;
        match d.kind {
            desc::INTERFACE if x.len() >= 9 => {
                let proto = match (x[5], x[6], x[7]) {
                    (2, 6, _) => Some(Proto::Ecm),
                    (2, 0x0D, _) => Some(Proto::Ncm),
                    // Le tre facce di RNDIS: ACM «del produttore», controller senza fili, varie.
                    (2, 2, 0xFF) | (0xE0, 1, 3) | (0xEF, 4, 1) => Some(Proto::Rndis),
                    _ => None,
                };
                open = proto.is_some() && x[3] == 0 && n < found.len();
                if let (true, Some(proto)) = (open, proto) {
                    let data_iface = x[2].wrapping_add(1);
                    found[n] = Some(Eth { proto, config, ctrl_iface: x[2], data_iface, data_alt: 0, mac_string: 0, ep_in: 0, ep_out: 0, mps_in: 0, mps_out: 0, notify: (0, 0, 0) });
                    n += 1;
                }
            }
            desc::CS_INTERFACE if open && x.len() >= 4 => {
                if let Some(e) = &mut found[n - 1] {
                    match x[2] {
                        // Union: la prima interfaccia comandata.
                        6 if x.len() >= 5 => e.data_iface = x[4],
                        0x0F => e.mac_string = x[3],
                        _ => {}
                    }
                }
            }
            desc::ENDPOINT if open && x.len() >= 7 && x[3] & 3 == 3 && x[2] & 0x80 != 0 && x[2] & 0xF != 0 => {
                if let Some(e) = found[n - 1].as_mut().filter(|e| e.proto != Proto::Rndis) {
                    e.notify = (x[2], u16::from_le_bytes([x[4], x[5]]) & 0x7FF, x[6]);
                }
            }
            _ => {}
        }
    }
    found.into_iter().flatten().find_map(|e| endpoints(cfg, e))
}

/// Completa `e` con la prima impostazione dell'interfaccia dati che ha un bulk per verso.
fn endpoints(cfg: &[u8], e: Eth) -> Option<Eth> {
    if e.proto != Proto::Rndis && e.mac_string == 0 {
        return None;
    }
    let mut cur = None::<Eth>;
    for d in desc::iter(cfg).map_while(Result::ok) {
        let x = d.bytes;
        match d.kind {
            desc::INTERFACE if x.len() >= 9 => {
                cur = (x[2] == e.data_iface && x[5] == 0x0A).then_some(Eth { data_alt: x[3], ..e });
            }
            desc::ENDPOINT if x.len() >= 7 && x[3] & 3 == 2 && x[2] & 0xF != 0 => {
                let Some(c) = &mut cur else { continue };
                let mps = u16::from_le_bytes([x[4], x[5]]) & 0x7FF;
                if mps == 0 {
                    continue;
                }
                if x[2] & 0x80 != 0 {
                    (c.ep_in, c.mps_in) = (x[2], mps);
                } else {
                    (c.ep_out, c.mps_out) = (x[2], mps);
                }
                if c.ep_in != 0 && c.ep_out != 0 {
                    return cur;
                }
            }
            _ => {}
        }
    }
    None
}

/// Fra le configurazioni di un dispositivo quella da usare. NCM prima (più frame per trasferimento), poi
/// ECM, poi RNDIS. Gli adattatori Realtek e ASIX recenti hanno la loro configurazione privata per prima, e
/// una standard dopo: si usa quella.
pub fn better(a: Option<Eth>, b: Option<Eth>) -> Option<Eth> {
    let rank = |e: &Eth| match e.proto {
        Proto::Ncm => 0,
        Proto::Ecm => 1,
        Proto::Rndis => 2,
    };
    match (a, b) {
        (Some(a), Some(b)) => Some(if rank(&b) < rank(&a) { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Come stanno i frame nei trasferimenti in uscita.
#[derive(Clone, Copy, Debug)]
enum Wrap {
    Bare,
    /// NTB a 16 bit: allineamento della tabella, divisore e resto del frame, numero del blocco.
    Ncm { table: usize, div: usize, rem: usize, seq: u16 },
    Rndis,
}

/// Una scheda aperta.
#[derive(Clone, Copy, Debug)]
pub struct Session {
    pub mac: [u8; 6],
    wrap: Wrap,
    mps_out: usize,
    /// Trasferimento più lungo che il dispositivo accetta.
    max_out: usize,
}

fn le16(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

fn le32(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

const OUT_IF: u8 = CLASS | INTERFACE;
const IN_IF: u8 = IN | CLASS | INTERFACE;
// CDC.
const SEND_ENCAPSULATED: u8 = 0x00;
const GET_ENCAPSULATED: u8 = 0x01;
const SET_PACKET_FILTER: u8 = 0x43;
const GET_NTB_PARAMETERS: u8 = 0x80;
const SET_NTB_FORMAT: u8 = 0x84;
const SET_NTB_INPUT_SIZE: u8 = 0x86;
const SET_CRC_MODE: u8 = 0x8A;
/// Diretti, broadcast, tutti i multicast.
const FILTER: u16 = 0x0E;

/// Apre la scheda `e`, a configurazione già scelta. `pause`: un'attesa di una ventina di millisecondi.
pub fn open<P: Pipes>(p: &mut P, e: &Eth, pause: &mut dyn FnMut()) -> Result<Session, XferError> {
    let ctrl = e.ctrl_iface as u16;
    let mut s = Session { mac: [0; 6], wrap: Wrap::Bare, mps_out: (e.mps_out as usize).max(1), max_out: TX_MAX };
    if e.proto == Proto::Rndis {
        select(p, e)?;
        rndis_open(p, ctrl, &mut s, pause)?;
        return Ok(s);
    }
    // Il MAC è una stringa di 12 cifre esadecimali in UTF-16.
    let mut b = [0u8; 64];
    let n = p.control(Setup::new(IN | DEVICE, GET_DESCRIPTOR, 0x0300 | e.mac_string as u16, 0x0409, 26), &mut b)?;
    s.mac = mac_string(&b[..n.min(26)]).ok_or(XferError::Io)?;
    if e.proto == Proto::Ncm {
        ncm_open(p, ctrl, &mut s)?;
    }
    select(p, e)?;
    // Facoltativo: alcuni adattatori lo rifiutano.
    let _ = p.control(Setup::new(OUT_IF, SET_PACKET_FILTER, FILTER, ctrl, 0), &mut []);
    Ok(s)
}

fn select<P: Pipes>(p: &mut P, e: &Eth) -> Result<(), XferError> {
    if e.data_alt != 0 {
        p.control(Setup::new(INTERFACE, SET_INTERFACE, e.data_alt as u16, e.data_iface as u16, 0), &mut [])?;
    }
    Ok(())
}

fn mac_string(b: &[u8]) -> Option<[u8; 6]> {
    let hex = |i: usize| (*b.get(2 + 2 * i)? as char).to_digit(16).map(|d| d as u8);
    let mut m = [0; 6];
    for (i, x) in m.iter_mut().enumerate() {
        *x = hex(2 * i)? << 4 | hex(2 * i + 1)?;
    }
    valid(m)
}

/// Un indirizzo di scheda: non zero e non di gruppo.
fn valid(m: [u8; 6]) -> Option<[u8; 6]> {
    (m != [0; 6] && m[0] & 1 == 0).then_some(m)
}

fn ncm_open<P: Pipes>(p: &mut P, ctrl: u16, s: &mut Session) -> Result<(), XferError> {
    let mut b = [0u8; 28];
    if p.control(Setup::new(IN_IF, GET_NTB_PARAMETERS, 0, ctrl, 28), &mut b)? < 28 {
        return Err(XferError::Io);
    }
    let (w, d) = (|i| le16(&b, i).unwrap_or(0), |i| le32(&b, i).unwrap_or(0));
    // Formato a 16 bit e niente CRC: è così già dopo il reset, e chi ha un formato solo può rifiutare.
    let _ = p.control(Setup::new(OUT_IF, SET_NTB_FORMAT, 0, ctrl, 0), &mut []);
    let _ = p.control(Setup::new(OUT_IF, SET_CRC_MODE, 0, ctrl, 0), &mut []);
    if d(4) > RX_MAX {
        p.control(Setup::new(OUT_IF, SET_NTB_INPUT_SIZE, 0, ctrl, 4), &mut (RX_MAX as u32).to_le_bytes())?;
    }
    let align = |v: usize| if v.is_power_of_two() && (4..=256).contains(&v) { v } else { 4 };
    let div = align(w(20));
    s.wrap = Wrap::Ncm { table: align(w(24)), div, rem: w(22) % div, seq: 0 };
    s.max_out = d(16);
    // Deve starci almeno un frame intero.
    if s.max_out < TX_MAX {
        return Err(XferError::Io);
    }
    Ok(())
}

// RNDIS: messaggi di controllo.
const R_INIT: u32 = 2;
const R_QUERY: u32 = 4;
const R_SET: u32 = 5;
const OID_FILTER: u32 = 0x0001_010E;
const OID_MAC: u32 = 0x0101_0101;

fn rndis_open<P: Pipes>(p: &mut P, ctrl: u16, s: &mut Session, pause: &mut dyn FnMut()) -> Result<(), XferError> {
    let mut b = [0u8; 256];
    // Versione 1.0, e quanto sappiamo ricevere.
    let n = ask(p, ctrl, R_INIT, &[1, 0, RX_MAX as u32], &mut b, pause)?;
    s.max_out = le32(&b[..n], 36).filter(|&m| m >= FRAME + 44).ok_or(XferError::Io)?;
    // Dopo tipo, lunghezza e numero: OID, lunghezza dei dati, posizione dei dati (dal numero), riservato.
    // Un po' di dati vuoti ci vogliono: una posizione che cade alla fine del messaggio c'è chi la rifiuta.
    let mut q = [0u32; 16];
    q[..3].copy_from_slice(&[OID_MAC, 48, 20]);
    let n = ask(p, ctrl, R_QUERY, &q, &mut b, pause)?;
    let (len, at) = (le32(&b[..n], 16).unwrap_or(0), le32(&b[..n], 20).unwrap_or(0));
    let m = if len >= 6 { at.checked_add(8).and_then(|i| b[..n].get(i..i.checked_add(6)?)) } else { None };
    s.mac = m.and_then(|m| valid(m.try_into().ok()?)).ok_or(XferError::Io)?;
    // Diretti, tutti i multicast, broadcast. Da qui passano i dati.
    ask(p, ctrl, R_SET, &[OID_FILTER, 4, 20, 0, 0x0D], &mut b, pause)?;
    s.wrap = Wrap::Rndis;
    Ok(())
}

/// Manda un messaggio e aspetta la sua risposta (byte in `b`), con stato 0.
fn ask<P: Pipes>(p: &mut P, ctrl: u16, kind: u32, body: &[u32], b: &mut [u8; 256], pause: &mut dyn FnMut()) -> Result<usize, XferError> {
    let mut m = [0u8; 80];
    let len = 12 + 4 * body.len();
    // Il numero della richiesta basta che non sia 0 (0 = messaggi non chiesti): una alla volta.
    for (c, v) in m.chunks_exact_mut(4).zip([kind, len as u32, kind].iter().chain(body)) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    p.control(Setup::new(OUT_IF, SEND_ENCAPSULATED, 0, ctrl, len as u16), &mut m[..len])?;
    for _ in 0..25 {
        // Finché non è pronta il dispositivo rifiuta, o dà una risposta vuota.
        let n = p.control(Setup::new(IN_IF, GET_ENCAPSULATED, 0, ctrl, 256), b).unwrap_or(0).min(256);
        let r = &b[..n];
        if le32(r, 0) == Some((kind | 0x8000_0000) as usize) && le32(r, 8) == Some(kind as usize) {
            return if le32(r, 12) == Some(0) { Ok(n) } else { Err(XferError::Io) };
        }
        // Avvisi di stato arrivati prima della risposta: si legge ancora, subito.
        if n < 8 {
            pause();
        }
    }
    Err(XferError::Timeout)
}

/// Che cosa dice una scheda del suo cavo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cable {
    On,
    Off,
    /// Bit al secondo verso di noi.
    Speed(u32),
}

/// Gli avvisi CDC: otto byte, e quello della velocità altri otto, che possono arrivare in un trasferimento a parte.
#[derive(Clone, Copy, Debug, Default)]
pub struct Notices {
    buf: [u8; 16],
    n: usize,
}

impl Notices {
    /// Aggiunge i byte di un trasferimento e dice a `out` gli avvisi completi.
    pub fn feed(&mut self, b: &[u8], out: &mut dyn FnMut(Cable)) {
        for &x in b {
            self.buf[self.n] = x;
            self.n += 1;
            let (full, kind) = (&self.buf[..self.n], self.buf[1]);
            // Un trasferimento che non comincia da un avviso si butta intero.
            if full[0] != IN_IF {
                self.n = 0;
                return;
            }
            let more = kind == 0x2A && self.n >= 8 && le16(full, 6) == Some(8);
            if self.n < if more { 16 } else { 8 } {
                continue;
            }
            match kind {
                0 => out(if le16(full, 2) == Some(0) { Cable::Off } else { Cable::On }),
                0x2A if more => out(Cable::Speed(le32(full, 8).unwrap_or(0) as u32)),
                _ => {}
            }
            self.n = 0;
        }
    }
}

/// Dove si è arrivati a leggere in un trasferimento ricevuto.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    /// NCM: tabella in lettura (0 = da cominciare) e voce; altri: posizione.
    at: usize,
    item: usize,
    /// Tabelle già lette: un anello di tabelle non fa girare a vuoto.
    tables: u8,
    done: bool,
}

const fn up(v: usize, to: usize) -> usize {
    v.div_ceil(to) * to
}

impl Session {
    /// Quanto è grande un buffer di ricezione. L'ECM manda un frame per trasferimento: buffer piccoli, e tanti.
    pub fn rx_size(&self) -> usize {
        if matches!(self.wrap, Wrap::Bare) { TX_MAX } else { RX_MAX }
    }

    /// Mette `frame` in `out`. Byte da mandare, e se dopo ci vuole un pacchetto vuoto.
    pub fn encode(&mut self, frame: &[u8], out: &mut [u8; TX_MAX]) -> Option<(usize, bool)> {
        if frame.is_empty() || frame.len() > FRAME {
            return None;
        }
        let (at, mut end);
        match &mut self.wrap {
            Wrap::Bare => (at, end) = (0, frame.len()),
            Wrap::Rndis => {
                (at, end) = (44, 44 + frame.len());
                // La lunghezza del messaggio è senza il riempitivo che può seguire.
                out[..44].fill(0);
                for (i, v) in [(0, 1), (4, end), (8, 36), (12, frame.len())] {
                    out[i..i + 4].copy_from_slice(&(v as u32).to_le_bytes());
                }
                // Con RNDIS i pacchetti vuoti non sono graditi a tutti: un byte in più li evita.
                if end % self.mps_out == 0 {
                    *out.get_mut(end)? = 0;
                    end += 1;
                }
            }
            Wrap::Ncm { table, div, rem, seq } => {
                let t = up(12, *table);
                at = up(t + 16 - (*rem).min(t + 16), *div) + *rem;
                end = at + frame.len();
                if end > TX_MAX {
                    return None;
                }
                out[..at].fill(0);
                let mut w = |i: usize, v: usize| out[i..i + 2].copy_from_slice(&(v as u16).to_le_bytes());
                w(4, 12);
                w(6, *seq as usize);
                w(8, end);
                w(10, t);
                w(t + 4, 16);
                w(t + 8, at);
                w(t + 10, frame.len());
                out[..4].copy_from_slice(b"NCMH");
                out[t..t + 4].copy_from_slice(b"NCM0");
                *seq = seq.wrapping_add(1);
            }
        }
        out.get_mut(at..at + frame.len())?.copy_from_slice(frame);
        (end <= self.max_out).then_some((end, end % self.mps_out == 0 && end != self.max_out))
    }

    /// Il prossimo frame del trasferimento `b`: dove comincia e quanto è lungo.
    pub fn next(&self, b: &[u8], c: &mut Cursor) -> Option<(usize, usize)> {
        while !c.done {
            let r = match self.wrap {
                Wrap::Bare => {
                    c.done = true;
                    Some((0, b.len()))
                }
                Wrap::Rndis => rndis_next(b, c),
                Wrap::Ncm { .. } => ncm_next(b, c),
            };
            match r {
                None => c.done = true,
                Some((at, len)) if (14..=FRAME).contains(&len) && at + len <= b.len() => return Some((at, len)),
                // Un messaggio che non è un frame, o fuori misura: si passa al prossimo.
                Some(_) => {}
            }
        }
        None
    }
}

fn rndis_next(b: &[u8], c: &mut Cursor) -> Option<(usize, usize)> {
    let m = b.get(c.at..)?;
    let (kind, len) = (le32(m, 0)?, le32(m, 4)?);
    if len < 44 || len > m.len() {
        return None;
    }
    let base = c.at;
    c.at += len;
    if kind != 1 {
        return Some((0, 0));
    }
    let (at, n) = (le32(m, 8)?.checked_add(8)?, le32(m, 12)?);
    Some(if at.checked_add(n)? <= len { (base + at, n) } else { (0, 0) })
}

fn ncm_next(b: &[u8], c: &mut Cursor) -> Option<(usize, usize)> {
    if c.at == 0 {
        if b.get(..4)? != b"NCMH" || le16(b, 8)? > b.len() {
            return None;
        }
        c.at = le16(b, 10)?;
    }
    loop {
        let t = b.get(c.at..)?;
        let len = le16(t, 4)?;
        if c.at < 12 || t.get(..4)? != b"NCM0" || len < 16 || len > t.len() {
            return None;
        }
        let i = 8 + 4 * c.item;
        let (at, n) = if i + 4 <= len { (le16(t, i)?, le16(t, i + 2)?) } else { (0, 0) };
        if at != 0 && n != 0 {
            c.item += 1;
            return Some((at, n));
        }
        // Fine di questa tabella: la prossima, se c'è.
        (c.at, c.item) = (le16(t, 6)?, 0);
        c.tables += 1;
        if c.at == 0 || c.tables >= 8 {
            return None;
        }
    }
}
