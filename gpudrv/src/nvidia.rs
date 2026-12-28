//! Le GPU NVIDIA Maxwell, Pascal, Turing e Ampere dietro il contratto `hal` (docs/gpu-nvidia.md): dalla GTX 950
//! alle RTX 30.
//!
//! Una coda sola, che calcola e copia. I comandi di un invio stanno in uno slot in RAM, che comincia
//! mettendo tutto a posto e finisce scrivendo in RAM il numero dell'invio; la fila degli invii dice alla
//! scheda dov'è lo slot. Niente interruzioni: guarda `poll`. I programmi e le tabelle delle pagine stanno
//! nella memoria della scheda, che la CPU scrive un MB per volta passando dai registri.
//!
//! Registri, comandi e ordine da nouveau (Linux e Mesa, licenza MIT; `chip`, `pages`, `falcon` e `rom`
//! dicono da dove) e dai manuali di NVIDIA (`open-gpu-doc`, `clc06f.h`, `clc1c0.h`, `clc46f.h`, `clc5c0.h`,
//! `clc56f.h` e `clc7c0.h`, licenza MIT). Mai provato su una scheda vera: `tests/nvidia.rs` ne imita una.

mod chip;
mod falcon;
mod pages;
mod rom;
mod sound;

use core::fmt::Arguments;
use core::mem::take;
use core::ptr::read_volatile;
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::{Class, Error, Info, Isa, Lines, Space, Work, ALIGN};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::nv::{self, Arch};
use haiku_gpu::Code;
use haiku_nvgr::topo::Gen::*;
use haiku_nvgr::topo::{Chip, Topo, GA102, GM200, GP102, GP104, GP107, TU102};

use crate::board::{dma, Board, Engine, Frame, Pen, Sheet, View, MAX, MEMS, PAGE, PIPES, SLOTS};
use chip::{Hw, TURN};
use falcon::{Desk, Files, ROOM};
use pages::{Pages, BIG, BLOCK, CODE, DOOR, HELPER, OWN, REACH, SIGNED, SPARE, STACKS, WINDOW};

pub use sound::sound;

const QUEUE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];

/// La RAM della coda, in parole: l'ultimo invio finito, la fila degli invii, una pagina a perdere, un posto
/// per i programmi firmati, gli slot.
const RING: usize = 1024;
const BLANK: usize = 2 * 1024;
const GUARD: usize = 3 * 1024;
const SLOTTED: usize = GUARD + ROOM / 4;
/// Parole di uno slot: i comandi dall'inizio, gli argomenti dalla fine.
const SLOT: usize = 16 << 10;

/// Un comando con `n` parole dopo la prima: alla coda (`HOST`) o al motore di calcolo (`GRID`).
const HOST: u32 = 0;
const GRID: u32 = 1;
const fn cmd(to: u32, at: u32, n: u32) -> u32 {
    1 << 29 | n << 16 | to << 13 | at >> 2
}
const fn high(v: u64) -> u32 {
    (v >> 32) as u32
}
/// Aspettare i lanci prima, e riportare in memoria ciò che hanno scritto.
const FLUSH: [u32; 2] = [cmd(GRID, 0x21c, 1), 1 << 4 | 1 << 2];

/// La scheda vista dalla CPU.
pub trait Regs {
    /// I registri (BAR 0), a byte dal loro inizio.
    fn r32(&self, at: u32) -> u32;
    fn w32(&mut self, at: u32, v: u32);
    /// Apre alla CPU una pagina della finestra sulla memoria (BAR 1), da `at`. Falso = non ci arriva.
    fn reach(&mut self, at: u64) -> bool;
    /// Una parola di quella pagina, a byte dal suo inizio.
    fn peek(&self, at: u32) -> u32;
    fn poke(&mut self, at: u32, v: u32);
    /// Una riga nel registro di avvio.
    fn note(&self, line: Arguments);
}

/// Ciò che il kernel sa già della scheda.
#[derive(Clone, Copy)]
pub struct Card<'f> {
    /// Nome nel catalogo.
    pub name: &'static str,
    /// Lo schermo acceso dal firmware, se passa da questa scheda.
    pub screen: Option<Frame>,
    /// I firmware di NVIDIA, per nome («gp106/acr/bl.bin»): ogni chip ha i suoi in una cartella.
    pub firmware: &'f dyn Fn(&str) -> Option<&'static [u8]>,
}

