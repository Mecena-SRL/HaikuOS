//! Lo spazio di indirizzi della scheda: tabelle a 4 livelli da 512 voci, pagine da 4 KB. Formato da
//! i915 (`gt/gen8_ppgtt.c`, Copyright © Intel Corporation, licenza MIT).
//!
//! In fondo i comandi, poi i programmi (sotto i 4 GB, dove arrivano i loro puntatori), poi le memorie.

use alloc::{boxed::Box, vec, vec::Vec};
use core::ptr::write_volatile;

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::{Dma, Host};

use super::{MEMS, PIPES};

pub const PAGE: u64 = 4096;
/// Voce di una pagina: presente, scrivibile, con la cache.
pub const CACHED: u64 = 0x83;
/// Senza cache: la legge lo schermo, che guarda solo la RAM.
pub const PLAIN: u64 = 0x1b;
/// Voce di una tabella.
const TABLE: u64 = 3;

const CODE: u64 = 1 << 20;
const DATA: u64 = 1 << 32;
/// Alcune schede vedono solo 64 GB.
const END: u64 = 1 << 36;

struct Table {
    page: Dma,
    /// Le tabelle sotto; niente all'ultimo livello.
    sub: Vec<Option<Box<Table>>>,
}

pub struct Pages {
    top: Table,
    /// Ciò che si trova dove non c'è niente: una pagina a zero, poi una tabella per livello. La scheda
    /// legge sempre un po' oltre la fine dei comandi e dei programmi.
    blank: [Dma; 4],
    /// Le tabelle vanno portate in RAM: la scheda le cerca solo lì.
    apart: bool,
    /// I tre programmi in più sono quelli del driver, la memoria in più è lo schermo.
    code: Space<{ PIPES + 3 }>,
    data: Space<{ MEMS + 1 }>,
}

/// Una tabella con tutte le voci uguali.
fn table(host: &mut impl Host, empty: u64, apart: bool) -> Option<Dma> {
    let mut page = host.dma(PAGE as usize)?;
    for w in page.words().chunks_exact_mut(2) {
        w.copy_from_slice(&[empty as u32, (empty >> 32) as u32]);
    }
    if apart {
        host.clean(page.at(), PAGE as usize);
    }
    Some(page)
}

/// Cambia una voce, in un colpo solo: la scheda può star leggendo quella accanto.
fn put(host: &impl Host, t: &Table, i: u64, v: u64, apart: bool) {
    let at = t.page.at() + 8 * i as usize;
    // SAFETY: `i` è sotto 512 e la tabella è nostra.
    unsafe { write_volatile(at as *mut u64, v) };
    if apart {
        host.clean(at, 8);
    }
}

fn below(level: u32) -> Vec<Option<Box<Table>>> {
    if level == 0 { vec![] } else { (0..512).map(|_| None).collect() }
}

impl Pages {
    pub fn new(host: &mut impl Host, apart: bool) -> Option<Pages> {
        let page = table(host, 0, apart)?;
        let last = table(host, page.bus | CACHED, apart)?;
        let mid = table(host, last.bus | TABLE, apart)?;
        let high = table(host, mid.bus | TABLE, apart)?;
        let top = Table { page: table(host, high.bus | TABLE, apart)?, sub: below(3) };
        Some(Pages { top, blank: [page, last, mid, high], apart, code: Space::new(DATA - CODE), data: Space::new(END - DATA) })
    }

    /// La tabella più alta, per il contesto.
    pub fn root(&self) -> u64 {
        self.top.page.bus
    }

    /// La pagina a zero.
    pub fn blank(&self) -> u64 {
        self.blank[0].bus
    }

    /// Scrive le voci di `n` pagine da `va` in poi; zero = non c'è più niente.
    pub fn set(&mut self, host: &mut impl Host, va: u64, n: u64, entry: impl Fn(u64) -> u64) -> Result<(), Error> {
        for k in 0..n {
            let at = va / PAGE + k;
            let mut t = &mut self.top;
            for level in (1..4).rev() {
                let i = at >> (9 * level) & 511;
                if t.sub[i as usize].is_none() {
                    let empty = self.blank[level as usize - 1].bus | if level == 1 { CACHED } else { TABLE };
                    let new = Table { page: table(host, empty, self.apart).ok_or(Error::NoSpace)?, sub: below(level - 1) };
                    put(host, t, i, new.page.bus | TABLE, self.apart);
                    t.sub[i as usize] = Some(Box::new(new));
                }
                t = t.sub[i as usize].as_mut().ok_or(Error::NoSpace)?;
            }
            let v = entry(k);
            put(host, t, at & 511, if v == 0 { self.blank[0].bus | CACHED } else { v }, self.apart);
        }
        Ok(())
    }

    /// Trova posto a `n` pagine, con una vuota in fondo, e ne scrive le voci.
    pub fn map(&mut self, host: &mut impl Host, code: bool, n: u64, entry: impl Fn(u64) -> u64) -> Result<u64, Error> {
        let len = (n + 1) * PAGE;
        let at = if code { self.code.alloc(len, PAGE).map(|a| CODE + a) } else { self.data.alloc(len, PAGE).map(|a| DATA + a) };
        let at = at.ok_or(Error::NoSpace)?;
        self.set(host, at, n, entry).inspect_err(|_| self.unmap(host, at, n)).map(|_| at)
    }

    /// La scheda dimentica le voci vecchie all'inizio di ogni invio.
    pub fn unmap(&mut self, host: &mut impl Host, va: u64, n: u64) {
        // Se manca memoria per una tabella, lì non c'era niente da togliere.
        let _ = self.set(host, va, n, |_| 0);
        if va < DATA { self.code.free(va - CODE) } else { self.data.free(va - DATA) }
    }
}
