//! La federazione contro schede finte: eseguono davvero (con `Soft`), ma in un tempo finto e con
//! velocità diverse. Fanno di proposito ciò che una GPU può fare: comandi senza barriera in ordine
//! sparso, letture presto e scritture tardi. Il confronto è sempre una scheda sola.

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use haiku_fusion::share::{Launch, Pages, Prog, Share, Tile, PAGE};
use haiku_fusion::{Grant, Team};
use haiku_gpu::hal::{Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Screen, Span, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::soft::Soft;
use haiku_gpu::surface::Rect;
use haiku_gpu::{conform, kernels, AtomOp, Code, Op, Program};

const ALL: Cmd = Cmd::Barrier { after: Work::ALL, before: Work::ALL };

/// Ciò che le schede finte e le prove hanno in comune.
struct World {
    lines: Lines,
    ns: Cell<u64>,
    dice: Cell<u64>,
    /// Byte di RAM in uso.
    ram: Cell<usize>,
}

impl World {
    fn new(seed: u64) -> &'static World {
        Box::leak(Box::new(World { lines: Lines::new(), ns: Cell::new(0), dice: Cell::new(seed), ram: Cell::new(0) }))
    }
    fn rand(&self, n: u64) -> u64 {
        let x = self.dice.get().wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        self.dice.set(x);
        (x >> 33) % n
    }
    fn pass(&self, ns: u64) {
        self.ns.set(self.ns.get() + ns);
    }
}

#[derive(Clone, Copy)]
struct Kern(&'static World);

impl Host for Kern {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let at = unsafe { alloc_zeroed(Layout::from_size_align(bytes, 4096).unwrap()) } as usize;
        self.0.ram.set(self.0.ram.get() + bytes);
        Some(unsafe { Dma::new(at, bytes, at as u64) })
    }
    fn free(&mut self, d: Dma) {
        self.0.ram.set(self.0.ram.get() - d.len());
        unsafe { dealloc(d.at() as *mut u8, Layout::from_size_align(d.len(), 4096).unwrap()) }
    }
    fn bus(&self, at: usize, _: usize) -> Option<u64> {
        Some(at as u64)
    }
    /// Anche guardare l'ora prende tempo: chi aspetta va avanti.
    fn now_us(&self) -> u64 {
        self.0.pass(200);
        self.0.ns.get() / 1000
    }
}

/// Un comando tenuto da parte.
struct Own(Cmd<'static>, Vec<u32>, Vec<Span>);

impl Own {
    fn new(c: &Cmd<'_>) -> Own {
        match *c {
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                Own(Cmd::Dispatch { pipe, params: &[], bufs: &[], first, threads }, params.to_vec(), bufs.to_vec())
            }
            Cmd::DispatchUpTo { pipe, params, bufs, threads, count } => {
                Own(Cmd::DispatchUpTo { pipe, params: &[], bufs: &[], threads, count }, params.to_vec(), bufs.to_vec())
            }
            Cmd::Copy { src, dst } => Own(Cmd::Copy { src, dst }, vec![], vec![]),
            Cmd::Fill { dst, value } => Own(Cmd::Fill { dst, value }, vec![], vec![]),
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => Own(Cmd::CopyRect { src, sp, dst, dp, line, rows }, vec![], vec![]),
            Cmd::Barrier { after, before } => Own(Cmd::Barrier { after, before }, vec![], vec![]),
            Cmd::Timestamp { dst } => Own(Cmd::Timestamp { dst }, vec![], vec![]),
            Cmd::Present { screen, src, pitch, rect } => Own(Cmd::Present { screen, src, pitch, rect }, vec![], vec![]),
        }
    }
    fn cmd(&self) -> Cmd<'_> {
        match self.0 {
            Cmd::Dispatch { pipe, first, threads, .. } => Cmd::Dispatch { pipe, params: &self.1, bufs: &self.2, first, threads },
            Cmd::DispatchUpTo { pipe, threads, count, .. } => Cmd::DispatchUpTo { pipe, params: &self.1, bufs: &self.2, threads, count },
            c => c,
        }
    }
}

/// Com'è fatta una scheda finta.
#[derive(Clone, Copy)]
struct Spec {
    name: &'static str,
    class: Class,
    /// Memoria propria, in byte.
    local: u64,
    launch_ns: u64,
    op_ps: u64,
    byte_ps: u64,
    /// Quante volte è più lenta del solito sui programmi con questo blocco.
    odd: (u32, u64),
    /// Comandi per invio e invii in volo, al massimo.
    cmds: usize,
    depth: usize,
    screens: &'static [Screen],
}

const FAST: Spec =
    Spec { name: "veloce", class: Class::Discrete, local: 16 << 20, launch_ns: 10_000, op_ps: 100, byte_ps: 100, odd: (0, 1), cmds: 64, depth: 4, screens: &[] };
const MID: Spec = Spec { name: "media", launch_ns: 12_000, op_ps: 200, byte_ps: 200, ..FAST };
const CHIP: Spec = Spec { name: "integrata", class: Class::Integrated, local: 0, launch_ns: 8_000, op_ps: 600, byte_ps: 60, ..FAST };
const CPU: Spec = Spec { name: "processore", class: Class::Cpu, local: 0, launch_ns: 1_000, op_ps: 4_000, byte_ps: 50, ..FAST };

struct Flight {
    end: u64,
    cmds: Vec<Own>,
    signal: Point,
}

/// Ciò che la prova può guardare, o cambiare, di una scheda finta.
#[derive(Default)]
struct Peek {
    dead: bool,
    asleep: bool,
    /// Byte copiati tra la RAM e la scheda, e invii ricevuti.
    copied: u64,
    sent: usize,
    shown: Vec<u32>,
    mems: usize,
}

struct Slow {
    w: &'static World,
    s: Spec,
    info: Info,
    soft: Soft<'static, 256, 64>,
    /// Operazioni di un filo di ogni programma, blocco, buffer.
    pipes: Vec<(Pipe, u64, u32, usize)>,
    /// Byte di ogni memoria, e se è RAM.
    mems: Vec<(Mem, u64, bool)>,
    flying: VecDeque<Flight>,
    last: u64,
    fault: Option<Error>,
    peek: Rc<RefCell<Peek>>,
}

/// Operazioni eseguite da un filo di `splitmix_sum` per ogni giro; per gli altri programmi non
/// ci sono cicli.
fn ops(code: Code<'_>) -> u64 {
    code.ops().len() as u64
}

impl Slow {
    fn new(w: &'static World, s: Spec) -> (Box<dyn Gpu>, Rc<RefCell<Peek>>) {
        let zone = Box::leak(vec![0u32; (s.local as usize / 4).max(4096)].into_boxed_slice());
        let ops = Box::leak(vec![Op::Loop; 8192].into_boxed_slice());
        let soft = Soft::new(s.name, zone, ops, &w.lines, || 0);
        let info = Info { name: s.name, class: s.class, isa: Isa::Cpu, local: s.local, tick_ps: 0, ..*soft.info() };
        let peek = Rc::new(RefCell::new(Peek::default()));
        (Box::new(Slow { w, s, info, soft, pipes: vec![], mems: vec![], flying: VecDeque::new(), last: 0, fault: None, peek: peek.clone() }), peek)
    }

