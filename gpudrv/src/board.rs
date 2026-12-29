//! Ciò che le schede vere fanno tutte allo stesso modo, dietro il contratto `hal`: memorie e programmi,
//! copie e riempimenti coi programmi nostri, la fila degli invii, la ripartenza quando uno non finisce.
//! Ciò che cambia da una famiglia all'altra sta in un `Engine`.

use alloc::vec::Vec;
use core::cell::Cell;
use core::mem::take;
use core::slice::from_raw_parts_mut;

use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Info, Lines, Mem, Part, Pipe, Point, Screen, Slab, Span};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::{kernels, Code, Program, BUFS, PARAMS};

pub const PAGE: u64 = 4096;
pub const MEMS: usize = 128;
pub const PIPES: usize = 64;
/// Byte di una memoria, al massimo.
pub const MAX: u64 = 1 << 30;
/// Invii in volo: l'invio `n` sta nello slot `n % SLOTS`.
pub const SLOTS: usize = 8;

/// Un invio fermo da più di così gira senza fine.
const LIMIT_US: u64 = 5_000_000;
/// Volte di fila che si riparte prima di rinunciare.
const TRIES: u32 = 3;
/// Senza lavoro da così tanto, la scheda riposa.
const REST_US: u64 = 100_000;

/// Un'immagine a 32 bit (B, G, R, X) che la scheda sta mostrando.
#[derive(Clone, Copy)]
pub struct Frame {
    /// Il suo indirizzo, contato dall'inizio della finestra della scheda sulla memoria.
    pub at: u64,
    pub pitch: u32,
    pub w: u16,
    pub h: u16,
}

/// Un buffer di un lancio.
#[derive(Clone, Copy, Default)]
pub struct View {
    pub va: u64,
    pub len: u64,
    /// Lo legge lo schermo, che guarda solo la memoria.
    pub shown: bool,
}

/// Scrive i comandi di un invio.
pub trait Pen<P> {
    /// `threads` è multiplo del blocco, mai zero. `args`: primo filo, primo blocco, parametri.
    fn launch(&mut self, p: &P, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error>;
    /// Ciò che i lanci prima hanno scritto è pronto per quelli dopo.
    fn barrier(&mut self) -> Result<(), Error>;
    /// Scrive l'orologio quando i lanci prima sono finiti. `copy` copia 16 byte per filo: serve a chi può
    /// scriverlo solo altrove.
    fn clock(&mut self, va: u64, copy: &P) -> Result<(), Error>;
}

/// Uno slot: i comandi dall'inizio, i dati dei lanci dalla fine.
pub struct Sheet<'a> {
    w: &'a mut [u32],
    /// Parole di comandi.
    pub n: usize,
    /// Dove comincia per la scheda.
    at: u64,
}

impl<'a> Sheet<'a> {
    pub fn new(w: &'a mut [u32], at: u64) -> Self {
        Sheet { w, n: 0, at }
    }

    pub fn put(&mut self, v: &[u32]) -> Result<(), Error> {
        self.w.get_mut(self.n..self.n + v.len()).ok_or(Error::NoSpace)?.copy_from_slice(v);
        self.n += v.len();
        Ok(())
    }

    /// `n` parole a zero, a un multiplo di 64 byte, e il loro indirizzo.
    pub fn state(&mut self, n: usize) -> Result<(&'a mut [u32], u64), Error> {
        let at = self.w.len().checked_sub(n).map(|a| a & !15).filter(|&a| a >= self.n).ok_or(Error::NoSpace)?;
        let (w, s) = take(&mut self.w).split_at_mut(at);
        self.w = w;
        s.fill(0);
        Ok((s, self.at + 4 * at as u64))
    }

    /// Prima parola dei dati.
    pub fn end(&self) -> usize {
        self.w.len()
    }
}

/// Il motore di una famiglia.
pub trait Engine {
    type Host: Host;
    type Prog;

    fn host(&mut self) -> &mut Self::Host;

