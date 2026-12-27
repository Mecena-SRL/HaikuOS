//! Lo spazio di indirizzi della scheda: quattro livelli da 512 voci, nella sua memoria; prima delle Vega due, coi
//! due più alti fusi in una tabella lunga. Formato da amdgpu (Linux, `amdgpu_vm.h`, `gmc_v8_0.c`, `gmc_v9_0.c` e
//! `gmc_v10_0.c`, Copyright © Advanced Micro Devices, Inc., licenza MIT).
//!
//! Da 4 GB la RAM che la scheda usa, a pagine da 4 KB. Da 8 GB la sua memoria, tutta a pagine da 2 MB,
//! tranne ciò che è solo del driver e del processore di sicurezza. Prima delle Vega le pagine grandi non ci
//! sono: le tabelle di quella memoria si scrivono quando serve la prima volta.

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::Host;

use super::chip::Hw;
use super::psp::MB;
use super::Regs;
use crate::board::{MEMS, PAGE};

/// Il blocco del driver nella memoria della scheda, a byte dal suo inizio: una pagina a perdere, tre per
/// parlare coi processori della scheda, le tabelle, 800 KB per chi governa la corrente prima delle Vega, 1 MB per i
/// firmware, le tabelle della RAM, i programmi.
pub const TALK: u64 = PAGE;
pub const TOP: u64 = 4 * PAGE;
const MID: u64 = TOP + PAGE;
const LOW: u64 = MID + PAGE;
pub const ROOM: u64 = 48 * PAGE;
pub const LOAD: u64 = MB;
pub const LAST: u64 = 2 * MB;
pub const CODE: u64 = 10 * MB;
pub const BLOCK: u64 = 18 * MB;
/// La tabella lunga, da zero: le prime quattro pagine sono i 4 GB che non si usano, e restano vuote.
pub const DIR: u64 = LOW - RAM / GB * PAGE;

/// Una pagina grande.
pub const BIG: u64 = 2 * MB;
const GB: u64 = 1 << 30;
/// Dove stanno la RAM e la memoria della scheda, e quanti GB se ne vedono.
pub const RAM: u64 = 4 * GB;
const RAMS: u64 = 4;
pub const OWN: u64 = RAM + RAMS * GB;
const OWNS: u64 = 32;
/// Da qui in su lo spazio è della scheda.
pub const END: u64 = OWN + OWNS * GB;

/// Voci: valida; in RAM, guardando anche nella cache della CPU; da eseguire; da leggere e scrivere.
const VALID: u64 = 1;
const HOST: u64 = 1 << 1 | 1 << 2;
const RUN: u64 = 1 << 4;
const DATA: u64 = 3 << 5;
/// Una pagina grande, tutta in fila; o una piccola fra 512 in fila.
const WIDE: u64 = 1 << 54 | ROW;
const ROW: u64 = 9 << 7;

pub struct Pages {
    /// Dove comincia il blocco, e dove per chi segue le tabelle; quanto è lungo.
    at: u64,
    real: u64,
    len: u64,
    /// Ciò che dice di non tenere mai in cache la RAM: quello che la CPU scrive si vede subito. Prima delle Vega non
    /// c'è, e bastano le cache svuotate fra un invio e l'altro.
    plain: u64,
    /// Tabelle della RAM già pronte, e byte della memoria della scheda già in vista: si preparano la prima volta che
    /// servono.
    ready: u64,
    shown: u64,
    ram: Space<{ MEMS + 1 }>,
}

impl Pages {
    /// Byte del blocco: prima delle Vega in fondo ci sono anche le tabelle della memoria della scheda, una ogni 2 MB.
    pub fn block<H, R>(hw: &Hw<H, R>) -> u64 {
        BLOCK + if hw.model.early() { (hw.size / BIG * PAGE).next_multiple_of(BIG) } else { 0 }
    }

    /// Le tabelle, vuote.
    pub fn new<H: Host, R: Regs>(hw: &mut Hw<H, R>, at: u64) -> Pages {
        let early = hw.model.early();
        let plain = if early { 0 } else { 3 << if hw.model.old() { 57 } else { 48 } };
        let real = at + if early { hw.base } else { hw.real };
        let p = Pages { at, real, len: Self::block(hw), plain, ready: 0, shown: 0, ram: Space::new(RAMS * GB) };
        p.clear(hw, DIR, END / GB);
        if !early {
            hw.io.w64(at + TOP, real + MID | VALID);
            for gb in RAM / GB..END / GB {
                hw.io.w64(at + MID + 8 * gb, real + DIR + gb * PAGE | VALID);
            }
        }
        hw.land();
        p
    }

    fn clear<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>, from: u64, pages: u64) {
        (0..pages * PAGE / 8).for_each(|i| hw.io.w64(self.at + from + 8 * i, 0));
    }

    /// Mostra la memoria della scheda fino a `end`, se non è già in vista. Vero = c'è qualcosa di nuovo.
    pub fn show<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, end: u64) -> bool {
        let first = self.shown;
        // Prima della terza GCN si esegue tutto ciò che si legge.
        let code = if hw.model.bare() { 0 } else { RUN };
        while self.shown < end {
            let at = self.shown;
            self.shown += BIG;
            let run = match at.wrapping_sub(self.at) {
                CODE..BLOCK => code,
                k if k < self.len => continue,
                _ => 0,
            };
            let page = hw.real + at | VALID | DATA | run;
            let entry = if hw.model.early() {
                let table = BLOCK + at / BIG * PAGE;
                (0..512).for_each(|k| hw.io.w64(self.at + table + 8 * k, page + k * PAGE | ROW));
                self.real + table | VALID
            } else {
                page | WIDE
            };
            hw.io.w64(self.at + DIR + 8 * ((OWN + at) / BIG), entry);
        }
        first < self.shown
    }

    /// Trova posto a `n` pagine di RAM.
    pub fn map<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        let at = self.ram.alloc(n * PAGE, PAGE).ok_or(Error::NoSpace)?;
        let first = at / PAGE;
        while self.ready * 512 < first + n {
            self.clear(hw, LAST + self.ready * PAGE, 1);
            hw.io.w64(self.at + DIR + 8 * (RAM / BIG + self.ready), self.real + LAST + self.ready * PAGE | VALID);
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
        if hw.model.early() {
            self.clear(hw, DIR, END / GB);
            self.clear(hw, LAST, 1);
        }
        hw.io.w64(self.at + TOP, 0);
        let _ = hw.changed();
    }
}
