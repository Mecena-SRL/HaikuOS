//! Le GPU AMD dalla prima GCN alle RDNA 2 dietro il contratto `hal` (docs/gpu-amd.md): Radeon da HD 7730 a R9 390 e
//! Fury, da RX 460 a RX 6900, quelle dei Mac dal 2013, la Steam Deck, e quelle dentro gli A8, gli A10 e i Ryzen dal
//! 2000 al 9000.
//!
//! Una coda sola, che calcola e copia. I comandi di un invio stanno in uno slot in RAM; nella coda vanno
//! l'attesa dell'invio prima, il ricambio delle cache e il salto allo slot, che finisce scrivendo in RAM il
//! numero dell'invio. Niente interruzioni: guarda `poll`. I programmi e le tabelle delle pagine stanno
//! nella memoria della scheda.
//!
//! Registri, comandi e ordine da amdgpu (Linux) e da Mesa (`src/amd`), Copyright © Advanced Micro
//! Devices, Inc., licenza MIT. Mai provato su una scheda vera: `tests/amd.rs` ne imita una.

mod chip;
mod early;
mod first;
mod pages;
mod psp;
mod sound;

use alloc::vec::Vec;
use core::fmt::Arguments;
use core::mem::take;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::{Class, Error, Info, Isa, Lines, Space, Work, ALIGN};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::rdna::{self, Gen};
use haiku_gpu::Code;

use crate::board::{dma, Board, Engine, Frame, Pen, Sheet, View, MAX, MEMS, PAGE, PIPES, SLOTS};
use chip::{Hw, Model, Queue, Roots};
use pages::{Pages, BIG, BLOCK, CODE, END, LOAD, OWN, TALK};
use psp::{twos, Desk, MB};
pub use sound::sound;

const QUEUE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];

/// La RAM della coda, in parole: fin dove è arrivata la scheda (invii finiti, parole lette) e il driver
/// (parole scritte), una parola di soli uno, la coda, la sua descrizione, gli eventi, una pagina a perdere, gli slot.
const COUNT: usize = 0;
const READ: usize = 16;
const WRITE: usize = 32;
const UNITS: usize = 48;
const RING: usize = 1024;
const COPY: usize = 2 * 1024;
const EVENTS: usize = COPY + 512;
const BLANK: usize = 3 * 1024;
const SLOTTED: usize = 4 * 1024;
/// Parole di uno slot: i comandi dall'inizio, gli argomenti dalla fine.
const SLOT: usize = 8 << 10;
/// Parole di un giro della coda, e di una richiesta.
const TURN: u64 = 1024;
const REQUEST: usize = 16;

/// Un comando con `n` parole dopo la prima.
const fn cmd(op: u32, n: u32) -> u32 {
    3 << 30 | (n - 1) << 16 | op << 8
}
/// Un comando vuoto di una parola.
fn nop(gen: Gen) -> u32 {
    if gen > Gen::Gcn1 { 0xffff_1000 } else { first::NOP }
}
/// Scrivere registri di un lancio.
const SET: u32 = 0x76;
/// Aspettare che i lanci prima siano finiti.
const WAIT: [u32; 2] = [cmd(0x46, 1), 4 << 8 | 7];
/// Dimenticare ciò che dicono le cache di chi calcola, o quelle di tutti, riportandolo prima in memoria: dalla terza
/// GCN bisogna dirlo.
fn forget(gen: Gen, all: bool) -> [u32; 8] {
    if gen < Gen::Rdna {
        let what = 1 << 27 | 1 << 22 | if all { 1 << 29 | 1 << 23 | ((gen > Gen::Gcn2) as u32) << 18 } else { 0 };
        if gen == Gen::Gcn1 {
            return [cmd(0x43, 4), what, !0, 0, 10, first::NOP, first::NOP, first::NOP];
        }
        return [cmd(0x58, 6), what, !0, if gen < Gen::Gcn5 { 0xff } else { 0xff_ffff }, 0, 0, 10, nop(gen)];
    }
    let what = 1 << 9 | 1 << 8 | if all { 1 << 15 | 1 << 14 | 1 << 7 | 1 << 5 | 1 << 4 | 1 } else { 0 };
    [cmd(0x58, 7), 0, !0, 0xff_ffff, 0, 0, 10, what]
}

