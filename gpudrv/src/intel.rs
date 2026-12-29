//! Le GPU Intel dalla 7ª generazione grafica alla 12,5 dietro il contratto `hal` (docs/gpu-intel.md):
//! quelle dentro quasi tutti i processori Intel dal 2012 al 2025, dai Core di 3ª generazione ai Core Ultra
//! di 1ª serie, e le schede Arc A.
//!
//! Un motore solo, che calcola e copia, con un contesto e un anello di comandi. I comandi di un invio
//! stanno in uno slot; nell'anello va il salto allo slot e poi il numero dell'invio, che la scheda
//! scrive nella pagina di stato quando ha finito. Niente interruzioni: guarda `poll`. La memoria è la
//! RAM, vista così com'è; le Arc hanno anche la loro.
//!
//! La 7ª non ha contesti: l'anello sta nei registri, e l'unico spazio di indirizzi è la tabella globale.
//! La 12,5 ha un motore per chi calcola soltanto, e un modo suo di lanciare i programmi (`xe.rs`).
//!
//! Registri, comandi e ordine da i915 (Linux) e da Mesa (`src/intel`), Copyright © Intel Corporation,
//! licenza MIT. Mai provato su una scheda vera: `tests/intel.rs` ne imita una.

mod aux_ch;
mod chip;
mod pages;
mod screen;
mod sound;
mod xe;

use alloc::vec::Vec;
use core::fmt::Arguments;
use core::mem::take;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::{Class, Error, Info, Isa, Lines, Space, Work, ALIGN};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::{eu, Code, BUFS};

use crate::board::{dma, Board, Engine, Frame, Pen, Sheet, View, MAX, MEMS, PAGE, SLOTS};
use chip::{mask, Hw, Model, Units};
use pages::{Pages, LOCAL, OWN};
pub use screen::Panel;
pub use sound::sound;

const QUEUE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];
/// Parole di uno slot: i comandi dall'inizio, gli stati dalla fine.
const SLOT: usize = 8 << 10;
/// Parole delle tabelle dei buffer di uno slot: `BUFS` per lancio.
const ROWS: usize = 1 << 10;
/// Registri che un lancio può portare, pari: quelli uguali per tutti (5) e uno per thread. Ivy Bridge non
/// ne ha di uguali per tutti: ogni thread porta i suoi.
const CURBE: [u32; 2] = [70, 6 * 64];

/// Le nostre pagine nella tabella globale: quella di stato, e dopo 64 KB, perché la memoria di una Arc si
/// mostra solo a pezzi così, l'anello e il contesto (la sua prima pagina, poi i registri).
const RING: usize = 16;
const CONTEXT: usize = RING + 1;
const KEPT: usize = 32;
/// Parole della pagina di stato: eventi del motore e numero dell'ultimo invio finito.
const EVENTS: usize = 0x10;
const COUNT: usize = 0x40;
/// Parole dall'inizio dell'anello al contesto, e ai suoi registri.
const IMAGE: usize = (CONTEXT - RING) * 1024;
const REGS: usize = IMAGE + 1024;
/// Il pezzo del driver nella memoria di una Arc: anello, contesto, poi tabelle per 5 GB di RAM.
const BLOCK: usize = 10 << 20;
/// Byte di una richiesta nell'anello, e di quella che prepara il contesto.
const REQUEST: usize = 256;
const SETUP: usize = 1024;

/// Comandi di `PIPE_CONTROL`: aspettare, svuotare, dimenticare, scrivere.
const STALL: u32 = 1 << 20;
const FLUSH: u32 = 1 << 5;
const CLEAR: u32 = 1 << 18 | 1 << 11 | 1 << 10 | 1 << 4 | 1 << 3 | 1 << 2;
const WRITE: u32 = 1 << 14;
const CLOCK: u32 = 3 << 14;
const GLOBAL: u32 = 1 << 24;
const BATCH_END: u32 = 0x0500_0000;

/// Registri della scheda, dal primo del BAR 0. La seconda metà del BAR è la tabella globale.
pub trait Regs {
    fn r32(&self, at: u32) -> u32;
    fn w32(&mut self, at: u32, v: u32);
    /// Dove la CPU vede `len` byte della memoria della scheda (BAR 2) da `at`, se ci arriva.
    fn reach(&mut self, _at: u64, _len: usize) -> Option<usize> {
        None
    }
    /// Una riga nel registro di avvio.
    fn note(&self, line: Arguments);
}

/// Ciò che il kernel sa già della scheda.
#[derive(Clone, Copy)]
pub struct Card {
    /// Nome nel catalogo.
    pub name: &'static str,
    /// Il suo numero nella configurazione PCI.
    pub device: u16,
    /// Parola 0x50 della configurazione PCI.
    pub gmch: u32,
    /// Byte del BAR 0.
    pub bar: u32,
    /// Lo schermo acceso dal firmware, se passa da questa scheda.
    pub screen: Option<Frame>,
}

