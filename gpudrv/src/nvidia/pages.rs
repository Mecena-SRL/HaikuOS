//! Gli spazi di indirizzi della scheda: quattro livelli di tabelle nella sua memoria, l'ultimo a pagine da
//! 4 KB; una voce del terzo può anche mostrare 2 MB da sola. Nel Maxwell i livelli sono due: una voce ogni
//! 128 MB, che porta a una tabella di pagine da 4 KB e a una di pagine da 128 KB. Formati dal manuale di
//! NVIDIA (`gp100-mmu-format.pdf`, licenza MIT) e da nouveau (Linux, `vmmgp100.c` e `vmmgf100.c`, Copyright
//! 2017 Red Hat Inc., licenza MIT).
//!
//! Lo spazio dei programmi: da 4 GB la RAM che la scheda usa, a pagine da 4 KB; da 16 GB la sua memoria, a
//! pagine da 2 MB, tranne ciò che è solo del driver. Lo spazio della finestra della CPU (BAR 1): lo schermo
//! dov'era, e subito dopo l'inizio del blocco del driver.

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::Host;
use haiku_nvgr::topo::Gen::{self, *};

use super::chip::Hw;
use super::Regs;
use crate::board::{MEMS, PAGE};

pub const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;
/// Una pagina grande.
pub const BIG: u64 = 2 * MB;

/// Il blocco del driver nella memoria della scheda, a byte dal suo inizio. Fino a `IMAGE` non lo vede
/// nessun programma: le tabelle della finestra e dei programmi, chi le usa (`WINDOW`, `HELPER`, `CHANNEL`),
/// la fila delle code, il posto dove la CPU dice fin dove ha scritto, due pagine a perdere, i programmi
/// firmati, le tabelle della RAM.
const VIEW: u64 = 0;
const TOP: u64 = 4 * PAGE;
const LOW: u64 = 7 * PAGE;
pub const WINDOW: u64 = LOW + (RAMS + OWNS) * PAGE;
pub const HELPER: u64 = WINDOW + PAGE;
pub const CHANNEL: u64 = HELPER + PAGE;
pub const LIST: u64 = CHANNEL + PAGE;
pub const DOOR: u64 = LIST + PAGE;
pub const SPARE: u64 = DOOR + PAGE;
const TABLES: u64 = SPARE + 2 * PAGE;
pub const SIGNED: u64 = MB;
const LAST: u64 = 2 * MB;
/// Nel Maxwell, le tabelle della memoria della scheda: 8 KB ogni 128 MB, dopo il pezzo chiuso.
const BIGS: u64 = SIGNED + (256 << 10);
/// Solo del driver ma nello spazio dei programmi, che non possono toccarli: lo stato del motore, i suoi
/// buffer. Poi i programmi, che nessuno può riscrivere, e le pile dei loro rami; le Turing tengono i rami nei
/// registri, e quel posto è di un altro buffer del motore.
pub const IMAGE: u64 = 10 * MB;
pub const POOLS: u64 = 16 * MB;
pub const CODE: u64 = 26 * MB;
pub const STACKS: u64 = 34 * MB;
pub const BLOCK: u64 = 38 * MB;

/// Dove i programmi vedono la RAM e la memoria della scheda, e quanti pezzi da 512 MB.
const RAM: u64 = 4 * GB;
const RAMS: u64 = 8;
pub const OWN: u64 = 16 * GB;
const OWNS: u64 = 32;
const PART: u64 = GB / 2;
/// Una voce del primo livello del Maxwell.
const AREA: u64 = 128 * MB;
/// La finestra della CPU, e fin dove si vede la memoria della scheda: nel Maxwell quanta ne ha la più grande.
pub const REACH: u64 = PART;
pub fn seen(gen: Gen) -> u64 {
    if gen == Maxwell { (LAST - BIGS) / (2 * PAGE) * AREA } else { OWNS * PART }
}

/// Voci: valida; in RAM, mai in cache; solo per il driver; da leggere e basta. `DIR`: una tabella nella
/// memoria della scheda.
const VALID: u64 = 1;
const DIR: u64 = 1 << 1;
/// Come si scrivono le voci: di quanto si sposta l'indirizzo, e quei tre segni.
struct Form {
    skip: u32,
    host: u64,
    kept: u64,
    fixed: u64,
}
fn form(gen: Gen) -> Form {
    if gen == Maxwell {
        Form { skip: 8, host: 2 << 33 | 1 << 32, kept: 1 << 1, fixed: 1 << 2 }
    } else {
        Form { skip: 4, host: 2 << 1 | 1 << 3, kept: 1 << 5, fixed: 1 << 6 }
    }
}

pub struct Pages {
    /// Dove comincia il blocco.
    at: u64,
    /// Tabelle della RAM già pronte: si preparano la prima volta che servono.
    ready: u64,
    ram: Space<{ MEMS + 1 }>,
}