/// La scheda vista dalla CPU.
pub trait Regs {
    /// I registri (BAR 5, o BAR 2 se non c'è), contati a parole.
    fn r32(&self, at: u32) -> u32;
    fn w32(&mut self, at: u32, v: u32);
    /// Apre alla CPU `len` byte della memoria della scheda (BAR 0), da `at`. Falso = non ci arriva.
    fn reach(&mut self, at: u64, len: u64) -> bool;
    /// Quella parte di memoria, a byte dal suo inizio, sempre a multipli di 8.
    fn r64(&self, at: u64) -> u64;
    fn w64(&mut self, at: u64, v: u64);
    /// Il campanello a questo byte del BAR 2, di otto byte (`wide`) o di quattro.
    fn ring(&mut self, at: u32, v: u64, wide: bool);
    /// Una riga nel registro di avvio.
    fn note(&self, line: Arguments);
}

/// Ciò che il kernel sa già della scheda.
#[derive(Clone, Copy)]
pub struct Card<'f> {
    /// Nome nel catalogo.
    pub name: &'static str,
    /// Dalla configurazione PCI.
    pub device: u16,
    pub revision: u8,
    /// Lo schermo acceso dal firmware, se passa da questa scheda.
    pub screen: Option<Frame>,
    /// I firmware di AMD, per nome («navi14_sos.bin»).
    pub firmware: &'f dyn Fn(&str) -> Option<&'f [u8]>,
}

/// Un programma: dove sta fra i programmi e come si lancia (`k`, senza più il codice).
pub struct Prog {
    at: u64,
    va: u64,
    k: rdna::Kernel,
}

/// Chi scrive uno slot, per quale generazione, e se un lancio a blocchi grandi deve girare da solo.
struct Ink<'a> {
    s: Sheet<'a>,
    gen: Gen,
    lonely: bool,
}

impl Ink<'_> {
    /// Quando succede `event`, `what` finisce a `va`: `how` dice cos'è e da dove passa. Nella prima GCN gli eventi
    /// attraversano chi disegna, che qui nessuno accende: scrive chi legge i comandi.
    fn release(&mut self, event: u32, how: u32, va: u64, what: u64) -> Result<(), Error> {
        let w = [cmd(0x49, 7), event, how, va as u32, (va >> 32) as u32, what as u32, (what >> 32) as u32, 0];
        match self.gen {
            Gen::Gcn1 => self.s.put(&[cmd(0x37, 5), 5 << 8 | 1 << 20, w[3], w[4], w[5], w[6]]),
            Gen::Gcn2 | Gen::Gcn3 => {
                self.s.put(&[cmd(0x49, 6)])?;
                self.s.put(&w[1..7])
            }
            _ => self.s.put(&w),
        }
    }

    /// Finito tutto, ciò che hanno scritto i lanci è in memoria.
    fn settle(&mut self) -> Result<(), Error> {
        self.s.put(&WAIT)?;
        self.s.put(&forget(self.gen, true))
    }
}