    fn mem(&self, m: Mem) -> Result<(u64, bool), Error> {
        self.mems.iter().find(|x| x.0 == m).map(|x| (x.1, x.2)).ok_or(Error::Handle)
    }

    fn time(&self, c: &Own) -> u64 {
        let far = |s: &Span| if self.s.local == 0 || self.mem(s.mem).unwrap().1 { s.len } else { 0 };
        let ps = match &c.0 {
            Cmd::Dispatch { pipe, threads, .. } | Cmd::DispatchUpTo { pipe, threads, .. } => {
                let (_, ops, block, _) = self.pipes.iter().find(|p| p.0 == *pipe).unwrap();
                let per = if c.1.len() == 5 { c.1[3] as u64 } else { 1 };
                let bus: u64 = if self.s.local == 0 { 0 } else { c.2.iter().map(far).sum() };
                let slow = if *block == self.s.odd.0 { self.s.odd.1 } else { 1 };
                *threads as u64 * ops * per * self.s.op_ps * slow + bus * self.s.byte_ps
            }
            Cmd::Copy { src, dst } => (far(src) + far(dst)) * self.s.byte_ps,
            Cmd::Fill { dst, .. } => far(dst) * self.s.byte_ps,
            Cmd::CopyRect { src, dst, .. } => (far(src) + far(dst)) * self.s.byte_ps,
            _ => 0,
        };
        ps / 1000
    }

    /// Esegue i comandi; tra due barriere l'ordine è a caso.
    fn run(&mut self, cmds: Vec<Own>) {
        let mut group: Vec<Own> = vec![];
        for c in cmds.into_iter().map(Some).chain([None]) {
            match c {
                Some(c) if !matches!(c.0, Cmd::Barrier { .. }) => group.push(c),
                _ => {
                    while !group.is_empty() {
                        let c = group.swap_remove(self.w.rand(group.len() as u64) as usize);
                        self.exec(&c);
                    }
                }
            }
        }
    }

    fn exec(&mut self, c: &Own) {
        let mut peek = self.peek.borrow_mut();
        match c.0 {
            Cmd::Present { src, pitch, .. } => {
                let b = &self.soft.map(src.mem).unwrap()[src.off as usize..src.end() as usize];
                peek.shown = b.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
                assert_eq!(pitch % 4, 0);
                return;
            }
            Cmd::Copy { src, dst } if self.mem(src.mem).unwrap().1 != self.mem(dst.mem).unwrap().1 => peek.copied += src.len,
            _ => {}
        }
        // Il punto vero lo dà il tempo: qui se ne usa uno già passato.
        self.soft.submit(0, &[c.cmd()], &[], Point { line: 63, value: 0 }).unwrap();
        self.fault = self.soft.poll().err().or(self.fault);
    }
}

impl Gpu for Slow {
    fn info(&self) -> &Info {
        &self.info
    }
    fn screens(&self) -> &[Screen] {
        self.s.screens
    }
    fn alloc(&mut self, bytes: u64, heap: Heap) -> Result<Mem, Error> {
        let m = self.soft.alloc(bytes, heap)?;
        self.mems.push((m, bytes, false));
        self.peek.borrow_mut().mems = self.mems.len();
        Ok(m)
    }
    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        let m = unsafe { self.soft.import(parts) }?;
        self.mems.push((m, parts[0].len as u64, true));
        self.peek.borrow_mut().mems = self.mems.len();
        Ok(m)
    }
    fn free(&mut self, m: Mem) -> Result<(), Error> {
        self.soft.free(m)?;
        self.mems.retain(|x| x.0 != m);
        self.peek.borrow_mut().mems = self.mems.len();
        Ok(())
    }
    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        self.soft.map(m)
    }
    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        let p = self.soft.pipeline(code)?;
        self.pipes.push((p, ops(code), code.block(), code.bufs()));
        Ok(p)
    }
    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        self.pipes.retain(|q| q.0 != p);
        self.soft.drop_pipeline(p)
    }

    fn submit(&mut self, _: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        assert!(!self.peek.borrow().asleep, "lavoro a chi dorme");
        if self.peek.borrow().dead {
            return Err(Error::Lost);
        }
        if !self.w.lines.all(wait) || self.flying.len() == self.s.depth {
            return Err(Error::Busy);
        }
        let pipe = |p| self.pipes.iter().find(|x| x.0 == p).map(|x| (x.2, x.3)).ok_or(Error::Handle);
        cmds.iter().try_for_each(|c| c.check(|m| Ok(self.mem(m)?.0), pipe))?;
        if cmds.len() > self.s.cmds {
            return Err(Error::NoSpace);
        }
        self.peek.borrow_mut().sent += 1;
        let mut own: Vec<Own> = cmds.iter().map(Own::new).collect();
        let ns = self.s.launch_ns + own.iter().map(|c| self.time(c)).sum::<u64>();
        if self.s.class == Class::Cpu {
            self.run(own);
            self.w.pass(ns);
            self.w.lines.signal(signal);
            return Ok(());
        }
        // Una parte subito e il resto alla fine: chi non ha aspettato trova dati vecchi, o rovina
        // quelli che un altro sta leggendo.
        let idle = self.flying.is_empty();
        let early = own.iter().position(|c| matches!(c.0, Cmd::Barrier { .. })).unwrap_or(own.len());
        if idle && self.w.rand(2) == 0 {
            let rest = own.split_off(early);
            self.run(own);
            own = rest;
        }
        self.last = self.last.max(self.w.ns.get()) + ns;
        self.flying.push_back(Flight { end: self.last, cmds: own, signal });
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        if self.peek.borrow().dead {
            return Err(Error::Lost);
        }
        while self.flying.front().is_some_and(|f| f.end <= self.w.ns.get()) {
            let f = self.flying.pop_front().unwrap();
            self.run(f.cmds);
            self.w.lines.signal(f.signal);
        }
        self.fault.take().map_or(Ok(()), Err)
    }

    fn sleep(&mut self) {
        assert!(self.flying.is_empty(), "si dorme a metà di un lavoro");
        self.peek.borrow_mut().asleep = true;
    }
    fn wake(&mut self) -> Result<(), Error> {
        let mut p = self.peek.borrow_mut();
        p.asleep = false;
        (!p.dead).then_some(()).ok_or(Error::Lost)
    }
}

type Fed = Team<'static, Kern>;

fn team(w: &'static World, specs: &[Spec]) -> (Fed, Vec<Rc<RefCell<Peek>>>) {
    let mut t = Team::new(Kern(w), &w.lines);
    let peeks = specs.iter().enumerate().map(|(i, s)| {
        let (g, p) = Slow::new(w, *s);
        t.add(g, 10 + i as u8).unwrap();
        p
    });
    let peeks = peeks.collect();
    (t, peeks)
}

