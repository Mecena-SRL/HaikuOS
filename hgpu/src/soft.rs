//! Scheda di riferimento: le regole di `hal` eseguite dalla CPU con l'interprete, dentro
//! `submit`. Serve come ripiego senza GPU, come confronto per i driver e per provare il motore
//! sull'host. Memoria e programmi stanno in due zone date dal chiamante. Chi sa eseguire i programmi
//! più in fretta (il kernel, compilati e su più core) lo dice con `with`.

use alloc::boxed::Box;
use core::marker::PhantomData;
use core::slice::{from_raw_parts, from_raw_parts_mut};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::hal::{Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Slab, Space, Span, Work};
use crate::{cpu, Code, Op, BUFS};

struct Area {
    at: *mut u32,
    words: usize,
    /// Posto nella zona nostra; `None` se importata.
    own: Option<u64>,
}

/// Un programma pronto: parametri, buffer, primo filo, fili. Come `cpu::range`.
pub type Run = dyn Fn(&[u32], &[&[AtomicU32]], u32, u32) -> Result<(), crate::Error>;

struct Prog {
    run: How,
    bufs: usize,
    /// Il resto del programma, senza le operazioni.
    shape: Code<'static>,
}

enum How {
    Native(Box<Run>),
    /// Interpretato: dove stanno le operazioni nella zona nostra, e quante.
    Ops(u64, usize),
}

const QUEUES: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];

/// `M` memorie e `P` programmi al massimo.
pub struct Soft<'a, const M: usize, const P: usize> {
    info: Info,
    ram: *mut u32,
    ops: &'a mut [Op],
    lines: &'a Lines,
    clock_ns: fn() -> u64,
    make: fn(Code<'_>) -> Option<Box<Run>>,
    space: Space<M>,
    mems: Slab<Area, M>,
    code: Space<P>,
    pipes: Slab<Prog, P>,
    fault: Option<Error>,
    /// Lancia sempre tutto ([`Cmd::plain`]), come una scheda che non sa leggere quanti blocchi vuole una memoria: per provare chi la usa.
    pub plain: bool,
    _ram: PhantomData<&'a mut [u32]>,
}

impl<'a, const M: usize, const P: usize> Soft<'a, M, P> {
    pub fn new(name: &'static str, ram: &'a mut [u32], ops: &'a mut [Op], lines: &'a Lines, clock_ns: fn() -> u64) -> Self {
        let bytes = ram.len() as u64 * 4;
        let info = Info {
            name,
            class: Class::Cpu,
            isa: Isa::Cpu,
            units: 1,
            local: 0,
            shared: bytes,
            queues: &QUEUES,
            waits: false,
            tick_ps: 1000,
            video: &[],
        };
        Soft {
            info,
            ram: ram.as_mut_ptr(),
            code: Space::new(ops.len() as u64),
            ops,
            lines,
            clock_ns,
            make: |_| None,
            space: Space::new(bytes),
            mems: Slab::new(),
            pipes: Slab::new(),
            fault: None,
            plain: false,
            _ram: PhantomData,
        }
    }

