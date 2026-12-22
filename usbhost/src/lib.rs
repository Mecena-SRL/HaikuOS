//! Quello che i controller USB senza anelli (UHCI, OHCI, EHCI) hanno in comune: il trait `Bus`,
//! l'enumerazione e gli **hub**. La logica degli hub (`hub`) non dipende dal controller: la usa
//! anche xHCI. Niente I/O: i test lavorano su dispositivi e hub software (`finto`).
//!
//! Un dispositivo low o full speed dietro un hub high speed si raggiunge col traduttore (TT)
//! dell'hub: chi lo indirizza deve dire anche hub e porta (`Link::tt`). Dietro un hub full speed
//! no, l'hub ripete i pacchetti; se quell'hub sta a sua volta dietro un TT, vale lo stesso TT.
//! Fatti da USB 2.0 cap. 11 e da Linux v6.8 (`hub.c`, `ch11.h`, GPL-2.0): nessuna riga copiata.
#![cfg_attr(not(any(test, feature = "finto")), no_std)]

pub mod hub;

#[cfg(any(test, feature = "finto"))]
pub mod finto;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Timeout(&'static str),
    Misaligned,
    /// La regione deve stare sotto i 4 GiB.
    HighMemory,
    NoPorts,
    /// Il dispositivo ha risposto STALL.
    Stall,
    /// Errore di transazione (byte di stato o codice di condizione).
    Transfer(u8),
    TooBig,
    /// Lo slot interrupt è già in uso o non esiste.
    BadSlot,
    /// Controller o dispositivo non gestito.
    Unsupported,
}

/// Regione di memoria condivisa (allineata a 4 KiB, sotto i 4 GiB, azzerata dal chiamante).
#[derive(Clone, Copy)]
pub struct Mem {
    pub virt: *mut u8,
    pub phys: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    Full,
    Low,
    High,
}

/// Come si raggiunge un dispositivo: velocità e, se serve, traduttore (indirizzo dell'hub high
/// speed e sua porta, da 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub speed: Speed,
    pub tt: Option<(u8, u8)>,
}

impl Link {
    /// Dispositivo su una porta radice.
    pub const fn root(speed: Speed) -> Link {
        Link { speed, tt: None }
    }
    pub fn low(&self) -> bool {
        self.speed == Speed::Low
    }
    /// Un dispositivo a `speed` sulla porta `port` (da 1) di un hub che ha questo `Link`.
    pub fn child(&self, hub_addr: u8, port: u8, speed: Speed) -> Link {
        let tt = match (self.speed, speed) {
            (_, Speed::High) => None,
            (Speed::High, _) => Some((hub_addr, port)),
            _ => self.tt,
        };
        Link { speed, tt }
    }
}

/// Endpoint: indirizzo del dispositivo, numero, pacchetto massimo, toggle e percorso.
#[derive(Clone, Copy, Debug)]
pub struct Ep {
    pub addr: u8,
    pub num: u8,
    pub mps: u16,
    pub toggle: bool,
    pub link: Link,
}

#[derive(Clone, Copy)]
pub struct Device {
    /// Porta radice (da 0), o porta dell'hub `hub` (da 1).
    pub port: u8,
    /// Indirizzo dell'hub a cui è attaccato, 0 per le porte radice.
    pub hub: u8,
    /// Hub attraversati per arrivarci.
    pub depth: u8,
    pub addr: u8,
    pub link: Link,
    pub mps0: u8,
    pub vid: u16,
    pub pid: u16,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub cfg: [u8; 256],
    pub cfg_len: usize,
}

impl Device {
    pub const EMPTY: Device = Device {
        port: 0,
        hub: 0,
        depth: 0,
        addr: 0,
        link: Link::root(Speed::Full),
        mps0: 0,
        vid: 0,
        pid: 0,
        class: 0,
        sub: 0,
        proto: 0,
        cfg: [0; 256],
        cfg_len: 0,
    };
    pub fn is_hub(&self) -> bool {
        self.class == 9
    }
}

/// Slot interrupt: un endpoint IN che resta in attesa (tastiera, mouse).
pub const SLOTS: usize = 8;
/// Byte al massimo per un rapporto di uno slot.
pub const SLOT_BUF: usize = 64;

