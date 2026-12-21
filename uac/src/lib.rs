//! Schede audio USB Audio Class 1.0 e 2.0. Nessun I/O, nessuna allocazione.
//!
//! Dal descrittore di configurazione: versione, terminali (microfono, altoparlante, cuffie...),
//! sorgenti di clock (UAC2), flussi con formato PCM, canali, bit e frequenze (UAC1).
//! In UAC2 le frequenze non sono nei descrittori: si leggono con la richiesta RANGE
//! sul clock (sola lettura), qui generata e decodificata.
#![cfg_attr(not(test), no_std)]

use haiku_usb::desc;
use haiku_usb::setup::{self, Setup};

pub const CLASS_AUDIO: u8 = 0x01;
pub const SUBCLASS_CONTROL: u8 = 0x01;
pub const SUBCLASS_STREAMING: u8 = 0x02;
pub const SUBCLASS_MIDI: u8 = 0x03;
/// bInterfaceProtocol: 0 = UAC1, 0x20 = UAC2, 0x30 = UAC3 (solo riconosciuto).
pub const PROTO_UAC2: u8 = 0x20;
pub const PROTO_UAC3: u8 = 0x30;

// Sottotipi AudioControl.
const AC_HEADER: u8 = 0x01;
const AC_INPUT_TERMINAL: u8 = 0x02;
const AC_OUTPUT_TERMINAL: u8 = 0x03;
const AC_CLOCK_SOURCE: u8 = 0x0A;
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
    Full,
    /// Nessuna interfaccia AudioControl trovata.
    NotAudio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Uac1,
    Uac2,
    /// UAC3: riconosciuto, non gestito.
    Uac3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Terminal {
    pub id: u8,
    pub kind: u16,
    pub input: bool,
    /// Canali (solo terminali di ingresso; 0 se non dichiarati).
    pub channels: u8,
    /// UAC2: id del clock che lo governa.
    pub clock: u8,
    /// Terminale di uscita: unità o terminale da cui prende il segnale.
    pub source: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub id: u8,
    /// 0 esterno, 1 interno fisso, 2 interno variabile, 3 interno programmabile.
    pub kind: u8,
}

/// Frequenze: elenco discreto o intervallo continuo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rates {
    /// UAC2: vanno lette con la richiesta RANGE sul clock.
    AskClock(u8),
    Discrete([u32; 8], usize),
    Continuous(u32, u32),
}

impl Default for Rates {
    fn default() -> Self {
        Rates::Discrete([0; 8], 0)
    }
}

impl Rates {
    pub fn contains(&self, hz: u32) -> bool {
        match *self {
            Rates::Discrete(r, n) => r[..n].contains(&hz),
            Rates::Continuous(a, b) => (a..=b).contains(&hz),
            Rates::AskClock(_) => false,
        }
    }
}

/// Un'impostazione alternativa di un'interfaccia di streaming (un formato).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stream {
    pub iface: u8,
    pub alt: u8,
    /// Terminale collegato: un terminale USB in ingresso significa riproduzione (host → scheda).
    pub terminal: u8,
    pub pcm: bool,
    pub channels: u8,
    /// Byte per campione per canale nel pacchetto.
    pub subslot: u8,
    pub bits: u8,
    pub rates: Rates,
    pub endpoint: u8,
    pub max_packet: u16,
    /// Vero se riproduzione; calcolato a fine lettura.
    pub playback: bool,
}

pub const MAX_TERMINALS: usize = 8;
pub const MAX_STREAMS: usize = 8;
pub const MAX_CLOCKS: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct Device {
    pub version: Version,
    pub control_iface: u8,
    terminals: [Terminal; MAX_TERMINALS],
    n_terminals: usize,
    clocks: [Clock; MAX_CLOCKS],
    n_clocks: usize,
    streams: [Stream; MAX_STREAMS],
    n_streams: usize,
}

fn le16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn le24(d: &[u8], o: usize) -> u32 {
    d[o] as u32 | (d[o + 1] as u32) << 8 | (d[o + 2] as u32) << 16
}
fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn push<T: Copy>(arr: &mut [T], n: &mut usize, v: T) -> Result<(), Error> {
    if *n == arr.len() {
        return Err(Error::Full);
    }
    arr[*n] = v;
    *n += 1;
    Ok(())
}

