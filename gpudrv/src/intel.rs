//! Le GPU Intel dall'8ª all'11ª generazione dietro il contratto `hal` (docs/gpu-intel.md): quelle
//! dentro quasi tutti i processori Intel dal 2015 al 2021.
//!
//! Un motore solo, che calcola e copia, con un contesto e un anello di comandi. I comandi di un invio
//! stanno in uno slot; nell'anello va il salto allo slot e poi il numero dell'invio, che la scheda
//! scrive nella pagina di stato quando ha finito. Niente interruzioni: guarda `poll`. La memoria è la
//! RAM, vista così com'è.
//!
//! Registri, comandi e ordine da i915 (Linux) e da Mesa (`src/intel`), Copyright © Intel Corporation,
//! licenza MIT. Mai provato su una scheda vera: `tests/intel.rs` ne imita una.

mod chip;
mod pages;

use alloc::vec::Vec;
use core::fmt::Arguments;
use core::mem::take;
use core::ptr::{read_volatile, write_volatile};
use core::slice::from_raw_parts_mut;
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::{Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Screen, Slab, Span, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::{eu, kernels, Code, Program, BUFS};

use chip::{Hw, Model, Units};
use pages::{Pages, CACHED, PAGE, PLAIN};

const MEMS: usize = 128;
const PIPES: usize = 64;
/// Byte di una memoria, al massimo: il limite di un buffer sulla 8ª generazione.
const MAX: u64 = 1 << 30;
const QUEUE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];
const SLOTS: usize = 8;
/// Parole di uno slot: i comandi dall'inizio, gli stati dalla fine.
const SLOT: usize = 8 << 10;
/// Parole delle tabelle dei buffer di uno slot: `BUFS` per lancio.
const ROWS: usize = 1 << 10;
/// Registri che un lancio può portare: quelli uguali per tutti e uno per thread, pari.
const CURBE: u32 = 70;

/// Pagine nella tabella globale: stato, anello, contesto (la sua prima pagina, poi i registri).
const RING: usize = 1;
const CONTEXT: usize = 2;
const OWN: usize = CONTEXT + 24;
/// Parole della pagina di stato: eventi del motore e numero dell'ultimo invio finito.
const EVENTS: usize = 0x10;
const COUNT: usize = 0x40;
/// Parole dei registri del contesto.
const REGS: usize = (CONTEXT + 1) * 1024;
/// Byte di una richiesta nell'anello, e di quella che prepara il contesto.
const REQUEST: usize = 256;
const SETUP: usize = 1024;

/// Un invio fermo da più di così gira senza fine.
const LIMIT_US: u64 = 5_000_000;
/// Volte di fila che si riaccende prima di rinunciare.
const TRIES: u32 = 3;
/// Senza lavoro da così tanto, la frequenza scende.
const REST_US: u64 = 100_000;

/// Comandi di `PIPE_CONTROL`: aspettare, svuotare, dimenticare, scrivere.
const STALL: u32 = 1 << 20;
const FLUSH: u32 = 1 << 5;
const CLEAR: u32 = 1 << 18 | 1 << 11 | 1 << 10 | 1 << 3 | 1 << 2;
const WRITE: u32 = 1 << 14;
const CLOCK: u32 = 3 << 14;
const GLOBAL: u32 = 1 << 24;
const BATCH_END: u32 = 0x0500_0000;

/// Registri della scheda, dal primo del BAR 0. La seconda metà del BAR è la tabella globale.
pub trait Regs {
    fn r32(&self, at: u32) -> u32;
    fn w32(&mut self, at: u32, v: u32);
    /// Una riga nel registro di avvio.
    fn note(&self, line: Arguments);
}

/// Ciò che il kernel sa già della scheda.
#[derive(Clone, Copy)]
pub struct Card {
    /// Nome nel catalogo.
    pub name: &'static str,
    /// Parola 0x50 della configurazione PCI.
    pub gmch: u32,
    /// Byte del BAR 0.
    pub bar: u32,
    /// Lo schermo acceso dal firmware, se passa da questa scheda.
    pub screen: Option<Frame>,
}

/// Un'immagine a 32 bit (B, G, R, X) che la scheda sta mostrando.
#[derive(Clone, Copy)]
pub struct Frame {
    /// Dove comincia nella tabella globale: il suo indirizzo meno il BAR 2.
    pub at: u64,
    pub pitch: u32,
    pub w: u16,
    pub h: u16,
}

