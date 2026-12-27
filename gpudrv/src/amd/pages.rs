//! Lo spazio di indirizzi della scheda: quattro livelli da 512 voci, nella sua memoria. Formato da amdgpu
//! (Linux, `amdgpu_vm.h`, `gmc_v9_0.c` e `gmc_v10_0.c`, Copyright © Advanced Micro Devices, Inc., licenza MIT).
//!
//! Da 4 GB la RAM che la scheda usa, a pagine da 4 KB. Da 16 GB la sua memoria, tutta a pagine da 2 MB,
//! tranne ciò che è solo del driver e del processore di sicurezza.

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::Host;

use super::chip::Hw;
use super::psp::MB;
use super::Regs;
use crate::board::{MEMS, PAGE};

/// Il blocco del driver nella memoria della scheda, a byte dal suo inizio: una pagina a perdere, tre per
/// parlare col processore di sicurezza, le tabelle, 1 MB per i firmware, le tabelle della RAM, i programmi.
pub const TALK: u64 = PAGE;
pub const TOP: u64 = 4 * PAGE;
const MID: u64 = TOP + PAGE;
const LOW: u64 = MID + PAGE;
pub const LOAD: u64 = MB;
const LAST: u64 = 2 * MB;
pub const CODE: u64 = 10 * MB;
pub const BLOCK: u64 = 18 * MB;

/// Una pagina grande.
pub const BIG: u64 = 2 * MB;
const GB: u64 = 1 << 30;
/// Dove stanno la RAM e la memoria della scheda, e quanti GB se ne vedono.
const RAM: u64 = 4 * GB;
const RAMS: u64 = 4;
pub const OWN: u64 = 16 * GB;
const OWNS: u64 = 32;
/// Da qui in su lo spazio è della scheda.
pub const END: u64 = OWN + OWNS * GB;

/// Voci: valida; in RAM, guardando anche nella cache della CPU; da eseguire; da leggere e scrivere.
const VALID: u64 = 1;
const HOST: u64 = 1 << 1 | 1 << 2;
const RUN: u64 = 1 << 4;
const DATA: u64 = 3 << 5;
/// Pagina grande, tutta in fila.
const WIDE: u64 = 1 << 54 | 9 << 7;

pub struct Pages {
    /// Dove comincia il blocco, e dove per le tabelle.
    at: u64,
    real: u64,
    /// Ciò che dice di non tenere mai in cache la RAM: quello che la CPU scrive si vede subito.
    plain: u64,
    /// Tabelle della RAM già pronte: si preparano la prima volta che servono.
    ready: u64,
    ram: Space<{ MEMS + 1 }>,
}

impl Pages {
    /// Le tabelle, vuote.
    pub fn new<H: Host, R: Regs>(hw: &mut Hw<H, R>, at: u64) -> Pages {
        let plain = 3 << if hw.model.old() { 57 } else { 48 };
        let p = Pages { at, real: hw.real + at, plain, ready: 0, ram: Space::new(RAMS * GB) };
        p.clear(hw, TOP, 2 + RAMS + OWNS);
        hw.io.w64(at + TOP, p.real + MID | VALID);
        for (i, gb) in (0..).zip((RAM / GB..).take(RAMS as usize).chain((OWN / GB..).take(OWNS as usize))) {
            hw.io.w64(at + MID + 8 * gb, p.real + LOW + i * PAGE | VALID);
        }
        hw.land();
        p
    }

    fn clear<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>, from: u64, pages: u64) {
        (0..pages * PAGE / 8).for_each(|i| hw.io.w64(self.at + from + 8 * i, 0));
    }

    /// Mostra la memoria della scheda fino a `end`.
    pub fn show<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>, end: u64) {
        for at in (0..end / BIG).map(|k| k * BIG) {
            let run = match at.wrapping_sub(self.at) {
                0..CODE => continue,
                CODE..BLOCK => RUN,
                _ => 0,
            };
            hw.io.w64(self.at + LOW + RAMS * PAGE + 8 * (at / BIG), hw.real + at | VALID | DATA | WIDE | run);
        }
        hw.land();
    }

    /// Trova posto a `n` pagine di RAM.
    pub fn map<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        let at = self.ram.alloc(n * PAGE, PAGE).ok_or(Error::NoSpace)?;
        let first = at / PAGE;
        while self.ready * 512 < first + n {
            self.clear(hw, LAST + self.ready * PAGE, 1);
            hw.io.w64(self.at + LOW + 8 * self.ready, self.real + LAST + self.ready * PAGE | VALID);
            self.ready += 1;
        }
        for k in 0..n {
            hw.io.w64(self.at + LAST + 8 * (first + k), bus(k) | VALID | HOST | DATA | self.plain);
        }
        hw.changed().map(|_| RAM + at)
    }

    pub fn unmap<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, n: u64) {
        let at = va - RAM;
        (0..n).for_each(|k| hw.io.w64(self.at + LAST + 8 * (at / PAGE + k), 0));
        // Se non risponde lo si vede al prossimo invio.
        let _ = hw.changed();
        self.ram.free(at);
    }

    /// Toglie tutto: da qui in poi ogni indirizzo è sbagliato.
    pub fn hide<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>) {
        hw.io.w64(self.at + TOP, 0);
        let _ = hw.changed();
    }
}
