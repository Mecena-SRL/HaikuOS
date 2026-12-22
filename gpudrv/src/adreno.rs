//! La GPU Qualcomm Adreno 320 del Nexus 7 2013 dietro il contratto `hal` (docs/gpu-adreno.md): sta dentro
//! il chip APQ8064, col processore.
//!
//! Una coda sola, che calcola e copia. I comandi di un invio stanno in uno slot in RAM, che comincia
//! mettendo tutto a posto; la fila degli invii dice alla GPU dov'è lo slot e, quando tutto è finito e
//! scritto in RAM, le fa scrivere il numero dell'invio. Niente interruzioni: guarda `poll`. La GPU non ha
//! memoria sua: vede la RAM con le tabelle di `pages`, e la sua cache il processore non la guarda.
//!
//! Come si lancia un calcolo dai due esempi pubblici, tutti e due MIT: quello di Qualcomm in Mesa
//! (`src/freedreno/computerator/a3xx.cc`, Copyright © Qualcomm Technologies, Inc.) e quello di Rob Clark
//! (`freedreno/freedreno`, `fdre-a3xx/{freedreno,program}.c`, Copyright © 2012-2013 Rob Clark), l'unico che
//! si sa aver girato su una 320: dove non vanno d'accordo vale il secondo. Mai provato sul tablet:
//! `tests/adreno.rs` ne imita uno.

mod chip;
mod pages;
mod soc;

use alloc::vec::Vec;
use core::fmt::Arguments;
use core::mem::take;
use core::ptr::read_volatile;
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::{Class, Error, Info, Isa, Lines, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::ir3::{self, BLOCK, LOST};
use haiku_gpu::Code;

use crate::board::{dma, Board, Engine, Frame, Pen, Sheet, View, PAGE, PIPES, SLOTS};
use chip::{Hw, CLOCK, RING};
use pages::{Pages, SIZE};

const QUEUE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];

/// La RAM della coda, in parole: l'ultimo invio finito, una parola sempre a zero, una che nessuno legge
/// (lontane, per non stare mai nella stessa riga di cache), la fila degli invii, gli slot, la memoria dei
/// blocchi.
const ZERO: usize = 256;
const TRASH: usize = 512;
const QUEUED: usize = 1024;
const SLOTTED: usize = QUEUED + RING;
/// Parole di uno slot.
const SLOT: usize = 16 << 10;
const SHARED: usize = SLOTTED + SLOTS * SLOT;
/// Byte della memoria dei blocchi: bastano a trentadue, dei più grandi. Un lancio non ha mai più gruppi di
/// così: la GPU li conta con 24 bit.
const SHARE: u32 = 1 << 20;
const _: () = assert!(SHARE <= ir3::BLOCKS);
/// Parole nella fila per ogni invio: così nessuno sta a cavallo della fine.
const TURN: usize = 16;

/// Un comando con `n` parole dopo la prima, e `n` registri da `at`.
const fn op(code: u32, n: u32) -> u32 {
    3 << 30 | (n - 1) << 16 | code << 8
}
const fn regs(at: u32, n: u32) -> u32 {
    (n - 1) << 16 | at
}
const NOTHING: u32 = 2 << 30;
/// Aspetta che sia tutto fermo.
const WAIT: u32 = op(0x26, 1);
const EVENT: u32 = 0x46;
/// Carica nella GPU un programma, o le costanti di un lancio.
const LOAD: u32 = 0x30;
const CONSTS: u32 = 6 << 19;
/// Un registro in RAM.
const SAVE: u32 = op(0x3e, 2);

/// All'inizio di ogni invio: la GPU dimentica programmi, costanti e cache (la RAM può essere cambiata), e
/// ciò che non cambia da un lancio all'altro.
const SETUP: [u32; 35] = [
    WAIT, 0, op(0x3b, 1), 0x7fff, regs(0xea0, 2), 0, 9 << 28,
    // Niente memoria privata dei fili.
    regs(0x22d6, 3), 0, 0, 0, regs(0x22e4, 3), 0, 0, 0,
    // Si calcola, non si disegna: nessuna uscita, nessuna costante da tenere, niente vertici.
    regs(0x2072, 1), 0, regs(0x20c0, 1), 3 << 8 | 1 << 7, regs(0x2206, 2), 0, 0, regs(0x22ec, 1), 0, regs(0x22f0, 4), 0, 0, 0, 0,
    regs(0xee0, 1), 0, regs(0xf03, 1), 2, regs(0x22df, 1), 0,
];

