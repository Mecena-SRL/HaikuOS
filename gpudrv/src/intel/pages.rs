//! Lo spazio di indirizzi della scheda, a pagine da 4 KB: tabelle a 4 livelli da 512 voci, o sulla 7ª la
//! tabella globale, che è una fila sola. Formato da i915 (`gt/gen8_ppgtt.c`, `gt/intel_ggtt.c`,
//! Copyright © Intel Corporation, licenza MIT).
//!
//! In fondo i comandi, poi i programmi (sotto i 4 GB, dove arrivano i loro puntatori), poi le memorie. Le Arc
//! tengono le tabelle nella loro memoria, e quella si vede dai 64 GB in su, tutta a pagine da 2 MB.

use alloc::{boxed::Box, vec, vec::Vec};
use core::ops::Range;
use core::ptr::write_volatile;

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::{Dma, Host};

use super::chip::{Hw, Model};
use super::Regs;
use crate::board::{MEMS, PAGE, PIPES};

/// Voce di una tabella; di una pagina grande, con la cache; nella memoria della scheda, non nella RAM. Quelle delle
/// pagine normali le dice `Model`.
const TABLE: u64 = 3;
const WIDE: u64 = 0x83;
pub const LOCAL: u64 = 1 << 11;
/// Una pagina grande.
pub const BIG: u64 = 2 << 20;

/// Dove cominciano i programmi, dopo i comandi, e le memorie: quelle della 7ª sono più vicine.
const CODE: u64 = 1 << 20;
const DATA: u64 = 1 << 32;
const NEAR: u64 = 32 << 20;
/// Alcune schede vedono solo 64 GB. Da qui in su le altre vedono la loro memoria.
const END: u64 = 1 << 36;
pub const OWN: u64 = END;

struct Table {
    page: Dma,
    /// Le tabelle sotto; niente all'ultimo livello.
    sub: Vec<Option<Box<Table>>>,
}

/// Le tabelle a 4 livelli, e quelle vuote, una per livello.
struct Tree {
    top: Table,
    blank: [Dma; 3],
}

pub struct Pages {
    /// Niente sulla 7ª.
    tree: Option<Tree>,
    /// Dove prendere le tabelle nuove, se non dalla RAM.
    shelf: Option<Dma>,
    /// Ciò che si trova dove non c'è niente, una pagina a zero: la scheda legge sempre un po' oltre la
    /// fine dei comandi e dei programmi.
    blank: Dma,
    /// Dove cominciano i programmi e le memorie.
    from: [u64; 2],
    /// I tre programmi in più sono quelli del driver, la memoria in più è lo schermo.
    code: Space<{ PIPES + 3 }>,
    data: Space<{ MEMS + 1 }>,
}

/// Una tabella con tutte le voci uguali.
fn table<H: Host, R: Regs>(hw: &mut Hw<H, R>, shelf: &mut Option<Dma>, empty: u64) -> Option<Dma> {
    let mut page = match shelf {
        Some(s) => s.cut(PAGE as usize)?,
        None => hw.host.dma(PAGE as usize)?,
    };
    for w in page.words().chunks_exact_mut(2) {
        w.copy_from_slice(&[empty as u32, (empty >> 32) as u32]);
    }
    hw.clean(page.at(), PAGE as usize);
    Some(page)
}

/// Cambia una voce, in un colpo solo: la scheda può star leggendo quella accanto.
fn put<H: Host, R: Regs>(hw: &Hw<H, R>, t: &Table, i: u64, v: u64) {
    let at = t.page.at() + 8 * i as usize;
    // SAFETY: `i` è sotto 512 e la tabella è nostra.
    unsafe { write_volatile(at as *mut u64, v) };
    hw.clean(at, 8);
}

fn below(level: u32) -> Vec<Option<Box<Table>>> {
    if level == 0 { vec![] } else { (0..512).map(|_| None).collect() }
}

