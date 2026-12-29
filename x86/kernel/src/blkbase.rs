//! Registri MMIO, memoria DMA e attese con scadenza per i driver dei dischi. Lo usano i kernel a 64 e 32 bit:
//! ognuno dice in `blkdev` quali indirizzi vede (`mapped`, `window`).
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use haiku_blk::Error;

use crate::blkdev::mapped;
use crate::{mem, timer};

/// Attesa massima di una richiesta senza novità dal controller.
pub const IO_TIMEOUT_US: u64 = 5_000_000;

/// Finestra di registri in memoria (BAR). Il kernel ha la mappa identità su 0..1 GB e 3..4 GB.
#[derive(Clone, Copy)]
pub struct Mmio(pub usize);

impl Mmio {
    pub fn r32(&self, off: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.0 + off) as *const u32) }
    }
    pub fn w32(&self, off: usize, v: u32) {
        unsafe { core::ptr::write_volatile((self.0 + off) as *mut u32, v) }
    }
    pub fn r64(&self, off: usize) -> u64 {
        self.r32(off) as u64 | (self.r32(off + 4) as u64) << 32
    }
    pub fn w64(&self, off: usize, v: u64) {
        self.w32(off, v as u32);
        self.w32(off + 4, (v >> 32) as u32);
    }
}

/// Pagine fisiche contigue azzerate per il DMA (2^order pagine). Indirizzo fisico = virtuale.
pub struct Dma {
    pub phys: u64,
    order: usize,
    /// Presa da una finestra concessa a un dispositivo esterno, non dalla memoria di sistema.
    from: Option<Arc<Arena>>,
}

/// Pagine di una finestra DMA già concessa, date a pezzi ai driver dei dispositivi esterni. Sono di
/// chi ha concesso la finestra: qui si segna solo quali sono in uso.
pub struct Arena {
    base: u64,
    pages: usize,
    used: [AtomicU64; 16],
}

impl Arena {
    /// `base`: `pages` pagine contigue (al massimo 1024) concesse al dispositivo.
    pub fn new(base: u64, pages: usize) -> Arena {
        Arena { base, pages: pages.min(1024), used: [const { AtomicU64::new(0) }; 16] }
    }
    fn taken(&self, p: usize) -> bool {
        self.used[p / 64].load(Ordering::Relaxed) & 1 << (p % 64) != 0
    }
    fn mark(&self, at: usize, n: usize, on: bool) {
        for p in at..at + n {
            let (w, b) = (&self.used[p / 64], 1 << (p % 64));
            if on { w.fetch_or(b, Ordering::Relaxed) } else { w.fetch_and(!b, Ordering::Relaxed) };
        }
    }
    /// Nessun driver ne tiene un pezzo: le pagine si possono riusare.
    pub fn idle(&self) -> bool {
        self.used.iter().all(|w| w.load(Ordering::Relaxed) == 0)
    }
}

/// Da dove un driver prende la memoria DMA.
#[derive(Clone)]
pub enum Mem {
    System,
    Window(Arc<Arena>),
}

impl Mem {
    pub fn alloc(&self, order: usize) -> Option<Dma> {
        let Mem::Window(a) = self else { return Dma::new(order) };
        let n = 1usize << order;
        let at = (0..a.pages).step_by(n).find(|&i| i + n <= a.pages && (i..i + n).all(|p| !a.taken(p)))?;
        a.mark(at, n, true);
        let mut d = Dma { phys: a.base + at as u64 * 4096, order, from: Some(a.clone()) };
        d.bytes().fill(0);
        Some(d)
    }
    /// Memoria di un dispositivo collegato da fuori: non gli si crede.
    pub fn external(&self) -> bool {
        matches!(self, Mem::Window(_))
    }
}

impl Dma {
    pub fn new(order: usize) -> Option<Dma> {
        let phys = mem::alloc_pages(order)?;
        let d = Dma { phys, order, from: None };
        unsafe { core::ptr::write_bytes(phys as *mut u8, 0, d.len()) };
        Some(d)
    }
    pub fn len(&self) -> usize {
        4096 << self.order
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.phys as *mut u8, self.len()) }
    }
}

impl Drop for Dma {
    fn drop(&mut self) {
        match &self.from {
            Some(a) => a.mark(((self.phys - a.base) / 4096) as usize, 1 << self.order, false),
            None => mem::free_pages(self.phys, self.order),
        }
    }
}

/// Indirizzo fisico di un buffer del kernel (mappa identità), controllato.
pub fn phys_of(p: *const u8, len: usize, align: u64) -> Result<u64, Error> {
    let a = p as u64;
    if a % align != 0 || !mapped(a, len as u64) {
        return Err(Error::Misaligned);
    }
    Ok(a)
}

/// Lettura e scrittura volatile di una dword in memoria condivisa con un controller.
pub fn mem_w32(addr: u64, v: u32) {
    unsafe { core::ptr::write_volatile(addr as *mut u32, v) }
}
pub fn mem_r32(addr: u64) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

/// Toglie il bus master: da qui il dispositivo non può più toccare la memoria. Ultima difesa quando
/// un controller non si ferma da sé.
pub fn no_dma(d: &crate::pci::Dev) {
    let cmd = crate::pci::read(d.bus, d.dev, d.func, 0x04);
    crate::pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF & !0b100);
}

/// Aspetta che `ok()` diventi vero entro `us` microsecondi.
pub fn wait_until(us: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = timer::now_us() + us;
    loop {
        if ok() {
            return true;
        }
        if timer::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Segna l'ultimo progresso di un motore: `poll` vuoto dopo IO_TIMEOUT_US = scaduto.
pub struct Watch {
    last: u64,
    look: u64,
}

/// Ogni quanto, senza novità, si guarda se il controller è ancora vivo (lettura MMIO, lenta).
const LOOK_US: u64 = 10_000;

impl Watch {
    pub fn new() -> Watch {
        let t = timer::now_us();
        Watch { last: t, look: t + LOOK_US }
    }
    pub fn progress(&mut self) {
        *self = Watch::new();
    }
    /// Nessuna novità: errore se il tempo è scaduto o se `alive` dice che il controller è guasto.
    pub fn idle(&mut self, alive: impl FnOnce() -> bool) -> Result<(), Error> {
        let t = timer::now_us();
        if t >= self.look {
            self.look = t + LOOK_US;
            if !alive() {
                return Err(Error::Controller);
            }
        }
        if t > self.last + IO_TIMEOUT_US { Err(Error::Timeout) } else { Ok(()) }
    }
}