/// Un programma: dove sta e come si lancia (`k`, senza più il codice).
pub struct Prog {
    mem: Dma,
    va: u64,
    k: eu::Kernel,
}

/// Uno slot e le tabelle dei suoi buffer.
struct Ink<'a> {
    s: Sheet<'a>,
    rows: &'a mut [u32],
    row: u32,
    model: Model,
    units: Units,
}

impl<'a> Ink<'a> {
    fn pc(&mut self, flags: u32, at: u64, v: u64) -> Result<(), Error> {
        if self.model.ver == 7 {
            let to = if flags & CLOCK != 0 { GLOBAL } else { 0 };
            return self.s.put(&[0x7a00_0003, flags | to, at as u32, v as u32, (v >> 32) as u32]);
        }
        // Alla 12ª ciò che i programmi scrivono si svuota con un bit suo, che vale anche per
        // dimenticare le costanti (Wa_14010840176); alla 12,5 sono due.
        let (hdc, flags) = match self.model.ver {
            12 => (1 << 9, flags & !(1 << 3)),
            13 => (1 << 11 | 1 << 9, flags),
            _ => (0, flags),
        };
        self.s.put(&[0x7a00_0004 | hdc, flags, at as u32, (at >> 32) as u32, v as u32, (v >> 32) as u32])
    }

    /// Quanti thread insieme, e quanti registri portano. `alone`: le unità della 12ª, che lavorano a
    /// coppie, vanno ognuna per sé.
    fn front(&mut self, alone: bool) -> Result<(), Error> {
        self.pc(STALL | FLUSH, 0, 0)?;
        let (ver, curbe) = (self.model.ver, CURBE[self.model.ivy() as usize]);
        if ver == 13 {
            return self.s.put(&[0x7200_0004, 0, 0, self.units.threads << 16 | 2 << 14 | (alone as u32) << 6 | 1 << 3, 0, 0]);
        }
        let gate = (self.units.threads - 1) << 16 | ((ver < 11) as u32) << 7 | ((ver <= 8 || alone) as u32) << 6;
        if ver == 7 {
            return self.s.put(&[0x7000_0006, 0, gate | 1 << 2, 0, curbe, 0, 0, 0]);
        }
        self.s.put(&[0x7000_0007, 0, 0, gate | 2 << 8, 0, 2 << 16 | curbe, 0, 0, 0])
    }

    /// La tabella dei buffer di un lancio, e il suo indirizzo.
    fn row(&mut self) -> Result<(&'a mut [u32], u32), Error> {
        let (r, rest) = take(&mut self.rows).split_at_mut_checked(BUFS).ok_or(Error::NoSpace)?;
        self.rows = rest;
        self.row += 4 * BUFS as u32;
        Ok((r, self.row - 4 * BUFS as u32))
    }

    /// La descrizione di un buffer, a byte: il suo indirizzo.
    fn view(&mut self, b: View) -> Result<u32, Error> {
        let (seven, (s, to)) = (self.model.ver == 7, self.s.state(16)?);
        let Some(n) = (b.len as u32).checked_sub(1) else {
            s[0] = 7 << 29 | 0xd7 << 18 | if seven { 1 << 16 | 3 << 13 } else { 3 << 12 }; // vuoto
            return Ok(to as u32);
        };
        let (raw, mocs) = (4 << 29 | 0x1ff << 18 | 1 << 16, self.model.mocs()[b.shown as usize]);
        let (low, high) = (n & 0x7f | (n >> 7 & 0x3fff) << 16, n >> 21 << 21);
        if seven {
            s[..6].copy_from_slice(&[raw, b.va as u32, low, high, 0, mocs << 16]);
        } else {
            s[..4].copy_from_slice(&[raw | if self.model.ver == 13 { 3 } else { 1 } << 14, mocs << 24, low, high]);
            s[7..10].copy_from_slice(&[4 << 25 | 5 << 22 | 6 << 19 | 7 << 16, b.va as u32, (b.va >> 32) as u32]);
        }
        Ok(to as u32)
    }

    /// Tutti gli indirizzi partono da zero; quelli degli stati, sulla 7ª, da dove sono (`base`): ne vede solo i
    /// primi 64 KB.
    fn bases(&mut self, base: u32) -> Result<(), Error> {
        let (ver, m, mut s) = (self.model.ver, self.model.mocs()[0], [0; 22]);
        let size = [10, 16, 19, 0, 22, 22, 22][ver as usize - 7];
        if ver == 7 {
            let (at, max) = (m << 8 | 1, 0xffff_f001);
            s[1..10].copy_from_slice(&[at | m << 4, at | base, at | base, at, at, max, max, 0, max]);
        } else {
            for i in [1, 4, 6, 8, 10, 16, 19] {
                s[i] = m << 4 | 1;
            }
            s[3] = m << 16;
            s[12..16].fill(0xffff_f001);
        }
        s[0] = 0x6101_0000 | (size as u32 - 2);
        self.s.put(&s[..size])
    }
}