/// Un programma: dove sta fra i programmi, da dove dice di cominciare un lancio, il comando che lo fa partire,
/// e come si lancia (`k`, senza più il codice).
pub struct Prog {
    at: u64,
    start: u64,
    go: u32,
    k: nv::Kernel,
}

impl Pen<Prog> for Sheet<'_> {
    fn launch(&mut self, p: &Prog, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error> {
        let k = &p.k;
        let threads = u32::try_from(threads).map_err(|_| Error::NoSpace)?;
        // Il descrittore e gli argomenti cominciano a multipli di 256 byte.
        let (w, at) = self.state(64 + k.size().next_multiple_of(64))?;
        let (head, table) = w.split_at_mut(64);
        head.copy_from_slice(&k.launch(p.start, at + 256, threads.div_ceil(k.width)));
        k.args(table, args, threads, bufs.iter().map(|b| (b.va, b.len as u32)));
        self.put(&[cmd(GRID, 0x2b4, 1), (at >> 8) as u32, cmd(GRID, p.go, 1), 3])
    }

    fn barrier(&mut self) -> Result<(), Error> {
        self.put(&FLUSH)?;
        self.put(&[cmd(GRID, 0x1698, 1), 1 << 4])
    }

    /// La scheda scrive l'orologio insieme ad altro, 16 byte: `copy` ne porta a `va` gli 8 che servono.
    fn clock(&mut self, va: u64, copy: &Prog) -> Result<(), Error> {
        let (_, at) = self.state(64)?;
        self.put(&[cmd(HOST, 0x10, 4), high(at), at as u32, 0, 2, cmd(HOST, 0x50, 1), 0])?;
        let v = |va| View { va, len: 8, shown: false };
        self.launch(copy, &[0, 0], &[v(at + 8), v(va)], 1)
    }
}

/// I chip di questo driver, col nome nel catalogo, e le misure del loro motore di calcolo.
const CHIPS: [(&str, Chip); 18] = [
    ("GM200", GM200),
    ("GM204", GM200),
    ("GM206", GM200),
    ("GP102", GP102),
    ("GP104", GP104),
    ("GP106", GP104),
    ("GP107", GP107),
    ("GP108", GP107),
    ("TU102", TU102),
    ("TU104", TU102),
    ("TU106", TU102),
    ("TU116", TU102),
    ("TU117", TU102),
    ("GA102", GA102),
    ("GA103", GA102),
    ("GA104", GA102),
    ("GA106", GA102),
    ("GA107", GA102),
];

/// È una scheda di questo driver?
pub fn knows(name: &str) -> bool {
    CHIPS.iter().any(|c| c.0 == name)
}

pub type Nvidia<'a, H, R> = Board<'a, Compute<H, R>>;

/// Il motore di calcolo.
pub struct Compute<H: Host, R: Regs> {
    hw: Hw<H, R>,
    pages: Pages,
    files: Files,
    desk: Desk,
    topo: Topo,
    /// Il blocco del driver, e la sua pagina `DOOR` nella finestra della CPU.
    at: u64,
    door: u64,
    /// La RAM della coda, e dove la vede la scheda.
    room: Dma,
    va: u64,
    code: Space<{ PIPES + 3 }>,
    /// La memoria libera della scheda, e dove comincia.
    free: Space<MEMS>,
    from: u64,
    /// Invii messi in fila dall'ultima accensione, parole di comandi di ogni slot, l'ultimo finito.
    tail: u64,
    size: [u32; SLOTS],
    done: u64,
}