impl Pages {
    /// Le tabelle, vuote, e chi le usa. La finestra mostra lo schermo, le pagine grandi `screen`, dov'è, e
    /// dopo l'inizio del blocco.
    pub fn new<H: Host, R: Regs>(hw: &mut Hw<H, R>, at: u64, screen: (u64, u64)) -> Result<Pages, Error> {
        hw.clear(at, TABLES);
        if hw.gen == Maxwell {
            let n = hw.size.min(seen(Maxwell)).div_ceil(AREA);
            hw.clear(at + BIGS, n * 2 * PAGE);
            for (top, first, table, n) in [(VIEW, 0, LOW, REACH / AREA), (TOP, OWN / AREA, BIGS, n)] {
                (0..n).for_each(|k| hw.put64(at + top + 8 * (first + k), (at + table + k * 2 * PAGE) >> 8 | VALID));
            }
        } else {
            let mut link = |table: u64, i: u64, next: u64| hw.put64(at + table + 8 * i, (at + next) >> 4 | DIR);
            for k in (0..3).map(|k| k * PAGE) {
                link(VIEW + k, 0, VIEW + k + PAGE);
            }
            link(TOP, 0, TOP + PAGE);
            link(TOP + PAGE, 0, TOP + 2 * PAGE);
            for (k, part) in (0..).zip((RAM / PART..).take(RAMS as usize).chain((OWN / PART..).take(OWNS as usize))) {
                link(TOP + 2 * PAGE, part, LOW + k * PAGE);
            }
        }
        let table = at + if hw.gen == Maxwell { LOW } else { VIEW + 3 * PAGE };
        for (k, to) in (screen.0..screen.1).map(|k| (k, k * BIG)).chain([(screen.1, at)]) {
            big(hw, table, k, to, 0);
        }
        for (who, top, len) in [(WINDOW, VIEW, REACH), (HELPER, TOP, OWN + seen(Pascal)), (CHANNEL, TOP, OWN + seen(Pascal))] {
            // Dal Pascal: formato nuovo, pagine medie da 64 KB.
            let root = at + top | if hw.gen == Maxwell { 0 } else { 1 << 10 | 1 << 11 };
            hw.put64(at + who + 0x200, root);
            hw.put64(at + who + 0x208, len - 1);
            if hw.gen >= Turing {
                // Una coda può avere 64 spazi: vale il primo, gli altri non ci sono (`gv100_vmm_join`).
                hw.put64(at + who + 0x218, 0);
                hw.put64(at + who + 0x298, 1);
                for i in 0..64 {
                    hw.put64(at + who + 0x2a0 + 16 * i, if i == 0 { root } else { 1 << 32 | 1 });
                    hw.put64(at + who + 0x2a8 + 16 * i, 0);
                }
            }
        }
        // Le altre tabelle si fanno dimenticare a ogni cambio.
        hw.forget(at + VIEW)?;
        Ok(Pages { at, ready: 0, ram: Space::new(RAMS * PART) })
    }

    /// Mostra ai programmi la memoria della scheda da `from` a `to`.
    pub fn show<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>, from: u64, to: u64) {
        let (f, table) = (form(hw.gen), self.at + if hw.gen == Maxwell { BIGS } else { LOW + RAMS * PAGE });
        for at in (from / BIG..to / BIG).map(|k| k * BIG) {
            let how = match at.wrapping_sub(self.at) {
                0..IMAGE => continue,
                IMAGE..CODE => f.kept,
                CODE..STACKS => f.fixed,
                STACKS..BLOCK if hw.gen >= Turing => f.kept,
                _ => 0,
            };
            big(hw, table, at / BIG, at, how);
        }
    }

    /// Trova posto a `n` pagine di RAM.
    pub fn map<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        let at = self.ram.alloc(n * PAGE, PAGE).ok_or(Error::NoSpace)?;
        let (first, f) = (at / PAGE, form(hw.gen));
        // Pagine di una tabella.
        let one = (if hw.gen == Maxwell { AREA } else { BIG }) / PAGE;
        while self.ready * one < first + n {
            let table = self.at + LAST + self.ready * one * 8;
            hw.clear(table, one * 8);
            if hw.gen == Maxwell {
                hw.put64(self.at + TOP + 8 * (RAM / AREA + self.ready), (table >> 8 | VALID) << 32);
            } else {
                hw.put64(self.at + LOW + 16 * self.ready + 8, table >> 4 | DIR);
            }
            self.ready += 1;
        }
        for k in 0..n {
            hw.put64(self.at + LAST + 8 * (first + k), bus(k) >> f.skip | VALID | f.host);
        }
        self.changed(hw).map(|_| RAM + at)
    }

    pub fn unmap<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, n: u64) {
        let at = va - RAM;
        (0..n).for_each(|k| hw.put64(self.at + LAST + 8 * (at / PAGE + k), 0));
        // Se non risponde lo si vede al prossimo invio.
        let _ = self.changed(hw);
        self.ram.free(at);
    }

    /// Le voci sono cambiate: la scheda dimentica quelle vecchie.
    pub fn changed<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>) -> Result<(), Error> {
        hw.forget(self.at + TOP)
    }

    /// Toglie tutto: da qui in poi ogni indirizzo è sbagliato.
    pub fn hide<H: Host, R: Regs>(&self, hw: &mut Hw<H, R>) {
        hw.clear(self.at + TOP, PAGE);
        let _ = self.changed(hw);
    }
}

/// La voce `i` di `table` mostra 2 MB della memoria della scheda, da `to`: nel Maxwell sono sedici pagine.
fn big<H: Host, R: Regs>(hw: &mut Hw<H, R>, table: u64, i: u64, to: u64, how: u64) {
    if hw.gen == Maxwell {
        (0..16).for_each(|k| hw.put64(table + 8 * (16 * i + k), (to + k * BIG / 16) >> 8 | VALID | how));
    } else {
        hw.put64(table + 16 * i, to >> 4 | VALID | how);
    }
}