fn wait(t: &mut Fed, w: &World, p: Point) {
    let end = w.ns.get() + 2_000_000_000;
    while !w.lines.reached(p) {
        t.poll().unwrap();
        w.pass(1000);
        assert!(w.ns.get() < end, "fermo");
    }
}

/// Tempo di un invio, in µs.
fn timed(t: &mut Fed, w: &World, cmds: &[Cmd]) -> u64 {
    let (p, t0) = (w.lines.next(0), w.ns.get());
    t.submit(0, cmds, &[], p).unwrap();
    wait(t, w, p);
    (w.ns.get() - t0) / 1000
}

fn done(t: &Fed) -> Vec<u64> {
    t.cards().map(|c| c.3).collect()
}

fn splitmix() -> Program<128> {
    let mut p = Program::new();
    kernels::splitmix_sum(&mut p);
    p
}

/// `y[g] = y[g] × 3 + g + P0`: ognuno nel suo.
fn own() -> Program<64> {
    let mut p = Program::new();
    let (g, two, three, k) = (p.gid(), p.konst(2), p.konst(3), p.param(0));
    let at = p.shl(g, two);
    let v = p.load(0, at);
    let g = p.add(g, k);
    let v = p.mad(v, three, g);
    p.store(0, at, v);
    p
}

/// `y[g] += x[(g × P0) mod P1]`: legge ovunque, scrive nel suo.
fn gather() -> Program<64> {
    let mut p = Program::new();
    let (g, two, k, n) = (p.gid(), p.konst(2), p.param(0), p.param(1));
    let from = p.mul(g, k);
    let from = p.rem(from, n);
    let from = p.shl(from, two);
    let v = p.load(1, from);
    let at = p.shl(g, two);
    let old = p.load(0, at);
    let v = p.add(v, old);
    p.store(0, at, v);
    p
}

/// `y[g] = y[g] + g + P0`, solo nei primi `x[0]` blocchi.
fn up_to() -> Program<64> {
    let mut p = Program::new();
    let (g, two, six, zero, k) = (p.gid(), p.konst(2), p.konst(6), p.konst(0), p.param(0));
    let (block, count) = (p.shr(g, six), p.load(1, zero));
    let ours = p.lt(block, count);
    p.begin_if(ours);
    let at = p.shl(g, two);
    let v = p.load(0, at);
    let v = p.add(v, g);
    let v = p.add(v, k);
    p.store(0, at, v);
    p.end_if();
    p
}

/// `y[P0 - 1 - g] = x[g]`, e conta in `y[0]` i dispari di `x` se P1 è 1: scrive dove vuole.
fn scatter() -> Program<64> {
    let mut p = Program::new();
    let (g, two, one, zero, n, count) = (p.gid(), p.konst(2), p.konst(1), p.konst(0), p.param(0), p.param(1));
    let at = p.shl(g, two);
    let v = p.load(1, at);
    p.begin_if(count);
    let odd = p.and(v, one);
    p.atom(AtomOp::Add, haiku_gpu::Mem::Buf(0), zero, odd);
    p.begin_else();
    let last = p.sub(n, one);
    let to = p.sub(last, g);
    let to = p.shl(to, two);
    p.store(0, to, v);
    p.end_if();
    p
}

#[test]
fn conforme() {
    for specs in [&[FAST][..], &[CPU], &[FAST, MID, CHIP, CPU], &[CPU, CHIP], &[MID, CPU]] {
        let w = World::new(1);
        let (mut t, _) = team(w, specs);
        let clock = || {
            w.pass(1000);
            w.ns.get() / 1000
        };
        for _ in 0..3 {
            conform::run(&mut t, &w.lines, 0, &clock).unwrap();
        }
    }
}