/// La GPU vista dalla CPU.
pub trait Regs {
    /// Un registro, al suo indirizzo fisico: le parti che servono stanno sparse nel chip.
    fn r32(&self, at: u32) -> u32;
    /// Ciò che la CPU ha scritto prima in RAM deve esserci già arrivato.
    fn w32(&mut self, at: u32, v: u32);
    /// Una riga nel registro di avvio.
    fn note(&self, line: Arguments);
}

/// Ciò che il kernel sa già.
#[derive(Clone, Copy)]
pub struct Card<'f> {
    /// Lo schermo acceso da chi avvia il tablet: `at` è il suo indirizzo fisico.
    pub screen: Option<Frame>,
    /// Fili che vanno insieme: sedici, o otto se la GPU non li vuole così.
    pub wave: u32,
    /// I microcodici di Qualcomm, per nome («a300_pm4.fw»).
    pub firmware: &'f dyn Fn(&str) -> Option<&'static [u8]>,
}

/// Un programma: la sua RAM, dove la vede la GPU, e come si lancia (`k`, senza più il codice).
pub struct Prog {
    own: Dma,
    va: u64,
    /// Istruzioni, a quattro a quattro.
    len: u32,
    k: ir3::Kernel,
}

/// Uno slot, e ciò che serve a ogni lancio: fili che vanno insieme, memoria dei blocchi, parola a zero e
/// parola che nessuno legge.
struct Ink<'a> {
    s: Sheet<'a>,
    wave: u32,
    own: [u32; 3],
}

impl Pen<Prog> for Ink<'_> {
    fn launch(&mut self, p: &Prog, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error> {
        let k = &p.k;
        let bufs: Vec<(u32, u32)> = bufs.iter().map(|b| (b.va as u32, b.len as u32)).collect();
        // Quanti ne vanno per volta: i blocchi che hanno una memoria la vogliono.
        let most = SHARE / k.shared.max(1) * k.width;
        let (mut first, mut left) = (args[0], u32::try_from(threads).map_err(|_| Error::NoSpace)?);
        while left > 0 {
            let n = left.min(most);
            self.group(p, &k.consts(first, self.own, &args[2..], n, &bufs), n.div_ceil(k.width), &bufs)?;
            (first, left) = (first.wrapping_add(n), left - n);
        }
        Ok(())
    }

    /// Ogni lancio aspetta di essere finito, e la cache è una sola.
    fn barrier(&mut self) -> Result<(), Error> {
        Ok(())
    }

    /// Chi legge i comandi scrive in RAM senza passare dalla cache: `copy` porta l'orologio a `va`.
    fn clock(&mut self, va: u64, copy: &Prog) -> Result<(), Error> {
        let (_, at) = self.s.state(16)?;
        self.s.put(&[SAVE, CLOCK.0, at as u32, SAVE, CLOCK.1, at as u32 + 4, WAIT, 0])?;
        let v = |va| View { va, len: 8, shown: false };
        self.launch(copy, &[0, 0], &[v(at), v(va)], 1)
    }
}

impl Ink<'_> {
    fn group(&mut self, p: &Prog, consts: &[u32], groups: u32, bufs: &[(u32, u32)]) -> Result<(), Error> {
        let (k, s) = (&p.k, &mut self.s);
        let wide = self.wave / 16;
        // Le costanti si contano a quattro a quattro; oltre 256 servono anche quelle dei vertici.
        let c = consts.len() as u32 / 4;
        let all = (c > 256) as u32;
        // Un programma lungo resta in RAM e passa da una cache.
        let long = (p.len >= 128) as u32;
        let len = if long > 0 { 192 } else { p.len };
        s.put(&[
            regs(0x2200, 6),
            1 << 31 | 1 << 28 | all << 27 | 1 << 26 | 1 << 25 | long << 9 | 1 << 8 | wide << 6 | wide << 4,
            // Nessun registro riceve ciò che riguarda i pixel.
            252 << 24 | 252 << 16,
            31 << 26 | 252 << 18 | 252 << 2,
            252 << 24 | 252 << 16 | 252 << 8 | 252,
            0,
            len << 24 | c,
            regs(0x22c0, 1),
            1 << 20 | all << 18,
            regs(0x22e0, 4),
            len << 24 | 1 << 23 | wide << 21 | wide << 20 | k.regs << 10 | 1 << 2 | long << 1 | 1,
            3 << 20 | (c - 1) << 10 | c,
            long * 64 << 25,
            p.va as u32,
            regs(0x22ff, 1),
            p.len,
        ])?;
        if long == 0 {
            s.put(&[op(LOAD, 2), len << 22 | CONSTS | 4 << 16, p.va as u32])?;
        }
        // Al più 512 parole per volta.
        for (i, w) in (0..).step_by(256).zip(consts.chunks(512)) {
            let n = w.len() as u32;
            s.put(&[op(LOAD, 2 + n), n / 2 << 22 | CONSTS | i, 1])?;
            s.put(w)?;
        }
        // La memoria che il programma tocca, un pezzo alla volta.
        for &(at, len) in bufs.iter().chain(&[(self.own[0], SHARE), (self.own[1], 4), (self.own[2], 4)]) {
            s.put(&[regs(0xe23, 1), at, regs(0xe22, 1), len])?;
        }
        s.put(&[
            // I fili di un gruppo e di tutto il lancio, tutti sulla prima delle tre dimensioni.
            regs(0x220a, 7),
            1 << 22 | 1 << 12 | k.width << 2 | 3,
            k.width * groups,
            0,
            1,
            0,
            1,
            0,
            // Il posto nel gruppo va nel primo registro, il numero del gruppo fra le costanti.
            regs(0x2211, 2),
            LOST << 12 | BLOCK,
            LOST << 12 | LOST,
            regs(0x2214, 4),
            LOST << 12 | LOST,
            groups,
            1,
            1,
            regs(0x221a, 1),
            LOST,
            op(0x31, 1),
            0,
            WAIT,
            0,
        ])
    }
}

