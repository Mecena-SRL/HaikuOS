//! Più schede come una sola: la `Gpu` che il motore vede quando la macchina ne ha più d'una, anche
//! di marche diverse, processore compreso (docs/fusion-gpu.md).
//!
//! - Lavori diversi vanno insieme su schede diverse: ogni comando va dove finirebbe prima, contando
//!   la fila, l'avvio, i dati da portare e il calcolo.
//! - Un lancio in cui ogni filo scrive solo il suo tratto (`Uso::Suo`) si divide tra più schede, in
//!   proporzione alla velocità misurata, se così finisce prima.
//! - Di ogni tratto di memoria si sa chi ha la copia buona e da quale lotto: prima di un comando si
//!   porta ciò che manca, passando dalla RAM, e si aspetta solo chi serve.
//!
//! Un lotto è ciò che una scheda riceve in una volta. Ogni scheda ha la sua linea del tempo; il
//! punto di un invio arriva quando sono arrivati tutti i suoi lotti, dentro `poll`.

use alloc::{boxed::Box, collections::VecDeque, vec, vec::Vec};
use core::mem::{replace, take};
use core::ops::Range;
use core::slice::from_raw_parts_mut;

use haiku_gpu::hal::{rows_len, Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Screen, Slab, Span, Work, ALIGN};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::shape::{self, Uso};
use haiku_gpu::{conform::{self, Failure}, kernels, Code, Op, Program, BUFS};

use crate::model::{plan, sync_ns, Cand, Grant, Job as Load, Strategy, MAX_DEV as CARDS, SPLIT_MARGIN_PCT};

/// Memorie e programmi, al massimo.
const MEMS: usize = 256;
const PIPES: usize = 128;
/// Tratti con storie diverse in una memoria, al massimo.
const SEGS: usize = 4096;
/// Distanza tra i numeri di due lotti: uno troppo lungo per la scheda si divide in due, più volte.
const STEP: u64 = 256;
/// Nessuna copia buona.
const NO: u64 = u64::MAX;
const ALL: (Work, Work) = (Work::ALL, Work::ALL);
/// Code offerte al motore: servono a chi ha lavori che non si aspettano tra loro.
const QUEUES: &[Work] = &[Work::COPY.or(Work::COMPUTE); 4];
/// RAM usata per misurare una scheda nuova.
const PROBE: usize = 256 << 10;

/// Come un comando usa un tratto di memoria.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    /// Lo riscrive tutto: ciò che c'era non serve.
    Write,
    Both,
}

/// Un tratto di memoria con la stessa storia. I lotti già arrivati valgono 0.
#[derive(Clone, Copy, PartialEq)]
struct Seg {
    end: u64,
    /// Vale tutto questa parola: chi la vuole la scrive da sé.
    fill: Option<u32>,
    /// Chi ha scritto la copia buona in RAM, e in quale lotto.
    ram: Option<(usize, u64)>,
    /// Da quale lotto di ogni scheda è buona la copia nella sua memoria.
    at: [u64; CARDS],
    /// Ultimo lotto di ogni scheda che tocca questo tratto in RAM.
    last: [u64; CARDS],
}

struct Vmem {
    len: u64,
    /// Ogni scheda con memoria propria ne tiene lì una copia.
    local: bool,
    /// La RAM. Per la memoria delle schede nasce quando i dati devono passarci.
    ram: Option<Part>,
    dma: Option<Dma>,
    /// La RAM come la vede ogni scheda, e la copia nella sua memoria.
    view: [Option<Mem>; CARDS],
    copy: [Option<Mem>; CARDS],
    segs: Vec<Seg>,
    /// Ultimo invio che ha messo da parte i tratti com'erano.
    kept: u64,
}

impl Vmem {
    /// I tratti dentro `s`, e quanti byte ne prende ognuno.
    fn over(&self, s: Span) -> impl Iterator<Item = (&Seg, u64)> {
        let (from, mut at) = (self.segs.partition_point(|g| g.end <= s.off), s.off);
        self.segs[from..].iter().map_while(move |g| {
            let n = g.end.min(s.end()) - at;
            at += n;
            (n > 0).then_some((g, n))
        })
    }
}

struct Vpipe {
    on: [Option<Pipe>; CARDS],
    /// Picosecondi per filo su ogni scheda: a occhio, e misurati.
    guess: [u64; CARDS],
    ps: [u64; CARDS],
    /// Se ci ha già girato, e con quanti fili è stato misurato, al massimo.
    seen: [bool; CARDS],
    most: [u32; CARDS],
    uses: [Uso; BUFS],
    /// Buffer riscritti per intero (`shape::fills`).
    fills: u8,
    bufs: usize,
    block: u32,
}

impl Vpipe {
    /// La misura vale per un lancio di `threads` fili: un lancio corto conta soprattutto l'attesa.
    fn known(&self, k: usize, threads: u32) -> bool {
        threads / 16 <= self.most[k]
    }

    /// Picosecondi per filo in un lancio di `threads` fili sulla scheda `k`.
    fn pace(&self, k: usize, threads: u32) -> u64 {
        if self.most[k] == 0 || self.known(k, threads) { self.ps[k] } else { self.ps[k].min(self.guess[k]) }
    }
}

/// Un comando per una scheda, coi parametri e i buffer di un lancio a parte.
struct Own(Cmd<'static>, Vec<u32>, Vec<Span>);

impl Own {
    fn cmd(&self) -> Cmd<'_> {
        match self.0 {
            Cmd::Dispatch { pipe, first, threads, .. } => Cmd::Dispatch { pipe, params: &self.1, bufs: &self.2, first, threads },
            Cmd::DispatchUpTo { pipe, threads, count, .. } => Cmd::DispatchUpTo { pipe, params: &self.1, bufs: &self.2, threads, count },
            c => c,
        }
    }
}

#[derive(Default)]
struct Batch {
    cmds: Vec<Own>,
    wait: Vec<Point>,
    value: u64,
    /// Chi l'ha chiesto (`Host::who`).
    who: u8,
    /// Numeri liberi prima di `value`, per dividere il lotto.
    room: u64,
    /// Stima di tutto il lotto e del solo calcolo; i lanci che ne impareranno.
    ns: u64,
    calc: u64,
    runs: Vec<(Pipe, u32)>,
}

/// Velocità misurate di una scheda.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speed {
    pub launch_ns: u64,
    /// Operazioni della lingua al microsecondo.
    pub ops_us: u64,
    /// Picosecondi per portare un byte tra la RAM e la scheda.
    pub byte_ps: u64,
}

struct Card<'a> {
    gpu: Box<dyn Gpu + 'a>,
    line: u8,
    /// Ciò che le si può chiedere, oltre allo schermo; e se lavora nella memoria sua.
    work: Work,
    far: bool,
    speed: Speed,
    alive: bool,
    /// Numero del lotto aperto.
    value: u64,
    open: Batch,
    /// Lotti chiusi, e lotti che la scheda ha già preso.
    queue: VecDeque<Batch>,
    flying: VecDeque<Batch>,
    /// Lotti delle altre schede già aspettati.
    seen: [u64; CARDS],
    /// Barriera da mettere prima del prossimo comando; l'ultimo era un trasferimento nostro.
    bar: (Work, Work),
    moving: bool,
    /// Stima di tutto ciò che non ha finito.
    busy: u64,
    /// Quando ha cominciato il primo lotto in volo, e quando si è guardato l'ultima volta (µs).
    since: u64,
    looked: u64,
    /// Fili lanciati in tutto.
    threads: u64,
}