/// Una memoria: dove la vede la scheda, quante pagine prende, dove la vede la CPU.
struct Area {
    va: u64,
    len: u64,
    cpu: Option<usize>,
    own: Option<Dma>,
}

impl Area {
    fn pages(&self) -> u64 {
        (self.va % PAGE + self.len).div_ceil(PAGE)
    }
}

/// Un programma: dove sta, come si lancia (`k`, senza più il codice), fili per blocco e buffer.
struct Prog {
    mem: Dma,
    va: u64,
    k: eu::Kernel,
    block: u32,
    bufs: usize,
}

/// Un buffer di un lancio: indirizzo, byte, MOCS.
type View = (u64, u64, u32);

/// Scrive in uno slot: comandi in avanti, stati all'indietro.
struct Pen<'a> {
    w: &'a mut [u32],
    n: usize,
    /// Indirizzo dello slot per la scheda.
    at: u32,
    rows: &'a mut [u32],
    row: u32,
}

impl<'a> Pen<'a> {
    fn put(&mut self, v: &[u32]) -> Result<(), Error> {
        self.w.get_mut(self.n..self.n + v.len()).ok_or(Error::NoSpace)?.copy_from_slice(v);
        self.n += v.len();
        Ok(())
    }

    fn pc(&mut self, flags: u32, at: u64, v: u64) -> Result<(), Error> {
        self.put(&[0x7a00_0004, flags, at as u32, (at >> 32) as u32, v as u32, (v >> 32) as u32])
    }

    /// `n` parole a zero, a un multiplo di 64 byte, e il loro indirizzo.
    fn state(&mut self, n: usize) -> Result<(&'a mut [u32], u32), Error> {
        let at = self.w.len().checked_sub(n).map(|a| a & !15).filter(|&a| a >= self.n).ok_or(Error::NoSpace)?;
        let (w, s) = take(&mut self.w).split_at_mut(at);
        self.w = w;
        s.fill(0);
        Ok((s, self.at + 4 * at as u32))
    }

    /// La tabella dei buffer di un lancio, e il suo indirizzo.
    fn row(&mut self) -> Result<(&'a mut [u32], u32), Error> {
        let (r, rest) = take(&mut self.rows).split_at_mut_checked(BUFS).ok_or(Error::NoSpace)?;
        self.rows = rest;
        self.row += 4 * BUFS as u32;
        Ok((r, self.row - 4 * BUFS as u32))
    }
}

/// Ciò che i comandi possono nominare.
struct Stock {
    ver: u32,
    mocs: [u32; 2],
    mems: Slab<Area, MEMS>,
    pipes: Slab<Prog, PIPES>,
    fill: Prog,
    copy: Prog,
    rect: Prog,
    /// Lo schermo: dove lo vede la scheda.
    screen: Option<(u64, Frame)>,
}

impl Stock {
    fn view(&self, s: Span) -> Result<View, Error> {
        Ok((self.mems.get(s.mem.0)?.va + s.off, s.len, self.mocs[0]))
    }

    /// Un lancio. Il primo giro fa i gruppi interi; se i fili non riempiono l'ultimo, ne fa un altro.
    fn launch(&self, pen: &mut Pen, p: &Prog, params: &[u32], bufs: &[View], first: u32, threads: u32) -> Result<(), Error> {
        let (k, n) = (&p.k, (threads as u64).next_multiple_of(p.block as u64));
        if n == 0 {
            return Ok(());
        }
        let (full, rest, teams) = ((n / k.width as u64) as u32, (n % k.width as u64) as u32, k.threads());
        // Registri: prima quelli uguali per tutti, poi il posto di ogni corsia, due per parola.
        let (w, regs) = pen.state((8 * (k.consts + teams)).next_multiple_of(16) as usize)?;
        let bytes = 4 * w.len() as u32;
        let (same, lanes) = w.split_at_mut(8 * k.consts as usize);
        for (w, v) in same.iter_mut().zip([first, first / p.block].iter().chain(params)) {
            *w = *v;
        }
        for (i, w) in (0u32..).zip(lanes) {
            let at = i / 8 * k.lanes + i % 8 * 2;
            *w = at | (at + 1) << 16;
        }
        let (row, table) = pen.row()?;
        for (r, &(at, len, mocs)) in row.iter_mut().zip(&bufs[..p.bufs]) {
            let (s, to) = pen.state(16)?;
            *r = to;
            s[0] = 7 << 29 | 0xd7 << 18 | 3 << 12; // vuoto
            if let Some(n) = (len as u32).checked_sub(1) {
                s[..4].copy_from_slice(&[4 << 29 | 0x1ff << 18 | 1 << 16 | 1 << 14, mocs << 24, n & 0x7f | (n >> 7 & 0x3fff) << 16, n >> 21 << 21]);
                s[7..10].copy_from_slice(&[4 << 25 | 5 << 22 | 6 << 19 | 7 << 16, at as u32, (at >> 32) as u32]);
            }
        }
        let slm = match k.slm {
            0 => 0,
            b if self.ver == 8 => b.max(4096) / 4096,
            b => b.ilog2() - 9,
        };
        let (d, desc) = pen.state(8)?;
        d[..8].copy_from_slice(&[p.va as u32, (p.va >> 32) as u32, 1 << 19, 0, table, 1 << 16, teams | slm << 16 | (k.barrier as u32) << 21, k.consts]);
        pen.put(&[0x7001_0002, 0, bytes, regs, 0x7002_0002, 0, 32, desc])?;
        let mut walk = |from: u32, to: u32, last: u32| {
            // Corsie accese dell'ultimo thread di ogni gruppo.
            let on = if last == 0 { !0 } else { (1 << last) - 1 };
            pen.put(&[0x7105_000d, 0, 0, 0, k.lanes / 16 << 30 | (teams - 1), from, 0, to, 0, 0, 1, 0, 1, on, !0, 0x7004_0000, 0])
        };
        if full > 0 {
            walk(0, full, k.width % k.lanes)?;
        }
        if rest > 0 { walk(full, full + 1, rest) } else { Ok(()) }
    }