/// Invii a caso, alla federazione e a una scheda sola: la memoria deve restare uguale.
#[test]
fn come_una_scheda_sola() {
    const WORDS: usize = 8192;
    let seeds: u64 = std::env::var("SEMI").map_or(60, |s| s.parse().unwrap());
    for seed in 0..seeds {
        let w = World::new(seed);
        let small = Spec { cmds: 8, depth: 2, ..MID };
        let mut specs = vec![FAST, small, CHIP, CPU, FAST];
        for _ in 0..w.rand(4) {
            specs.remove(w.rand(specs.len() as u64) as usize);
        }
        let (mut t, _) = team(w, &specs);
        let (ref_ram, ref_ops) = (Box::leak(vec![0u32; WORDS * 16].into_boxed_slice()), Box::leak(vec![Op::Loop; 1024].into_boxed_slice()));
        let mut one = Soft::<'_, 64, 16>::new("una", ref_ram, ref_ops, &w.lines, || 0);
        let (a, b, c, d, e) = (splitmix(), own(), gather(), scatter(), up_to());
        let codes = [a.code().unwrap(), b.code().unwrap(), c.code().unwrap(), d.code().unwrap(), e.code().unwrap()];
        let pipes = codes.map(|c| (t.pipeline(c).unwrap(), one.pipeline(c).unwrap()));
        let extra: &'static mut [u32] = Box::leak(vec![0u32; WORDS].into_boxed_slice());
        let part = Part { addr: extra.as_ptr() as usize, len: WORDS * 4 };
        let len = WORDS as u64 * 4;
        let mut mems: Vec<(Mem, Mem)> = (0..6)
            .map(|i| {
                let heap = if i % 3 == 0 { Heap::Shared } else { Heap::Local };
                (t.alloc(len, heap).unwrap(), one.alloc(len, heap).unwrap())
            })
            .collect();
        mems.push((unsafe { t.import(&[part]) }.unwrap(), one.alloc(len, Heap::Shared).unwrap()));
        let mut last = [w.lines.next(0), w.lines.next(1)].map(|p| Point { value: 0, ..p });
        let mut n = 0;
        for turn in 0..60 {
            // Due catene che non si toccano, ognuna con le sue memorie: vanno insieme.
            let lane = w.rand(2) as usize;
            let pick = |w: &World| mems[(w.rand(3) * 2) as usize + lane];
            let span = |w: &World, m: Mem, align: u64| {
                let off = w.rand(WORDS as u64 * 4 / align) * align;
                Span { mem: m, off, len: w.rand((len - off) / 4 + 1) * 4 }
            };
            let mut cmds: [Vec<Own>; 2] = [vec![], vec![]];
            for _ in 0..1 + w.rand(6) {
                let (x, mut y) = (pick(w), pick(w));
                while y == x {
                    y = pick(w);
                }
                let kind = w.rand(9);
                let s = [span(w, x.0, 4), span(w, y.0, 4)];
                let l = s[0].len.min(s[1].len);
                let (sb, db) = (span(w, x.0, 256), span(w, y.0, 256));
                let (value, k) = (w.rand(1 << 32) as u32, w.rand(1000) as u32);
                let words = db.len / 4;
                let first = (w.rand(words + 1) / 2 / 64 * 64) as u32;
                let threads = w.rand(words - first as u64 + 1) as u32 / 64 * 64;
                for (i, cmds) in cmds.iter_mut().enumerate() {
                    let on = |s: Span| Span { mem: if i == 0 { s.mem } else if s.mem == x.0 { x.1 } else { y.1 }, ..s };
                    let pipe = |k: usize| if i == 0 { pipes[k].0 } else { pipes[k].1 };
                    let run = |k: usize, params: &[u32], bufs: &[Span], first, threads| Own::new(&Cmd::Dispatch { pipe: pipe(k), params, bufs, first, threads });
                    cmds.push(Own::new(&ALL));
                    // Quanti blocchi fare lo dice una memoria, scritta un momento prima.
                    let count = Span { len: 12, ..on(sb) };
                    if kind == 8 && sb.len >= 12 {
                        let blocks = Span { len: 4, ..count };
                        cmds.extend([Cmd::Fill { dst: count, value: 1 }, ALL, Cmd::Fill { dst: blocks, value: value % (threads / 64 + 1) }, ALL].iter().map(Own::new));
                    }
                    cmds.push(match kind {
                        0 | 1 => Own::new(&Cmd::Copy { src: Span { len: l, ..on(s[0]) }, dst: Span { len: l, ..on(s[1]) } }),
                        2 => Own::new(&Cmd::Fill { dst: on(s[1]), value }),
                        3 => Own::new(&Cmd::CopyRect { src: Span { len: 4000, off: 256, ..on(sb) }, sp: 200, dst: Span { off: 512, len: 8000, ..on(db) }, dp: 400, line: 100, rows: 20 }),
                        4 => run(0, &[value, k, 3, 2, !0], &[on(db)], first / 2 / 64 * 64, threads / 2 / 64 * 64),
                        5 => run(1, &[k], &[on(db)], first, threads),
                        6 if sb.len >= 4 => run(2, &[k, sb.len as u32 / 4], &[on(db), on(sb)], first, threads),
                        7 => {
                            let n = (sb.len.min(db.len) / 4) as u32 / 64 * 64;
                            run(3, &[n, value & 1], &[on(db), on(sb)], 0, n)
                        }
                        8 if sb.len >= 12 => Own::new(&Cmd::DispatchUpTo { pipe: pipe(4), params: &[k], bufs: &[on(db), on(sb)], threads, count }),
                        _ => Own::new(&ALL),
                    });
                }
            }
            // Una scheda sola fa tutto in fila; la federazione aspetta solo la catena giusta.
            let [ours, theirs] = &cmds;
            n += 1;
            let p = Point { line: lane as u8, value: n };
            let ours: Vec<Cmd> = ours.iter().map(Own::cmd).collect();
            t.submit(w.rand(4) as usize, &ours, &[last[lane]], p).unwrap();
            last[lane] = p;
            one.submit(0, &theirs.iter().map(Own::cmd).collect::<Vec<_>>(), &[], Point { line: 40, value: n }).unwrap();
            one.poll().unwrap();
            w.pass(w.rand(60_000));
            if w.rand(3) == 0 {
                t.poll().unwrap();
            }
            if turn % 20 == 19 {
                for p in last {
                    wait(&mut t, w, p);
                }
                // La CPU guarda e cambia la memoria condivisa; quella delle schede si legge copiando.
                for (i, m) in mems.iter().enumerate() {
                    let shared = t.map(m.0).is_some();
                    let look = if shared { m.0 } else { t.alloc(len, Heap::Shared).unwrap() };
                    if !shared {
                        let all = |mem| Span { mem, off: 0, len };
                        timed(&mut t, w, &[Cmd::Copy { src: all(m.0), dst: all(look) }]);
                        n = w.lines.next(0).value;
                        last[0].value = n - 1;
                    }
                    assert!(t.map(look).unwrap() == one.map(m.1).unwrap(), "seme {seed}, turno {turn}, memoria {i}");
                    if shared {
                        let at = w.rand(WORDS as u64) as usize * 4;
                        t.map(m.0).unwrap()[at..at + 4].fill(7);
                        one.map(m.1).unwrap()[at..at + 4].fill(7);
                    } else {
                        t.free(look).unwrap();
                    }
                }
            }
        }
    }
}

const KB: u64 = 1024;

fn span(mem: Mem, len: u64) -> Span {
    Span { mem, off: 0, len }
}

/// Un lancio grande va a tutte, ognuna in proporzione, e finisce molto prima che sulla migliore.
#[test]
fn un_lancio_su_tutte() {
    let run = |specs: &[Spec]| {
        let w = World::new(3);
        let (mut t, _) = team(w, specs);
        let (p, out) = (splitmix(), t.alloc(512 * KB, Heap::Local).unwrap());
        let pipe = t.pipeline(p.code().unwrap()).unwrap();
        let cmd = Cmd::Dispatch { pipe, params: &[1, 2, 3, 8, !0], bufs: &[span(out, 512 * KB)], first: 0, threads: 65536 };
        let us: Vec<u64> = (0..6).map(|_| timed(&mut t, w, &[cmd])).collect();
        (us, done(&t))
    };
    let (alone, _) = run(&[FAST]);
    let (all, share) = run(&[FAST, MID, CHIP, CPU]);
    println!("sola {alone:?}, tutte {all:?}, fili {share:?}");
    // Il primo lo fa la migliore, per sapere quanto dura. Velocità 10 + 5 + 1,7 + 0,25: poi il
    // meglio possibile è il 59% del tempo.
    assert!(all[1..].iter().zip(&alone).all(|(a, b)| a * 100 < b * 68), "{all:?} contro {alone:?}");
    let share: Vec<u64> = share.iter().enumerate().map(|(k, n)| n - if k == 0 { 65536 } else { 0 }).collect();
    assert!(share[0] > share[1] * 17 / 10 && share[1] > share[2] * 2 && share[2] > share[3] * 3 && share[3] > 0, "{share:?}");
}

/// Lavori che non si dividono e non si aspettano: insieme su schede diverse.
#[test]
fn lavori_in_parallelo() {
    let w = World::new(4);
    let (mut t, _) = team(w, &[FAST, FAST]);
    let (p, n) = (scatter(), 1 << 18);
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let bufs: Vec<[Span; 2]> = (0..2).map(|_| [(); 2].map(|_| span(t.alloc(4 * n, Heap::Local).unwrap(), 4 * n))).collect();
    let params = [n as u32, 0];
    let cmd = |i: usize| Cmd::Dispatch { pipe, params: &params, bufs: &bufs[i], first: 0, threads: n as u32 };
    let one = timed(&mut t, w, &[cmd(0)]);
    let t0 = w.ns.get();
    let p = [w.lines.next(0), w.lines.next(1)];
    for i in 0..2 {
        t.submit(i, &[cmd(i)], &[], p[i]).unwrap();
    }
    p.iter().for_each(|p| wait(&mut t, w, *p));
    let two = (w.ns.get() - t0) / 1000;
    println!("uno {one} us, due {two} us, fili {:?}", done(&t));
    assert!(two * 10 < one * 12, "{two} contro {one}");
    // Un invio che non dà lavoro a nessuno aspetta lo stesso chi deve.
    let p = [w.lines.next(0), w.lines.next(1)];
    t.submit(0, &[cmd(0)], &[], p[0]).unwrap();
    t.submit(1, &[Cmd::Fill { dst: bufs[1][0], value: 1 }], &[p[0]], p[1]).unwrap();
    assert!(!w.lines.reached(p[1]));
    wait(&mut t, w, p[1]);
    assert!(w.lines.reached(p[0]));
}