struct Job {
    signal: Point,
    parts: [u64; CARDS],
}

/// L'invio che si sta preparando.
struct Now {
    /// Ultimo lotto di ogni scheda che lavora per lui, o per chi lo precede nella sua coda.
    parts: [u64; CARDS],
    /// Lotti da aspettare, e quali schede lo fanno già.
    gate: [u64; CARDS],
    gated: u8,
    /// Le memorie com'erano: se qualcosa non va, non è partito niente.
    undo: Vec<(Mem, Vec<Seg>)>,
}

type Piece<'c> = (usize, Cmd<'c>);

pub struct Team<'a, H: Host> {
    host: H,
    lines: &'a Lines,
    info: Info,
    cards: Vec<Card<'a>>,
    allow: u8,
    mems: Slab<Vmem, MEMS>,
    pipes: Slab<Vpipe, PIPES>,
    screens: Vec<Screen>,
    /// Scheda e schermo suo di ogni schermo.
    shows: Vec<(usize, u8)>,
    /// `parts` dell'ultimo invio di ogni coda.
    tail: [[u64; CARDS]; QUEUES.len()],
    jobs: Vec<Job>,
    count: u64,
    fault: Option<Error>,
}

/// Operazioni di un filo, a occhio: un ciclo vale otto giri. Poi si misura.
fn weight(code: Code<'_>) -> u64 {
    let (mut n, mut each) = (1, 1);
    for o in code.ops() {
        match o {
            Op::Loop => each = (each * 8).min(1 << 24),
            Op::EndLoop => each = (each / 8).max(1),
            _ => n += each,
        }
    }
    n
}

/// Il pezzo più piccolo in cui si divide un lancio; niente se i fili scrivono dove vogliono.
fn unit(p: &Vpipe, bufs: &[Span], first: u32, threads: u32) -> Option<u32> {
    let (all, mut unit) = ((threads as u64).next_multiple_of(p.block as u64), p.block);
    for (i, b) in bufs.iter().enumerate() {
        let passo = match p.uses[i] {
            u @ Uso::Suo { passo } if u.apart(first, all) => passo as u64,
            Uso::Suo { .. } | Uso::Ovunque => return None,
            _ => continue,
        };
        // Nessun altro buffer guarda dove questo scrive.
        if bufs.iter().enumerate().any(|(j, o)| i != j && p.uses[j] != Uso::Nessuno && b.overlaps(o)) {
            return None;
        }
        while unit as u64 * passo % ALIGN != 0 {
            unit *= 2;
        }
    }
    (first as u64 + all <= 1 << 32).then_some(unit)
}

impl<'a, H: Host> Team<'a, H> {
    pub fn new(host: H, lines: &'a Lines) -> Self {
        let info = Info {
            name: "nessuna scheda",
            class: Class::Cpu,
            isa: Isa::Mixed,
            units: 0,
            local: 0,
            shared: 0,
            queues: &[Work(0)],
            waits: false,
            tick_ps: 0,
            video: &[],
        };
        Team {
            host,
            lines,
            info,
            cards: Vec::new(),
            allow: !0,
            mems: Slab::new(),
            pipes: Slab::new(),
            screens: Vec::new(),
            shows: Vec::new(),
            tail: [[0; CARDS]; QUEUES.len()],
            jobs: Vec::new(),
            count: 0,
            fault: None,
        }
    }

    /// Prende una scheda, che da qui usa la linea del tempo `line`: la prova (`conform`) e la misura.
    /// Se sbaglia non calcola, e qui si dice che cosa ha sbagliato; lo schermo lo dà solo se è di una
    /// macchina virtuale, dove i pixel fanno un'altra strada. I programmi già tradotti non le toccano.
    pub fn add(&mut self, mut gpu: Box<dyn Gpu + 'a>, line: u8) -> Result<(), Failure> {
        let (k, mut i) = (self.cards.len(), *gpu.info());
        if k == CARDS {
            return Err(("posto", Some(Error::NoSpace)));
        }
        let tried = if i.queues[0].has(QUEUES[0]) {
            let run = conform::run(&mut *gpu, self.lines, line, &|| self.host.now_us());
            run.and_then(|_| self.probe(&mut *gpu, line).map_err(|e| ("misura", Some(e)))).map(Some)
        } else {
            Ok(None)
        };
        let speed = tried.unwrap_or(None);
        let work = if speed.is_some() { i.queues[0] } else { Work(0) };
        if speed.is_none() {
            (i.units, i.local) = (0, 0);
        }
        let screens = if tried.is_ok() || i.class == Class::Virtual { gpu.screens() } else { &[] };
        self.shows.extend((0..screens.len()).map(|s| (k, s as u8)));
        self.screens.extend(screens);
        let (n, queues) = (self.info, if speed.is_some() { QUEUES } else { self.info.queues });
        self.info = Info { queues, waits: false, tick_ps: 0, ..i };
        if k > 0 {
            let (class, units, local, shared) = (n.class.max(i.class), n.units + i.units, n.local.max(i.local), n.shared.max(i.shared));
            self.info = Info { name: "più schede", class, isa: Isa::Mixed, units, local, shared, queues, ..n };
        }
        let now = self.host.now_us();
        self.cards.push(Card {
            gpu,
            line,
            work,
            far: i.local > 0,
            speed: speed.unwrap_or_default(),
            alive: true,
            value: self.lines.next(line).value.next_multiple_of(STEP) + STEP,
            open: Batch::default(),
            queue: VecDeque::new(),
            flying: VecDeque::new(),
            seen: [0; CARDS],
            bar: (Work(0), Work(0)),
            moving: false,
            busy: 0,
            since: now,
            looked: now,
            threads: 0,
        });
        tried.map(|_| ())
    }

    /// Quali schede può usare chi calcola; gli schermi restano alla scheda che li ha.
    pub fn grant(&mut self, g: Grant) {
        self.allow = g.devices;
    }

    /// Le schede: cosa dichiarano, quanto vanno (zero: solo schermo), se rispondono, quanti fili
    /// hanno avuto in tutto.
    pub fn cards(&self) -> impl Iterator<Item = (&Info, Speed, bool, u64)> {
        self.cards.iter().map(|c| (c.gpu.info(), c.speed, c.alive, c.threads))
    }

    /// La scheda di uno schermo.
    pub fn shown_by(&self, screen: usize) -> Option<&Info> {
        self.shows.get(screen).map(|s| self.cards[s.0].gpu.info())
    }

    /// Un punto che non arriverà più: il suo invio è andato perso con una scheda.
    pub fn lost(&self, p: Point) -> bool {
        !self.lines.reached(p) && !self.jobs.iter().any(|j| j.signal.line == p.line && j.signal.value >= p.value)
    }