/// Quello che serve all'enumerazione e ai driver di classe, uguale per ogni controller.
pub trait Bus {
    fn nports(&self) -> usize;
    /// Porte lasciate a un altro controller (EHCI: low/full speed al companion).
    fn released(&self) -> usize {
        0
    }
    fn delay_us(&mut self, us: u32);
    /// Resetta la porta radice. `None`: niente collegato (o non è roba di questo controller).
    fn port_reset(&mut self, port: usize) -> Option<Speed>;
    /// Spegne la porta radice: chi c'è attaccato non risponde più.
    fn port_disable(&mut self, port: usize);
    fn control(&mut self, addr: u8, link: Link, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error>;
    /// Mette in attesa un IN su `slot` (al più `SLOT_BUF` byte).
    fn submit_in(&mut self, slot: usize, ep: &Ep, len: usize) -> Result<(), Error>;
    /// `Ok(None)` finché il dispositivo non risponde; `Ok(Some(n))` con `n` byte in `out`.
    /// Dopo `Some` o un errore lo slot è libero.
    fn poll_in(&mut self, slot: usize, ep: &mut Ep, out: &mut [u8]) -> Result<Option<usize>, Error>;
    /// Libera uno slot ancora in attesa.
    fn cancel(&mut self, slot: usize);
}

/// Tentativi per dispositivo, ciascuno con il suo reset.
const TRIES: usize = 3;

/// Resetta le porte e legge i dispositivi (indirizzo, device e configurazione), anche dietro gli
/// hub, che restano configurati. Ritorna quanti ne ha messi in `out`, ogni hub prima di quello che
/// ha dietro. `next` è il prossimo indirizzo libero (da 1).
pub fn enumerate<B: Bus + ?Sized>(b: &mut B, next: &mut u8, out: &mut [Device]) -> usize {
    let mut n = 0;
    for p in 0..b.nports() {
        if n == out.len() {
            return n;
        }
        let place = Device { port: p as u8, ..Device::EMPTY };
        if let Some(d) = probe(b, next, place, |b| b.port_reset(p).map(Link::root), |b| b.port_disable(p)) {
            out[n] = d;
            n += 1;
        }
    }
    // `out` fa da coda: gli hub trovati dietro altri hub arrivano dopo.
    let mut i = 0;
    while i < n {
        let h = out[i];
        i += 1;
        if !h.is_hub() || h.depth as usize >= hub::MAX_DEPTH {
            continue;
        }
        let Ok(desc) = hub::open(&mut OnBus { b, d: &h }, h.cfg[5]) else { continue };
        for p in 1..=desc.ports {
            if n == out.len() {
                return n;
            }
            let place = Device { port: p, hub: h.addr, depth: h.depth + 1, ..Device::EMPTY };
            let up = |b: &mut B| hub::port_up(&mut OnBus { b, d: &h }, p).map(|s| h.link.child(h.addr, p, s));
            if let Some(d) = probe(b, next, place, up, |b| hub::port_off(&mut OnBus { b, d: &h }, p)) {
                out[n] = d;
                n += 1;
            }
        }
    }
    n
}

/// `up` resetta la porta e dice come si raggiunge chi c'è; se poi non risponde si riprova, e alla
/// fine si spegne la porta (`off`): all'indirizzo 0 può stare un solo dispositivo alla volta.
fn probe<B: Bus + ?Sized>(b: &mut B, next: &mut u8, place: Device, mut up: impl FnMut(&mut B) -> Option<Link>, off: impl FnOnce(&mut B)) -> Option<Device> {
    if *next > 127 {
        return None;
    }
    for _ in 0..TRIES {
        let link = up(b)?;
        if let Ok(d) = setup_device(b, Device { link, ..place }, *next) {
            *next += 1;
            return Some(d);
        }
    }
    off(b);
    None
}

fn setup_device<B: Bus + ?Sized>(b: &mut B, mut d: Device, addr: u8) -> Result<Device, Error> {
    let link = d.link;
    let mut h = [0u8; 18];
    // Pacchetto da 8 (il minimo per tutti; high speed è sempre 64): i primi 8 byte dicono la misura vera.
    let first = if link.speed == Speed::High { 64 } else { 8 };
    if b.control(0, link, first, [0x80, 6, 0, 1, 0, 0, 8, 0], &mut h[..8])? < 8 {
        return Err(Error::Unsupported);
    }
    d.mps0 = if matches!(h[7], 8 | 16 | 32 | 64) { h[7] } else { first as u8 };
    b.control(0, link, first, [0, 5, addr, 0, 0, 0, 0, 0], &mut [])?;
    b.delay_us(10_000);
    d.addr = addr;
    let m = d.mps0 as u16;
    b.control(addr, link, m, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut h)?;
    d.class = h[4];
    d.sub = h[5];
    d.proto = h[6];
    d.vid = u16::from_le_bytes([h[8], h[9]]);
    d.pid = u16::from_le_bytes([h[10], h[11]]);
    let mut c = [0u8; 9];
    b.control(addr, link, m, [0x80, 6, 0, 2, 0, 0, 9, 0], &mut c)?;
    let len = (u16::from_le_bytes([c[2], c[3]]) as usize).clamp(9, 256);
    d.cfg_len = b.control(addr, link, m, [0x80, 6, 0, 2, 0, 0, len as u8, (len >> 8) as u8], &mut d.cfg[..len])?;
    Ok(d)
}

pub fn set_configuration<B: Bus + ?Sized>(b: &mut B, d: &Device, value: u8) -> Result<(), Error> {
    b.control(d.addr, d.link, d.mps0 as u16, [0, 9, value, 0, 0, 0, 0, 0], &mut []).map(|_| ())
}

/// Un hub già indirizzato su un `Bus`.
struct OnBus<'a, B: Bus + ?Sized> {
    b: &'a mut B,
    d: &'a Device,
}

impl<B: Bus + ?Sized> hub::Io for OnBus<'_, B> {
    fn control(&mut self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        self.b.control(self.d.addr, self.d.link, self.d.mps0 as u16, setup, data)
    }
    fn delay_us(&mut self, us: u32) {
        self.b.delay_us(us)
    }
}

#[cfg(test)]
mod tests;