impl Pages {
    /// Lo spazio da `base` in poi; sulla 7ª fino a `end`. Le tabelle stanno in `shelf`, o nella RAM.
    pub fn new<H: Host, R: Regs>(hw: &mut Hw<H, R>, base: u64, end: u64, mut shelf: Option<Dma>) -> Option<Pages> {
        let blank = table(hw, &mut None, 0)?;
        let near = hw.model.ver == 7;
        let tree = if near { None } else {
            let last = table(hw, &mut shelf, blank.bus | hw.model.cached())?;
            let mid = table(hw, &mut shelf, last.bus | TABLE)?;
            let high = table(hw, &mut shelf, mid.bus | TABLE)?;
            Some(Tree { top: Table { page: table(hw, &mut shelf, high.bus | TABLE)?, sub: below(3) }, blank: [last, mid, high] })
        };
        let (data, end) = if near { (base + NEAR, end) } else { (DATA, END) };
        let from = [base + CODE, data];
        Some(Pages { tree, shelf, blank, from, code: Space::new(data - from[0]), data: Space::new(end.checked_sub(data)?) })
    }

    /// La tabella più alta, per il contesto.
    pub fn root(&self) -> u64 {
        self.tree.as_ref().map_or(0, |t| t.top.page.bus)
    }

    /// La voce della pagina a zero.
    pub fn blank(&self, model: Model) -> u64 {
        self.blank.bus | model.cached()
    }

    /// Mostra la memoria della scheda fino a `end`, salvo il pezzo del driver.
    pub fn show<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, own: Range<u64>, end: u64) -> Result<(), Error> {
        (0..end).step_by(BIG as usize).filter(|at| !own.contains(at)).try_for_each(|at| self.put(hw, 1, OWN + at, at | LOCAL | WIDE))
    }

    /// Scrive le voci di `n` pagine da `va` in poi; zero = non c'è più niente.
    pub fn set<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, n: u64, entry: impl Fn(u64) -> u64) -> Result<(), Error> {
        let blank = self.blank(hw.model);
        for k in 0..n {
            let v = match entry(k) {
                0 => blank,
                v => v,
            };
            self.put(hw, 0, va + k * PAGE, v)?;
        }
        if self.tree.is_none() {
            hw.flush();
        }
        Ok(())
    }

    /// Scrive la voce `v` per `va`, in una tabella di questo livello: 0 per le pagine normali, 1 per le grandi.
    fn put<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, floor: u32, va: u64, v: u64) -> Result<(), Error> {
        let (at, blank) = (va / PAGE, self.blank(hw.model));
        let Some(tree) = &mut self.tree else {
            hw.put(at as u32, v);
            return Ok(());
        };
        let mut t = &mut tree.top;
        for level in (floor + 1..4).rev() {
            let i = at >> (9 * level) & 511;
            if t.sub[i as usize].is_none() {
                let empty = if level == 1 { blank } else { tree.blank[level as usize - 2].bus | TABLE };
                let new = Table { page: table(hw, &mut self.shelf, empty).ok_or(Error::NoSpace)?, sub: below(level - 1) };
                put(hw, t, i, new.page.bus | TABLE);
                t.sub[i as usize] = Some(Box::new(new));
            }
            t = t.sub[i as usize].as_mut().ok_or(Error::NoSpace)?;
        }
        put(hw, t, at >> (9 * floor) & 511, v);
        Ok(())
    }

    /// Trova posto a `n` pagine, con una vuota in fondo, e ne scrive le voci.
    pub fn map<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, code: bool, n: u64, entry: impl Fn(u64) -> u64) -> Result<u64, Error> {
        let len = (n + 1) * PAGE;
        let at = if code { self.code.alloc(len, PAGE) } else { self.data.alloc(len, PAGE) };
        let at = self.from[!code as usize] + at.ok_or(Error::NoSpace)?;
        self.set(hw, at, n, entry).inspect_err(|_| self.unmap(hw, at, n)).map(|_| at)
    }

    /// La scheda dimentica le voci vecchie all'inizio di ogni invio.
    pub fn unmap<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, n: u64) {
        // Se manca memoria per una tabella, lì non c'era niente da togliere.
        let _ = self.set(hw, va, n, |_| 0);
        if va < self.from[1] { self.code.free(va - self.from[0]) } else { self.data.free(va - self.from[1]) }
    }
}