    /// Aspetta un punto, per chi non ha altro da fare. Il limite di tempo lo tengono i driver.
    pub fn wait(&mut self, p: Point) -> Result<(), Error> {
        while !self.lines.reached(p) {
            self.poll()?;
            if self.lost(p) {
                return Err(Error::Lost);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }

    fn probe(&mut self, gpu: &mut dyn Gpu, line: u8) -> Result<Speed, Error> {
        const N: u32 = 4096;
        let far = gpu.info().local > 0;
        let mut p = Program::<128>::new();
        kernels::splitmix_sum(&mut p);
        let code = p.code().map_err(Error::Program)?;
        let (pipe, turn) = (gpu.pipeline(code)?, weight(code) / 8);
        let (a, b) = (self.host.dma(PROBE).ok_or(Error::NoSpace)?, self.host.dma(PROBE).ok_or(Error::NoSpace)?);
        // SAFETY: RAM nostra; torna al kernel dopo `free`.
        let see = |g: &mut dyn Gpu, d: &Dma| unsafe { g.import(&[Part { addr: d.at(), len: PROBE }]) };
        let (src, dst) = (see(gpu, &a)?, if far { gpu.alloc(PROBE as u64, Heap::Local)? } else { see(gpu, &b)? });
        let [src, dst] = [src, dst].map(|mem| Span { mem, off: 0, len: PROBE as u64 });
        let (lines, host) = (self.lines, &self.host);
        // `n` invii uguali, uno dietro l'altro; a coda piena si aspetta che finisca ciò che ha.
        let mut ns = |c: Cmd<'_>, n: u32| {
            let (p, t) = (lines.next(line), host.now_us());
            let at = |i: u32| Point { value: p.value + i as u64, ..p };
            for i in 0..n {
                match gpu.submit(0, &[c], &[], at(i)) {
                    Err(Error::Busy) if i > 0 => {
                        conform::wait(gpu, lines, at(i - 1), &|| host.now_us())?;
                        gpu.submit(0, &[c], &[], at(i))?;
                    }
                    r => r?,
                }
            }
            conform::wait(gpu, lines, at(n - 1), &|| host.now_us()).map(|_| (host.now_us() - t) * 1000)
        };
        // Sempre di più finché si misura bene: quanti, e in quanto tempo.
        let long = |ns: &mut dyn FnMut(u32) -> Result<u64, Error>, most: u32| {
            let mut n = 1;
            loop {
                let t = ns(n)?;
                if t > 2_000_000 || n == most {
                    return Ok((n as u64, t));
                }
                n *= 4;
            }
        };
        let out = [Span { len: N as u64 * 8, ..dst }];
        // Il più corto di quattro: gli altri hanno aspettato qualcosa.
        let one = Cmd::Dispatch { pipe, params: &[1, 2, 0, 1, !0], bufs: &out, first: 0, threads: p.block };
        let mut launch_ns = (0..4).try_fold(u64::MAX, |t, _| ns(one, 1).map(|n| n.min(t)))?;
        let (per, t) = long(&mut |per| ns(Cmd::Dispatch { pipe, params: &[1, 2, 0, per, !0], bufs: &out, first: 0, threads: N }, 1), 4096)?;
        let ops_us = (N as u64 * per * turn * 1000 / t.saturating_sub(launch_ns).max(1)).max(1);
        launch_ns = launch_ns.saturating_sub(p.block as u64 * turn * 1000 / ops_us);
        let (n, t) = long(&mut |n| ns(Cmd::Copy { src, dst }, n), 64)?;
        // Senza memoria propria una copia legge e scrive la RAM: vale il doppio.
        let byte_ps = t.saturating_sub(launch_ns) * 1000 / (n * PROBE as u64 * if far { 1 } else { 2 });
        gpu.drop_pipeline(pipe).and(gpu.free(src.mem)).and(gpu.free(dst.mem))?;
        self.host.free(a);
        self.host.free(b);
        Ok(Speed { launch_ns, ops_us, byte_ps: byte_ps.max(1) })
    }

    /// La scheda `k` lavora sulla sua copia, non in RAM.
    fn direct(&self, k: usize, m: &Vmem) -> bool {
        m.local && self.cards[k].far
    }

    fn reached(&self, k: usize, value: u64) -> bool {
        self.lines.reached(Point { line: self.cards[k].line, value })
    }

    // ---- Memoria -------------------------------------------------------------------------------

    /// La RAM di una memoria vista dalla scheda `k`.
    fn view(&mut self, k: usize, mem: Mem) -> Result<Mem, Error> {
        let m = self.mems.get_mut(mem.0)?;
        if let Some(v) = m.view[k] {
            return Ok(v);
        }
        let part = match m.ram {
            Some(p) => p,
            None => {
                let d = self.host.dma(m.len as usize).ok_or(Error::NoSpace)?;
                // Nasce a zero: chi vuole zeri li ha già.
                m.segs.iter_mut().filter(|g| g.fill == Some(0)).for_each(|g| g.ram = Some((k, 0)));
                *m.ram.insert(Part { addr: m.dma.insert(d).at(), len: m.len as usize })
            }
        };
        // SAFETY: RAM nostra, o data a `import`, fino a `free`.
        // Una scheda che non arriva a quella RAM lascia fare alle altre.
        let v = unsafe { self.cards[k].gpu.import(&[part]) }.map_err(|e| if e == Error::Range { Error::NoSpace } else { e })?;
        m.view[k] = Some(v);
        Ok(v)
    }

    /// Dove la scheda `k` lavora su una memoria: la sua copia, che se manca nasce ora, o la RAM.
    fn home(&mut self, k: usize, mem: Mem) -> Result<Mem, Error> {
        if !self.direct(k, self.mems.get(mem.0)?) {
            return self.view(k, mem);
        }
        let m = self.mems.get_mut(mem.0)?;
        if m.copy[k].is_none() {
            m.copy[k] = Some(self.cards[k].gpu.alloc(m.len, Heap::Local)?);
            m.segs.iter_mut().filter(|g| g.fill == Some(0)).for_each(|g| g.at[k] = 0);
        }
        m.copy[k].ok_or(Error::Handle)
    }

    /// Taglia i tratti di una memoria ai bordi di `s` e dice quali ci stanno dentro.
    fn split(&mut self, s: Span, now: &mut Now) -> Result<Range<usize>, Error> {
        let (count, m) = (self.count, self.mems.get_mut(s.mem.0)?);
        if replace(&mut m.kept, count) != count {
            now.undo.push((s.mem, m.segs.clone()));
        }
        let mut cut = |at: u64| {
            let i = m.segs.partition_point(|g| g.end <= at);
            let inside = i < m.segs.len() && at > if i == 0 { 0 } else { m.segs[i - 1].end };
            if inside {
                m.segs.insert(i, Seg { end: at, ..m.segs[i] });
            }
            i + inside as usize
        };
        let r = cut(s.off)..cut(s.end());
        if m.segs.len() > SEGS { Err(Error::NoSpace) } else { Ok(r) }
    }

    fn seg(&mut self, mem: Mem, i: usize) -> Result<&mut Seg, Error> {
        self.mems.get_mut(mem.0)?.segs.get_mut(i).ok_or(Error::Handle)
    }

    /// Chi ha la copia buona di un tratto che in RAM è vecchio: la scheda che la porta prima.
    fn owner(&self, g: &Seg) -> Option<usize> {
        (0..self.cards.len()).filter(|&o| g.at[o] != NO).min_by_key(|&o| self.cards[o].speed.byte_ps)
    }

    // ---- Lotti ---------------------------------------------------------------------------------

    fn close(&mut self, k: usize) {
        let (who, c) = (self.host.who(), &mut self.cards[k]);
        if !c.open.cmds.is_empty() {
            let b = take(&mut c.open);
            c.busy += c.speed.launch_ns;
            c.queue.push_back(Batch { value: c.value, who, room: STEP, ns: b.ns + c.speed.launch_ns, ..b });
            c.value += STEP;
        }
    }

    /// Da qui in poi la scheda `k` lavora solo quando la scheda `o` ha finito il lotto `v`.
    fn after(&mut self, k: usize, o: usize, v: u64) {
        if k == o || v <= self.cards[k].seen[o] || self.reached(o, v) {
            return;
        }
        if v == self.cards[o].value {
            self.close(o);
        }
        // Ciò che è già pronto parte senza aspettare.
        if !self.cards[k].open.cmds.is_empty() {
            self.close(k);
        }
        let p = Point { line: self.cards[o].line, value: v };
        let c = &mut self.cards[k];
        c.seen[o] = v;
        c.open.wait.retain(|w| w.line != p.line);
        c.open.wait.push(p);
    }

    /// Mette un comando nel lotto aperto. `moves`: è un trasferimento nostro. Tra un trasferimento e
    /// un comando serve sempre una barriera, tra due trasferimenti mai: toccano tratti diversi.
    fn push(&mut self, k: usize, c: Own, ns: u64, moves: bool, now: &mut Now) {
        let card = &mut self.cards[k];
        if replace(&mut card.moving, moves) != moves {
            card.bar = ALL;
        }
        let (after, before) = replace(&mut card.bar, (Work(0), Work(0)));
        if after.0 | before.0 != 0 {
            card.open.cmds.push(Own(Cmd::Barrier { after, before }, vec![], vec![]));
        }
        card.open.cmds.push(c);
        card.open.ns += ns;
        card.busy += ns;
        now.parts[k] = card.value;
    }

    fn carry(&mut self, k: usize, src: Mem, dst: Mem, s: Span, now: &mut Now) {
        let [src, dst] = [src, dst].map(|mem| Span { mem, ..s });
        self.push(k, Own(Cmd::Copy { src, dst }, vec![], vec![]), s.len * self.cards[k].speed.byte_ps / 1000, true, now);
    }

    /// Aspetta che nessuno stia più toccando in RAM il tratto `i`.
    fn alone(&mut self, k: usize, mem: Mem, i: usize) -> Result<(), Error> {
        let last = self.seg(mem, i)?.last;
        (0..self.cards.len()).for_each(|o| self.after(k, o, last[o]));
        Ok(())
    }

    /// Fa in modo che il tratto `i` (byte `s`) sia buono in RAM, e che `k` aspetti che lo sia.
    fn saved(&mut self, k: usize, s: Span, i: usize, now: &mut Now) -> Result<(), Error> {
        let g = *self.seg(s.mem, i)?;
        let (o, v) = match (g.ram, g.fill) {
            (Some(r), _) => r,
            (None, Some(value)) => {
                let dst = Span { mem: self.view(k, s.mem)?, ..s };
                self.alone(k, s.mem, i)?;
                self.push(k, Own(Cmd::Fill { dst, value }, vec![], vec![]), s.len * self.cards[k].speed.byte_ps / 1000, true, now);
                (k, self.cards[k].value)
            }
            (None, None) => {
                let o = self.owner(&g).ok_or(Error::Lost)?;
                let (src, dst) = (self.home(o, s.mem)?, self.view(o, s.mem)?);
                self.alone(o, s.mem, i)?;
                self.carry(o, src, dst, s, now);
                (o, self.cards[o].value)
            }
        };
        let g = self.seg(s.mem, i)?;
        g.ram = Some((o, v));
        g.last[o] = g.last[o].max(v);
        self.after(k, o, v);
        Ok(())
    }

    /// Prima di un comando: la scheda `k` ha dati buoni in `s`, se li legge, e nessuno è di mezzo.
    fn ready(&mut self, k: usize, s: Span, u: Use, now: &mut Now) -> Result<(), Error> {
        let direct = self.direct(k, self.mems.get(s.mem.0)?);
        let mut at = s.off;
        for i in self.split(s, now)? {
            let g = *self.seg(s.mem, i)?;
            let part = Span { off: at, len: g.end - at, ..s };
            at = g.end;
            if !direct {
                if u != Use::Write {
                    self.saved(k, part, i, now)?;
                }
                if u != Use::Read {
                    self.alone(k, s.mem, i)?;
                }
            } else if u != Use::Write && g.at[k] == NO {
                let dst = self.home(k, s.mem)?;
                if let Some(value) = g.fill {
                    self.push(k, Own(Cmd::Fill { dst: Span { mem: dst, ..part }, value }, vec![], vec![]), 0, true, now);
                } else {
                    self.saved(k, part, i, now)?;
                    let src = self.view(k, s.mem)?;
                    self.carry(k, src, dst, part, now);
                }
                let v = self.cards[k].value;
                let g = self.seg(s.mem, i)?;
                g.at[k] = v;
                if g.fill.is_none() {
                    g.last[k] = v;
                }
            }
        }
        Ok(())
    }

    /// Dopo un comando della scheda `k`: chi tocca `s` e chi ne ha la copia buona.
    fn mark(&mut self, k: usize, s: Span, u: Use, now: &mut Now) -> Result<(), Error> {
        let (r, v, direct) = (self.split(s, now)?, self.cards[k].value, self.direct(k, self.mems.get(s.mem.0)?));
        for g in &mut self.mems.get_mut(s.mem.0)?.segs[r.clone()] {
            if !direct {
                g.last[k] = v;
            }
            if u != Use::Read {
                (g.fill, g.ram, g.at) = (None, (!direct).then_some((k, v)), [NO; CARDS]);
                if direct {
                    g.at[k] = v;
                }
            }
        }
        self.tidy(s.mem, r)
    }

    /// I lotti arrivati valgono 0; storie ormai uguali tornano un tratto solo.
    fn tidy(&mut self, mem: Mem, r: Range<usize>) -> Result<(), Error> {
        let (cards, lines, segs) = (&self.cards, self.lines, &mut self.mems.get_mut(mem.0)?.segs);
        let old = |o: usize, v: &mut u64| {
            if *v != NO && lines.reached(Point { line: cards[o].line, value: *v }) {
                *v = 0;
            }
        };
        let (from, to) = (r.start.saturating_sub(1), r.end.min(segs.len() - 1));
        for g in &mut segs[from..=to] {
            for o in 0..cards.len() {
                old(o, &mut g.at[o]);
                old(o, &mut g.last[o]);
            }
            if let Some((o, v)) = &mut g.ram {
                old(*o, v);
            }
        }
        for i in (from..to).rev() {
            if segs[i] == (Seg { end: segs[i].end, ..segs[i + 1] }) {
                segs.remove(i);
            }
        }
        Ok(())
    }

    // ---- Chi fa che cosa -----------------------------------------------------------------------

    /// I tratti che un comando tocca, e come.
    fn touches(&self, c: &Cmd<'_>) -> [Option<(Span, Use)>; BUFS] {
        let mut t = [None; BUFS];
        let mut put = |i: usize, s: Span, u| t[i] = (s.len > 0).then_some((s, u));
        match *c {
            Cmd::Copy { src, dst } => {
                put(0, src, Use::Read);
                put(1, dst, Use::Write);
            }
            Cmd::Fill { dst, .. } => put(0, dst, Use::Write),
            // Tra una riga e l'altra resta ciò che c'era.
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                put(0, Span { len: rows_len(sp, line, rows), ..src }, Use::Read);
                put(1, Span { len: rows_len(dp, line, rows), ..dst }, Use::Both);
            }
            Cmd::Present { src, .. } => put(0, src, Use::Read),
            Cmd::Dispatch { pipe, bufs, first, threads, .. } => {
                let Ok(p) = self.pipes.get(pipe.0) else { return t };
                for (i, (b, u)) in bufs.iter().zip(p.uses).enumerate() {
                    let n = (threads as u64).next_multiple_of(p.block as u64);
                    let (from, to) = u.range(first, n, b.len);
                    let how = match u {
                        Uso::Legge => Use::Read,
                        _ if p.fills >> i & 1 != 0 && u.apart(first, n) => Use::Write,
                        _ => Use::Both,
                    };
                    put(i, Span { mem: b.mem, off: b.off + from, len: to - from }, how);
                }
            }
            Cmd::DispatchUpTo { .. } | Cmd::Barrier { .. } | Cmd::Timestamp { .. } => {}
        }
        t
    }