impl Pen<Prog> for Ink<'_> {
    /// Il primo giro fa i gruppi interi; se i fili non riempiono l'ultimo, ne fa un altro.
    fn launch(&mut self, p: &Prog, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error> {
        let (k, model) = (&p.k, self.model);
        if model.ver == 13 {
            return self.walk(p, args, bufs, threads);
        }
        let seven = model.ver == 7;
        let (full, rest, teams) = ((threads / k.width as u64) as u32, (threads % k.width as u64) as u32, k.threads());
        // Registri: quelli uguali per tutti, poi quelli di ogni thread; l'ultimo di un thread è il posto
        // delle sue corsie, due per parola.
        let (same, own) = if model.ivy() { (0, k.consts + 1) } else { (k.consts, 1) };
        let (w, regs) = self.s.state((8 * (same + own * teams)).next_multiple_of(16) as usize)?;
        let bytes = 4 * w.len() as u32;
        let fill = |w: &mut [u32]| w.iter_mut().zip(args).for_each(|(w, v)| *w = *v);
        let (all, each) = w.split_at_mut(8 * same as usize);
        fill(all);
        for (t, w) in (0..teams).zip(each.chunks_exact_mut(8 * own as usize)) {
            let (consts, lanes) = w.split_at_mut(8 * own as usize - 8);
            fill(consts);
            for (i, w) in (0u32..).zip(lanes) {
                let at = t * k.lanes + i * 2;
                *w = at | (at + 1) << 16;
            }
        }
        let (row, table) = self.row()?;
        for (r, b) in row.iter_mut().zip(bufs) {
            *r = self.view(*b)?;
        }
        let slm = match k.slm {
            0 => 0,
            b if model.ver <= 8 => b.max(4096) / 4096,
            b => b.ilog2() - 9,
        };
        let (d, desc) = self.s.state(8)?;
        // I numeri piccolissimi li decide il programma (la 7ª li azzera); alla 12ª un thread non si ferma
        // a metà.
        let how = 1 << 19 | ((model.ver == 12) as u32) << 20;
        let head = [p.va as u32, (p.va >> 32) as u32, if seven { 0 } else { how }, 0];
        let head = &head[..4 - seven as usize];
        d[..head.len()].copy_from_slice(head);
        d[head.len()..][..4].copy_from_slice(&[table, own << 16, teams | slm << 16 | (k.barrier as u32) << 21, same]);
        if k.alone {
            self.front(true)?;
        }
        self.s.put(&[0x7001_0002, 0, bytes, regs as u32, 0x7002_0002, 0, 32, desc as u32])?;
        let mut walk = |from: u32, to: u32, last: u32| {
            // Corsie accese dell'ultimo thread di ogni gruppo.
            let on = if last == 0 { !0 } else { (1 << last) - 1 };
            let how = k.lanes / 16 << 30 | (teams - 1);
            if seven {
                return self.s.put(&[0x7105_0009, 0, how, from, to, 0, 1, 0, 1, on, !0, 0x7004_0000, 0]);
            }
            self.s.put(&[0x7105_000d, 0, 0, 0, how, from, 0, to, 0, 0, 1, 0, 1, on, !0, 0x7004_0000, 0])
        };
        if full > 0 {
            walk(0, full, k.width % k.lanes)?;
        }
        if rest > 0 {
            walk(full, full + 1, rest)?;
        }
        if k.alone { self.front(false) } else { Ok(()) }
    }

    fn barrier(&mut self) -> Result<(), Error> {
        self.pc(STALL | FLUSH, 0, 0)
    }

    fn clock(&mut self, va: u64, _: &Prog) -> Result<(), Error> {
        self.pc(STALL | FLUSH, 0, 0)?;
        self.pc(STALL | CLOCK, va, 0)
    }
}

pub type Intel<'a, H, R> = Board<'a, Render<H, R>>;

