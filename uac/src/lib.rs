//! Schede audio USB Audio Class 1.0 e 2.0: descrittori e richieste, senza I/O.
//!
//! Dal descrittore di configurazione escono lo schema (terminali, unità, clock), i flussi con formato,
//! frequenze ed endpoint (anche quello di ritorno delle schede asincrone) e le porte MIDI.
//! In UAC2 le frequenze non sono nei descrittori: si chiedono al clock (`range_setup`).
#![cfg_attr(not(test), no_std)]
extern crate alloc;

use alloc::{vec, vec::Vec};
use haiku_usb::desc;
use haiku_usb::setup::{self, Setup};

pub const CLASS_AUDIO: u8 = 0x01;
pub const SUBCLASS_CONTROL: u8 = 0x01;
pub const SUBCLASS_STREAMING: u8 = 0x02;
pub const SUBCLASS_MIDI: u8 = 0x03;
/// bInterfaceProtocol: 0 = UAC1, 0x20 = UAC2, 0x30 = UAC3 (le schede UAC3 offrono anche UAC1 o 2).
pub const PROTO_UAC2: u8 = 0x20;
pub const PROTO_UAC3: u8 = 0x30;

// Sottotipi AudioControl.
const AC_INPUT_TERMINAL: u8 = 0x02;
const AC_OUTPUT_TERMINAL: u8 = 0x03;
const AC_FEATURE: u8 = 0x06;
const AC_CLOCK_SOURCE: u8 = 0x0A;
const AC_CLOCK_SELECTOR: u8 = 0x0B;
// Sottotipi AudioStreaming.
const AS_GENERAL: u8 = 0x01;
const AS_FORMAT_TYPE: u8 = 0x02;

/// Tipi di terminale (USB Audio Terminal Types 1.0/2.0).
pub const TT_USB_STREAMING: u16 = 0x0101;
pub const TT_MICROPHONE: u16 = 0x0201;
pub const TT_SPEAKER: u16 = 0x0301;
pub const TT_HEADPHONES: u16 = 0x0302;
pub const TT_HEADSET: u16 = 0x0402;
pub const TT_LINE: u16 = 0x0603;
pub const TT_SPDIF: u16 = 0x0605;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    /// Nessuna interfaccia AudioControl trovata.
    NotAudio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Uac1,
    Uac2,
    /// Riconosciuto, non gestito.
    Uac3,
}

/// Un elemento dello schema: terminale, unità o clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub id: u8,
    /// Sottotipo del descrittore.
    pub sub: u8,
    /// Tipo del terminale; 0 per il resto.
    pub term: u16,
    /// Da chi prende il segnale (o il clock, per i selettori di clock).
    pub from: Vec<u8>,
    /// UAC2: clock del terminale.
    pub clock: u8,
    /// Ingressi: i posti dei canali attorno a chi ascolta; 0 = numerati e basta, come in uno studio.
    pub map: u32,
    /// Regolazioni che si possono scrivere, dal canale 0 (tutti insieme): `MUTE`, `VOLUME`.
    /// Per un clock: `FREQ`.
    pub ctl: Vec<u8>,
}

pub const MUTE: u8 = 1;
pub const VOLUME: u8 = 2;
pub const FREQ: u8 = 4;

/// Un'impostazione alternativa di un'interfaccia: un formato.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stream {
    pub iface: u8,
    pub alt: u8,
    /// Terminale collegato: se è un ingresso USB, si suona.
    pub terminal: u8,
    pub pcm: bool,
    pub channels: u8,
    /// Byte per campione nel pacchetto, e quanti bit valgono.
    pub subslot: u8,
    pub bits: u8,
    /// Frequenze: minima e massima di ogni intervallo. UAC2: vuoto finché non si chiede al clock.
    pub rates: Vec<(u32, u32)>,
    pub endpoint: u8,
    /// `wMaxPacketSize`: i bit 11 e 12 sono le transazioni in più per micro-frame.
    pub max_packet: u16,
    pub interval: u8,
    /// La scheda va col suo orologio.
    pub asynchronous: bool,
    /// Endpoint su cui la scheda dice quanti campioni vuole, e il suo intervallo. 0 = non c'è.
    pub feedback: u8,
    pub feedback_interval: u8,
    /// UAC1: l'endpoint accetta la frequenza.
    pub set_rate: bool,
    pub playback: bool,
}

impl Stream {
    pub fn has(&self, hz: u32) -> bool {
        self.rates.iter().any(|&(a, b)| (a..=b).contains(&hz))
    }
}