/// Un lavoro piccolo non si divide e non va dove costa di più portare i dati.
#[test]
fn piccoli_su_una() {
    let w = World::new(5);
    let (mut t, peeks) = team(w, &[FAST, MID, CHIP]);
    let (p, mem) = (own(), t.alloc(64 * KB, Heap::Local).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let all = [span(mem, 64 * KB)];
    let run = |threads| Cmd::Dispatch { pipe, params: &[1], bufs: &all, first: 0, threads };
    let moved = |p: &[Rc<RefCell<Peek>>]| p.iter().map(|p| p.borrow().copied).sum::<u64>();
    // Grande abbastanza da scegliere la veloce; poi i dati sono lì.
    timed(&mut t, w, &[run(16384), ALL, run(16384), ALL, run(16384)]);
    let (n, bytes) = (done(&t), moved(&peeks));
    for _ in 0..5 {
        timed(&mut t, w, &[run(4096)]);
    }
    let after = done(&t);
    assert_eq!((moved(&peeks), after.iter().zip(&n).filter(|(a, b)| a > b).count()), (bytes, 1), "{n:?} {after:?}");
}

/// Una catena sugli stessi dati: ogni scheda tiene il suo pezzo e niente passa più dalla RAM.
#[test]
fn ognuno_tiene_il_suo() {
    let w = World::new(6);
    let (mut t, peeks) = team(w, &[FAST, MID]);
    let (n, p) = (1u64 << 20, own());
    let (mem, back) = (t.alloc(4 * n, Heap::Local).unwrap(), t.alloc(4 * n, Heap::Shared).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    // Prima impara altrove quanto dura; al secondo lancio può ancora correggere il taglio.
    let other = t.alloc(4 * n, Heap::Local).unwrap();
    let [learn, run] = [other, mem].map(|m| Cmd::Dispatch { pipe, params: &[1], bufs: Box::leak(Box::new([span(m, 4 * n)])), first: 0, threads: n as u32 });
    timed(&mut t, w, &[learn]);
    let first = [(); 2].map(|_| timed(&mut t, w, &[run]));
    let moved = |p: &[Rc<RefCell<Peek>>]| p.iter().map(|p| p.borrow().copied).sum::<u64>();
    let bytes = moved(&peeks);
    let more: Vec<u64> = (0..8).map(|_| timed(&mut t, w, &[run, ALL, run])).collect();
    println!("primi {first:?} us, coppie {more:?}, fili {:?}, portati {} KB", done(&t), (moved(&peeks) - bytes) / KB);
    assert_eq!(moved(&peeks), bytes);
    assert!(done(&t).iter().all(|&f| f > n * 3));
    timed(&mut t, w, &[Cmd::Copy { src: span(mem, 4 * n), dst: span(back, 4 * n) }]);
    let mut want: Vec<u32> = (0..n as u32).map(|_| 0).collect();
    for _ in 0..18 {
        want.iter_mut().enumerate().for_each(|(g, v)| *v = v.wrapping_mul(3).wrapping_add(g as u32 + 1));
    }
    assert!(t.map(back).unwrap().chunks(4).zip(want).all(|(b, w)| b == w.to_le_bytes()));
}

/// La sonda dice una cosa, questo programma un'altra: dopo qualche lancio la divisione è giusta.
#[test]
fn impara_dal_vero() {
    let w = World::new(7);
    let odd = Spec { odd: (128, 6), ..FAST };
    let (mut t, _) = team(w, &[odd, FAST]);
    let mut p = splitmix();
    p.block = 128;
    let (out, pipe) = (t.alloc(512 * KB, Heap::Local).unwrap(), t.pipeline(p.code().unwrap()).unwrap());
    let cmd = Cmd::Dispatch { pipe, params: &[1, 2, 3, 8, !0], bufs: &[span(out, 512 * KB)], first: 0, threads: 65536 };
    let us: Vec<u64> = (0..12).map(|_| timed(&mut t, w, &[cmd])).collect();
    let a = done(&t);
    timed(&mut t, w, &[cmd]);
    let b = done(&t);
    println!("tempi {us:?}, ultimo lancio {:?}", a.iter().zip(&b).map(|(a, b)| b - a).collect::<Vec<_>>());
    // Una va sei volte più piano dell'altra: le tocca circa un settimo.
    assert!(us[11] * 10 < us[0] * 6 && (b[1] - a[1]) > (b[0] - a[0]) * 4, "{us:?}");
}

#[test]
fn permessi() {
    let w = World::new(8);
    let (mut t, _) = team(w, &[FAST, MID, CPU]);
    let (p, out) = (splitmix(), t.alloc(512 * KB, Heap::Local).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let cmd = Cmd::Dispatch { pipe, params: &[1, 2, 3, 8, !0], bufs: &[span(out, 512 * KB)], first: 0, threads: 65536 };
    t.grant(Grant { devices: 0b010, power_cap_mw: 0 });
    timed(&mut t, w, &[cmd]);
    assert_eq!(done(&t), [0, 65536, 0]);
    t.grant(Grant::NONE);
    assert_eq!(t.submit(0, &[cmd], &[], w.lines.next(0)), Err(Error::Unsupported));
    t.grant(Grant::all(0));
    timed(&mut t, w, &[cmd]);
    assert!(done(&t)[0] > 0);
}

/// Una scheda muore a metà lavoro: chi aspettava riparte, il lavoro si rifà sulle altre.
#[test]
fn scheda_persa() {
    let w = World::new(9);
    let (mut t, peeks) = team(w, &[FAST, MID, CPU]);
    let (n, a, b) = (1u64 << 17, splitmix(), own());
    let (mem, back) = (t.alloc(8 * n, Heap::Local).unwrap(), t.alloc(8 * n, Heap::Shared).unwrap());
    let pipes = [a.code().unwrap(), b.code().unwrap()].map(|c| t.pipeline(c).unwrap());
    let cmds = [
        Cmd::Dispatch { pipe: pipes[0], params: &[1, 2, 3, 8, !0], bufs: &[span(mem, 8 * n)], first: 0, threads: n as u32 },
        ALL,
        Cmd::Dispatch { pipe: pipes[1], params: &[5], bufs: &[span(mem, 8 * n)], first: 0, threads: 2 * n as u32 },
        ALL,
        Cmd::Copy { src: span(mem, 8 * n), dst: span(back, 8 * n) },
    ];
    timed(&mut t, w, &cmds);
    let want = t.map(back).unwrap().to_vec();
    t.map(back).unwrap().fill(0);
    let p = w.lines.next(0);
    t.submit(0, &cmds, &[], p).unwrap();
    w.pass(100_000);
    t.poll().unwrap();
    peeks[0].borrow_mut().dead = true;
    let e = loop {
        w.pass(1000);
        if let Err(e) = t.poll() {
            break e;
        }
    };
    assert_eq!((e, w.lines.reached(p), t.lost(p)), (Error::Lost, false, true));
    assert_eq!(t.wait(p), Err(Error::Lost)); // nessuno resta ad aspettare per sempre
    let before = done(&t)[0];
    timed(&mut t, w, &cmds);
    assert!(t.map(back).unwrap() == want && done(&t)[0] == before);
    assert_eq!(t.cards().map(|c| c.2).collect::<Vec<_>>(), [false, true, true]);
    // Restano solo macerie: ogni invio dà `Lost`, senza bloccare niente.
    peeks[1].borrow_mut().dead = true;
    peeks[2].borrow_mut().dead = true;
    assert_eq!(t.poll(), Err(Error::Lost));
    assert_eq!(t.submit(0, &cmds, &[], p), Err(Error::Lost));
    t.free(mem).unwrap();
}

/// Il computer dorme: prima si finisce tutto, poi chi non si risveglia lascia il lavoro alle altre.
#[test]
fn sonno() {
    let w = World::new(12);
    let (mut t, peeks) = team(w, &[FAST, MID, CPU]);
    let (n, a) = (1u64 << 17, splitmix());
    let (mem, back) = (t.alloc(8 * n, Heap::Local).unwrap(), t.alloc(8 * n, Heap::Shared).unwrap());
    let pipe = t.pipeline(a.code().unwrap()).unwrap();
    let run = Cmd::Dispatch { pipe, params: &[1, 2, 3, 8, !0], bufs: &[span(mem, 8 * n)], first: 0, threads: n as u32 };
    let cmds = [run, ALL, Cmd::Copy { src: span(mem, 8 * n), dst: span(back, 8 * n) }];
    timed(&mut t, w, &cmds);
    let want = t.map(back).unwrap().to_vec();
    for alive in [3, 2, 1] {
        t.map(back).unwrap().fill(0);
        let ps = [0; 4].map(|_| {
            let p = w.lines.next(0);
            while t.submit(0, &cmds, &[], p) == Err(Error::Busy) {
                t.poll().unwrap();
            }
            p
        });
        t.sleep();
        assert!(ps.iter().all(|&p| w.lines.reached(p) && !t.lost(p)) && t.map(back).unwrap() == want);
        assert_eq!(peeks.iter().filter(|p| p.borrow().asleep).count(), t.cards().filter(|c| c.2).count());
        // Le prime non si risvegliano: lo si dice una volta, e poi si va avanti.
        peeks[..3 - alive].iter().for_each(|p| p.borrow_mut().dead = true);
        t.wake().unwrap();
        assert_eq!(t.poll(), if alive < 3 { Err(Error::Lost) } else { Ok(()) });
        let before = done(&t);
        t.map(back).unwrap().fill(0);
        timed(&mut t, w, &cmds);
        assert!(t.map(back).unwrap() == want && done(&t)[..3 - alive] == before[..3 - alive]);
        assert_eq!(t.cards().filter(|c| c.2).count(), alive);
    }
    t.sleep();
    peeks[2].borrow_mut().dead = true;
    assert_eq!((t.wake(), t.submit(0, &cmds, &[], w.lines.next(0))), (Err(Error::Lost), Err(Error::Lost)));
}

/// Una scheda senza più posto lascia fare alle altre; se non c'è posto da nessuna parte l'invio
/// torna indietro intero, e tutta la memoria torna al kernel.
#[test]
fn memoria_piena() {
    let w = World::new(10);
    let used = w.ram.get();
    let small = Spec { local: PROBE, ..FAST };
    let (mut t, peeks) = team(w, &[small, MID]);
    assert_eq!(w.ram.get(), used);
    let (p, big) = (own(), 2 * PROBE);
    let (mem, back) = (t.alloc(big, Heap::Local).unwrap(), t.alloc(big, Heap::Shared).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let n = (big / 4) as u32;
    let run = Cmd::Dispatch { pipe, params: &[1], bufs: &[span(mem, big)], first: 0, threads: n };
    timed(&mut t, w, &[run]);
    assert_eq!(done(&t), [0, n as u64]);
    // Troppo per tutte: niente è partito, e la memoria di prima è com'era.
    let huge = t.alloc(MID.local + 4096, Heap::Local).unwrap();
    let copy = Cmd::Copy { src: span(huge, 4096), dst: span(mem, 4096) };
    let sent = peeks[1].borrow().sent;
    assert_eq!(t.submit(0, &[run, ALL, copy], &[], w.lines.next(0)), Err(Error::NoSpace));
    assert_eq!(peeks[1].borrow().sent, sent);
    timed(&mut t, w, &[Cmd::Copy { src: span(mem, big), dst: span(back, big) }]);
    assert!(t.map(back).unwrap().chunks(4).enumerate().all(|(g, b)| b == (g as u32 + 1).to_le_bytes()));
    for m in [mem, back, huge] {
        t.free(m).unwrap();
    }
    assert_eq!((w.ram.get(), peeks[0].borrow().mems, peeks[1].borrow().mems), (used, 0, 0));
}

const PROBE: u64 = 256 << 10;

/// Una scheda calcola, un'altra mostra; e una che accetta invii corti li riceve divisi.
#[test]
fn schermo_su_unaltra_scheda() {
    let w = World::new(11);
    let show = Spec { op_ps: 50_000, screens: &[Screen { w: 64, h: 32 }], cmds: 8, ..CHIP };
    let (mut t, peeks) = team(w, &[FAST, show]);
    assert_eq!(t.screens().len(), 1);
    let (p, img) = (own(), t.alloc(8192, Heap::Local).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let run = Cmd::Dispatch { pipe, params: &[1], bufs: &[span(img, 8192)], first: 0, threads: 2048 };
    let show = |screen| Cmd::Present { screen, src: span(img, 8192), pitch: 256, rect: Rect { x: 0, y: 0, w: 64, h: 32 } };
    timed(&mut t, w, &[run, ALL, run, ALL, run, ALL, run, ALL, run, ALL, show(0)]);
    let mut want = vec![0u32; 2048];
    for _ in 0..5 {
        want.iter_mut().enumerate().for_each(|(g, v)| *v = v.wrapping_mul(3).wrapping_add(g as u32 + 1));
    }
    assert_eq!(peeks[1].borrow().shown, want);
    assert_eq!(t.submit(0, &[show(1)], &[], w.lines.next(0)), Err(Error::Range));
}

/// Chi sbaglia la prova non calcola; e se è una scheda vera, dove i pixel passano dal suo calcolo, non
/// mostra niente.
#[test]
fn schermo_di_chi_sbaglia() {
    for (class, n) in [(Class::Virtual, 1), (Class::Integrated, 0)] {
        let w = World::new(13);
        let (g, peek) = Slow::new(w, Spec { class, screens: &[Screen { w: 64, h: 32 }], ..CHIP });
        peek.borrow_mut().dead = true;
        let mut t = Team::new(Kern(w), &w.lines);
        assert!(t.add(g, 10).is_err());
        assert_eq!((t.screens().len(), t.shown_by(0).is_some()), (n, n == 1));
    }
}

/// Un programma che esce dai suoi buffer lo si sa una volta; tutto il resto va avanti.
#[test]
fn programma_sbagliato() {
    let w = World::new(12);
    let (mut t, _) = team(w, &[CHIP, CPU]);
    let (p, mem) = (own(), t.alloc(1024, Heap::Shared).unwrap());
    let pipe = t.pipeline(p.code().unwrap()).unwrap();
    let bufs = [span(mem, 1024)];
    let run = |threads| Cmd::Dispatch { pipe, params: &[1], bufs: &bufs, first: 0, threads };
    let p = w.lines.next(0);
    t.submit(0, &[run(256), ALL, run(512)], &[], p).unwrap();
    let mut told = vec![];
    while !w.lines.reached(p) {
        w.pass(1000);
        told.extend(t.poll().err());
    }
    assert!(told == [Error::Program(haiku_gpu::Error::OutOfBounds)] && t.cards().all(|c| c.2));
    timed(&mut t, w, &[run(256)]);
}

// ---- memoria dei programmi, a tratti (`share`) ----

/// Memoria finta di un programma: le pagine ferme si contano, e non più di `most` insieme.
struct Zone {
    px: Vec<u32>,
    pins: Vec<u32>,
    most: usize,
    /// Uso di ogni pagina, e ciò che si sapeva già.
    used: Vec<u32>,
    known: Option<Vec<u8>>,
}

const WORDS: usize = 1024;

impl Zone {
    fn new(pages: usize, most: usize) -> Zone {
        Zone { px: vec![0; pages * WORDS], pins: vec![0; pages], most, used: vec![0; pages], known: None }
    }
}

impl Pages for Zone {
    fn pin(&mut self, at: u32, n: u32) -> Result<usize, Error> {
        let r = at as usize..(at + n) as usize;
        let new = self.pins[r.clone()].iter().filter(|p| **p == 0).count();
        if n as usize > self.most {
            return Err(Error::NoSpace);
        }
        if self.pins.iter().filter(|p| **p > 0).count() + new > self.most {
            return Err(Error::Busy);
        }
        self.pins[r].iter_mut().for_each(|p| *p += 1);
        Ok(self.px[at as usize * WORDS..].as_mut_ptr() as usize)
    }
    fn unpin(&mut self, at: u32, n: u32, _: bool) {
        self.pins[at as usize..(at + n) as usize].iter_mut().for_each(|p| *p -= 1);
    }
    fn used(&mut self, at: u32, n: u32) {
        self.used[at as usize..(at + n) as usize].iter_mut().for_each(|p| *p += 1);
    }
    fn learned(&self, at: u32) -> Option<u8> {
        self.known.as_ref().map(|k| k[at as usize])
    }
}

/// Manda un lancio, aspettando se serve.
fn launch(s: &mut Share, t: &mut Fed, w: &World, z: &mut Zone, l: &Launch<'_>) -> Point {
    for _ in 0..10_000_000 {
        let p = w.lines.next(0);
        // Un punto solo alla volta sulla linea 0.
        match s.run(t, z, &w.lines, l, p) {
            Ok(()) => return p,
            Err(Error::Busy) => {
                t.poll().unwrap();
                w.pass(1000);
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    panic!("fermo")
}

const ROWS: u32 = 64;
/// Una fascia della matrice: 64 righe da 256 numeri, quattro pagine.
const BAND: u32 = 4;

/// Una matrice di `bands` fasce, il vettore nella pagina dopo e il risultato, una pagina per fascia.
fn matrix(z: &mut Zone, bands: u32) {
    let mut x = 7u32;
    for w in &mut z.px[..((bands * BAND + 1) as usize) * WORDS] {
        x = x.wrapping_mul(0x5851_f42d).wrapping_add(0x1405_7b7f);
        *w = x ^ x >> 13;
    }
}

fn right(z: &Zone, bands: u32, b: u32) -> bool {
    let byte = |page: u32, i: usize| (z.px[page as usize * WORDS + i / 4] >> (i % 4 * 8)) as i8 as i32;
    (0..ROWS as usize).all(|r| {
        let want: i32 = (0..256).map(|i| byte(b * BAND, r * 256 + i) * byte(bands * BAND, i)).sum();
        z.px[(bands * BAND + 1 + b) as usize * WORDS + r] as i32 == want
    })
}

fn band<'a>(prog: &'a Prog, t: &'a [Tile; 3]) -> Launch<'a> {
    Launch { prog, params: &[64], tiles: t, first: 0, threads: ROWS }
}
fn tiles(bands: u32, b: u32) -> [Tile; 3] {
    let one = |at| Tile { at, pages: 1 };
    [Tile { at: b * BAND, pages: BAND }, one(bands * BAND), one(bands * BAND + 1 + b)]
}

fn matvec(t: &mut Fed) -> Prog {
    let mut p = Program::<96>::new();
    kernels::matvec8(&mut p);
    Prog::new(t, p.code().unwrap()).unwrap()
}

/// Una matrice più grande della memoria della scheda e della RAM che si può fermare: ogni giro torna
/// giusto, e la parte che ci sta non passa più dal bus.
#[test]
fn tratti_piu_grandi_della_scheda() {
    let w = World::new(3);
    let (mut t, peeks) = team(w, &[FAST]);
    const BANDS: u32 = 16;
    let mut z = Zone::new((BANDS * (BAND + 1) + 1) as usize, 3 * BAND as usize);
    matrix(&mut z, BANDS);
    let (prog, mut s) = (matvec(&mut t), Share::default());
    s.set_room(33 * PAGE); // vettore e otto fasce
    for turn in 0..12 {
        z.px[(BANDS * BAND + 1) as usize * WORDS..].fill(0);
        let before = s.stats();
        let mut last = None;
        for b in 0..BANDS {
            last = Some(launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, b))));
            // Un punto alla volta: il prossimo numero della linea nasce quando questo è arrivato.
            wait(&mut t, w, last.unwrap());
        }
        assert!(last.is_some() && (0..BANDS).all(|b| right(&z, BANDS, b)), "giro {turn}");
        let (now, half) = (s.stats(), (BANDS / 2 * BAND) as u64 * PAGE);
        if turn > 0 {
            assert_eq!(now.local - before.local, half + BANDS as u64 * PAGE, "metà matrice e il vettore dalla copia");
            assert_eq!(now.copies, before.copies, "nessun viavai");
        }
    }
    assert!(s.held() <= 33 * PAGE && s.stats().evicted == 0);
    s.collect(&mut t, &mut z, &w.lines);
    assert!(s.idle() && z.pins.iter().all(|p| *p == 0));
    assert!(peeks[0].borrow().mems <= 9);
    s.forget(&mut t, &mut z);
    assert!(s.held() == 0 && peeks[0].borrow().mems == 0);
}

/// Le fasce calde vengono per ultime: la prima volta le copie si spostano su di loro, quella dopo ci
/// nascono.
#[test]
fn tratti_caldi_imparati() {
    const BANDS: u32 = 16;
    let run = |known: Option<Vec<u8>>| {
        let w = World::new(5);
        let (mut t, _) = team(w, &[FAST]);
        let mut z = Zone::new((BANDS * (BAND + 1) + 1) as usize, 64);
        matrix(&mut z, BANDS);
        z.known = known;
        let (prog, mut s) = (matvec(&mut t), Share::default());
        s.set_room(17 * PAGE); // vettore e quattro fasce
        for turn in 0..12 {
            // Le ultime quattro otto volte per giro, le altre una.
            for b in (0..BANDS).chain((0..28).map(|i| BANDS - 4 + i % 4)) {
                let p = launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, b)));
                wait(&mut t, w, p);
                assert!(right(&z, BANDS, b), "giro {turn} fascia {b}");
            }
        }
        let total: u64 = z.used.iter().map(|&u| u as u64).sum();
        let learned = z.used.iter().map(|&u| (u as u64 * z.used.len() as u64 * 64 / total).min(255) as u8).collect::<Vec<_>>();
        (s.stats(), learned)
    };
    let (first, learned) = run(None);
    let (second, _) = run(Some(learned));
    assert!(first.evicted >= 4, "{first:?}");
    assert!(second.ram < first.ram && second.local > first.local, "{first:?} {second:?}");
    // Il massimo: in ogni giro il vettore 44 volte e le fasce calde 32.
    let best = 12 * (44 + 32 * BAND as u64) * PAGE;
    assert!(second.local * 100 >= best * 98, "{second:?} {best}");
}

/// La scheda ha posto per la matrice e basta. Il vettore, letto da ogni fascia ma riscritto a ogni giro, non
/// scaccia nessuna fascia.
#[test]
fn ingressi_nuovi_a_ogni_giro() {
    let w = World::new(11);
    let (mut t, _) = team(w, &[FAST]);
    const BANDS: u32 = 4;
    let mut z = Zone::new((BANDS * (BAND + 1) + 1) as usize, 64);
    matrix(&mut z, BANDS);
    let (prog, mut s) = (matvec(&mut t), Share::default());
    s.set_room((BANDS * BAND) as u64 * PAGE);
    for turn in 0..12u32 {
        s.changed(&mut t, &mut z, &w.lines, Tile { at: BANDS * BAND, pages: 1 }).unwrap();
        z.px[(BANDS * BAND) as usize * WORDS..][..WORDS].fill(turn.wrapping_mul(0x0123_4567));
        let before = s.stats();
        for b in 0..BANDS {
            let p = launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, b)));
            wait(&mut t, w, p);
            assert!(right(&z, BANDS, b), "giro {turn} fascia {b}");
        }
        s.collect(&mut t, &mut z, &w.lines);
        let now = s.stats();
        if turn > 1 {
            assert_eq!((now.local - before.local, now.copies), ((BANDS * BAND) as u64 * PAGE, before.copies), "giro {turn}");
        }
    }
}