    fn able(&self, k: usize, c: &Cmd<'_>) -> bool {
        let card = &self.cards[k];
        let has = |w| self.allow >> k & 1 != 0 && card.work.has(w);
        card.alive
            && match *c {
                Cmd::Present { screen, .. } => self.shows[screen as usize].0 == k,
                Cmd::Dispatch { pipe, .. } => has(Work::COMPUTE) && self.pipes.get(pipe.0).is_ok_and(|p| p.on[k].is_some()),
                _ => has(Work::COPY),
            }
    }

    /// Stima di ciò che la scheda `k` ha ancora da fare, in ns.
    fn backlog(&self, k: usize) -> u64 {
        let c = &self.cards[k];
        c.busy - c.flying.front().map_or(0, |b| b.ns.min(self.host.now_us().saturating_sub(c.since) * 1000))
    }

    /// Stima del solo comando, coi dati al loro posto: tutto, e la parte di calcolo (ns).
    fn work(&self, k: usize, c: &Cmd<'_>) -> (u64, u64) {
        let run = match *c {
            Cmd::Dispatch { pipe, threads, .. } => self.pipes.get(pipe.0).map_or(0, |p| threads.div_ceil(p.block) as u64 * p.block as u64 * p.pace(k, threads) / 1000),
            _ => 0,
        };
        // In RAM una scheda lontana va al passo del collegamento; le altre pagano solo le copie.
        let far = self.cards[k].far || !matches!(c, Cmd::Dispatch { .. });
        let slow = |s: &Span| far && self.mems.get(s.mem.0).is_ok_and(|m| !self.direct(k, m));
        let bytes: u64 = self.touches(c).iter().flatten().filter(|(s, _)| slow(s)).map(|(s, _)| s.len).sum();
        (run + bytes * self.cards[k].speed.byte_ps / 1000, run)
    }