pub type Adreno<'a, H, R> = Board<'a, Compute<H, R>>;

/// Il motore di calcolo.
pub struct Compute<H: Host, R: Regs> {
    hw: Hw<H, R>,
    pages: Pages,
    /// I due programmi di chi legge i comandi.
    codes: [&'static [u8]; 2],
    wave: u32,
    /// La RAM della coda, e dove la vede la GPU.
    room: Dma,
    va: u32,
    /// Programmi tradotti.
    progs: usize,
    /// Accesa: i suoi registri si possono toccare. E se va alla frequenza di lavoro.
    on: bool,
    fast: bool,
    /// Parole nella fila dall'ultima accensione, parole di comandi di ogni slot, l'ultimo finito.
    tail: usize,
    size: [u32; SLOTS],
    done: u64,
}

impl<'a, H: Host, R: Regs> Adreno<'a, H, R> {
    /// Accende la GPU. Se non va, la sua memoria resta persa: potrebbe ancora usarla.
    pub fn new(host: H, io: R, lines: &'a Lines, card: Card) -> Result<Self, Error> {
        let mut hw = Hw { host, io };
        let find = |name: &str, len: usize| (card.firmware)(name).filter(|f| f.len() == len);
        let (Some(main), Some(ahead)) = (find("a300_pm4.fw", 9220), find("a300_pfp.fw", 1156)) else {
            hw.io.note(format_args!("microcodice mancante o rovinato"));
            return Err(Error::Unsupported);
        };
        let mut pages = Pages::new(&mut hw.host)?;
        let room = dma(&mut hw.host, 4 * SHARED as u64 + SHARE as u64)?;
        let mut show = |at: u64, len: u64| pages.map(&mut hw, (at % PAGE + len).div_ceil(PAGE), &|k| at - at % PAGE + k * PAGE).map(|va| va + at % PAGE);
        let va = show(room.bus, room.len() as u64)? as u32;
        let screen = match card.screen.filter(|f| f.at % 4 == 0 && f.pitch % 4 == 0) {
            Some(f) => Some((show(f.at, f.pitch as u64 * f.h as u64)?, f)),
            None => None,
        };
        let info = Info {
            name: "Adreno 320",
            class: Class::Integrated,
            isa: Isa::Ir3,
            units: 4,
            local: 0,
            shared: SIZE,
            queues: &QUEUE,
            waits: false,
            tick_ps: soc::TICK_PS,
            video: &[],
        };
        let engine = Compute { hw, pages, codes: [main, ahead], wave: card.wave, room, va, progs: 0, on: false, fast: false, tail: 0, size: [0; SLOTS], done: 0 };
        Board::power(engine, lines, info, screen)
    }
}

impl<H: Host, R: Regs> Compute<H, R> {
    /// Dove la GPU vede una parola della RAM della coda.
    fn seen(&self, word: usize) -> u32 {
        self.va + 4 * word as u32
    }