impl<'a, H: Host, R: Regs> Nvidia<'a, H, R> {
    /// Accende la scheda. Se non va, la sua memoria resta persa: potrebbe ancora usarla.
    pub fn new(host: H, io: R, lines: &'a Lines, card: Card) -> Result<Self, Error> {
        let chip = CHIPS.iter().find(|c| c.0 == card.name).ok_or(Error::Unsupported)?.1;
        let gen = chip.gen;
        let mut hw = Hw::new(host, io, gen);
        let shown = card.screen.map_or((0, 0), |f| (f.at, f.at + f.pitch as u64 * f.h as u64));
        let (from, end) = hw.look(shown)?;
        // Nella finestra della CPU, subito dopo lo schermo, sta l'inizio del blocco.
        let wide = (shown.0 / BIG, shown.1.div_ceil(BIG));
        let door = wide.1 * BIG + DOOR;
        let (Some(main), Some([boss, nvdec]), true) = (hw.find(0), hw.falcons(), door < REACH && hw.io.reach(door)) else {
            hw.io.note(format_args!("manca un pezzo che serve"));
            return Err(Error::Unsupported);
        };
        hw.take(main);
        let files = Files::read(card.firmware, gen, card.name).map_err(|name| {
            hw.io.note(format_args!("firmware mancante o rovinato: {name}"));
            Error::Unsupported
        })?;
        // Da qui la scheda cambia.
        let mut room = dma(&mut hw.host, 4 * (SLOTTED + SLOTS * SLOT) as u64)?;
        let (bus, n) = (room.bus, room.len() as u64 / PAGE);
        hw.tray = bus + 4 * GUARD as u64;
        let ram = &mut room.bytes()[4 * GUARD..][..ROOM];
        hw.open(bus + 4 * BLANK as u64, from + SPARE);
        hw.unlock(&files, nvdec, ram)?;
        let mut pages = Pages::new(&mut hw, from, wide)?;
        hw.window(from + WINDOW, from + DOOR)?;
        let va = pages.map(&mut hw, n, &|k| bus + k * PAGE)?;
        let desk = hw.secure(&files, boss, from + SIGNED, from + HELPER, ram, va + 4 * GUARD as u64)?;
        pages.show(&mut hw, wide.0 * BIG, wide.1 * BIG);
        pages.show(&mut hw, from, end);
        pages.changed(&mut hw)?;
        let topo = Topo::read(chip, |a| hw.io.r32(a)).filter(|t| gen >= Turing || stack(t) <= BLOCK - STACKS).ok_or_else(|| {
            hw.io.note(format_args!("unità di calcolo in un numero inatteso"));
            Error::Lost
        })?;
        let first = from + BLOCK;
        let info = Info {
            name: card.name,
            class: Class::Discrete,
            isa: if gen >= Turing { Isa::Sm70 } else { Isa::Sm50 },
            // Dalle Turing ogni unità ne ha dentro due.
            units: topo.sm_nr as u16 * if gen >= Turing { 2 } else { 1 },
            local: end - first,
            shared: MAX,
            queues: &QUEUE,
            waits: false,
            tick_ps: 1000,
            video: &[],
        };
        let screen = card.screen.filter(|f| f.at % 4 == 0 && f.pitch % 4 == 0).map(|f| (OWN + f.at, f));
        // L'ultima pagina dei programmi resta vuota: la scheda legge un po' oltre la fine.
        let (code, free) = (Space::new(STACKS - CODE - PAGE), Space::new(end - first));
        let engine = Compute { hw, pages, files, desk, topo, at: from, door, room, va, code, free, from: OWN + first, tail: 0, size: [0; SLOTS], done: 0 };
        Board::power(engine, lines, info, screen)
    }
}

/// Byte delle pile dei rami: 64 gruppi di fili per unità, e in tutto a pezzi da 128 KB.
fn stack(t: &Topo) -> u64 {
    (stack_of_one() * t.tpc_total as u64).next_multiple_of(128 << 10)
}
const fn stack_of_one() -> u64 {
    (nv::STACK as u64 * 64).next_multiple_of(32 << 10)
}

impl<H: Host, R: Regs> Compute<H, R> {
    /// Dove la scheda vede una parola della RAM della coda.
    fn seen(&self, word: usize) -> u64 {
        self.va + 4 * word as u64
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
        self.free.alloc(len, ALIGN).map(|a| self.from + a).ok_or(Error::NoSpace)
    }

    fn free(&mut self, va: u64) {
        self.free.free(va - self.from)
    }

    fn build(&mut self, code: Code<'_>) -> Result<Prog, Error> {
        let arch = match self.hw.gen {
            Maxwell => Arch::Maxwell,
            Pascal => Arch::Pascal,
            Turing => Arch::Turing,
            Ampere => Arch::Ampere,
        };
        let mut k = nv::emit(code, arch).map_err(Error::Program)?;
        let text = take(&mut k.code);
        let at = self.code.alloc(4 * text.len() as u64, 256).ok_or(Error::NoSpace)?;
        for (i, w) in (0..).zip(text) {
            self.hw.put(self.at + CODE + at + 4 * i, w);
        }
        self.hw.land();
        // Dalle Turing serve l'indirizzo intero; dalle Ampere il lancio è un altro comando, con le stesse parole.
        let start = if arch >= Arch::Turing { OWN + self.at + CODE + at } else { at };
        let go = if arch >= Arch::Ampere { 0x2c0 } else { 0x2bc };
        Ok(Prog { at, start, go, k })
    }