/// Il motore di calcolo e disegno.
pub struct Render<H: Host, R: Regs> {
    hw: Hw<H, R>,
    units: Units,
    chip: eu::Chip,
    /// La pagina di stato; l'anello e il contesto; dove cominciano nella tabella globale.
    page: Dma,
    own: Dma,
    at: u32,
    /// Tabelle dei buffer, poi gli slot: l'inizio dello spazio della scheda, e dov'è.
    room: Dma,
    base: u32,
    pages: Pages,
    /// La memoria libera di una Arc, e dove la vede.
    free: Space<MEMS>,
    from: u64,
    /// Fine dei comandi nell'anello, e fin dove lo sa la scheda; l'ultimo invio, allo stesso modo.
    tail: usize,
    told: usize,
    asked: u64,
    known: u64,
    /// La scheda non ha ancora risposto all'ultimo avviso.
    pending: bool,
    /// Il contesto non è ancora mai stato salvato: fino ad allora si aspetta.
    fresh: bool,
    /// Ultimo evento letto.
    event: usize,
    /// Frequenza bassa e alta, e quale si è chiesta.
    speeds: [u32; 2],
    fast: bool,
    /// Le nostre voci della tabella globale, mentre il computer dorme.
    kept: Vec<u32>,
}

impl<'a, H: Host, R: Regs> Intel<'a, H, R> {
    /// Accende la scheda. Se non va, la sua memoria resta persa: potrebbe ancora usarla.
    pub fn new(host: H, io: R, lines: &'a Lines, card: Card) -> Result<Self, Error> {
        let model = Model::find(card.name).ok_or(Error::Unsupported)?.chip(card.device);
        let (seven, table) = (model.ver == 7, card.bar / 2);
        let mut hw = Hw { host, io, model, table };
        hw.wake()?;
        let units = hw.units();
        // La tabella globale: in cima, lontano dallo schermo del firmware.
        let top = model.globals(card.gmch).min(table / if seven { 4 } else { 8 });
        if units.eus == 0 || top < 1024 {
            return Err(Error::Unsupported);
        }
        let at = top - 64;
        // La 7ª ci mette tutto, dopo ciò che la CPU vede dalla finestra del firmware (256 MB).
        let end = card.screen.map_or(0, |f| f.at + f.pitch as u64 * f.h as u64);
        let base = if seven { end.max(256 << 20).next_multiple_of(PAGE) } else { 0 };
        // Una Arc tiene nella sua memoria anello, contesto e tabelle; la pagina di stato, che la CPU legge di
        // continuo, resta nella RAM.
        let mut block = if model.card() { Some(hw.memory(end, BLOCK).ok_or(Error::Unsupported)?) } else { None };
        let (page, len) = (dma(&mut hw.host, PAGE)?, if seven { PAGE as usize } else { KEPT * PAGE as usize });
        let own = match &mut block {
            Some((_, b)) => b.cut(len).ok_or(Error::NoSpace)?,
            None => dma(&mut hw.host, len as u64)?,
        };
        let (last, shelf) = block.map_or((0, None), |(last, b)| (last, Some(b)));
        let from = own.bus + BLOCK as u64;
        let mut pages = Pages::new(&mut hw, base, at as u64 * PAGE, shelf).ok_or(Error::NoSpace)?;
        let warm = model.cached();
        for i in if seven { (base / PAGE) as u32 } else { at }..top {
            hw.put(i, match i.wrapping_sub(at) as usize {
                0 => page.bus | warm,
                k if (RING..RING + len / PAGE as usize).contains(&k) => own.bus + (k - RING) as u64 * PAGE | warm | if model.card() { LOCAL } else { 0 },
                _ => pages.blank(model),
            });
        }
        hw.flush();
        let room = dma(&mut hw.host, 4 * (SLOTS * (ROWS + SLOT)) as u64)?;
        pages.set(&mut hw, base, room.len() as u64 / PAGE, |k| room.bus + k * PAGE | warm)?;
        if model.card() {
            pages.show(&mut hw, own.bus..from, end.max(last))?;
        }
        let screen = match card.screen {
            Some(f) if f.at % 4 == 0 && f.pitch % 4 == 0 && (model.ver == 13 || end <= at as u64 * PAGE) => {
                hw.plain();
                // Dalla 12,5 la finestra del firmware è la memoria com'è, e non passa dalla tabella globale.
                let first = f.at / PAGE;
                let list: Vec<u64> = (first..end.div_ceil(PAGE)).map(|i| if model.ver == 13 { i * PAGE | LOCAL } else { hw.entry(i as u32) } | model.bare()).collect();
                let va = if model.card() { OWN + f.at } else { pages.map(&mut hw, false, list.len() as u64, |k| list[k as usize])? + f.at % PAGE };
                Some((va, f))
            }
            _ => None,
        };
        let local = last.saturating_sub(from);
        let info = Info {
            name: card.name,
            class: if model.card() { Class::Discrete } else { Class::Integrated },
            isa: Isa::Eu,
            units: units.eus as u16,
            local,
            shared: MAX,
            queues: &QUEUE,
            waits: false,
            tick_ps: hw.tick_ps(),
            video: &[],
        };
        let chip = eu::Chip { ver: model.ver, ivy: model.ivy(), ultra: model.ultra(), mul32: model.mul32(), threads: units.group, lanes: 16 };
        let speeds = hw.speeds();
        let at = at * PAGE as u32;
        let engine = Render { hw, units, chip, page, own, at, room, base: base as u32, pages, free: Space::new(local), from: OWN + from, tail: 0, told: 0, asked: 0, known: 0, pending: false, fresh: true, event: 0, speeds, fast: false, kept: Vec::new() };
        Board::power(engine, lines, info, screen)
    }
}