/// Un endpoint MIDI (USB MIDI 1.0), con i suoi cavi da 16 canali.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Midi {
    pub iface: u8,
    pub alt: u8,
    pub endpoint: u8,
    pub max_packet: u16,
    /// Trasferimenti a interruzione invece che in blocco, e il loro intervallo.
    pub interrupt: bool,
    pub interval: u8,
    pub cables: u8,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub version: Version,
    pub control_iface: u8,
    pub nodes: Vec<Node>,
    pub streams: Vec<Stream>,
    pub midi: Vec<Midi>,
}

/// Un descrittore letto senza mai uscire: oltre la fine ci sono zeri.
struct D<'a>(&'a [u8]);

impl D<'_> {
    fn b(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }
    fn n(&self, i: usize, bytes: usize) -> u32 {
        (0..bytes).fold(0, |v, k| v | (self.b(i + k) as u32) << (8 * k))
    }
    /// `n` byte da `i`, meno se il descrittore finisce prima.
    fn list(&self, i: usize, n: usize) -> Vec<u8> {
        self.0.iter().skip(i).take(n).copied().collect()
    }
}

impl Device {
    pub fn parse(cfg: &[u8]) -> Result<Device, Error> {
        let mut dev = Device { version: Version::Uac1, control_iface: 0, nodes: vec![], streams: vec![], midi: vec![] };
        // Interfaccia corrente: numero, alternativa, sottoclasse audio (0 = altro).
        let (mut found, mut at) = (false, (0, 0, 0));
        for d in desc::iter(cfg) {
            let desc::Desc { kind, bytes } = d.map_err(|_| Error::Malformed)?;
            let d = D(bytes);
            match (kind, at.2) {
                (desc::INTERFACE, _) => {
                    at = (d.b(2), d.b(3), if d.b(5) == CLASS_AUDIO { d.b(6) } else { 0 });
                    if at.2 == SUBCLASS_CONTROL && !found {
                        found = true;
                        dev.control_iface = at.0;
                        dev.version = match d.b(7) {
                            PROTO_UAC2 => Version::Uac2,
                            PROTO_UAC3 => Version::Uac3,
                            _ => Version::Uac1,
                        };
                    }
                    // L'alternativa 0 non ha endpoint: è «niente banda».
                    if at.2 == SUBCLASS_STREAMING && d.b(4) > 0 {
                        dev.streams.push(Stream { iface: at.0, alt: at.1, ..Default::default() });
                    }
                }
                (desc::CS_INTERFACE, SUBCLASS_CONTROL) => dev.nodes.extend(node(dev.version, &d)),
                (desc::CS_INTERFACE, SUBCLASS_STREAMING) => {
                    if let Some(s) = dev.streams.last_mut().filter(|s| (s.iface, s.alt) == (at.0, at.1)) {
                        format(dev.version, s, &d);
                    }
                }
                (desc::ENDPOINT, SUBCLASS_STREAMING) if d.b(3) & 3 == 1 => {
                    let Some(s) = dev.streams.last_mut() else { continue };
                    // Bit 4-5: 1 è un endpoint di ritorno. Molte UAC1 non lo dicono: è il secondo.
                    if d.b(3) >> 4 & 3 == 1 || s.endpoint != 0 {
                        (s.feedback, s.feedback_interval) = (d.b(2), d.b(6));
                    } else {
                        (s.endpoint, s.max_packet, s.interval) = (d.b(2), d.n(4, 2) as u16 & 0x1FFF, d.b(6));
                        s.asynchronous = d.b(3) >> 2 & 3 == 1;
                    }
                }
                (desc::CS_ENDPOINT, SUBCLASS_STREAMING) if dev.version == Version::Uac1 && d.b(2) == 1 => {
                    if let Some(s) = dev.streams.last_mut() {
                        s.set_rate = d.b(3) & 1 != 0;
                    }
                }
                (desc::ENDPOINT, SUBCLASS_MIDI) if matches!(d.b(3) & 3, 2 | 3) => {
                    dev.midi.push(Midi { iface: at.0, alt: at.1, endpoint: d.b(2), max_packet: d.n(4, 2) as u16 & 0x7FF, interrupt: d.b(3) & 3 == 3, interval: d.b(6), cables: 1 });
                }
                (desc::CS_ENDPOINT, SUBCLASS_MIDI) if d.b(2) == 1 => {
                    if let Some(m) = dev.midi.last_mut() {
                        m.cables = d.b(3).clamp(1, 16);
                    }
                }
                _ => {}
            }
        }
        // Le porte MIDI senza controllo audio esistono: niente schema, ma suonano.
        if !found && dev.midi.is_empty() {
            return Err(Error::NotAudio);
        }
        dev.streams.retain(|s| s.endpoint != 0);
        for i in 0..dev.streams.len() {
            // La direzione dell'endpoint è la più sicura: certi schemi sono sbagliati.
            dev.streams[i].playback = dev.streams[i].endpoint & 0x80 == 0;
        }
        Ok(dev)
    }