impl Pen<Prog> for Ink<'_> {
    /// L'ultimo gruppo può essere a metà.
    fn launch(&mut self, p: &Prog, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error> {
        let k = &p.k;
        let (w, at) = self.s.state((k.words + 4 * k.bufs) as usize)?;
        let (head, table) = w.split_at_mut(k.words as usize);
        for (w, v) in head.iter_mut().zip(args) {
            *w = *v;
        }
        for (i, w) in table.chunks_exact_mut(4).enumerate() {
            let b = bufs.get(i).copied().unwrap_or_default();
            w.copy_from_slice(&rdna::buffer(self.gen, b.va, b.len as u32));
        }
        let (groups, rest) = (threads.div_ceil(k.width as u64) as u32, (threads % k.width as u64) as u32);
        let how = 1 | (rest > 0) as u32 * 2 | 1 << 2 | ((self.gen > Gen::Gcn1) as u32) << 6 | ((self.gen == Gen::Rdna) as u32) << 15;
        let (code, one, alone) = (p.va >> 8, 1 << 16 | 1, self.lonely && k.width > 256);
        if alone {
            self.s.put(&WAIT)?;
        }
        self.s.put(&[cmd(SET, 4), 0x207, rest << 16 | k.width, one, one])?;
        self.s.put(&[cmd(SET, 3), 0x20c, code as u32, (code >> 32) as u32])?;
        self.s.put(&[cmd(SET, 3), 0x212, k.rsrc[0], k.rsrc[1]])?;
        self.s.put(&[cmd(SET, 3), 0x240, at as u32, (at >> 32) as u32])?;
        self.s.put(&[cmd(0x15, 4) | 1 << 1, groups, 1, 1, how])?;
        self.s.put(if alone { &WAIT } else { &[] })
    }

    fn barrier(&mut self) -> Result<(), Error> {
        self.s.put(&WAIT)?;
        self.s.put(&forget(self.gen, false))
    }

    /// Passa dalla cache della scheda, come ciò che scrivono i lanci. Nelle prime due GCN potrebbe restarci: si svuota
    /// prima, e si scrive in memoria.
    fn clock(&mut self, va: u64, _: &Prog) -> Result<(), Error> {
        if self.gen > Gen::Gcn2 {
            return self.release(5 << 8 | 0x28, 3 << 29 | 1 << 16, va, 0);
        }
        self.settle()?;
        self.s.put(&[cmd(0x40, 5), 9 | 5 << 8 | 1 << 16 | 1 << 20, 0, 0, va as u32, (va >> 32) as u32])
    }
}

/// È una scheda di questo driver? Col nome nel catalogo.
pub fn knows(name: &str) -> bool {
    Model::find(name, 0).is_some()
}

pub type Amd<'a, H, R> = Board<'a, Compute<H, R>>;

/// Il motore di calcolo.
pub struct Compute<H: Host, R: Regs> {
    hw: Hw<H, R>,
    pages: Pages,
    /// La RAM della coda, e dove la vede la scheda.
    room: Dma,
    va: u64,
    /// I programmi, e dove comincia il loro posto nella memoria della scheda.
    code: Space<{ PIPES + 3 }>,
    text: u64,
    /// La memoria libera della scheda, e dove comincia.
    free: Space<MEMS>,
    from: u64,
    /// Parole date alla coda, e parole di comandi di ogni slot.
    tail: u64,
    size: [u32; SLOTS],
}