    /// Tra quanti ns la scheda `k` avrebbe finito `c`: la fila, i dati da portare, il lavoro.
    fn cost(&self, k: usize, c: &Cmd<'_>) -> u64 {
        let (mut start, mut ps) = (self.backlog(k), 0);
        for (s, u) in self.touches(c).into_iter().flatten() {
            let Ok(m) = self.mems.get(s.mem.0) else { continue };
            let direct = self.direct(k, m);
            for (g, n) in m.over(s).filter(|(g, _)| u != Use::Write && g.fill.is_none() && !(direct && g.at[k] != NO)) {
                if direct {
                    ps += n * self.cards[k].speed.byte_ps;
                }
                let o = match g.ram {
                    Some((o, v)) if o == k || self.reached(o, v) => continue,
                    Some((o, _)) => o,
                    None => {
                        let Some(o) = self.owner(g) else { continue };
                        ps += n * self.cards[o].speed.byte_ps;
                        o
                    }
                };
                start = start.max(self.backlog(o) + self.cards[o].speed.launch_ns);
            }
        }
        start + self.cards[k].speed.launch_ns + ps / 1000 + self.work(k, c).0
    }

    /// Riunire poi ciò che un pezzo ha scritto con il resto, che sta sulla scheda `big` (ns).
    fn join(&self, k: usize, c: &Cmd<'_>, big: usize) -> u64 {
        let wrote = |(s, u): &(Span, Use)| if *u != Use::Read && self.mems.get(s.mem.0).is_ok_and(|m| m.local) { s.len } else { 0 };
        let ps: u64 = [k, big].iter().map(|&k| &self.cards[k]).filter(|c| c.far).map(|c| c.speed.byte_ps).sum();
        if k == big { 0 } else { self.touches(c).iter().flatten().map(wrote).sum::<u64>() * ps / 1000 }
    }

