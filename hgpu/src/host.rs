//! Ciò che un driver chiede al kernel, uguale per tutte le schede e tutti i kernel: memoria che la
//! scheda vede, indirizzi e orologio. I registri li dà ogni famiglia col suo tratto.

use core::slice::from_raw_parts_mut;

/// RAM contigua, azzerata e allineata alla pagina, di chi tiene questo valore.
#[derive(Debug)]
pub struct Dma {
    at: usize,
    len: usize,
    /// Indirizzo da dare alla scheda.
    pub bus: u64,
}

impl Dma {
    /// # Safety
    /// `at .. at + len` è RAM valida e di nessun altro finché il valore esiste, allineata a 4 byte;
    /// la scheda la vede a `bus`.
    pub const unsafe fn new(at: usize, len: usize, bus: u64) -> Dma {
        Dma { at, len, bus }
    }
    pub fn at(&self) -> usize {
        self.at
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Stacca i primi `n` byte, se ci sono: da qui in poi sono di chi li riceve.
    pub fn cut(&mut self, n: usize) -> Option<Dma> {
        self.len = self.len.checked_sub(n)?;
        let head = Dma { at: self.at, len: n, bus: self.bus };
        (self.at, self.bus) = (self.at + n, self.bus + n as u64);
        Some(head)
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: promesso a `new`.
        unsafe { from_raw_parts_mut(self.at as *mut u8, self.len) }
    }
    pub fn words(&mut self) -> &mut [u32] {
        // SAFETY: promesso a `new`.
        unsafe { from_raw_parts_mut(self.at as *mut u32, self.len / 4) }
    }
}

pub trait Host {
    /// Almeno `bytes` byte.
    fn dma(&mut self, bytes: usize) -> Option<Dma>;

    /// La scheda non la usa più.
    fn free(&mut self, d: Dma);

    /// Indirizzo per la scheda della RAM a `at`, se la può vedere tutta e di seguito.
    fn bus(&self, at: usize, len: usize) -> Option<u64>;

    /// Porta in RAM ciò che la CPU ha solo in cache: serve alle schede che non guardano lì.
    fn clean(&self, _at: usize, _len: usize) {}

    fn now_us(&self) -> u64;

    /// Per chi si sta lavorando adesso, e quanto ha lavorato la scheda `k` per qualcuno: per chi tiene i conti
    /// (docs/monitor.md).
    fn who(&self) -> u8 {
        0
    }
    fn worked(&mut self, _k: usize, _who: u8, _us: u64) {}
}