impl<H: Host, R: Regs> Render<H, R> {
    /// I registri che tengono le nostre voci della tabella globale: la 7ª ci mette tutto.
    fn mine(&self) -> impl Iterator<Item = u32> + use<H, R> {
        let (from, size) = if self.hw.model.ver == 7 { (self.base, 4) } else { (self.at, 8) };
        let (page, end) = (PAGE as u32, self.at / PAGE as u32 + 64);
        (self.hw.table + from / page * size..self.hw.table + end * size).step_by(4)
    }

    fn status(&self, i: usize) -> *mut u32 {
        (self.page.at() + 4 * i) as *mut u32
    }

    /// Una parola dei registri nell'immagine del contesto.
    fn image(&self, i: usize) -> *mut u32 {
        (self.own.at() + 4 * (REGS + i)) as *mut u32
    }

    /// L'ultimo invio finito.
    fn count(&self) -> u64 {
        let at = self.status(COUNT);
        self.hw.clean(at as usize, 8);
        // SAFETY: parola della pagina di stato, che la scheda scrive quando vuole.
        unsafe { read_volatile(at as *const u64) }
    }

    /// Eventi che la scheda tiene, e dove scrive il numero dell'ultimo.
    fn events(&self) -> (usize, usize) {
        if self.hw.model.ver > 9 { (12, 0x2f) } else { (6, 0x1f) }
    }

    /// L'immagine di un contesto mai usato: dove sta l'anello, le tabelle delle pagine, quante unità.
    fn context(&mut self) {
        let (ring, root, power, ver) = (self.at + (RING * PAGE as usize) as u32, self.pages.root(), self.units.power, self.hw.model.ver);
        let engine = self.hw.own(0x2000);
        // Non cambia contesto da sola; la prima volta non c'è niente da caricare.
        let control = 1 << 19 | 1 << 3 | 1 << 16 | 1 | if ver < 11 { (1 << 1 | 1 << 2) << 16 } else { 0 };
        let first = [(0x244, control), (0x34, 0), (0x30, 0), (0x38, ring), (0x3c, 1), (0x168, 0), (0x140, 0), (0x110, 1 << 5)];
        let more: &[u32] = match ver {
            13 => &[0x1c0, 0x1c4, 0x1c8, 0x180, 0x2b4, 0x120, 0x124],
            12 => &[0x1c0, 0x1c4, 0x1c8, 0x180, 0x2b4],
            _ => &[0x11c, 0x114, 0x118, 0x1c0, 0x1c4, 0x1c8],
        };
        let first = first.into_iter().chain(more.iter().map(|r| (*r, 0)));
        let pages = [0x3a8, 0x28c, 0x288, 0x284, 0x280, 0x27c, 0x278].map(|r| (r, 0)).into_iter().chain([(0x274, (root >> 32) as u32), (0x270, root as u32)]);
        self.own.words()[IMAGE..].fill(0);
        let w = &mut self.own.words()[REGS..];
        let mut load = |at: usize, posted: u32, n: u32, list: &mut dyn Iterator<Item = (u32, u32)>| {
            // Dalla 11ª il motore somma da sé il suo primo registro.
            w[at] = 0x1100_0000 | ((ver > 9) as u32) << 19 | posted << 12 | (2 * n - 1);
            for (w, (r, v)) in w[at + 1..].chunks_exact_mut(2).zip(list) {
                w.copy_from_slice(&[engine + r, v]);
            }
        };
        load(1, 1, 8 + more.len() as u32, &mut { first });
        load(0x21, 1, 9, &mut { pages });
        if ver == 13 {
            w[0x34] = BATCH_END | 1;
            return;
        }
        load(0x41, 0, 1, &mut [(0xc8, power)].into_iter());
        w[0x44] = BATCH_END | (ver > 9) as u32;
    }