    /// Mostra alla scheda `n` pagine di RAM in fila: `bus` dice dove sta ognuna.
    fn map(&mut self, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error>;
    fn unmap(&mut self, va: u64, n: u64);

    /// Memoria della scheda, coi resti di chi c'era prima. Solo se `Info::local` non è zero.
    fn local(&mut self, _len: u64) -> Result<u64, Error> {
        Err(Error::Unsupported)
    }
    fn free(&mut self, _va: u64) {}

    /// Traduce un programma. Ne tiene `PIPES`, più i tre del driver; poi `NoSpace`.
    fn build(&mut self, code: Code<'_>) -> Result<Self::Prog, Error>;
    fn discard(&mut self, p: Self::Prog);

    /// Accende il motore, o lo ferma e lo riaccende: gli invii già dati sono dimenticati. L'ultimo
    /// finito è `done`.
    fn reset(&mut self, done: u64) -> Result<(), Error>;
    /// Scrive i comandi dell'invio `n` nel suo slot.
    fn write(&mut self, n: u64, f: &mut dyn FnMut(&mut dyn Pen<Self::Prog>) -> Result<(), Error>) -> Result<(), Error>;
    /// Dà alla scheda l'invio `n`, già scritto: comincia quando quello prima è finito.
    fn send(&mut self, n: u64) -> Result<(), Error>;
    /// L'ultimo invio finito.
    fn done(&mut self) -> u64;

    /// Ferma tutto: da qui in poi la scheda non tocca più la RAM.
    fn stop(&mut self);
    /// Dopo `stop` e prima di S3: mette in RAM ciò che la scheda dimenticherà.
    fn sleep(&mut self) {}
    /// Dopo S3 rimette ciò che c'era, motore escluso: lo accende `reset`. Chi non lo sa fare è persa.
    fn wake(&mut self) -> Result<(), Error> {
        Err(Error::Lost)
    }
    /// Vero = arriva lavoro; falso = non ce n'è da un po'.
    fn speed(&mut self, _fast: bool) {}
    /// Dice nel registro di avvio che la scheda è ferma all'invio `n`.
    fn tell(&mut self, n: u64);
}

enum Place {
    /// RAM: dove la vede la CPU, se è tutta in fila, e chi la deve ridare.
    Ram(Option<usize>, Option<Dma>),
    /// Memoria della scheda, e l'invio che la azzera; zero = ha ancora i resti di un'altra app.
    Local(Cell<u64>),
}

struct Area {
    va: u64,
    len: u64,
    place: Place,
}

/// Un programma tradotto, coi suoi fili per blocco e i suoi buffer.
struct Ready<P> {
    prog: P,
    block: u32,
    bufs: usize,
}

/// Ciò che i comandi possono nominare.
struct Stock<P> {
    mems: Slab<Area, MEMS>,
    pipes: Slab<Ready<P>, PIPES>,
    fill: Ready<P>,
    copy: Ready<P>,
    rect: Ready<P>,
    /// Lo schermo: dove lo vede la scheda.
    screen: Option<(u64, Frame)>,
}

impl<P> Stock<P> {
    /// Un tratto di memoria per l'invio `n`. `over`: il comando lo riscrive tutto.
    fn view(&self, pen: &mut dyn Pen<P>, n: u64, s: Span, over: bool) -> Result<View, Error> {
        let a = self.mems.get(s.mem.0)?;
        match &a.place {
            Place::Local(by) if by.get() == 0 => {
                by.set(n);
                if !over || s.len < a.len {
                    self.zero(pen, a)?;
                }
            }
            _ => {}
        }
        Ok(View { va: a.va + s.off, len: s.len, shown: false })
    }

    fn zero(&self, pen: &mut dyn Pen<P>, a: &Area) -> Result<(), Error> {
        self.fill(pen, View { va: a.va, len: a.len, shown: false }, 0)?;
        pen.barrier()
    }

    fn fill(&self, pen: &mut dyn Pen<P>, dst: View, value: u32) -> Result<(), Error> {
        let n = (dst.len / 4) as u32;
        self.launch(pen, &self.fill, &[value, 0, n], &[dst], 0, n.div_ceil(4))
    }

    fn rows(&self, pen: &mut dyn Pen<P>, (src, sp): (View, u32), (dst, dp): (View, u32), line: u32, rows: u32) -> Result<(), Error> {
        self.launch(pen, &self.rect, &[line / 4, line / 4 * rows, sp / 4, 0, dp / 4, 0], &[src, dst], 0, line / 4 * rows)
    }

    fn launch(&self, pen: &mut dyn Pen<P>, p: &Ready<P>, params: &[u32], bufs: &[View], first: u32, threads: u32) -> Result<(), Error> {
        let mut args = [0; 2 + PARAMS];
        args[..2].copy_from_slice(&[first, first / p.block]);
        args[2..][..params.len()].copy_from_slice(params);
        match (threads as u64).next_multiple_of(p.block as u64) {
            0 => Ok(()),
            n => pen.launch(&p.prog, &args[..2 + params.len()], &bufs[..p.bufs], n),
        }
    }

    /// Un comando già controllato.
    fn encode(&self, pen: &mut dyn Pen<P>, n: u64, c: &Cmd<'_>) -> Result<(), Error> {
        match *c {
            Cmd::Copy { src, dst } => {
                let v = [self.view(pen, n, src, false)?, self.view(pen, n, dst, true)?];
                self.launch(pen, &self.copy, &[], &v, 0, src.len.div_ceil(16) as u32)
            }
            Cmd::Fill { dst, value } => {
                let v = self.view(pen, n, dst, true)?;
                self.fill(pen, v, value)
            }
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                let v = [self.view(pen, n, src, false)?, self.view(pen, n, dst, false)?];
                self.rows(pen, (v[0], sp), (v[1], dp), line, rows)
            }
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                let p = self.pipes.get(pipe.0)?;
                let mut v = [View::default(); BUFS];
                for (v, b) in v.iter_mut().zip(bufs) {
                    *v = self.view(pen, n, *b, false)?;
                }
                self.launch(pen, p, params, &v, first, threads)
            }
            Cmd::DispatchUpTo { .. } => self.encode(pen, n, &c.plain()),
            Cmd::Barrier { .. } => pen.barrier(),
            Cmd::Timestamp { dst } => {
                let v = self.view(pen, n, dst, false)?;
                pen.clock(v.va, &self.copy.prog)
            }
            Cmd::Present { screen, src, pitch, rect: r } => {
                let (at, f) = self.screen.filter(|_| screen == 0).ok_or(Error::Range)?;
                let (x, y) = (r.x.min(f.w) as u32, r.y.min(f.h) as u32);
                let (w, h) = (4 * (r.w as u32).min(f.w as u32 - x), (r.h as u32).min(f.h as u32 - y));
                let skip = |pitch: u32| y as u64 * pitch as u64 + 4 * x as u64;
                let from = Span { mem: src.mem, off: src.off + skip(pitch).min(src.len), len: src.len.saturating_sub(skip(pitch)) };
                let to = View { va: at + skip(f.pitch), len: (f.pitch as u64 * f.h as u64).saturating_sub(skip(f.pitch)), shown: true };
                let from = self.view(pen, n, from, false)?;
                self.rows(pen, (from, pitch), (to, f.pitch), w, h)
            }
        }
    }
}