    /// Come preparare i programmi su `units` core; dove non riesce resta l'interprete.
    pub fn with(mut self, units: u16, make: fn(Code<'_>) -> Option<Box<Run>>) -> Self {
        (self.info.units, self.make) = (units, make);
        self
    }

    /// Fa finta di avere memoria propria: per provare senza una scheda vera chi ci tiene delle copie.
    pub fn apart(mut self) -> Self {
        (self.info.class, self.info.local) = (Class::Discrete, self.info.shared);
        self
    }

    /// Un tratto già controllato da `Cmd::check`.
    fn words(&self, s: Span) -> Result<&[AtomicU32], Error> {
        let a = self.mems.get(s.mem.0)?;
        // SAFETY: zona della nostra RAM o pezzo importato, validi fino a `free`; tratto controllato.
        Ok(unsafe { from_raw_parts(a.at.add(s.off as usize / 4) as *const AtomicU32, s.len as usize / 4) })
    }

    fn check(&self, c: &Cmd<'_>) -> Result<(), Error> {
        c.check(|m| Ok(self.mems.get(m.0)?.words as u64 * 4), |p| self.pipes.get(p.0).map(|p| (p.shape.block(), p.bufs)))?;
        if let Cmd::Present { .. } = c { Err(Error::Unsupported) } else { Ok(()) }
    }

    fn step(&self, c: &Cmd<'_>) -> Result<(), Error> {
        let copy = |s: &[AtomicU32], d: &[AtomicU32]| s.iter().zip(d).for_each(|(s, d)| d.store(s.load(Relaxed), Relaxed));
        match *c {
            Cmd::DispatchUpTo { .. } if self.plain => self.step(&c.plain())?,
            Cmd::DispatchUpTo { pipe, params, bufs, threads, count } => {
                let blocks = self.words(count)?.iter().fold(1u32, |n, w| n.saturating_mul(w.load(Relaxed)));
                let threads = blocks.saturating_mul(self.pipes.get(pipe.0)?.shape.block()).min(threads);
                self.step(&Cmd::Dispatch { pipe, params, bufs, first: 0, threads })?;
            }
            Cmd::Copy { src, dst } => copy(self.words(src)?, self.words(dst)?),
            Cmd::Fill { dst, value } => self.words(dst)?.iter().for_each(|w| w.store(value, Relaxed)),
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                let (s, d) = (self.words(src)?, self.words(dst)?);
                let (sp, dp, n) = (sp as usize / 4, dp as usize / 4, line as usize / 4);
                for y in 0..if n == 0 { 0 } else { rows as usize } {
                    copy(&s[y * sp..][..n], &d[y * dp..][..n]);
                }
            }
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                let p = self.pipes.get(pipe.0)?;
                let mut b: [&[AtomicU32]; BUFS] = [&[]; BUFS];
                for (b, s) in b.iter_mut().zip(bufs) {
                    *b = self.words(*s)?;
                }
                match &p.run {
                    How::Native(run) => run(params, &b, first, threads),
                    How::Ops(at, n) => cpu::range(p.shape.with(&self.ops[*at as usize..][..*n]), params, &b, first, threads),
                }
                .map_err(Error::Program)?;
            }
            Cmd::Timestamp { dst } => {
                let (t, w) = ((self.clock_ns)(), self.words(dst)?);
                w[0].store(t as u32, Relaxed);
                w[1].store((t >> 32) as u32, Relaxed);
            }
            Cmd::Barrier { .. } | Cmd::Present { .. } => {}
        }
        Ok(())
    }
}

impl<const M: usize, const P: usize> Gpu for Soft<'_, M, P> {
    fn info(&self) -> &Info {
        &self.info
    }

    fn alloc(&mut self, bytes: u64, _: Heap) -> Result<Mem, Error> {
        let bytes = bytes.checked_next_multiple_of(4).ok_or(Error::NoSpace)?;
        let at = self.space.alloc(bytes, 64).ok_or(Error::NoSpace)?;
        // SAFETY: `at .. at + bytes` sta nella zona data a `new` e non è di nessuno.
        let p = unsafe {
            let p = self.ram.add(at as usize / 4);
            p.write_bytes(0, bytes as usize / 4);
            p
        };
        self.mems.add(Area { at: p, words: bytes as usize / 4, own: Some(at) }).map(Mem)
    }

    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        match parts {
            [p] if (p.addr | p.len) % 4 == 0 => self.mems.add(Area { at: p.addr as *mut u32, words: p.len / 4, own: None }).map(Mem),
            [_] => Err(Error::Range),
            _ => Err(Error::Unsupported), // la CPU vuole memoria di seguito
        }
    }

    fn free(&mut self, m: Mem) -> Result<(), Error> {
        if let Some(at) = self.mems.take(m.0)?.own {
            self.space.free(at);
        }
        Ok(())
    }

    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let a = self.mems.get(m.0).ok()?;
        // SAFETY: come `words`; i comandi girano dentro `submit`, quindi ora nessuno la usa.
        Some(unsafe { from_raw_parts_mut(a.at as *mut u8, a.words * 4) })
    }

    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        let run = match (self.make)(code) {
            Some(run) => How::Native(run),
            None => {
                let (n, at) = (code.ops.len(), self.code.alloc(code.ops.len() as u64, 1).ok_or(Error::NoSpace)?);
                self.ops[at as usize..][..n].copy_from_slice(code.ops);
                How::Ops(at, n)
            }
        };
        self.pipes.add(Prog { run, bufs: code.bufs(), shape: code.with(&[]) }).map(Pipe)
    }

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        if let How::Ops(at, _) = self.pipes.take(p.0)?.run {
            self.code.free(at);
        }
        Ok(())
    }

    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        if queue != 0 {
            return Err(Error::Unsupported);
        }
        if !self.lines.all(wait) {
            return Err(Error::Busy);
        }
        cmds.iter().try_for_each(|c| self.check(c))?;
        for c in cmds {
            self.fault = self.step(c).err().or(self.fault);
        }
        self.lines.signal(signal);
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        self.fault.take().map_or(Ok(()), Err)
    }

    fn wake(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