    /// Mette nell'anello l'invio `n`, o la preparazione del contesto col numero di uno già finito.
    fn request(&mut self, n: u64, setup: bool) -> Result<(), Error> {
        let (model, len) = (self.hw.model, if setup { SETUP } else { REQUEST });
        let ver = model.ver;
        let w = &mut self.own.words()[self.tail / 4..][..len / 4];
        w.fill(0);
        let mut pen = Ink { s: Sheet::new(w, 0), rows: &mut [], row: 0, model, units: self.units };
        if ver == 12 {
            // Dopo un riposo non si fida delle istruzioni e degli stati che ricorda (Wa_18022495364).
            pen.s.put(&[0x1100_0001, 0x20d8, mask(0, 1 << 6)])?;
        }
        // Dimentica ciò che sapeva della memoria, anche i registri portati dai lanci di prima (bit 4: la 9ª
        // prima ne vuole uno vuoto). Scrivere serve a essere sicuri che sia successo: va nella prima
        // pagina del contesto (la 7ª: di stato), dove non guarda nessuno.
        if ver == 9 {
            pen.pc(0, 0, 0)?;
        }
        if ver < 13 {
            pen.pc(STALL | FLUSH, 0, 0)?;
        }
        // Dalla 11ª anche i comandi; la 12ª li legge in anticipo, e intanto non deve. Chi calcola soltanto non ha le
        // cache di chi disegna, e non le vuole sentire nominare.
        let clear = CLEAR & !(((ver == 13) as u32) << 4) | ((ver > 9) as u32) << 29;
        if ver > 11 {
            pen.s.put(&[0x0280_0101])?;
        }
        let (how, at) = if ver == 7 { (0, self.at) } else { (1 << 21, 0) };
        pen.pc(STALL | clear | WRITE | how, (at + 0x34 * 4) as u64, 0)?;
        if ver > 11 {
            pen.s.put(&[0x0280_0100])?;
        }
        if setup {
            pen.pc(STALL | FLUSH, 0, 0)?;
            pen.s.put(&[0x1100_0000 | (2 * model.context().count() as u32 - 1)])?;
            for (r, v) in model.context() {
                pen.s.put(&[r, v])?;
            }
            if ver > 7 && ver < 11 {
                pen.s.put(&[0x780e_0000, 0])?;
            }
            // Per calcolare (2) e non per disegnare (0); la 12ª vuole gli indirizzi prima (Wa_1607854226).
            let mode = |m: u32| 0x6904_0000 | if ver == 12 { 0x1310 } else if ver > 8 { 0x300 } else { 0 } | m;
            pen.s.put(&[mode(if ver == 12 { 0 } else { 2 })])?;
            pen.bases(self.base)?;
            pen.pc(STALL | FLUSH, 0, 0)?;
            pen.pc(STALL | CLEAR & !(1 << 18 | 1 << 4) | FLUSH, 0, 0)?;
            if ver == 12 {
                pen.pc(STALL | FLUSH | 1 << 13 | 1 << 12 | 1, 0, 0)?;
                pen.s.put(&[mode(2)])?;
            }
            pen.front(false)?;
        } else {
            // La 8ª non sa fermarsi a metà di un lancio.
            if ver == 8 {
                pen.s.put(&[0x0400_0000])?;
            }
            let at = self.base + 4 * (SLOTS * ROWS + n as usize % SLOTS * SLOT) as u32;
            let jump = if ver == 7 { [0x1880_0000, at, 0] } else { [0x1880_0101, at, 0] };
            pen.s.put(&jump)?;
        }
        // Le cache del disegno, che alla 12ª non si toccano mentre calcola (Wa_1606932921), e dalla 8ª alla 12ª
        // anche ciò che ricorda delle tabelle.
        let paint = match ver {
            13 => 1 << 7,
            12 => 1 << 18,
            11 => 1 << 28 | 1 << 18 | 1 << 12 | 1,
            7 => 1 << 12 | 1,
            _ => 1 << 18 | 1 << 12 | 1,
        };
        if ver == 13 {
            // Prima, uno finto (Wa_14016712196).
            pen.s.put(&[0x7a00_0004, 1, 0, 0, 0, 0])?;
        }
        let (end, at) = (STALL | WRITE | GLOBAL | 1 << 7, (self.at + 4 * COUNT as u32) as u64);
        if ver == 7 {
            // Tutto in uno: scrive il numero quando ha finito di svuotare.
            pen.pc(end | FLUSH | paint, at, n)?;
        } else {
            pen.pc(STALL | FLUSH | paint, 0, 0)?;
            pen.pc(end, at, n)?;
            pen.s.put(&[0x0400_0001, 0x0280_0000])?;
        }
        self.hw.clean(self.own.at() + self.tail, len);
        (self.tail, self.asked) = ((self.tail + len) % PAGE as usize, n);
        Ok(())
    }