/// Una scheda accesa.
pub struct Board<'a, E: Engine> {
    engine: E,
    lines: &'a Lines,
    info: Info,
    stock: Stock<E::Prog>,
    shown: Option<Screen>,
    /// L'ultimo invio dato alla scheda e l'ultimo finito.
    sent: u64,
    done: u64,
    signals: [Option<Point>; SLOTS],
    /// Da quando si aspetta il primo invio non finito, o da quando non c'è niente da fare.
    since: u64,
    /// Ripartenze di fila, e l'invio che ha fermato la scheda l'ultima volta.
    hangs: u32,
    guilty: u64,
    lost: bool,
}

/// RAM a pagine intere.
pub fn dma(host: &mut impl Host, bytes: u64) -> Result<Dma, Error> {
    host.dma(bytes.next_multiple_of(PAGE) as usize).ok_or(Error::NoSpace)
}

fn ready<E: Engine>(engine: &mut E, code: Code<'_>) -> Result<Ready<E::Prog>, Error> {
    Ok(Ready { prog: engine.build(code)?, block: code.block(), bufs: code.bufs() })
}

/// Pagine che prende una memoria, da quella dove comincia a quella dove finisce.
fn pages(va: u64, len: u64) -> u64 {
    (va % PAGE + len).div_ceil(PAGE)
}