impl<'a, H: Host, R: Regs> Amd<'a, H, R> {
    /// Accende la scheda. Se non va, la sua memoria resta persa: potrebbe ancora usarla.
    pub fn new(host: H, io: R, lines: &'a Lines, card: Card) -> Result<Self, Error> {
        let model = Model::find(card.name, card.device).ok_or(Error::Unsupported)?;
        let mut hw = Hw { host, io, model, size: 0, base: 0, real: 0, roots: Roots::default(), kept: Vec::new() };
        hw.look()?;
        let model = hw.model;
        // Il blocco del driver sta subito dopo lo schermo, dove la CPU arriva.
        let at = card.screen.map_or(0, |f| f.at + f.pitch as u64 * f.h as u64).next_multiple_of(BIG);
        // In cima alla memoria ci sono cose del suo firmware.
        let top = hw.size - BIG;
        let block = Pages::block(&hw);
        if at + block > top / 2 || hw.base < END || hw.size > END - OWN || !hw.io.reach(at, block) {
            hw.io.note(format_args!("memoria in un posto inatteso ({} MB, da {:#x}, blocco a {} MB)", hw.size / MB, hw.base, at / MB));
            return Err(Error::Unsupported);
        }
        let tail = hw.tail(card.device, card.revision);
        let files = hw.files(card.firmware, tail)?;
        // Da qui la scheda cambia.
        let room = dma(&mut hw.host, 4 * (SLOTTED + SLOTS * SLOT) as u64)?;
        hw.open();
        let mut pages = Pages::new(&mut hw, at);
        hw.roots = Roots { at, blank: room.bus + 4 * BLANK as u64 };
        hw.tables(true)?;
        let mut desk = Desk { talk: at + TALK, load: at + LOAD, n: 0 };
        let end = hw.boot(&files, &mut desk, top)? / BIG * BIG;
        let from = at + block;
        pages.show(&mut hw, if model.early() { from } else { end });
        let units = hw.engine()?;
        let bus = room.bus;
        let va = pages.map(&mut hw, room.len() as u64 / PAGE, &|k| bus + k * PAGE)?;
        let info = Info {
            name: card.name,
            class: if model.card() { Class::Discrete } else { Class::Integrated },
            isa: if model.old() { Isa::Gcn } else { Isa::Rdna },
            units: units as u16,
            local: end - from,
            shared: MAX,
            queues: &QUEUE,
            waits: false,
            tick_ps: hw.tick(),
            video: &[],
        };
        let screen = card.screen.filter(|f| f.at % 4 == 0 && f.pitch % 4 == 0).map(|f| (OWN + f.at, f));
        let (code, free) = (Space::new(BLOCK - CODE), Space::new(end - from));
        let engine = Compute { hw, pages, room, va, code, text: at + CODE, free, from: OWN + from, tail: 0, size: [0; SLOTS] };
        Board::power(engine, lines, info, screen)
    }
}

impl<H: Host, R: Regs> Compute<H, R> {
    /// Dove la scheda vede una parola della RAM della coda.
    fn seen(&self, word: usize) -> u64 {
        self.va + 4 * word as u64
    }

    fn word(&self, i: usize) -> *mut u64 {
        (self.room.at() + 4 * i) as *mut u64
    }
}

impl<H: Host, R: Regs> Engine for Compute<H, R> {
    type Host = H;
    type Prog = Prog;

    fn host(&mut self) -> &mut H {
        &mut self.hw.host
    }

    fn map(&mut self, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        self.pages.map(&mut self.hw, n, bus)
    }

    fn unmap(&mut self, va: u64, n: u64) {
        self.pages.unmap(&mut self.hw, va, n)
    }

    fn local(&mut self, len: u64) -> Result<u64, Error> {
        let at = self.free.alloc(len, ALIGN).ok_or(Error::NoSpace)? + self.from;
        if self.pages.show(&mut self.hw, at + len - OWN) {
            self.hw.changed()?;
        }
        Ok(at)
    }

    fn free(&mut self, va: u64) {
        self.free.free(va - self.from)
    }

    fn build(&mut self, code: Code<'_>) -> Result<Prog, Error> {
        let mut k = rdna::emit(self.hw.model.gen, code).map_err(Error::Program)?;
        let text = take(&mut k.code);
        let at = self.code.alloc(4 * text.len() as u64, 256).ok_or(Error::NoSpace)?;
        self.hw.lay(self.text + at, twos(&text));
        self.hw.land();
        Ok(Prog { at, va: OWN + self.text + at, k })
    }

    fn discard(&mut self, p: Prog) {
        self.code.free(p.at)
    }

    fn reset(&mut self, _: u64) -> Result<(), Error> {
        if !self.hw.cut() {
            return Err(Error::Lost);
        }
        let head: &[u32] = if self.hw.model.first() { &first::START } else { &[] };
        self.tail = head.len() as u64;
        let [ring, read, write, copy, events, units] = [RING, READ, WRITE, COPY, EVENTS, UNITS].map(|w| self.seen(w));
        let q = Queue { ring, read, write, copy, events, units };
        let w = self.room.words();
        w[..SLOTTED].fill(0);
        w[UNITS] = !0;
        w[RING..][..head.len()].copy_from_slice(head);
        self.hw.queue(&q, &mut w[COPY..EVENTS]);
        Ok(())
    }