    /// Avvisa la scheda che nell'anello c'è del nuovo, se ha già risposto all'avviso di prima.
    fn kick(&mut self) {
        if self.pending || self.told == self.tail || self.fresh && self.told > 0 {
            return;
        }
        let ver = self.hw.model.ver;
        (self.told, self.known, self.pending) = (self.tail, self.asked, ver > 7);
        if ver == 7 {
            fence(Ordering::SeqCst);
            return self.hw.io.w32(0x2030, self.tail as u32);
        }
        // SAFETY: la parola di TAIL nell'immagine del contesto.
        unsafe { write_volatile(self.image(7), self.tail as u32) };
        self.hw.clean(self.image(7) as usize, 4);
        fence(Ordering::SeqCst);
        if ver == 13 {
            // Una lettura non passa avanti a ciò che è stato scritto nella memoria della scheda.
            self.hw.io.r32(self.hw.own(0x2080));
        }
        // Valido, indirizzi a 48 bit, privilegi del kernel; da nuovo va caricato per forza.
        let low = self.at + (CONTEXT * PAGE as usize) as u32 | 1 | 3 << 3 | 1 << 8 | (self.fresh as u32) << 2 | if ver == 8 { 1 << 5 } else { 0 };
        // Il numero del contesto, che non può essere zero.
        let high = if ver == 13 { 1 << 7 } else { 1 << 5 };
        let list: &[(u32, u32)] = if ver > 9 {
            &[(0x2518, 0), (0x251c, 0), (0x2510, low), (0x2514, high), (0x2550, 1)]
        } else {
            &[(0x2230, 0), (0x2230, 0), (0x2230, high), (0x2230, low)]
        };
        for &(at, v) in list {
            self.hw.io.w32(self.hw.own(at), v);
        }
    }

    /// Legge gli eventi del motore: ha preso l'ultimo avviso, o ha finito tutto e salvato il contesto.
    fn listen(&mut self) {
        if self.hw.model.ver == 7 {
            return;
        }
        if self.hw.model.ver == 13 {
            // Senza eventi: ha finito ciò che sapeva quando lo scrive e non ha più niente in lista. Se la lista non
            // lo dicesse mai, si va avanti lo stesso.
            if self.pending && self.count() >= self.known {
                let at = self.hw.own(0x2234);
                self.hw.until(1_000, |r| r.r32(at) & 1 << 7 == 0);
                self.pending = false;
            }
            return;
        }
        let (n, last) = self.events();
        self.hw.clean(self.status(last) as usize, 4);
        // SAFETY: parole della pagina di stato, che la scheda scrive quando vuole.
        let end = unsafe { read_volatile(self.status(last)) } as usize;
        while self.event != end && end < n {
            let i = (self.event + 1) % n;
            let at = self.status(EVENTS + 2 * i) as *mut u64;
            let read = || {
                self.hw.clean(at as usize, 8);
                // SAFETY: come sopra.
                unsafe { read_volatile(at) }
            };
            // Il numero può arrivare prima dell'evento, che alla 12ª a volte si perde per strada: allora
            // lo si chiede alla scheda.
            let what = if self.hw.until(10, |_| read() != !0) { read() } else {
                let r = if i < 6 { 0x2370 } else { 0x2390 } + 8 * i as u32;
                self.hw.io.r32(r) as u64 | (self.hw.io.r32(r + 4) as u64) << 32
            };
            // SAFETY: come sopra; così si riconosce il prossimo.
            unsafe { write_volatile(at, !0) };
            self.hw.clean(at as usize, 8);
            self.event = i;
            // La 12ª dice da chi viene: da nessuno (tutti uno), o da chi c'era ma con una lista nuova.
            let taken = if self.hw.model.ver == 12 { what & 1 != 0 || what >> 47 & 0x7ff == 0x7ff } else { what & 3 != 0 };
            if taken {
                self.pending = false;
                // Un attimo prima del prossimo avviso, come i915.
                self.hw.io.r32(0x23a0);
            } else if self.fresh {
                // Salvato: da ora c'è qualcosa da caricare.
                self.fresh = false;
                let at = self.image(3);
                // SAFETY: l'immagine di un contesto fermo.
                unsafe { write_volatile(at, read_volatile(at) & !1 | 1 << 16) };
                self.hw.clean(at as usize, 4);
            }
        }
    }
}

impl<H: Host, R: Regs> Engine for Render<H, R> {
    type Host = H;
    type Prog = Prog;

    fn host(&mut self) -> &mut H {
        &mut self.hw.host
    }

    fn map(&mut self, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        let warm = self.hw.model.cached();
        self.pages.map(&mut self.hw, false, n, |k| bus(k) | warm)
    }

    fn unmap(&mut self, va: u64, n: u64) {
        self.pages.unmap(&mut self.hw, va, n)
    }

    fn local(&mut self, len: u64) -> Result<u64, Error> {
        self.free.alloc(len, ALIGN).map(|at| self.from + at).ok_or(Error::NoSpace)
    }

    fn free(&mut self, va: u64) {
        self.free.free(va - self.from)
    }