/// Chi scrive un tratto fa buttare la copia: né le schede né la CPU leggono mai dati vecchi.
#[test]
fn tratti_scritti_e_copie_vecchie() {
    let w = World::new(8);
    let (mut t, _) = team(w, &[FAST]);
    let mut z = Zone::new(8, 8);
    let mut p = Program::<64>::new();
    kernels::copy(&mut p);
    let (copy, mut s) = (Prog::new(&mut t, p.code().unwrap()).unwrap(), Share::default());
    s.set_room(64 * PAGE);
    let one = |at| Tile { at, pages: 1 };
    let mut model = vec![[0u32; 8]; 1];
    for step in 0..600u32 {
        let (a, b) = (w.rand(8) as u32, w.rand(8) as u32);
        if step % 5 == 0 {
            while s.changed(&mut t, &mut z, &w.lines, one(a)) == Err(Error::Busy) {
                t.poll().unwrap();
                w.pass(1000);
            }
            z.px[a as usize * WORDS..][..WORDS].fill(step + 1);
            model[0][a as usize] = step + 1;
        } else if a != b {
            let l = Launch { prog: &copy, params: &[], tiles: &[one(a), one(b)], first: 0, threads: WORDS as u32 / 4 };
            let p = launch(&mut s, &mut t, w, &mut z, &l);
            wait(&mut t, w, p);
            model[0][b as usize] = model[0][a as usize];
        }
        s.collect(&mut t, &mut z, &w.lines);
        for (i, &v) in model[0].iter().enumerate() {
            assert!(z.px[i * WORDS..][..WORDS].iter().all(|&x| x == v), "passo {step} pagina {i}");
        }
    }
    // Due tratti diversi che si toccano, e uno si scrive.
    let l = Launch { prog: &copy, params: &[], tiles: &[Tile { at: 0, pages: 2 }, one(1)], first: 0, threads: 4 };
    assert_eq!(s.run(&mut t, &mut z, &w.lines, &l, w.lines.next(0)), Err(Error::Range));
    assert!(s.idle() && z.pins.iter().all(|p| *p == 0));
}

