//! Controller USB 1.1 (UHCI e OHCI) senza I/O: la logica lavora su trait `Hw` e su una regione di
//! memoria condivisa; il kernel dà i registri veri, i test un controller e dispositivi software.
//! Servono ai dispositivi **low e full speed** (tastiere, mouse, chiavette vecchie), che i
//! controller EHCI lasciano ai companion (crate `haiku-ehci`).
//!
//! Registri e descrittori riscritti dai fatti di Linux v6.8 (`uhci-hcd.h`, `uhci-hub.c`,
//! `pci-quirks.c`: GPL-2.0; `ohci.h`, `ohci-hcd.c`: GPL-1.0+): nessuna riga copiata. Un pacchetto
//! alla volta (nessuna catena di TD: la fine di un trasferimento corto si vede subito e non serve
//! rimettere a posto la coda a mano), polling, niente interrupt, niente hub, niente isocrono.
//! Gli endpoint interrupt (tastiere) si servono dalla lista di controllo/bulk invece che da
//! quella periodica: il dispositivo risponde con dati o NAK a ogni richiesta, come per un bulk.
//! Provato con modelli software e in QEMU (`x86/scripts/test-usb11.sh`): su macchina vera **da verificare**.
#![cfg_attr(not(test), no_std)]

pub mod ohci;
pub mod uhci;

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
    /// Revisione del controller non gestita.
    Unsupported,
}

/// Regione di memoria condivisa (allineata a 4 KiB, sotto i 4 GiB, azzerata dal chiamante).
#[derive(Clone, Copy)]
pub struct Mem {
    pub virt: *mut u8,
    pub phys: u64,
}

/// Endpoint: indirizzo del dispositivo, numero, pacchetto massimo, toggle e velocità.
#[derive(Clone, Copy, Debug)]
pub struct Ep {
    pub addr: u8,
    pub num: u8,
    pub mps: u16,
    pub toggle: bool,
    pub low: bool,
}

#[derive(Clone, Copy)]
pub struct Device {
    pub port: u8,
    pub addr: u8,
    pub low: bool,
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
    pub const EMPTY: Device = Device { port: 0, addr: 0, low: false, mps0: 0, vid: 0, pid: 0, class: 0, sub: 0, proto: 0, cfg: [0; 256], cfg_len: 0 };
}

/// Slot interrupt: un endpoint IN che resta in attesa (tastiera, mouse).
pub const SLOTS: usize = 4;
/// Byte al massimo per un rapporto di uno slot.
pub const SLOT_BUF: usize = 64;
/// Byte al massimo per un trasferimento (bulk o controllo).
pub const MAX_XFER: usize = 1024;

/// Quello che serve all'enumerazione e ai driver di classe, uguale per UHCI e OHCI.
pub trait Bus {
    fn nports(&self) -> usize;
    fn delay_us(&mut self, us: u32);
    /// Resetta la porta. `None`: niente collegato (o non si abilita). `Some(low)`: abilitata,
    /// `low` se il dispositivo è low speed.
    fn port_reset(&mut self, port: usize) -> Option<bool>;
    fn control(&mut self, addr: u8, low: bool, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error>;
    /// Mette in attesa un IN su `slot` (al più `SLOT_BUF` byte).
    fn submit_in(&mut self, slot: usize, ep: &Ep, len: usize) -> Result<(), Error>;
    /// `Ok(None)` finché il dispositivo non risponde; `Ok(Some(n))` con `n` byte in `out`.
    /// Dopo `Some` o un errore lo slot è libero.
    fn poll_in(&mut self, slot: usize, ep: &mut Ep, out: &mut [u8]) -> Result<Option<usize>, Error>;
    /// Libera uno slot ancora in attesa.
    fn cancel(&mut self, slot: usize);
}

/// Resetta le porte e legge i dispositivi (indirizzo, device e configurazione). Ritorna quanti
/// ne ha messi in `out`. `next` è il prossimo indirizzo libero (da 1).
pub fn enumerate<B: Bus + ?Sized>(b: &mut B, next: &mut u8, out: &mut [Device]) -> usize {
    let mut n = 0;
    for p in 0..b.nports() {
        if n == out.len() || *next > 126 {
            break;
        }
        let Some(low) = b.port_reset(p) else { continue };
        if let Ok(d) = setup_device(b, p as u8, low, next) {
            out[n] = d;
            n += 1;
        }
    }
    n
}

fn setup_device<B: Bus + ?Sized>(b: &mut B, port: u8, low: bool, next: &mut u8) -> Result<Device, Error> {
    let mut d = Device::EMPTY;
    d.port = port;
    d.low = low;
    let mut h = [0u8; 18];
    // Pacchetto da 8 (il minimo per tutti): i primi 8 byte dicono la misura vera.
    b.control(0, low, 8, [0x80, 6, 0, 1, 0, 0, 8, 0], &mut h[..8])?;
    d.mps0 = if h[7] == 0 { 8 } else { h[7] };
    let addr = *next;
    *next += 1;
    b.control(0, low, 8, [0, 5, addr, 0, 0, 0, 0, 0], &mut [])?;
    b.delay_us(10_000);
    d.addr = addr;
    let m = d.mps0 as u16;
    b.control(addr, low, m, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut h)?;
    d.class = h[4];
    d.sub = h[5];
    d.proto = h[6];
    d.vid = u16::from_le_bytes([h[8], h[9]]);
    d.pid = u16::from_le_bytes([h[10], h[11]]);
    let mut c = [0u8; 9];
    b.control(addr, low, m, [0x80, 6, 0, 2, 0, 0, 9, 0], &mut c)?;
    let total = (u16::from_le_bytes([c[2], c[3]]) as usize).min(256);
    d.cfg_len = total.max(9);
    let len = d.cfg_len;
    let mut cfg = [0u8; 256];
    b.control(addr, low, m, [0x80, 6, 0, 2, 0, 0, len as u8, (len >> 8) as u8], &mut cfg[..len])?;
    d.cfg = cfg;
    Ok(d)
}

pub fn set_configuration<B: Bus + ?Sized>(b: &mut B, d: &Device, value: u8) -> Result<(), Error> {
    b.control(d.addr, d.low, d.mps0 as u16, [0, 9, value, 0, 0, 0, 0, 0], &mut []).map(|_| ())
}

#[cfg(test)]
mod tests;