    pub fn node(&self, id: u8) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Chi dà il segnale a `id`, `id` compreso, senza girare in tondo.
    fn above(&self, id: u8) -> Vec<&Node> {
        let mut v: Vec<&Node> = self.node(id).into_iter().collect();
        let mut i = 0;
        while i < v.len() {
            for &f in &v[i].from {
                if let Some(n) = self.node(f).filter(|n| v.iter().all(|m| m.id != n.id)) {
                    v.push(n);
                }
            }
            i += 1;
        }
        v
    }

    /// Dove finisce (o da dove viene) il suono di un flusso, e i regolatori che attraversa.
    pub fn path(&self, s: &Stream) -> (u16, Vec<&Node>) {
        let end = |n: &&Node| n.term != 0 && n.term != TT_USB_STREAMING;
        let way = if s.playback {
            let outs = self.nodes.iter().filter(|n| n.sub == AC_OUTPUT_TERMINAL).filter(end);
            outs.map(|n| self.above(n.id)).find(|w| w.iter().any(|n| n.id == s.terminal)).unwrap_or_default()
        } else {
            self.above(s.terminal)
        };
        let kind = way.iter().copied().find(end).map_or(0, |n| n.term);
        (kind, way.into_iter().filter(|n| n.sub == AC_FEATURE).collect())
    }

    /// UAC2: il clock di un flusso; se c'è un selettore, quello acceso ora (`pick`: da 1).
    pub fn clock(&self, s: &Stream, pick: impl Fn(u8) -> Option<u8>) -> Option<&Node> {
        let mut n = self.node(self.node(s.terminal)?.clock)?;
        for _ in 0..4 {
            if n.sub == AC_CLOCK_SOURCE {
                return Some(n);
            }
            let i = if n.sub == AC_CLOCK_SELECTOR { pick(n.id).unwrap_or(1).max(1) as usize - 1 } else { 0 };
            n = self.node(*n.from.get(i).or(n.from.first())?)?;
        }
        None
    }
}

fn node(v: Version, d: &D) -> Option<Node> {
    let two = v == Version::Uac2;
    let (sub, id) = (d.b(2), d.b(3));
    let one = |i| vec![d.b(i)];
    let many = |i| d.list(i + 1, d.b(i) as usize);
    let mut n = Node { id, sub, ..Default::default() };
    match (sub, two) {
        (AC_INPUT_TERMINAL, true) => (n.term, n.clock, n.map) = (d.n(4, 2) as u16, d.b(7), d.n(9, 4)),
        (AC_INPUT_TERMINAL, false) => (n.term, n.map) = (d.n(4, 2) as u16, d.n(8, 2)),
        (AC_OUTPUT_TERMINAL, _) => (n.term, n.from, n.clock) = (d.n(4, 2) as u16, one(7), if two { d.b(8) } else { 0 }),
        // Mixer e selettori.
        (4 | 5, _) | (AC_CLOCK_SELECTOR, true) => n.from = many(4),
        (AC_FEATURE, false) => {
            let size = d.b(5).max(1) as usize;
            n.from = one(4);
            n.ctl = (6..d.0.len().saturating_sub(size)).step_by(size).map(|i| d.b(i) & (MUTE | VOLUME)).collect();
        }
        (AC_FEATURE, true) => {
            n.from = one(4);
            // Due bit per regolazione: 3 = si può scrivere.
            n.ctl = (5..d.0.len().saturating_sub(4)).step_by(4).map(|i| ((d.b(i) & 3 == 3) as u8 * MUTE) | ((d.b(i) >> 2 & 3 == 3) as u8 * VOLUME)).collect();
        }
        // Effetti, elaborazioni, estensioni.
        (7 | 8, false) | (8 | 9, true) => n.from = many(6),
        (7, true) => n.from = one(6),
        (AC_CLOCK_SOURCE, true) => n.ctl = vec![(d.b(5) & 3 == 3) as u8 * FREQ],
        // Moltiplicatori di clock e convertitori di frequenza.
        (0x0C | 0x0D, true) => n.from = one(4),
        _ => return None,
    }
    Some(n)
}