    /// Un comando già controllato.
    fn encode(&self, pen: &mut Pen, c: &Cmd<'_>) -> Result<(), Error> {
        match *c {
            Cmd::Copy { src, dst } => self.launch(pen, &self.copy, &[], &[self.view(src)?, self.view(dst)?], 0, src.len.div_ceil(16) as u32),
            Cmd::Fill { dst, value } => {
                let n = (dst.len / 4) as u32;
                self.launch(pen, &self.fill, &[value, 0, n], &[self.view(dst)?], 0, n.div_ceil(4))
            }
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => self.rows(pen, self.view(src)?, sp, self.view(dst)?, dp, line, rows),
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                let p = self.pipes.get(pipe.0)?;
                let mut v = [(0, 0, 0); BUFS];
                for (v, b) in v.iter_mut().zip(bufs) {
                    *v = self.view(*b)?;
                }
                self.launch(pen, p, params, &v, first, threads)
            }
            Cmd::Barrier { .. } => pen.pc(STALL | FLUSH, 0, 0),
            Cmd::Timestamp { dst } => {
                pen.pc(STALL | FLUSH, 0, 0)?;
                pen.pc(STALL | CLOCK, self.view(dst)?.0, 0)
            }
            Cmd::Present { screen, src, pitch, rect: r } => {
                let (at, f) = self.screen.filter(|_| screen == 0).ok_or(Error::Range)?;
                let (x, y) = (r.x.min(f.w) as u32, r.y.min(f.h) as u32);
                let (w, h) = (4 * (r.w as u32).min(f.w as u32 - x), (r.h as u32).min(f.h as u32 - y));
                let skip = |pitch: u32| y as u64 * pitch as u64 + 4 * x as u64;
                let from = Span { mem: src.mem, off: src.off + skip(pitch).min(src.len), len: src.len.saturating_sub(skip(pitch)) };
                let to = (at + skip(f.pitch), (f.pitch as u64 * f.h as u64).saturating_sub(skip(f.pitch)), self.mocs[1]);
                self.rows(pen, self.view(from)?, pitch, to, f.pitch, w, h)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rows(&self, pen: &mut Pen, src: View, sp: u32, dst: View, dp: u32, line: u32, rows: u32) -> Result<(), Error> {
        self.launch(pen, &self.rect, &[line / 4, line / 4 * rows, sp / 4, 0, dp / 4, 0], &[src, dst], 0, line / 4 * rows)
    }
}

pub struct Intel<'a, H: Host, R: Regs> {
    hw: Hw<H, R>,
    lines: &'a Lines,
    info: Info,
    units: Units,
    chip: eu::Chip,
    /// Stato, anello e contesto, e dove cominciano nella tabella globale.
    own: Dma,
    at: u32,
    /// Tabelle dei buffer, poi gli slot: l'inizio dello spazio della scheda.
    room: Dma,
    pages: Pages,
    stock: Stock,
    shown: Option<Screen>,
    /// L'ultimo invio messo nell'anello e l'ultimo finito. L'invio `n` sta nello slot `n % SLOTS`.
    sent: u64,
    done: u64,
    signals: [Option<Point>; SLOTS],
    /// Da quando si aspetta il primo invio non finito, o da quando non c'è niente da fare.
    since: u64,
    /// Fine dei comandi nell'anello, e fin dove lo sa la scheda.
    tail: usize,
    told: usize,
    /// La scheda non ha ancora risposto all'ultimo avviso.
    pending: bool,
    /// Il contesto non è ancora mai stato salvato: fino ad allora si aspetta.
    fresh: bool,
    /// Ultimo evento letto.
    event: usize,
    /// Riaccensioni di fila, e l'invio che ha fermato la scheda l'ultima volta.
    hangs: u32,
    guilty: u64,
    /// Frequenza bassa e alta, e quale si è chiesta.
    speeds: [u32; 2],
    fast: bool,
    lost: bool,
}

/// RAM a pagine intere.
fn dma(host: &mut impl Host, bytes: u64) -> Result<Dma, Error> {
    host.dma(bytes.next_multiple_of(PAGE) as usize).ok_or(Error::NoSpace)
}

/// Traduce un programma e lo mette dove la scheda lo vede.
fn build<H: Host, R: Regs>(hw: &mut Hw<H, R>, pages: &mut Pages, chip: eu::Chip, code: Code<'_>) -> Result<Prog, Error> {
    let mut k = eu::emit(code, chip).map_err(Error::Program)?;
    let text = take(&mut k.code);
    let mut mem = dma(&mut hw.host, 16 * text.len() as u64)?;
    for (w, i) in mem.words().chunks_exact_mut(4).zip(text) {
        w.copy_from_slice(&[0, 32, 64, 96].map(|s| (i >> s) as u32));
    }
    hw.clean(mem.at(), mem.len());
    let bus = mem.bus;
    match pages.map(&mut hw.host, true, mem.len() as u64 / PAGE, |k| bus + k * PAGE | CACHED) {
        Ok(va) => Ok(Prog { mem, va, k, block: code.block(), bufs: code.bufs() }),
        Err(e) => {
            hw.host.free(mem);
            Err(e)
        }
    }
}

impl<'a, H: Host, R: Regs> Intel<'a, H, R> {
    /// Accende la scheda. Se non va, la sua memoria resta persa: potrebbe ancora usarla.
    pub fn new(host: H, io: R, lines: &'a Lines, card: Card) -> Result<Self, Error> {
        let model = Model::find(card.name).ok_or(Error::Unsupported)?;
        let mut hw = Hw { host, io, model };
        hw.wake()?;
        let units = hw.units();
        // La tabella globale: in cima, lontano dallo schermo del firmware.
        let table = card.bar / 2;
        let top = model.globals(card.gmch).min(table / 8);
        if units.eus == 0 || top < 1024 {
            return Err(Error::Unsupported);
        }
        let at = top - 64;
        let mut pages = Pages::new(&mut hw.host, model.apart()).ok_or(Error::NoSpace)?;
        let own = dma(&mut hw.host, OWN as u64 * PAGE)?;
        for i in 0..OWN as u32 + 1 {
            let bus = if i < OWN as u32 { own.bus + i as u64 * PAGE } else { pages.blank() };
            hw.io.w32(table + 8 * (at + i) + 4, (bus >> 32) as u32);
            hw.io.w32(table + 8 * (at + i), bus as u32 | 1);
        }
        hw.io.w32(0x10_1008, 1);
        hw.io.r32(0x10_1008);
        let room = dma(&mut hw.host, 4 * (SLOTS * (ROWS + SLOT)) as u64)?;
        pages.set(&mut hw.host, 0, room.len() as u64 / PAGE, |k| room.bus + k * PAGE | CACHED)?;
        let screen = match card.screen {
            Some(f) if f.at % 4 == 0 && f.pitch % 4 == 0 && f.at + f.pitch as u64 * f.h as u64 <= (at as u64) * PAGE => {
                let n = (f.at % PAGE + f.pitch as u64 * f.h as u64).div_ceil(PAGE);
                let entry = |k: u64| {
                    let e = table + 8 * (f.at / PAGE + k) as u32;
                    (hw.io.r32(e) as u64 | (hw.io.r32(e + 4) as u64 & 0x7f) << 32) & !(PAGE - 1) | PLAIN
                };
                Some((pages.map(&mut hw.host, false, n, entry)? + f.at % PAGE, f))
            }
            _ => None,
        };
        let chip = eu::Chip { ver: model.ver, mul32: model.mul32(), threads: units.group, lanes: 16 };
        let mut own_prog = |write: fn(&mut Program<64>)| {
            let mut p = Program::new();
            write(&mut p);
            build(&mut hw, &mut pages, chip, p.code().map_err(Error::Program)?)
        };
        let (fill, copy, rect) = (own_prog(kernels::fill)?, own_prog(kernels::copy)?, own_prog(kernels::copy_rect)?);
        let info = Info {
            name: card.name,
            class: Class::Integrated,
            isa: Isa::Eu,
            units: units.eus as u16,
            local: 0,
            shared: MAX,
            queues: &QUEUE,
            waits: false,
            tick_ps: hw.tick_ps(),
            video: &[],
        };
        let mut g = Intel {
            speeds: hw.speeds(),
            since: hw.host.now_us(),
            hw,
            lines,
            info,
            units,
            chip,
            own,
            at: at * PAGE as u32,
            room,
            pages,
            stock: Stock { ver: model.ver, mocs: model.mocs(), mems: Slab::new(), pipes: Slab::new(), fill, copy, rect, screen },
            shown: screen.map(|(_, f)| Screen { w: f.w, h: f.h }),
            sent: 1,
            done: 0,
            signals: [None; SLOTS],
            tail: 0,
            told: 0,
            pending: false,
            fresh: true,
            event: 0,
            hangs: 0,
            guilty: 0,
            fast: false,
            lost: false,
        };
        g.start()?;
        let end = g.since + 1_000_000;
        while g.done == 0 {
            g.poll()?;
            if g.hw.host.now_us() > end {
                return Err(g.stop());
            }
            core::hint::spin_loop();
        }
        Ok(g)
    }