    /// Mette in fila delle parole, e altre vuote fino a un multiplo di `TURN`.
    fn queue(&mut self, words: &[u32]) {
        let room = &mut self.room.words()[QUEUED..][self.tail % RING..];
        let n = words.len().next_multiple_of(TURN);
        room[..n].fill(NOTHING);
        room[..words.len()].copy_from_slice(words);
        self.tail += n;
        fence(Ordering::SeqCst);
        self.hw.ring(self.tail);
    }

    /// Ferma la GPU, se è accesa, senza lasciare niente a metà.
    fn halt(&mut self) {
        if take(&mut self.on) {
            self.hw.close();
            self.hw.hold();
            self.pages.leave();
        }
    }
}

/// Il numero intero, dall'ultimo che si sapeva e dalla metà bassa di quello nuovo.
const fn whole(known: u64, low: u32) -> u64 {
    known + low.wrapping_sub(known as u32) as u64
}
const _: () = assert!(whole(5, 7) == 7 && whole(0x2_ffff_fffe, 1) == 0x3_0000_0001);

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

    fn build(&mut self, code: Code<'_>) -> Result<Prog, Error> {
        if self.progs == PIPES + 3 {
            return Err(Error::NoSpace);
        }
        let mut k = ir3::emit(code, self.wave).map_err(Error::Program)?;
        let text = take(&mut k.code);
        let mut own = dma(&mut self.hw.host, 4 * text.len() as u64)?;
        own.words()[..text.len()].copy_from_slice(&text);
        let bus = own.bus;
        match self.map(own.len() as u64 / PAGE, &|n| bus + n * PAGE) {
            Ok(va) => {
                self.progs += 1;
                Ok(Prog { own, va, len: text.len() as u32 / 8, k })
            }
            Err(e) => {
                self.hw.host.free(own);
                Err(e)
            }
        }
    }

    fn discard(&mut self, p: Prog) {
        self.unmap(p.va, p.own.len() as u64 / PAGE);
        self.hw.host.free(p.own);
        self.progs -= 1;
    }

    fn reset(&mut self, done: u64) -> Result<(), Error> {
        self.halt();
        self.hw.power()?;
        (self.on, self.fast) = (true, true);
        self.pages.guard(&mut self.hw, self.va as u64, self.room.bus)?;
        // Chi sembrava fermo può aver finito proprio adesso.
        self.room.words()[0] = done as u32;
        fence(Ordering::SeqCst);
        self.hw.start(self.seen(QUEUED), self.codes[0], self.codes[1]);
        self.tail = 0;
        self.queue(&[op(0x48, 17), 0x3f7, 0, 0, 0, 0x80, 0x100, 0x180, 0x6600, 0x150, 0x14e, 0x154, 1, 0, 0, 0, 0, 0]);
        if self.hw.reads(100_000) {
            return Ok(());
        }
        self.tell(0);
        Err(Error::Lost)
    }

    fn write(&mut self, n: u64, f: &mut dyn FnMut(&mut dyn Pen<Prog>) -> Result<(), Error>) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let at = SLOTTED + slot * SLOT;
        let (seen, own) = (self.seen(at), [SHARED, ZERO, TRASH].map(|w| self.seen(w)));
        let mut ink = Ink { s: Sheet::new(&mut self.room.words()[at..][..SLOT], seen as u64), wave: self.wave, own };
        ink.s.put(&SETUP)?;
        f(&mut ink)?;
        self.size[slot] = ink.s.n as u32;
        Ok(())
    }

    fn send(&mut self, n: u64) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        // I comandi dello slot; quando tutto è fermo la cache va in RAM, e poi ci va il numero.
        let at = self.seen(SLOTTED + slot * SLOT);
        self.queue(&[op(0x37, 2), at, self.size[slot], op(EVENT, 1), 7, WAIT, 0, op(EVENT, 1), 6, WAIT, 0, op(EVENT, 3), 4, self.seen(0), n as u32]);
        Ok(())
    }

    /// In RAM c'è solo la metà bassa del numero.
    fn done(&mut self) -> u64 {
        // SAFETY: una parola nostra, che la GPU scrive quando vuole.
        let v = unsafe { read_volatile(self.room.at() as *const u32) };
        self.done = whole(self.done, v);
        self.done
    }

    fn stop(&mut self) {
        self.halt();
    }

    fn speed(&mut self, fast: bool) {
        if self.fast != fast {
            self.fast = fast;
            self.hw.speed(fast);
        }
    }

    fn tell(&mut self, n: u64) {
        self.hw.io.note(format_args!("ferma all'invio {n}"));
        self.hw.tell();
        let [a, b] = self.pages.faults(&self.hw);
        self.hw.io.note(format_args!("protezione {a:#x?} {b:#x?}"));
    }
}