    fn discard(&mut self, p: Prog) {
        self.code.free(p.at)
    }

    fn reset(&mut self, done: u64) -> Result<(), Error> {
        self.hw.cut(self.tail > 0);
        self.tail = 0;
        // Certe schede piccole, se il motore non resta spento a lungo, poi smettono di rispondere.
        if self.topo.chip == GP107 {
            self.hw.pause(50_000);
        }
        // Chi sembrava fermo può aver finito proprio adesso.
        self.room.words()[0] = done as u32;
        self.hw.power(true);
        self.hw.queues(self.door);
        let ram = &mut self.room.bytes()[4 * GUARD..][..ROOM];
        self.hw.engine(&mut self.desk, &self.files, ram, &self.topo, self.at)?;
        let ring = self.seen(RING);
        self.hw.attach(self.at, ring)
    }

    fn write(&mut self, n: u64, f: &mut dyn FnMut(&mut dyn Pen<Prog>) -> Result<(), Error>) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let at = SLOTTED + slot * SLOT;
        let (count, seen) = (self.seen(0), self.seen(at));
        let (stacks, code, one) = (OWN + self.at + STACKS, OWN + self.at + CODE, stack_of_one());
        let mut s = Sheet::new(&mut self.room.words()[at..][..SLOT], seen);
        // Il motore, le pile dei rami, le finestre dove un programma vede la sua memoria (sotto i 4 GB, che
        // sono vuoti), dove stanno i programmi; e chi calcola dimentica ciò che sapeva. Dalle Turing non ci sono
        // pile, ogni lancio dice dov'è il programma, e si dimenticano anche i lanci già letti.
        if self.hw.gen >= Turing {
            let class = if self.hw.gen >= Ampere { 0xc7c0 } else { 0xc5c0 };
            s.put(&[cmd(GRID, 0, 1), class, cmd(GRID, 0x2a0, 2), 0, 0xfe << 24, cmd(GRID, 0x7b0, 2), 0, 0xff << 24, cmd(GRID, 0x298, 1), 0])?;
        } else {
            let class = if self.hw.gen == Maxwell { 0xb1c0 } else { 0xc1c0 };
            s.put(&[cmd(GRID, 0, 1), class, cmd(GRID, 0x790, 2), high(stacks), stacks as u32])?;
            for at in [0x2e4, 0x2f0] {
                s.put(&[cmd(GRID, at, 3), high(one), one as u32, 0xff])?;
            }
            s.put(&[cmd(GRID, 0x77c, 1), 0xff << 24, cmd(GRID, 0x214, 1), 0xfe << 24, cmd(GRID, 0x1608, 2), high(code), code as u32])?;
        }
        s.put(&[cmd(GRID, 0x21c, 1), 1 << 12 | 1 << 4 | 1])?;
        f(&mut s)?;
        // Quando tutto è finito e scritto in memoria, il numero dell'invio.
        s.put(&FLUSH)?;
        s.put(&[cmd(HOST, 0x10, 4), high(count), count as u32, n as u32, 2])?;
        self.size[slot] = s.n as u32;
        Ok(())
    }

    fn send(&mut self, n: u64) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let at = self.seen(SLOTTED + slot * SLOT);
        let i = RING + 2 * (self.tail % TURN) as usize;
        self.room.words()[i..][..2].copy_from_slice(&[at as u32, high(at) | self.size[slot] << 10]);
        self.tail += 1;
        fence(Ordering::SeqCst);
        self.hw.ring((self.tail % TURN) as u32);
        Ok(())
    }

    /// In RAM c'è solo la metà bassa del numero.
    fn done(&mut self) -> u64 {
        // SAFETY: una parola nostra, che la scheda scrive quando vuole.
        let v = unsafe { read_volatile(self.room.at() as *const u32) };
        self.done += v.wrapping_sub(self.done as u32) as u64;
        self.done
    }

    /// Senza tabelle nessun lancio rimasto a metà arriva più in RAM.
    fn stop(&mut self) {
        self.hw.cut(self.tail > 0);
        self.hw.leave(&mut self.desk, &self.files, &mut self.room.bytes()[4 * GUARD..][..ROOM]);
        self.pages.hide(&mut self.hw);
    }

    fn tell(&mut self, n: u64) {
        self.hw.io.note(format_args!("ferma all'invio {n}"));
        self.hw.tell(self.at);
    }
}