    fn status(&self, i: usize) -> *mut u32 {
        (self.own.at() + 4 * i) as *mut u32
    }

    /// Eventi che la scheda tiene, e dove scrive il numero dell'ultimo.
    fn events(&self) -> (usize, usize) {
        if self.stock.ver == 11 { (12, 0x2f) } else { (6, 0x1f) }
    }

    /// Riaccende il motore con un contesto nuovo e gli ridà gli invii non finiti. Il numero del primo
    /// lo prende la preparazione del contesto.
    fn start(&mut self) -> Result<(), Error> {
        if !self.hw.reset() {
            return Err(self.stop());
        }
        self.hw.wake()?;
        self.hw.prepare(&self.units, self.at);
        // Gli eventi ricominciano dal primo posto. Due volte, come i915: la 11ª se ne dimentica.
        let (n, last) = self.events();
        for _ in 0..2 {
            self.hw.io.w32(0x23a0, 0xffff << 16 | (n as u32 - 1) << 8 | (n as u32 - 1));
            self.hw.io.r32(0x23a0);
            let w = self.own.words();
            w[EVENTS..EVENTS + 2 * n].fill(!0);
            w[last] = n as u32 - 1;
        }
        self.event = n - 1;
        self.context();
        self.hw.clean(self.own.at(), self.own.len());
        (self.tail, self.told, self.pending, self.fresh, self.fast) = (0, 0, false, true, false);
        self.request(self.done + 1, true)?;
        for n in self.done + 2..=self.sent {
            self.request(n, false)?;
        }
        self.kick();
        Ok(())
    }