    /// Chi fa un comando: la scheda che lo finirebbe prima o, per un lancio, i pezzi di più schede.
    fn cut<'c>(&self, c: &Cmd<'c>, ban: u8) -> Result<Vec<Piece<'c>>, Error> {
        let able = move || (0..self.cards.len()).filter(move |&k| ban >> k & 1 == 0 && self.able(k, c));
        let none = if ban == 0 { Error::Unsupported } else { Error::NoSpace };
        let (mut t, big) = able().map(|k| (self.cost(k, c), k)).min().ok_or(none)?;
        let mut best = vec![(big, *c)];
        let Cmd::Dispatch { pipe, params, bufs, first, threads } = *c else { return Ok(best) };
        let p = self.pipes.get(pipe.0)?;
        // Si divide solo ciò di cui si sa quanto dura: prima lo fa una volta la scheda migliore.
        let Some(unit) = unit(p, bufs, first, threads).filter(|&u| threads > u && p.known(big, threads)) else { return Ok(best) };
        let piece = |first, threads| Cmd::Dispatch { pipe, params, bufs, first, threads };
        // Da "quanti fili a chi" ai pezzi, e tra quanto finisce l'ultimo.
        let pieces = |v: &[(usize, u32)]| {
            let mut at = first;
            let next = |&(k, n): &(usize, u32)| {
                at = at.wrapping_add(n);
                (k, piece(at.wrapping_sub(n), n))
            };
            v.iter().map(next).collect::<Vec<Piece<'c>>>()
        };
        let end = |v: &[Piece<'_>]| v.iter().map(|(k, c)| self.cost(*k, c) + self.join(*k, c, big)).max().unwrap_or(0) + sync_ns(v.len());
        // Ogni scheda ha ciò che paga comunque e ciò che paga per ogni pezzo.
        let units = threads.div_ceil(unit) as u64;
        let cands = able().map(|id| {
            let launch_ns = self.cost(id, &piece(first, 0));
            let all = self.cost(id, c) + self.join(id, c, big);
            Cand { id, launch_ns, unit_ps: ((all - launch_ns.min(all)) * 1000 / units).max(1), power_mw: 0 }
        });
        if let Ok(p) = plan(&cands.collect::<Vec<_>>(), &Load::new(units, 0), Strategy::All, u32::MAX) {
            let mut left = threads;
            let give = (0..CARDS).filter(|&k| p.share[k] > 0).map(|k| {
                let n = left.min((p.share[k] * unit as u64).min(left as u64) as u32);
                left -= n;
                (k, n)
            });
            let v = pieces(&give.collect::<Vec<_>>());
            let e = end(&v);
            if v.len() > 1 && e * 100 < t * (100 - SPLIT_MARGIN_PCT) {
                (t, best) = (e, v);
            }
        }
        // A parità, o quasi, ognuno tiene i dati che ha già: niente viaggi e niente attese.
        if let Some(v) = self.follow(p, bufs, first, threads, unit).filter(|v| v.iter().all(|v| able().any(|k| k == v.0))) {
            let v = pieces(&v);
            if end(&v) * 100 < t * (100 + SPLIT_MARGIN_PCT) {
                best = v;
            }
        }
        Ok(best)
    }

    /// Il taglio che segue i dati: ogni tratto del buffer scritto più grande a chi ce l'ha già.
    fn follow(&self, p: &Vpipe, bufs: &[Span], first: u32, threads: u32, unit: u32) -> Option<Vec<(usize, u32)>> {
        let own = bufs.iter().zip(p.uses).filter_map(|(b, u)| if let Uso::Suo { passo } = u { Some((b, passo as u64)) } else { None });
        let (b, passo) = own.max_by_key(|b| b.1)?;
        let (from, to) = Uso::Suo { passo: passo as u32 }.range(first, threads as u64, b.len);
        let s = Span { mem: b.mem, off: b.off + from, len: to - from };
        let (mut v, mut at, mut done) = (Vec::<(usize, u32)>::new(), 0, 0);
        for (g, n) in self.mems.get(b.mem.0).ok()?.over(s) {
            at += n;
            let to = if at == s.len { threads } else { ((at / passo) as u32 / unit * unit).min(threads) };
            let has = |k: &usize| g.at[*k] != NO;
            let k = v.last().map(|l| l.0).filter(has).or_else(|| (0..CARDS).find(has)).or(g.ram.map(|r| r.0))?;
            let n = to - replace(&mut done, to);
            match v.last_mut() {
                Some(l) if l.0 == k => l.1 += n,
                _ if n > 0 => v.push((k, n)),
                _ => {}
            }
        }
        (done == threads && (2..=CARDS).contains(&v.len())).then_some(v)
    }

    /// Un comando coi riferimenti della scheda `k`; le memorie che le mancano nascono qui. `count`: è
    /// un lancio intero, e quanti blocchi ha lo dice quella memoria.
    fn translate(&mut self, k: usize, c: &Cmd<'_>, count: Option<Span>) -> Result<Own, Error> {
        let mut on = |s: Span| -> Result<Span, Error> { Ok(Span { mem: self.home(k, s.mem)?, ..s }) };
        let c = match *c {
            Cmd::Copy { src, dst } => Cmd::Copy { src: on(src)?, dst: on(dst)? },
            Cmd::Fill { dst, value } => Cmd::Fill { dst: on(dst)?, value },
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => Cmd::CopyRect { src: on(src)?, sp, dst: on(dst)?, dp, line, rows },
            Cmd::Present { screen, src, pitch, rect } => {
                let src = on(src)?;
                Cmd::Present { screen: self.shows[screen as usize].1, src, pitch, rect }
            }
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                let bufs = bufs.iter().map(|b| on(*b)).collect::<Result<_, _>>()?;
                let count = count.map(&mut on).transpose()?;
                let pipe = self.pipes.get(pipe.0)?.on[k].ok_or(Error::Unsupported)?;
                let c = match count {
                    Some(count) => Cmd::DispatchUpTo { pipe, params: &[], bufs: &[], threads, count },
                    None => Cmd::Dispatch { pipe, params: &[], bufs: &[], first, threads },
                };
                return Ok(Own(c, params.to_vec(), bufs));
            }
            Cmd::DispatchUpTo { .. } | Cmd::Barrier { .. } | Cmd::Timestamp { .. } => return Err(Error::Unsupported),
        };
        Ok(Own(c, vec![], vec![]))
    }

    /// Un pezzo sulla scheda `k`: aspetta chi deve, porta i dati, si mette in fila.
    fn run(&mut self, k: usize, c: &Cmd<'_>, own: Own, count: Option<Span>, now: &mut Now) -> Result<(), Error> {
        if now.gated >> k & 1 == 0 {
            now.gated |= 1 << k;
            if !self.reached(k, now.gate[k]) {
                self.cards[k].bar = ALL;
            }
            (0..self.cards.len()).for_each(|o| self.after(k, o, now.gate[o]));
        }
        let t: Vec<_> = self.touches(c).into_iter().flatten().chain(count.map(|s| (s, Use::Read))).collect();
        for (s, u) in &t {
            self.ready(k, *s, *u, now)?;
        }
        let (ns, calc) = self.work(k, c);
        self.push(k, own, ns, false, now);
        if let Cmd::Dispatch { pipe, threads, .. } = *c {
            let card = &mut self.cards[k];
            card.threads += threads as u64;
            card.open.calc += calc;
            // Se quanti erano lo sa solo la scheda, dal suo tempo non si impara.
            card.open.runs.extend(count.is_none().then_some((pipe, threads)));
        }
        t.iter().try_for_each(|(s, u)| self.mark(k, *s, *u, now))
    }

    fn place(&mut self, c: &Cmd<'_>, now: &mut Now) -> Result<(), Error> {
        let count = if let Cmd::DispatchUpTo { count, .. } = *c { Some(count) } else { None };
        let c = &c.plain();
        match *c {
            Cmd::Barrier { after, before } => {
                for c in &mut self.cards {
                    c.bar = (c.bar.0.or(after), c.bar.1.or(before));
                }
                return Ok(());
            }
            // La memoria delle schede si riempie dove e quando qualcuno la legge.
            Cmd::Fill { dst, value } if dst.len > 0 && self.mems.get(dst.mem.0)?.local => {
                let r = self.split(dst, now)?;
                for g in &mut self.mems.get_mut(dst.mem.0)?.segs[r.clone()] {
                    (g.fill, g.ram, g.at) = (Some(value), None, [NO; CARDS]);
                }
                return self.tidy(dst.mem, r);
            }
            Cmd::Present { .. } => {}
            _ if self.touches(c).iter().all(|t| t.is_none()) => return Ok(()),
            _ => {}
        }
        // Prima le memorie: una scheda che non ha più posto lascia fare alle altre.
        let mut ban = 0;
        'again: loop {
            let (cut, mut made) = (self.cut(c, ban)?, Vec::new());
            // Chi lo divide non sa quanti blocchi dare a ognuno: li dà tutti.
            let count = count.filter(|_| cut.len() == 1);
            for (k, c) in cut {
                match self.translate(k, &c, count) {
                    Ok(own) => made.push((k, c, own, count)),
                    Err(Error::NoSpace) => {
                        ban |= 1 << k;
                        continue 'again;
                    }
                    Err(e) => return Err(e),
                }
            }
            return made.into_iter().try_for_each(|(k, c, own, count)| self.run(k, &c, own, count, now));
        }
    }

    // ---- Andare avanti -------------------------------------------------------------------------

    /// Manda alle schede i lotti che possono partire. Il processore, che lavora dentro `submit`,
    /// viene per ultimo: le altre schede intanto sono già partite.
    fn pump(&mut self) {
        while [false, true].into_iter().any(|cpu| {
            let turn = |t: &Self, k: usize| t.cards[k].alive && (t.cards[k].gpu.info().class == Class::Cpu) == cpu;
            (0..self.cards.len()).fold(false, |any, k| any | (turn(self, k) && self.send(k)))
        }) {}
    }

    /// Manda il primo lotto in fila. Vero se è cambiato qualcosa.
    fn send(&mut self, k: usize) -> bool {
        let (t, c) = (self.host.now_us(), &mut self.cards[k]);
        let Some(b) = c.queue.front_mut().filter(|b| c.gpu.info().waits || self.lines.all(&b.wait)) else { return false };
        let cmds: Vec<Cmd<'_>> = b.cmds.iter().map(Own::cmd).collect();
        let sent = c.gpu.submit(0, &cmds, &b.wait, Point { line: c.line, value: b.value });
        drop(cmds);
        match sent {
            Ok(()) => {
                b.cmds = vec![];
                if c.flying.is_empty() {
                    c.since = t;
                }
                c.flying.extend(c.queue.pop_front());
                // Chi ha già finito ha lavorato proprio in questo tempo.
                c.looked = self.host.now_us();
                self.look(k);
                true
            }
            Err(Error::Busy) => false,
            Err(Error::NoSpace) if b.room > 1 && b.cmds.len() > 1 => {
                let cmds = b.cmds.split_off(b.cmds.len() / 2);
                let half = b.ns / 2;
                (b.room, b.ns, b.calc) = (b.room / 2, b.ns - half, 0);
                let rest = Batch { cmds, value: b.value, who: b.who, room: b.room, ns: half, ..Batch::default() };
                b.value -= b.room;
                c.queue.insert(1, rest);
                true
            }
            Err(e) => {
                self.lose(k, e);
                true
            }
        }
    }

    /// Toglie i lotti finiti, e impara dal tempo vero: solo se ne è finito uno e si era guardato da
    /// poco, altrimenti non si sa quando.
    fn look(&mut self, k: usize) {
        let (now, line, c) = (self.host.now_us(), self.cards[k].line, &mut self.cards[k]);
        let (us, late) = (now.saturating_sub(c.since), now.saturating_sub(replace(&mut c.looked, now)));
        let mut done = Vec::new();
        while let Some(b) = c.flying.pop_front_if(|b| self.lines.reached(Point { line, value: b.value })) {
            c.busy = c.busy.saturating_sub(b.ns);
            c.since = now;
            done.push(b);
        }
        // Quando ha finito davvero: fra l'ultima occhiata e adesso, dove dice la stima.
        let ns = done.iter().map(|b| b.ns).sum::<u64>().max(1);
        let real = (ns / 1000).clamp(us.saturating_sub(late), us);
        for b in &done {
            self.host.worked(k, b.who, (real as u128 * b.ns as u128 / ns as u128) as u64);
        }
        let [b] = &done[..] else { return };
        if late * 8 > us || us < 8 || b.calc * 2 < b.ns {
            return;
        }
        let real = (us * 1000).saturating_sub(b.ns - b.calc).max(1);
        for (i, (pipe, n)) in b.runs.iter().enumerate() {
            let Ok(p) = self.pipes.get_mut(pipe.0) else { continue };
            // Chi c'è più volte impara una volta sola, dal lancio più lungo.
            if b.runs.iter().enumerate().any(|(j, r)| r.0 == *pipe && (r.1, i) > (*n, j)) || n.saturating_mul(16) < p.most[k] {
                continue;
            }
            let (old, was) = (p.pace(k, *n), p.known(k, *n));
            let new = (old as u128 * real as u128 / b.calc as u128).max(1) as u64;
            // Il primo lancio può contare anche la preparazione: non vale se va molto peggio del previsto.
            if !replace(&mut p.seen[k], true) && new > 2 * old {
                continue;
            }
            p.ps[k] = if was { (3 * old + new).div_ceil(4) } else { new };
            p.most[k] = p.most[k].max(*n);
            // L'occhio sbaglia nello stesso modo per tutte: si corregge anche chi non ci ha mai girato.
            for j in (0..CARDS).filter(|&j| p.most[j] == 0) {
                p.ps[j] = (p.guess[j] as u128 * p.ps[k] as u128 / p.guess[k] as u128).max(1) as u64;
            }
        }
    }

    /// Una scheda si è fermata: le altre vanno avanti. Sono persi gli invii non ancora segnalati, e
    /// ciò che stava solo nella sua memoria torna a zero.
    fn lose(&mut self, k: usize, e: Error) {
        let c = &mut self.cards[k];
        (c.alive, c.busy, c.open) = (false, 0, Batch::default());
        c.queue.clear();
        c.flying.clear();
        // Chi aspettava lei riparte.
        self.lines.signal(Point { line: c.line, value: c.value });
        for m in self.mems.iter_mut() {
            (m.view[k], m.copy[k]) = (None, None);
            for g in &mut m.segs {
                g.at[k] = NO;
                if g.ram.is_none() && g.at == [NO; CARDS] {
                    g.fill = g.fill.or(Some(0));
                }
            }
        }
        self.pipes.iter_mut().for_each(|p| p.on[k] = None);
        self.jobs.clear();
        self.fault = Some(e);
    }

    /// Segnala gli invii finiti.
    fn finish(&mut self) {
        let (cards, lines) = (&self.cards, self.lines);
        self.jobs.retain(|j| {
            let done = cards.iter().zip(j.parts).all(|(c, value)| lines.reached(Point { line: c.line, value }));
            if done {
                lines.signal(j.signal);
            }
            !done
        });
    }
}