fn format(v: Version, s: &mut Stream, d: &D) {
    match (v, d.b(2)) {
        (Version::Uac1, AS_GENERAL) => (s.terminal, s.pcm) = (d.b(3), d.n(5, 2) == 1),
        (Version::Uac2, AS_GENERAL) => (s.terminal, s.pcm, s.channels) = (d.b(3), d.b(5) == 1 && d.b(6) & 1 != 0, d.b(10)),
        // Solo il tipo I: campioni in fila.
        (_, AS_FORMAT_TYPE) if d.b(3) != 1 => s.pcm = false,
        (Version::Uac1, AS_FORMAT_TYPE) => {
            (s.channels, s.subslot, s.bits) = (d.b(4), d.b(5), d.b(6));
            let hz = |i: usize| d.n(8 + 3 * i, 3);
            s.rates = match d.b(7) as usize {
                0 => vec![(hz(0), hz(1))],
                n => (0..n.min(d.0.len().saturating_sub(8) / 3)).map(|i| (hz(i), hz(i))).collect(),
            };
        }
        (Version::Uac2, AS_FORMAT_TYPE) => (s.subslot, s.bits) = (d.b(4), d.b(5)),
        _ => {}
    }
}

/// Selettore della frequenza: del clock in UAC2, dell'endpoint in UAC1.
const FREQ_CONTROL: u16 = 1 << 8;

const fn entity(id: u8, iface: u8) -> u16 {
    (id as u16) << 8 | iface as u16
}

/// UAC2: le frequenze di un clock (UAC 2.0 §5.2.3.3). Sola lettura.
pub fn range_setup(clock: u8, control_iface: u8, len: u16) -> Setup {
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, setup::UAC2_RANGE, FREQ_CONTROL, entity(clock, control_iface), len)
}

/// Risposta di `range_setup`: minimo e massimo di ogni intervallo; il passo conta solo se è uno solo.
pub fn parse_range(d: &[u8]) -> Result<Vec<(u32, u32)>, Error> {
    let n = D(d).n(0, 2) as usize;
    if d.len() < 2 || d.len() < 2 + 12 * n {
        return Err(Error::Malformed);
    }
    Ok((0..n).map(|i| (D(d).n(2 + 12 * i, 4), D(d).n(6 + 12 * i, 4))).collect())
}

/// UAC2: ingresso acceso di un selettore di clock (1 byte). Sola lettura.
pub fn selector_setup(id: u8, control_iface: u8) -> Setup {
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, setup::UAC2_CUR, FREQ_CONTROL, entity(id, control_iface), 1)
}

/// UAC2: frequenza del clock, 4 byte.
pub fn set_rate_uac2(clock: u8, control_iface: u8, hz: u32) -> (Setup, [u8; 4]) {
    (Setup::new(setup::CLASS | setup::INTERFACE, setup::UAC2_CUR, FREQ_CONTROL, entity(clock, control_iface), 4), hz.to_le_bytes())
}

/// UAC1: frequenza dell'endpoint, 3 byte.
pub fn set_rate_uac1(endpoint: u8, hz: u32) -> (Setup, [u8; 4]) {
    (Setup::new(setup::CLASS | setup::ENDPOINT, 1, FREQ_CONTROL, endpoint as u16, 3), hz.to_le_bytes())
}

/// Muto (1 byte) o volume (2 byte, 1/256 di decibel) di un canale di un regolatore. Uguale nelle due versioni.
pub fn set_feature(unit: u8, control_iface: u8, what: u8, channel: u8, v: i16) -> (Setup, [u8; 4]) {
    let [a, b] = v.to_le_bytes();
    (Setup::new(setup::CLASS | setup::INTERFACE, 1, (what as u16) << 8 | channel as u16, entity(unit, control_iface), what as u16), [a, b, 0, 0])
}

/// Chiede il volume massimo di un canale: 2 byte in UAC1, un intervallo da 8 byte in UAC2.
pub fn volume_max(v: Version, unit: u8, control_iface: u8, channel: u8) -> Setup {
    let (req, len) = if v == Version::Uac2 { (setup::UAC2_RANGE, 8) } else { (0x83, 2) };
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, req, (VOLUME as u16) << 8 | channel as u16, entity(unit, control_iface), len)
}

#[cfg(test)]
mod tests;