    /// L'immagine di un contesto mai usato: dove sta l'anello, le tabelle delle pagine, quante unità.
    fn context(&mut self) {
        let (ring, root, power, ver) = (self.at + (RING * PAGE as usize) as u32, self.pages.root(), self.units.power, self.stock.ver);
        // Non cambia contesto da sola; la prima volta non c'è niente da caricare.
        let control = 1 << 19 | 1 << 3 | 1 << 16 | 1 | if ver < 11 { (1 << 1 | 1 << 2) << 16 } else { 0 };
        let first = [(0x244, control), (0x34, 0), (0x30, 0), (0x38, ring), (0x3c, 1), (0x168, 0), (0x140, 0), (0x110, 1 << 5)];
        let first = first.into_iter().chain([0x11c, 0x114, 0x118, 0x1c0, 0x1c4, 0x1c8].map(|r| (r, 0)));
        let pages = [0x3a8, 0x28c, 0x288, 0x284, 0x280, 0x27c, 0x278].map(|r| (r, 0)).into_iter().chain([(0x274, (root >> 32) as u32), (0x270, root as u32)]);
        self.own.words()[CONTEXT * 1024..].fill(0);
        let w = &mut self.own.words()[REGS..];
        let mut load = |at: usize, posted: u32, n: u32, list: &mut dyn Iterator<Item = (u32, u32)>| {
            w[at] = 0x1100_0000 | posted << 12 | (2 * n - 1);
            for (w, (r, v)) in w[at + 1..].chunks_exact_mut(2).zip(list) {
                w.copy_from_slice(&[0x2000 + r, v]);
            }
        };
        load(1, 1, 14, &mut { first });
        load(0x21, 1, 9, &mut { pages });
        load(0x41, 0, 1, &mut [(0xc8, power)].into_iter());
        w[0x44] = BATCH_END | (ver == 11) as u32;
    }