impl<'a, E: Engine> Board<'a, E> {
    /// Accende il motore e aspetta che risponda. Se non va, la sua memoria resta persa: potrebbe
    /// ancora usarla.
    pub(crate) fn power(mut engine: E, lines: &'a Lines, info: Info, screen: Option<(u64, Frame)>) -> Result<Self, Error> {
        let mut own = |write: fn(&mut Program<64>)| {
            let mut p = Program::new();
            write(&mut p);
            ready(&mut engine, p.code().map_err(Error::Program)?)
        };
        let (fill, copy, rect) = (own(kernels::fill)?, own(kernels::copy)?, own(kernels::copy_rect)?);
        let mut g = Board {
            since: engine.host().now_us(),
            engine,
            lines,
            info,
            stock: Stock { mems: Slab::new(), pipes: Slab::new(), fill, copy, rect, screen },
            shown: screen.map(|(_, f)| Screen { w: f.w, h: f.h }),
            sent: 1,
            done: 0,
            signals: [None; SLOTS],
            hangs: 0,
            guilty: 0,
            lost: false,
        };
        g.start()?;
        let end = g.since + 1_000_000;
        while g.done == 0 {
            g.poll()?;
            if g.engine.host().now_us() > end {
                return Err(g.stop());
            }
            core::hint::spin_loop();
        }
        Ok(g)
    }

    /// Accende il motore, o lo riaccende. Al posto del primo invio non finito ne va uno che azzera
    /// soltanto le memorie che quello doveva azzerare; quelli dopo restano com'erano.
    fn start(&mut self) -> Result<(), Error> {
        let (engine, stock, n) = (&mut self.engine, &self.stock, self.done + 1);
        let up = engine.reset(self.done).and_then(|_| {
            engine.write(n, &mut |pen| {
                stock.mems.iter().try_for_each(|a| match &a.place {
                    Place::Local(by) if by.get() == n => stock.zero(pen, a),
                    _ => Ok(()),
                })
            })
        });
        up.and_then(|_| (n..=self.sent).try_for_each(|n| engine.send(n))).map_err(|_| self.stop())
    }

    /// Rinuncia alla scheda.
    fn stop(&mut self) -> Error {
        self.engine.stop();
        self.lost = true;
        Error::Lost
    }

    /// Lascia la scheda, anche a metà di un lavoro: da qui in poi non tocca più la RAM, e un altro driver può
    /// riaccenderla. La memoria che usava resta persa.
    pub fn off(mut self) {
        self.engine.stop()
    }

    /// Registra una memoria nuova, o rende le pagine già mostrate alla scheda.
    fn add(&mut self, va: u64, len: u64, cpu: Option<usize>) -> Result<Mem, Error> {
        self.stock.mems.add(Area { va, len, place: Place::Ram(cpu, None) }).map(Mem).inspect_err(|_| self.engine.unmap(va - va % PAGE, pages(va, len)))
    }
}