/// Una scheda che si ferma: le copie vanno perse, i dati no, e il lavoro si rifà altrove.
#[test]
fn tratti_e_scheda_ferma() {
    let w = World::new(9);
    let (mut t, peeks) = team(w, &[FAST, CPU]);
    const BANDS: u32 = 4;
    let mut z = Zone::new((BANDS * (BAND + 1) + 1) as usize, 64);
    matrix(&mut z, BANDS);
    let (prog, mut s) = (matvec(&mut t), Share::default());
    t.grant(Grant { devices: 1, power_cap_mw: 0 });
    s.set_room(64 * PAGE);
    for b in 0..BANDS {
        let p = launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, b)));
        wait(&mut t, w, p);
    }
    assert!(s.held() > 0);
    let p = launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, 0)));
    peeks[0].borrow_mut().dead = true;
    assert_eq!(t.wait(p), Err(Error::Lost));
    s.forget(&mut t, &mut z);
    assert!(s.held() == 0 && s.idle() && z.pins.iter().all(|p| *p == 0));
    s.set_room(0);
    t.grant(Grant { devices: 2, power_cap_mw: 0 });
    z.px[(BANDS * BAND + 1) as usize * WORDS..].fill(0);
    for b in 0..BANDS {
        let p = launch(&mut s, &mut t, w, &mut z, &band(&prog, &tiles(BANDS, b)));
        wait(&mut t, w, p);
        assert!(right(&z, BANDS, b));
    }
    assert!(s.held() == 0);
}