    /// Mette nell'anello l'invio `n`, o la preparazione del contesto col suo numero.
    fn request(&mut self, n: u64, setup: bool) -> Result<(), Error> {
        let (ver, len) = (self.stock.ver, if setup { SETUP } else { REQUEST });
        let w = &mut self.own.words()[RING * 1024..][self.tail / 4..][..len / 4];
        w.fill(0);
        let mut pen = Pen { w, n: 0, at: 0, rows: &mut [], row: 0 };
        // Dimentica ciò che sapeva della memoria. Scrivere serve a essere sicuri che sia successo: va
        // nella prima pagina del contesto, dove non guarda nessuno.
        pen.pc(STALL | FLUSH, 0, 0)?;
        pen.pc(STALL | CLEAR | WRITE | 1 << 21, 0x34 * 4, 0)?;
        if setup {
            pen.pc(STALL | FLUSH, 0, 0)?;
            let n = self.hw.model.context().count() as u32;
            pen.put(&[0x1100_0000 | (2 * n - 1)])?;
            for (r, v) in self.hw.model.context() {
                pen.put(&[r, v])?;
            }
            if ver < 11 {
                pen.put(&[0x780e_0000, 0])?;
            }
            pen.put(&[0x6904_0000 | if ver > 8 { 3 << 8 } else { 0 } | 2])?;
            // Tutti gli indirizzi partono da zero.
            let (mut s, m) = ([0; 22], self.stock.mocs[0]);
            let size = if ver == 8 { 16 } else if ver == 9 { 19 } else { 22 };
            for i in [1, 4, 6, 8, 10, 16, 19] {
                s[i] = m << 4 | 1;
            }
            s[0] = 0x6101_0000 | (size as u32 - 2);
            s[3] = m << 16;
            s[12..16].fill(0xffff_f001);
            pen.put(&s[..size])?;
            pen.pc(STALL | CLEAR & !(1 << 18) | FLUSH, 0, 0)?;
            pen.pc(STALL | FLUSH, 0, 0)?;
            let gate = if ver < 11 { 1 << 7 } else { 0 } | if ver == 8 { 1 << 6 } else { 0 };
            pen.put(&[0x7000_0007, 0, 0, (self.units.threads - 1) << 16 | 2 << 8 | gate, 0, 2 << 16 | CURBE, 0, 0, 0])?;
        } else {
            // La 8ª non sa fermarsi a metà di un lancio.
            if ver == 8 {
                pen.put(&[0x0400_0000])?;
            }
            pen.put(&[0x1880_0101, 4 * (SLOTS * ROWS + n as usize % SLOTS * SLOT) as u32, 0])?;
        }
        pen.pc(STALL | FLUSH | 1 << 18 | 1 << 12 | 1 | if ver == 11 { 1 << 28 } else { 0 }, 0, 0)?;
        pen.pc(STALL | WRITE | GLOBAL | 1 << 7, (self.at + 4 * COUNT as u32) as u64, n)?;
        pen.put(&[0x0400_0001, 0x0280_0000])?;
        self.hw.clean(self.own.at() + RING * PAGE as usize + self.tail, len);
        self.tail = (self.tail + len) % PAGE as usize;
        Ok(())
    }