impl<E: Engine> Gpu for Board<'_, E> {
    fn info(&self) -> &Info {
        &self.info
    }

    fn screens(&self) -> &[Screen] {
        self.shown.as_slice()
    }

    fn alloc(&mut self, bytes: u64, heap: Heap) -> Result<Mem, Error> {
        let len = bytes.checked_next_multiple_of(4).filter(|n| (1..=MAX).contains(n)).ok_or(Error::NoSpace)?;
        if heap == Heap::Local && self.info.local > 0 {
            let va = self.engine.local(len)?;
            return self.stock.mems.add(Area { va, len, place: Place::Local(Cell::new(0)) }).map(Mem).inspect_err(|_| self.engine.free(va));
        }
        let own = dma(self.engine.host(), len)?;
        let (cpu, bus) = (own.at(), own.bus);
        match self.engine.map(len.div_ceil(PAGE), &|k| bus + k * PAGE).and_then(|va| self.add(va, len, None)) {
            Ok(m) => {
                self.stock.mems.get_mut(m.0)?.place = Place::Ram(Some(cpu), Some(own));
                Ok(m)
            }
            Err(e) => {
                self.engine.host().free(own);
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
        let skip = parts[0].addr as u64 % PAGE;
        let mut list = Vec::with_capacity(pages(skip, len) as usize);
        for p in parts {
            let from = p.addr - p.addr % page;
            let (all, host) = (p.addr + p.len - from, self.engine.host());
            match host.bus(from, all) {
                Some(bus) => list.extend((0..all.div_ceil(page) as u64).map(|k| bus + k * PAGE)),
                // La memoria dei programmi è di seguito per la CPU, non in RAM: una pagina alla volta.
                None => {
                    for k in 0..all.div_ceil(page) {
                        list.push(host.bus(from + k * page, page).ok_or(Error::Range)?);
                    }
                }
            }
        }
        let va = self.engine.map(list.len() as u64, &|k| list[k as usize])? + skip;
        let whole = parts.windows(2).all(|p| p[0].addr + p[0].len == p[1].addr);
        self.add(va, len, whole.then_some(parts[0].addr))
    }

    fn free(&mut self, m: Mem) -> Result<(), Error> {
        let a = self.stock.mems.take(m.0)?;
        match a.place {
            Place::Local(_) => self.engine.free(a.va),
            Place::Ram(_, own) => {
                self.engine.unmap(a.va - a.va % PAGE, pages(a.va, a.len));
                if let Some(own) = own {
                    self.engine.host().free(own);
                }
            }
        }
        Ok(())
    }

    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let a = self.stock.mems.get(m.0).ok()?;
        let Place::Ram(Some(cpu), _) = a.place else { return None };
        // SAFETY: RAM nostra o importata, valida fino a `free`; il prestito tiene fermo il driver.
        Some(unsafe { from_raw_parts_mut(cpu as *mut u8, a.len as usize) })
    }

    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        let p = ready(&mut self.engine, code)?;
        self.stock.pipes.add(p).map(Pipe)
    }

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        let p = self.stock.pipes.take(p.0)?;
        self.engine.discard(p.prog);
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
        let (engine, stock, n) = (&mut self.engine, &self.stock, self.sent + 1);
        let made = engine.write(n, &mut |pen| {
            cmds.iter().try_for_each(|c| {
                c.check(|m| stock.mems.get(m.0).map(|a| a.len), |p| stock.pipes.get(p.0).map(|p| (p.block, p.bufs)))?;
                stock.encode(pen, n, c)
            })
        });
        let gone = made.and_then(|_| {
            engine.speed(true);
            engine.send(n)
        });
        if gone.is_err() {
            // Niente è partito: ciò che doveva azzerare resta da azzerare.
            stock.mems.iter().for_each(|a| match &a.place {
                Place::Local(by) if by.get() == n => by.set(0),
                _ => {}
            });
            return gone;
        }
        if self.sent == self.done {
            self.since = self.engine.host().now_us();
        }
        self.sent = n;
        self.signals[n as usize % SLOTS] = Some(signal);
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        if self.lost {
            return Err(Error::Lost);
        }
        let done = self.engine.done().min(self.sent);
        let now = self.engine.host().now_us();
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
        let idle = now.saturating_sub(self.since);
        if self.done == self.sent {
            if idle > REST_US {
                self.engine.speed(false);
            }
        } else if idle > LIMIT_US {
            self.engine.tell(self.done + 1);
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

    fn sleep(&mut self) {
        while self.done < self.sent && self.poll() != Err(Error::Lost) {}
        if !self.lost {
            self.engine.stop();
            self.engine.sleep();
        }
    }

    fn wake(&mut self) -> Result<(), Error> {
        self.lost = self.lost || self.engine.wake().is_err();
        if self.lost {
            return Err(Error::Lost);
        }
        self.start()
    }
}