    fn write(&mut self, n: u64, f: &mut dyn FnMut(&mut dyn Pen<Prog>) -> Result<(), Error>) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let (at, count) = (SLOTTED + slot * SLOT, self.seen(COUNT));
        let seen = self.seen(at);
        let (gen, old, lonely) = (self.hw.model.gen, self.hw.model.old(), self.hw.model.lonely());
        let mut ink = Ink { s: Sheet::new(&mut self.room.words()[at..][..SLOT], seen), gen, lonely };
        // Ciò che è uguale per ogni lancio: tutte le unità, nessuna memoria d'appoggio, si parte da zero.
        if gen >= Gen::Gcn5 {
            ink.s.put(&[cmd(0x79, 2), 0x7b, if old { 0 } else { 0x20 }])?;
        }
        ink.s.put(&[cmd(SET, 4), 0x204, 0, 0, 0])?;
        let last = if gen > Gen::Gcn1 { 7 } else { 5 };
        ink.s.put(&[cmd(SET, last), 0x215, 0, !0, !0, 0, !0, !0][..=last as usize])?;
        if !old {
            ink.s.put(&[cmd(SET, 6), 0x224, 0, 0, 0, 0, 0])?;
            ink.s.put(&[cmd(SET, 2), 0x27d, 0])?;
        }
        f(&mut ink)?;
        // Quando tutto è finito e scritto in memoria, il numero dell'invio.
        let what = match gen {
            Gen::Rdna => 3 << 25 | 1 << 22 | 1 << 21 | 1 << 13 | 1 << 12,
            Gen::Gcn5 => 1 << 21 | 7 << 15,
            Gen::Gcn3 => 7 << 15,
            Gen::Gcn2 => 3 << 16,
            Gen::Gcn1 => 0,
        };
        // Nelle prime due GCN l'annuncio della fine non basta (Mesa, `ac_cmdbuf.c`).
        if gen < Gen::Gcn3 {
            ink.settle()?;
        }
        ink.release(what | 5 << 8 | 0x14, 2 << 29, count, n)?;
        let Ink { mut s, .. } = ink;
        while s.n % 8 != 0 {
            s.put(&[nop(gen)])?;
        }
        self.size[slot] = s.n as u32;
        Ok(())
    }

    fn send(&mut self, n: u64) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let (at, gen) = (self.seen(SLOTTED + slot * SLOT), self.hw.model.gen);
        let w = &mut self.room.words()[RING + (self.tail % TURN) as usize..][..REQUEST];
        w.fill(nop(gen));
        w[..2].copy_from_slice(&WAIT);
        w[2..10].copy_from_slice(&forget(gen, true));
        w[10..14].copy_from_slice(&[cmd(0x3f, 3), at as u32, (at >> 32) as u32, 1 << 24 | ((gen > Gen::Gcn1) as u32) << 23 | self.size[slot]]);
        self.tail += REQUEST as u64;
        // Prima delle Vega non conta le parole date, ma il posto della prossima.
        let wide = gen >= Gen::Gcn5;
        let tail = if wide { self.tail } else { self.tail % TURN };
        fence(Ordering::SeqCst);
        // SAFETY: una parola nostra, che la scheda legge quando vuole.
        unsafe { write_volatile(self.word(WRITE), tail) };
        fence(Ordering::SeqCst);
        if gen > Gen::Gcn1 {
            self.hw.io.ring(4 * chip::BELL, tail, wide);
        } else {
            // Qui il campanello non c'è.
            self.hw.io.w32(first::WPTR, tail as u32);
            self.hw.io.r32(first::WPTR);
        }
        Ok(())
    }

    fn done(&mut self) -> u64 {
        // SAFETY: una parola nostra, che la scheda scrive quando vuole.
        unsafe { read_volatile(self.word(COUNT)) }
    }

    /// Senza tabelle nessun lancio rimasto a metà arriva più in RAM.
    fn stop(&mut self) {
        self.hw.halt();
        self.pages.hide(&mut self.hw);
    }

    fn tell(&mut self, n: u64) {
        self.hw.io.note(format_args!("ferma all'invio {n}"));
        self.hw.tell();
    }
}