    /// Avvisa la scheda che nell'anello c'è del nuovo, se ha già risposto all'avviso di prima.
    fn kick(&mut self) {
        if self.pending || self.told == self.tail || self.fresh && self.told > 0 {
            return;
        }
        (self.told, self.pending) = (self.tail, true);
        // SAFETY: la parola di TAIL nell'immagine del contesto.
        unsafe { write_volatile(self.status(REGS + 7), self.tail as u32) };
        self.hw.clean(self.status(REGS + 7) as usize, 4);
        fence(Ordering::SeqCst);
        let ver = self.stock.ver;
        // Valido, indirizzi a 48 bit, privilegi del kernel; da nuovo va caricato per forza.
        let low = self.at + (CONTEXT * PAGE as usize) as u32 | 1 | 3 << 3 | 1 << 8 | (self.fresh as u32) << 2 | if ver == 8 { 1 << 5 } else { 0 };
        let high = 1 << 5;
        let list: &[(u32, u32)] = if ver == 11 {
            &[(0x2518, 0), (0x251c, 0), (0x2510, low), (0x2514, high), (0x2550, 1)]
        } else {
            &[(0x2230, 0), (0x2230, 0), (0x2230, high), (0x2230, low)]
        };
        for &(at, v) in list {
            self.hw.io.w32(at, v);
        }
    }

    /// Legge gli eventi del motore: ha preso l'ultimo avviso, o ha finito tutto e salvato il contesto.
    fn listen(&mut self) {
        let (n, last) = self.events();
        self.hw.clean(self.status(last) as usize, 4);
        // SAFETY: parole della pagina di stato, che la scheda scrive quando vuole.
        let end = unsafe { read_volatile(self.status(last)) } as usize;
        while self.event != end && end < n {
            let i = (self.event + 1) % n;
            let at = self.status(EVENTS + 2 * i);
            self.hw.clean(at as usize, 8);
            // SAFETY: come sopra.
            let what = unsafe { read_volatile(at) };
            if what == !0 {
                break; // il numero è arrivato prima dell'evento
            }
            // SAFETY: come sopra; così si riconosce il prossimo.
            unsafe { write_volatile(at, !0) };
            self.hw.clean(at as usize, 8);
            self.event = i;
            if what & 3 != 0 {
                self.pending = false;
            } else if self.fresh {
                // Salvato: da ora c'è qualcosa da caricare.
                self.fresh = false;
                let at = self.status(REGS + 3);
                // SAFETY: l'immagine di un contesto fermo.
                unsafe { write_volatile(at, read_volatile(at) & !1 | 1 << 16) };
                self.hw.clean(at as usize, 4);
            }
        }
    }

    /// Rinuncia alla scheda: ferma il motore, che da qui in poi non tocca più la RAM.
    fn stop(&mut self) -> Error {
        self.hw.reset();
        self.lost = true;
        Error::Lost
    }

    fn speed(&mut self, fast: bool) {
        if self.fast != fast && self.speeds[1] != 0 {
            self.hw.io.w32(0xa008, self.speeds[fast as usize]);
        }
        self.fast = fast;
    }

    fn add(&mut self, a: Area) -> Result<Mem, Error> {
        let (va, n) = (a.va, a.pages());
        self.stock.mems.add(a).map(Mem).inspect_err(|_| self.pages.unmap(&mut self.hw.host, va - va % PAGE, n))
    }
}

impl<H: Host, R: Regs> Gpu for Intel<'_, H, R> {
    fn info(&self) -> &Info {
        &self.info
    }

    fn screens(&self) -> &[Screen] {
        self.shown.as_slice()
    }