    fn build(&mut self, code: Code<'_>) -> Result<Prog, Error> {
        let mut k = eu::emit(code, self.chip).map_err(Error::Program)?;
        let text = take(&mut k.code);
        let mut mem = dma(&mut self.hw.host, 16 * text.len() as u64)?;
        for (w, i) in mem.words().chunks_exact_mut(4).zip(text) {
            w.copy_from_slice(&[0, 32, 64, 96].map(|s| (i >> s) as u32));
        }
        self.hw.clean(mem.at(), mem.len());
        let (bus, warm) = (mem.bus, self.hw.model.cached());
        match self.pages.map(&mut self.hw, true, mem.len() as u64 / PAGE, |k| bus + k * PAGE | warm) {
            Ok(va) => Ok(Prog { mem, va, k }),
            Err(e) => {
                self.hw.host.free(mem);
                Err(e)
            }
        }
    }

    fn discard(&mut self, p: Prog) {
        self.pages.unmap(&mut self.hw, p.va, p.mem.len() as u64 / PAGE);
        self.hw.host.free(p.mem);
    }

    /// Un contesto nuovo, o l'anello della 7ª, e la sua preparazione come prima richiesta.
    fn reset(&mut self, done: u64) -> Result<(), Error> {
        if !self.hw.reset() {
            return Err(Error::Lost);
        }
        self.hw.wake()?;
        self.hw.prepare(&self.units, self.at);
        let (seven, plain) = (self.hw.model.ver == 7, self.hw.model.ver == 13);
        // Gli eventi ricominciano dal primo posto. Due volte, come i915: la 11ª se ne dimentica.
        let (n, last) = self.events();
        for _ in 0..if seven || plain { 0 } else { 2 } {
            self.hw.io.w32(0x23a0, 0xffff << 16 | (n as u32 - 1) << 8 | (n as u32 - 1));
            self.hw.io.r32(0x23a0);
            let w = self.page.words();
            w[EVENTS..EVENTS + 2 * n].fill(!0);
            w[last] = n as u32 - 1;
        }
        // Chi sembrava fermo può aver finito proprio adesso.
        self.page.words()[COUNT..COUNT + 2].copy_from_slice(&[done as u32, (done >> 32) as u32]);
        self.event = n - 1;
        if !seven {
            self.context();
        } else if !self.hw.start(self.at, self.at + (RING * PAGE as usize) as u32) {
            return Err(Error::Lost);
        }
        self.hw.clean(self.page.at(), self.page.len());
        self.hw.clean(self.own.at(), self.own.len());
        (self.tail, self.told, self.pending, self.fresh, self.fast) = (0, 0, false, !(seven || plain), false);
        // La 12,5 si prepara da capo a ogni invio.
        if plain { Ok(()) } else { self.request(done, true) }
    }

    fn write(&mut self, n: u64, f: &mut dyn FnMut(&mut dyn Pen<Prog>) -> Result<(), Error>) -> Result<(), Error> {
        let slot = n as usize % SLOTS;
        let (rows, slots) = self.room.words().split_at_mut(SLOTS * ROWS);
        let (rows, w) = (&mut rows[slot * ROWS..][..ROWS], &mut slots[slot * SLOT..][..SLOT]);
        let at = 4 * (SLOTS * ROWS + slot * SLOT);
        let mut pen = Ink { s: Sheet::new(w, at as u64), rows, row: 4 * (slot * ROWS) as u32, model: self.hw.model, units: self.units };
        if self.hw.model.ver == 13 {
            pen.begin()?;
        }
        f(&mut pen)?;
        pen.s.put(&[BATCH_END, 0])?;
        let (used, states) = (4 * pen.s.n, 4 * pen.s.end());
        let base = self.room.at();
        self.hw.clean(base + 4 * slot * ROWS, 4 * ROWS);
        self.hw.clean(base + at, used);
        self.hw.clean(base + at + states, 4 * SLOT - states);
        Ok(())
    }

    fn send(&mut self, n: u64) -> Result<(), Error> {
        self.request(n, false)?;
        self.kick();
        Ok(())
    }

    fn done(&mut self) -> u64 {
        self.listen();
        self.kick();
        self.count()
    }

    fn stop(&mut self) {
        self.hw.reset();
    }

    fn sleep(&mut self) {
        self.kept = self.mine().map(|at| self.hw.io.r32(at)).collect();
    }

    fn wake(&mut self) -> Result<(), Error> {
        if self.hw.model.card() {
            return Err(Error::Lost); // la sua memoria si è spenta
        }
        self.hw.wake()?;
        for (at, v) in self.mine().zip(take(&mut self.kept)) {
            self.hw.io.w32(at, v);
        }
        self.hw.flush();
        Ok(())
    }

    fn speed(&mut self, fast: bool) {
        if self.fast != fast && self.speeds[1] != 0 {
            self.hw.io.w32(0xa008, self.speeds[fast as usize]);
        }
        self.fast = fast;
    }

    fn tell(&mut self, n: u64) {
        self.hw.io.note(format_args!("ferma all'invio {n}"));
        self.hw.tell();
    }
}