impl Device {
    pub fn parse(cfg: &[u8]) -> Result<Device, Error> {
        let mut dev = Device {
            version: Version::Uac1,
            control_iface: 0,
            terminals: [Terminal::default(); MAX_TERMINALS],
            n_terminals: 0,
            clocks: [Clock::default(); MAX_CLOCKS],
            n_clocks: 0,
            streams: [Stream::default(); MAX_STREAMS],
            n_streams: 0,
        };
        let mut found = false;
        // Sottoclasse dell'interfaccia corrente (0 = non audio).
        let mut sub = 0u8;
        let mut cur: Option<Stream> = None;
        for d in desc::iter(cfg) {
            let desc::Desc { kind, bytes: d } = d.map_err(|_| Error::Malformed)?;
            match kind {
                desc::INTERFACE if d.len() >= 9 => {
                    if let Some(s) = cur.take() {
                        push(&mut dev.streams, &mut dev.n_streams, s)?;
                    }
                    sub = if d[5] == CLASS_AUDIO { d[6] } else { 0 };
                    if sub == SUBCLASS_CONTROL && !found {
                        found = true;
                        dev.control_iface = d[2];
                        dev.version = match d[7] {
                            PROTO_UAC2 => Version::Uac2,
                            PROTO_UAC3 => Version::Uac3,
                            _ => Version::Uac1,
                        };
                    }
                    // L'alt 0 di streaming non ha endpoint: è "nessuna banda". Si tengono le altre.
                    if sub == SUBCLASS_STREAMING && d[4] > 0 {
                        cur = Some(Stream { iface: d[2], alt: d[3], ..Default::default() });
                    }
                }
                desc::ENDPOINT if d.len() >= 7 => {
                    if let Some(s) = cur.as_mut() {
                        if d[3] & 3 == 1 && s.endpoint == 0 {
                            s.endpoint = d[2];
                            s.max_packet = le16(d, 4) & 0x7FF;
                        }
                    }
                }
                desc::CS_INTERFACE if d.len() >= 3 => match sub {
                    SUBCLASS_CONTROL => dev.control_desc(d)?,
                    SUBCLASS_STREAMING => {
                        if let Some(s) = cur.as_mut() {
                            stream_desc(dev.version, s, d)?;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some(s) = cur.take() {
            push(&mut dev.streams, &mut dev.n_streams, s)?;
        }
        if !found {
            return Err(Error::NotAudio);
        }
        for i in 0..dev.n_streams {
            let t = dev.terminal(dev.streams[i].terminal).copied();
            dev.streams[i].playback = t.is_some_and(|t| t.input && t.kind == TT_USB_STREAMING);
            if let (Version::Uac2, Some(t)) = (dev.version, t) {
                dev.streams[i].rates = Rates::AskClock(t.clock);
            }
        }
        Ok(dev)
    }

    fn control_desc(&mut self, d: &[u8]) -> Result<(), Error> {
        let v2 = self.version == Version::Uac2;
        match d[2] {
            AC_HEADER => {}
            AC_INPUT_TERMINAL => {
                let need = if v2 { 17 } else { 12 };
                if d.len() < need {
                    return Err(Error::Malformed);
                }
                let (clock, channels) = if v2 { (d[7], d[8]) } else { (0, d[7]) };
                let t = Terminal { id: d[3], kind: le16(d, 4), input: true, channels, clock, source: 0 };
                push(&mut self.terminals, &mut self.n_terminals, t)?;
            }
            AC_OUTPUT_TERMINAL => {
                let need = if v2 { 12 } else { 9 };
                if d.len() < need {
                    return Err(Error::Malformed);
                }
                let clock = if v2 { d[8] } else { 0 };
                let t = Terminal { id: d[3], kind: le16(d, 4), input: false, channels: 0, clock, source: d[7] };
                push(&mut self.terminals, &mut self.n_terminals, t)?;
            }
            AC_CLOCK_SOURCE if v2 => {
                if d.len() < 8 {
                    return Err(Error::Malformed);
                }
                push(&mut self.clocks, &mut self.n_clocks, Clock { id: d[3], kind: d[4] & 3 })?;
            }
            _ => {} // unità (mixer, feature, selettori): non ancora lette
        }
        Ok(())
    }

    pub fn terminals(&self) -> &[Terminal] {
        &self.terminals[..self.n_terminals]
    }
    pub fn clocks(&self) -> &[Clock] {
        &self.clocks[..self.n_clocks]
    }
    pub fn streams(&self) -> &[Stream] {
        &self.streams[..self.n_streams]
    }
    pub fn terminal(&self, id: u8) -> Option<&Terminal> {
        self.terminals().iter().find(|t| t.id == id)
    }

    /// Primo flusso PCM nella direzione chiesta che accetta la frequenza.
    /// In UAC2 la frequenza va verificata prima con [`range_setup`] / [`parse_range`].
    pub fn pick(&self, playback: bool, channels: u8, hz: u32) -> Option<&Stream> {
        self.streams().iter().find(|s| {
            s.pcm && s.playback == playback && s.channels == channels && (matches!(s.rates, Rates::AskClock(_)) || s.rates.contains(hz))
        })
    }
}

fn stream_desc(v: Version, s: &mut Stream, d: &[u8]) -> Result<(), Error> {
    match (v, d[2]) {
        (Version::Uac1, AS_GENERAL) => {
            if d.len() < 7 {
                return Err(Error::Malformed);
            }
            s.terminal = d[3];
            s.pcm = le16(d, 5) == 1;
        }
        (Version::Uac2, AS_GENERAL) => {
            if d.len() < 16 {
                return Err(Error::Malformed);
            }
            s.terminal = d[3];
            s.pcm = d[5] == 1 && le32(d, 6) & 1 != 0;
            s.channels = d[10];
        }
        (Version::Uac1, AS_FORMAT_TYPE) => {
            if d.len() < 8 || d[3] != 1 {
                return Ok(()); // solo Type I (PCM)
            }
            s.channels = d[4];
            s.subslot = d[5];
            s.bits = d[6];
            let n = d[7] as usize;
            if n == 0 {
                if d.len() < 14 {
                    return Err(Error::Malformed);
                }
                s.rates = Rates::Continuous(le24(d, 8), le24(d, 11));
            } else {
                if d.len() < 8 + 3 * n {
                    return Err(Error::Malformed);
                }
                let mut r = [0u32; 8];
                let k = n.min(8);
                for (i, slot) in r.iter_mut().enumerate().take(k) {
                    *slot = le24(d, 8 + 3 * i);
                }
                s.rates = Rates::Discrete(r, k);
            }
        }
        (Version::Uac2, AS_FORMAT_TYPE) => {
            if d.len() < 6 || d[3] != 1 {
                return Ok(());
            }
            s.subslot = d[4];
            s.bits = d[5];
        }
        _ => {}
    }
    Ok(())
}

/// Selettore del controllo di frequenza: del clock in UAC2, dell'endpoint in UAC1.
const SAM_FREQ_CONTROL: u16 = 0x01;

/// UAC2: richiesta RANGE della frequenza del clock (UAC 2.0 §5.2.3.3). Sola lettura.
/// wValue = SAM_FREQ_CONTROL (1) << 8, wIndex = clock << 8 | interfaccia di controllo.
pub fn range_setup(clock: u8, control_iface: u8, len: u16) -> Setup {
    let index = (clock as u16) << 8 | control_iface as u16;
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, setup::UAC2_RANGE, SAM_FREQ_CONTROL << 8, index, len)
}

/// Decodifica la risposta di RANGE: wNumSubRanges, poi (min, max, passo) a 32 bit.
pub fn parse_range(d: &[u8], out: &mut [(u32, u32, u32)]) -> Result<usize, Error> {
    if d.len() < 2 {
        return Err(Error::Malformed);
    }
    let n = le16(d, 0) as usize;
    if d.len() < 2 + 12 * n {
        return Err(Error::Malformed);
    }
    let k = n.min(out.len());
    for (i, o) in out.iter_mut().enumerate().take(k) {
        let b = 2 + 12 * i;
        *o = (le32(d, b), le32(d, b + 4), le32(d, b + 8));
    }
    Ok(k)
}

/// UAC2: imposta la frequenza (SET CUR sul clock, 4 byte di dati).
pub fn set_rate_uac2(clock: u8, control_iface: u8, hz: u32) -> (Setup, [u8; 4]) {
    let index = (clock as u16) << 8 | control_iface as u16;
    (Setup::new(setup::CLASS | setup::INTERFACE, setup::UAC2_CUR, SAM_FREQ_CONTROL << 8, index, 4), hz.to_le_bytes())
}

/// UAC1: imposta la frequenza sull'endpoint (UAC 1.0 §5.2.3.2.3.1, 3 byte di dati).
pub fn set_rate_uac1(endpoint: u8, hz: u32) -> (Setup, [u8; 3]) {
    const SET_CUR: u8 = 0x01;
    let b = hz.to_le_bytes();
    (Setup::new(setup::CLASS | setup::ENDPOINT, SET_CUR, SAM_FREQ_CONTROL << 8, endpoint as u16, 3), [b[0], b[1], b[2]])
}

/// Byte per pacchetto alla frequenza data, arrotondati per eccesso.
/// `packets_per_second`: 1000 a full speed, 8000 a high speed con intervallo 1.
pub fn packet_bytes(hz: u32, channels: u8, subslot: u8, packets_per_second: u32) -> u32 {
    (hz.div_ceil(packets_per_second)) * channels as u32 * subslot as u32
}

#[cfg(test)]
mod tests;