    fn alloc(&mut self, bytes: u64, _: Heap) -> Result<Mem, Error> {
        let len = bytes.checked_next_multiple_of(4).filter(|n| (1..=MAX).contains(n)).ok_or(Error::NoSpace)?;
        let own = dma(&mut self.hw.host, len)?;
        let (cpu, bus) = (own.at(), own.bus);
        let made = self.pages.map(&mut self.hw.host, false, len.div_ceil(PAGE), |k| bus + k * PAGE | CACHED);
        match made.and_then(|va| self.add(Area { va, len, cpu: Some(cpu), own: None })) {
            Ok(m) => {
                self.stock.mems.get_mut(m.0)?.own = Some(own);
                Ok(m)
            }
            Err(e) => {
                self.hw.host.free(own);
                Err(e)
            }
        }
    }

    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        // Per la scheda i pezzi stanno in fila: solo il primo può cominciare in mezzo a una pagina, e
        // solo l'ultimo finirci.
        let page = PAGE as usize;
        let len = parts.iter().map(|p| p.len as u64).sum::<u64>();
        let inner = parts.windows(2).all(|p| (p[0].addr + p[0].len) % page == 0 && p[1].addr % page == 0);
        if !inner || len == 0 || len > MAX || parts.iter().any(|p| (p.addr | p.len) % 4 != 0) {
            return Err(Error::Range);
        }
        let skip = parts[0].addr % page;
        let mut list = Vec::with_capacity((skip as u64 + len).div_ceil(PAGE) as usize);
        for p in parts {
            let from = p.addr - p.addr % page;
            let bus = self.hw.host.bus(from, p.addr + p.len - from).ok_or(Error::Range)?;
            list.extend((0..(p.addr + p.len - from).div_ceil(page) as u64).map(|k| bus + k * PAGE | CACHED));
        }
        let va = self.pages.map(&mut self.hw.host, false, list.len() as u64, |k| list[k as usize])? + skip as u64;
        let whole = parts.windows(2).all(|p| p[0].addr + p[0].len == p[1].addr);
        self.add(Area { va, len, cpu: whole.then_some(parts[0].addr), own: None })
    }

    fn free(&mut self, m: Mem) -> Result<(), Error> {
        let a = self.stock.mems.take(m.0)?;
        self.pages.unmap(&mut self.hw.host, a.va - a.va % PAGE, a.pages());
        if let Some(own) = a.own {
            self.hw.host.free(own);
        }
        Ok(())
    }

    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let a = self.stock.mems.get(m.0).ok()?;
        // SAFETY: RAM nostra o importata, valida fino a `free`; il prestito tiene fermo il driver.
        Some(unsafe { from_raw_parts_mut(a.cpu? as *mut u8, a.len as usize) })
    }

    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        if self.stock.pipes.iter().count() == PIPES {
            return Err(Error::NoSpace);
        }
        let p = build(&mut self.hw, &mut self.pages, self.chip, code)?;
        self.stock.pipes.add(p).map(Pipe)
    }

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        let p = self.stock.pipes.take(p.0)?;
        self.pages.unmap(&mut self.hw.host, p.va, p.mem.len() as u64 / PAGE);
        self.hw.host.free(p.mem);
        Ok(())
    }

    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        if self.lost {
            return Err(Error::Lost);
        }
        if queue != 0 {
            return Err(Error::Unsupported);
        }
        if !self.lines.all(wait) || self.sent - self.done == SLOTS as u64 {
            return Err(Error::Busy);
        }
        let n = self.sent + 1;
        let slot = n as usize % SLOTS;
        let (rows, slots) = self.room.words().split_at_mut(SLOTS * ROWS);
        let (rows, w) = (&mut rows[slot * ROWS..][..ROWS], &mut slots[slot * SLOT..][..SLOT]);
        let at = 4 * (SLOTS * ROWS + slot * SLOT) as u32;
        let mut pen = Pen { w, n: 0, at, rows, row: 4 * (slot * ROWS) as u32 };
        for c in cmds {
            let s = &self.stock;
            c.check(|m| s.mems.get(m.0).map(|a| a.len), |p| s.pipes.get(p.0).map(|p| (p.block, p.bufs)))?;
            s.encode(&mut pen, c)?;
        }
        pen.put(&[BATCH_END, 0])?;
        let (used, states) = (4 * pen.n, 4 * pen.w.len());
        let base = self.room.at();
        self.hw.clean(base + 4 * slot * ROWS, 4 * ROWS);
        self.hw.clean(base + at as usize, used);
        self.hw.clean(base + at as usize + states, 4 * SLOT - states);
        self.request(n, false)?;
        if self.sent == self.done {
            self.since = self.hw.host.now_us();
        }
        self.sent = n;
        self.signals[slot] = Some(signal);
        self.speed(true);
        self.kick();
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        if self.lost {
            return Err(Error::Lost);
        }
        self.listen();
        let at = self.status(COUNT);
        self.hw.clean(at as usize, 8);
        // SAFETY: parola della pagina di stato, che la scheda scrive quando vuole.
        let done = unsafe { read_volatile(at as *const u64) }.min(self.sent);
        let now = self.hw.host.now_us();
        while self.done < done {
            self.done += 1;
            self.since = now;
            if self.done != self.guilty {
                self.hangs = 0;
            }
            if let Some(p) = self.signals[self.done as usize % SLOTS].take() {
                self.lines.signal(p);
            }
        }
        self.kick();
        let idle = now.saturating_sub(self.since);
        if self.done == self.sent {
            if idle > REST_US {
                self.speed(false);
            }
        } else if idle > LIMIT_US {
            self.hw.io.note(format_args!("ferma all'invio {}", self.done + 1));
            self.hw.tell();
            self.hangs += 1;
            if self.hangs == TRIES {
                return Err(self.stop());
            }
            (self.guilty, self.since) = (self.done + 1, now);
            self.start()?;
            return Err(Error::Program(haiku_gpu::Error::Budget));
        }
        Ok(())
    }
}