impl<H: Host> Gpu for Team<'_, H> {
    fn info(&self) -> &Info {
        &self.info
    }

    fn screens(&self) -> &[Screen] {
        &self.screens
    }

    fn alloc(&mut self, bytes: u64, heap: Heap) -> Result<Mem, Error> {
        let len = bytes.checked_next_multiple_of(4).filter(|&n| n > 0).ok_or(Error::NoSpace)?;
        let local = heap == Heap::Local && self.cards.iter().any(|c| c.alive && c.far);
        let dma = if local { None } else { Some(self.host.dma(len as usize).ok_or(Error::NoSpace)?) };
        let ram = dma.as_ref().map(|d| Part { addr: d.at(), len: len as usize });
        let seg = Seg { end: len, fill: local.then_some(0), ram: (!local).then_some((0, 0)), at: [NO; CARDS], last: [0; CARDS] };
        self.mems.add(Vmem { len, local, ram, dma, view: [None; CARDS], copy: [None; CARDS], segs: vec![seg], kept: 0 }).map(Mem)
    }

    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        let [p] = parts else { return Err(Error::Unsupported) };
        if (p.addr | p.len) % 4 != 0 || p.len == 0 {
            return Err(Error::Range);
        }
        let seg = Seg { end: p.len as u64, fill: None, ram: Some((0, 0)), at: [NO; CARDS], last: [0; CARDS] };
        self.mems.add(Vmem { len: seg.end, local: false, ram: Some(*p), dma: None, view: [None; CARDS], copy: [None; CARDS], segs: vec![seg], kept: 0 }).map(Mem)
    }

    fn free(&mut self, m: Mem) -> Result<(), Error> {
        let m = self.mems.take(m.0)?;
        for (c, h) in self.cards.iter_mut().zip(m.view.into_iter().zip(m.copy)) {
            // Di una scheda che non risponde più se ne accorge `poll`.
            [h.0, h.1].into_iter().flatten().for_each(|h| _ = c.gpu.free(h));
        }
        if let Some(d) = m.dma {
            self.host.free(d);
        }
        Ok(())
    }

    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let p = self.mems.get(m.0).ok().filter(|m| !m.local)?.ram?;
        // SAFETY: RAM nostra, o data a `import`, fino a `free`; chi chiama sa che nessuno la usa.
        Some(unsafe { from_raw_parts_mut(p.addr as *mut u8, p.len) })
    }

    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        let (ops, mut err) = (weight(code), Error::Lost);
        let id = self.pipes.add(Vpipe {
            on: [None; CARDS],
            guess: [1; CARDS],
            ps: [1; CARDS],
            seen: [false; CARDS],
            most: [0; CARDS],
            uses: shape::uses(code),
            fills: shape::fills(code),
            bufs: code.bufs(),
            block: code.block(),
        })?;
        let p = self.pipes.get_mut(id)?;
        for (k, c) in self.cards.iter_mut().enumerate().filter(|(_, c)| c.alive && c.work.has(Work::COMPUTE)) {
            match c.gpu.pipeline(code) {
                Ok(h) => {
                    let ps = (ops * 1_000_000 / c.speed.ops_us).max(1);
                    (p.on[k], p.guess[k], p.ps[k]) = (Some(h), ps, ps);
                }
                Err(e) => err = e,
            }
        }
        if p.on == [None; CARDS] {
            self.pipes.take(id)?;
            return Err(err);
        }
        Ok(Pipe(id))
    }

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        let p = self.pipes.take(p.0)?;
        self.cards.iter_mut().zip(p.on).filter_map(|(c, h)| Some((c, h?))).for_each(|(c, h)| _ = c.gpu.drop_pipeline(h));
        Ok(())
    }

    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        let mut now = Now { parts: *self.tail.get(queue).ok_or(Error::Unsupported)?, gate: [0; CARDS], gated: 0, undo: Vec::new() };
        if !self.cards.iter().any(|c| c.alive) {
            return Err(Error::Lost);
        }
        for p in wait.iter().filter(|p| !self.lines.reached(**p)) {
            // Un invio nostro in volo: si aspettano i suoi lotti, e il motore non deve tornare.
            let on = self.jobs.iter().filter(|j| j.signal.line == p.line && j.signal.value >= p.value);
            let j = on.min_by_key(|j| j.signal.value).ok_or(Error::Busy)?;
            now.gate.iter_mut().zip(j.parts).for_each(|(g, v)| *g = v.max(*g));
        }
        // Vale anche per un invio che non dà lavoro a nessuno: il suo punto non arriva prima.
        now.parts.iter_mut().zip(now.gate).for_each(|(p, g)| *p = g.max(*p));
        for c in cmds {
            c.check(|m| Ok(self.mems.get(m.0)?.len), |p| self.pipes.get(p.0).map(|p| (p.block, p.bufs)))?;
            match c {
                Cmd::Timestamp { .. } => return Err(Error::Unsupported),
                Cmd::Present { screen, .. } if *screen as usize >= self.shows.len() => return Err(Error::Range),
                _ => {}
            }
        }
        self.count += 1;
        let before: Vec<_> = self.cards.iter().map(|c| (c.queue.len(), c.busy)).collect();
        if let Err(e) = cmds.iter().try_for_each(|c| self.place(c, &mut now)) {
            // Come se l'invio non fosse mai arrivato.
            for (m, segs) in now.undo {
                self.mems.get_mut(m.0)?.segs = segs;
            }
            for (c, (n, busy)) in self.cards.iter_mut().zip(before) {
                c.queue.truncate(n);
                (c.open, c.busy, c.bar, c.seen) = (Batch::default(), busy, ALL, [0; CARDS]);
            }
            return Err(e);
        }
        (0..self.cards.len()).for_each(|k| self.close(k));
        self.tail[queue] = now.parts;
        self.jobs.push(Job { signal, parts: now.parts });
        self.pump();
        self.finish();
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        for k in 0..self.cards.len() {
            if self.cards[k].alive {
                match self.cards[k].gpu.poll() {
                    // Un programma ha sbagliato: riguarda solo chi l'ha scritto.
                    Err(e) if !matches!(e, Error::Program(_)) => self.lose(k, e),
                    r => {
                        self.fault = r.err().or(self.fault);
                        self.look(k);
                    }
                }
            }
        }
        self.pump();
        self.finish();
        self.fault.take().map_or(Ok(()), Err)
    }

    fn sleep(&mut self) {
        while !self.jobs.is_empty() {
            let _ = self.poll();
        }
        self.cards.iter_mut().filter(|c| c.alive).for_each(|c| c.gpu.sleep());
    }

    /// Chi non si risveglia è perso, e tocca alle altre.
    fn wake(&mut self) -> Result<(), Error> {
        for k in 0..self.cards.len() {
            if self.cards[k].alive {
                if let Err(e) = self.cards[k].gpu.wake() {
                    self.lose(k, e);
                }
            }
        }
        self.cards.iter().any(|c| c.alive).then_some(()).ok_or(Error::Lost)
    }
}
