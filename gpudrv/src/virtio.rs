//! virtio-gpu dietro il contratto `hal` (docs/virtio-gpu.md): la GPU delle macchine virtuali.
//!
//! Con il 3D virgl l'host compila i nostri programmi e li esegue sulla sua GPU. La memoria della
//! scheda sta sull'host: quella condivisa ha un doppio in RAM, e ogni invio porta avanti ciò che
//! la CPU può aver cambiato e indietro ciò che la GPU ha scritto. Senza 3D sa solo mostrare
//! immagini. Il trasporto (PCI, MMIO) lo prepara il kernel e arriva qui come coda e `Link`.
//!
//! Un invio occupa uno `Slot`: comandi e risposte in fila, poi il flusso virgl. Solo l'ultimo
//! comando porta la fence, quindi torna a lavoro finito.

use core::ptr::{read_volatile, write_volatile};
use core::slice::from_raw_parts_mut;

use alloc::vec::Vec;

use haiku_gpu::hal::{Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Screen, Slab, Span, Work, ALIGN};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::shape::{self, Uso};
use haiku_gpu::{kernels, tgsi, Code, Program, BUFS};
use haiku_virtio::gpu::{self, Cmd as V, Rect};
use haiku_virtio::{virgl::Stream, Mem as Ram, Queue, Seg};

/// Voci della coda, al massimo.
pub const QN: usize = 128;
const SLOTS: usize = 8;
/// Byte di uno slot: comandi e risposte, poi (solo 3D) il flusso virgl.
const CTRL: usize = 8 << 10;
const STREAM: usize = 24 << 10;
const CMDS: usize = 48;
/// Tratti portati avanti, o indietro, da un invio.
const MOVES: usize = 16;
const MEMS: usize = 128;
const PIPES: usize = 64;
const SCREENS: usize = 4;
const CTX: u32 = 1;
/// Blocchi per lancio che ogni host accetta.
const BLOCKS: u32 = 65535;
/// Testo di un programma, al massimo: la lunghezza di un comando virgl ha 16 bit, in parole.
const TEXT: usize = 256 << 10;
/// Un invio fermo da più di così: l'host non risponde più.
const LIMIT_US: u64 = 10_000_000;
/// Mentre si aspetta il 3D si risuona il campanello: a ogni squillo QEMU guarda le fence, da solo
/// lo fa ogni 10 ms.
const NUDGE_US: u64 = 100;
/// Indirizzo di una RAM a pezzi: va bene per calcolare, non per lo schermo.
const APART: u64 = u64::MAX;
/// Memoria dell'host che ci concediamo.
const HOST: u64 = 256 << 20;

const INFO_3D: Info = Info {
    name: "virtio-gpu 3D",
    class: Class::Virtual,
    isa: Isa::Tgsi,
    units: 1,
    local: HOST,
    shared: HOST,
    queues: &[Work::COPY.or(Work::COMPUTE)],
    waits: false,
    tick_ps: 0,
    video: &[],
};
/// Senza 3D la coda porta solo immagini sullo schermo.
const INFO_2D: Info = Info { name: "virtio-gpu", local: 0, queues: &[Work(0)], ..INFO_3D };

/// Il trasporto visto dal driver.
pub trait Link {
    /// Suona il campanello della coda dei comandi.
    fn ring(&mut self);
    /// Spegne il dispositivo: da qui in poi non tocca più la RAM.
    fn stop(&mut self);
}

/// RAM vista dal dispositivo: l'indirizzo fisico è quello della CPU.
pub struct Phys;

impl Ram for Phys {
    fn r16(&self, a: u64) -> u16 {
        unsafe { read_volatile(a as usize as *const u16) }
    }
    fn r32(&self, a: u64) -> u32 {
        unsafe { read_volatile(a as usize as *const u32) }
    }
    fn w16(&mut self, a: u64, v: u16) {
        unsafe { write_volatile(a as usize as *mut u16, v) }
    }
    fn w32(&mut self, a: u64, v: u32) {
        unsafe { write_volatile(a as usize as *mut u32, v) }
    }
    fn w64(&mut self, a: u64, v: u64) {
        unsafe { write_volatile(a as usize as *mut u64, v) }
    }
}

/// Un invio in volo; `left` = 0 vuol dire libero.
struct Slot {
    /// Dove stanno le risposte.
    replies: [u16; CMDS],
    n: usize,
    left: usize,
    signal: Option<Point>,
    /// Memoria da restituire a invio finito.
    extra: Option<Dma>,
    since: u64,
}

/// Una memoria: risorsa dell'host (0 = nessuna, senza 3D) e, se la CPU la vede, il doppio in RAM.
struct Area {
    id: u32,
    len: u64,
    /// Indirizzo per la CPU e per il dispositivo.
    ram: Option<(usize, u64)>,
    /// La RAM, se è nostra e non importata.
    own: Option<Dma>,
    /// La RAM può essere più nuova dell'host.
    dirty: bool,
}

struct Prog {
    handle: u32,
    block: u32,
    bufs: usize,
    uses: [Uso; BUFS],
    /// Buffer riscritti per intero: ciò che c'era non va portato all'host.
    fills: u8,
}

/// Ciò che sta su uno schermo: una risorsa 2D appoggiata alla memoria di chi la mostra.
#[derive(Clone, Copy, Default)]
struct Scan {
    out: u32,
    id: u32,
    w: u32,
    h: u32,
    from: Option<(Mem, u64)>,
}

/// Un invio in preparazione: finché non passa da `push` non è partito niente.
struct Draft {
    slot: usize,
    /// Posto, lunghezza e dati a parte di ogni comando; la risposta sta `room` byte dopo.
    cmds: [(u16, u16, Option<Seg>); CMDS],
    n: usize,
    used: usize,
}

/// Tratti da portare tra RAM e host; quelli che si toccano diventano uno.
#[derive(Default)]
struct Moves([Option<Span>; MOVES]);

/// Posto di un comando di `len` byte: solo l'elenco delle pagine di una RAM a pezzi supera `CMD_MAX`.
fn room(len: usize) -> usize {
    len.next_multiple_of(8).max(gpu::CMD_MAX)
}

impl Moves {
    fn add(&mut self, s: Span) -> Result<(), Error> {
        for v in &mut self.0 {
            match v {
                Some(o) if o.mem == s.mem && s.off <= o.end() && o.off <= s.end() => {
                    let off = o.off.min(s.off);
                    *o = Span { mem: s.mem, off, len: o.end().max(s.end()) - off };
                    return Ok(());
                }
                Some(_) => {}
                None => {
                    *v = Some(s);
                    return Ok(());
                }
            }
        }
        Err(Error::NoSpace)
    }
}

pub struct VirtioGpu<'a, H: Host, L: Link> {
    host: H,
    link: L,
    lines: &'a Lines,
    info: Info,
    q: Queue<QN>,
    _ring: Dma,
    mem: Dma,
    slots: [Slot; SLOTS],
    /// Slot di ogni catena in volo.
    of: [u8; QN],
    fence: u64,
    ids: u32,
    used: u64,
    mems: Slab<Area, MEMS>,
    pipes: Slab<Prog, PIPES>,
    /// Ciò che virgl non ha: riempire e copiare a righe.
    fill: Prog,
    rect: Prog,
    screens: [Screen; SCREENS],
    scans: [Scan; SCREENS],
    lit: usize,
    /// Ultimo squillo.
    rung: u64,
    lost: bool,
}

const NONE: Prog = Prog { handle: 0, block: 1, bufs: 0, uses: [Uso::Nessuno; BUFS], fills: 0 };

/// Scrive un lancio nel flusso: buffer come (risorsa, inizio, byte).
fn launch(s: &mut Stream, p: &Prog, params: &[u32], bufs: impl Iterator<Item = (u32, u32, u32)>, first: u32, threads: u32) -> Option<()> {
    s.bind_shader(p.handle)?;
    for (i, b) in bufs.enumerate().filter(|(_, b)| b.2 > 0) {
        s.shader_buffer(i as u32, b.0, b.1, b.2)?;
    }
    let mut c = [0u32; tgsi::CONSTS];
    c[..params.len()].copy_from_slice(params);
    let (mut group, mut left) = (first / p.block, threads.div_ceil(p.block));
    while left > 0 {
        let n = left.min(BLOCKS);
        c[tgsi::FIRST..][..2].copy_from_slice(&[group.wrapping_mul(p.block), group]);
        s.constants(&c)?.launch([p.block, 1, 1], [n, 1, 1])?;
        (group, left) = (group.wrapping_add(n), left - n);
    }
    Some(())
}

impl<'a, H: Host, L: Link> VirtioGpu<'a, H, L> {
    /// `q` è la coda dei comandi, già accesa nella memoria `ring`; `three` = l'host offre virgl.
    pub fn new(mut host: H, link: L, lines: &'a Lines, q: Queue<QN>, ring: Dma, three: bool) -> Result<Self, Error> {
        let mem = host.dma(SLOTS * (CTRL + if three { STREAM } else { 0 })).ok_or(Error::NoSpace)?;
        let mut g = VirtioGpu {
            host,
            link,
            lines,
            info: if three { INFO_3D } else { INFO_2D },
            q,
            _ring: ring,
            mem,
            slots: [const { Slot { replies: [0; CMDS], n: 0, left: 0, signal: None, extra: None, since: 0 } }; SLOTS],
            of: [0; QN],
            fence: 0,
            ids: 0,
            used: 0,
            mems: Slab::new(),
            pipes: Slab::new(),
            fill: NONE,
            rect: NONE,
            screens: [Screen { w: 0, h: 0 }; SCREENS],
            scans: [Scan::default(); SCREENS],
            lit: 0,
            rung: 0,
            lost: false,
        };
        let mut d = g.room()?;
        g.add(&mut d, V::DisplayInfo, None)?;
        if three {
            g.add(&mut d, V::CtxCreate { ctx: CTX }, None)?;
        }
        let at = d.slot * g.step() + gpu::CMD_MAX;
        g.push(d, None, None)?;
        while g.slots.iter().any(|s| s.left > 0) {
            g.poll()?;
            core::hint::spin_loop();
        }
        for (out, r) in gpu::displays(&g.mem.bytes()[at..][..gpu::DISPLAY_INFO_LEN]).take(SCREENS) {
            g.screens[g.lit] = Screen { w: r.w as u16, h: r.h as u16 };
            g.scans[g.lit].out = out;
            g.lit += 1;
        }
        if three {
            let mut p = Program::<64>::new();
            kernels::fill(&mut p);
            g.fill = g.build(p.code().map_err(Error::Program)?)?;
            let mut p = Program::<64>::new();
            kernels::copy_rect(&mut p);
            g.rect = g.build(p.code().map_err(Error::Program)?)?;
        }
        Ok(g)
    }

    fn three(&self) -> bool {
        self.info.local > 0
    }

    /// Byte di uno slot.
    fn step(&self) -> usize {
        self.mem.len() / SLOTS
    }

    fn id(&mut self) -> u32 {
        self.ids += 1;
        self.ids
    }

    /// Posto per un invio, se c'è.
    fn draft(&self) -> Result<Draft, Error> {
        if self.lost {
            return Err(Error::Lost);
        }
        let slot = self.slots.iter().position(|s| s.left == 0).ok_or(Error::Busy)?;
        Ok(Draft { slot, cmds: [(0, 0, None); CMDS], n: 0, used: 0 })
    }

    /// Come `draft`, aspettando: per le memorie e i programmi, mai per i lanci.
    fn room(&mut self) -> Result<Draft, Error> {
        loop {
            self.poll()?;
            match self.draft() {
                Ok(d) if self.q.free() >= 24 => return Ok(d),
                Ok(_) | Err(Error::Busy) => core::hint::spin_loop(),
                Err(e) => return Err(e),
            }
        }
    }

    fn add(&mut self, d: &mut Draft, c: V, data: Option<Seg>) -> Result<(), Error> {
        let (at, end) = (d.used, d.used + gpu::CMD_MAX + c.reply_len());
        if d.n == CMDS || end > CTRL {
            return Err(Error::NoSpace);
        }
        let base = d.slot * self.step();
        let b = &mut self.mem.bytes()[base..][at..end];
        b.fill(0);
        d.cmds[d.n] = (at as u16, c.encode(0, b) as u16, data);
        (d.n, d.used) = (d.n + 1, end);
        Ok(())
    }

    /// Dà a una risorsa la sua RAM, a pezzi.
    fn attach(&mut self, d: &mut Draft, id: u32, runs: &[(u64, u32)]) -> Result<(), Error> {
        let (at, len) = (d.used, gpu::attach_len(runs.len()));
        let end = at + room(len) + gpu::HDR;
        if d.n == CMDS || end > CTRL {
            return Err(Error::NoSpace);
        }
        let base = d.slot * self.step();
        let b = &mut self.mem.bytes()[base..][at..end];
        b.fill(0);
        d.cmds[d.n] = (at as u16, gpu::attach(id, runs, b) as u16, None);
        (d.n, d.used) = (d.n + 1, end);
        Ok(())
    }

    /// Il flusso virgl di uno slot libero, e il suo indirizzo per il dispositivo.
    fn stream(&mut self, slot: usize) -> (Stream<'static>, u64) {
        let at = slot * self.step() + CTRL;
        let words = if self.three() { STREAM / 4 } else { 0 };
        // SAFETY: zona del solo slot, che è libero: la scrive soltanto chi prepara l'invio.
        (Stream::new(unsafe { from_raw_parts_mut((self.mem.at() + at) as *mut u32, words) }), self.mem.bus + at as u64)
    }

    /// Mette in coda i comandi, l'ultimo con la fence. `extra` torna al kernel quando sono finiti.
    fn push(&mut self, d: Draft, signal: Option<Point>, extra: Option<Dma>) -> Result<(), Error> {
        let need = d.cmds[..d.n].iter().map(|c| 2 + c.2.is_some() as u16).sum::<u16>();
        if d.n == 0 || need > self.q.free() {
            if let Some(e) = extra {
                self.host.free(e);
            }
            return if need > self.q.size() { Err(Error::NoSpace) } else if need > 0 { Err(Error::Busy) } else { Ok(()) };
        }
        let at = d.slot * self.step();
        let base = self.mem.bus + at as u64;
        self.fence += 1;
        // Bandiera e numero della fence stanno nell'intestazione dell'ultimo comando.
        let last = &mut self.mem.bytes()[at + d.cmds[d.n - 1].0 as usize..];
        last[4..8].copy_from_slice(&gpu::FLAG_FENCE.to_le_bytes());
        last[8..16].copy_from_slice(&self.fence.to_le_bytes());
        for (i, &(at, len, data)) in d.cmds[..d.n].iter().enumerate() {
            let reply = at + room(len as usize) as u16;
            let end = if i + 1 < d.n { d.cmds[i + 1].0 } else { d.used as u16 };
            let cmd = Seg { addr: base + at as u64, len: len as u32, write: false };
            let back = Seg { addr: base + reply as u64, len: (end - reply) as u32, write: true };
            let head = match data {
                Some(data) => self.q.push(&mut Phys, &[cmd, data, back]),
                None => self.q.push(&mut Phys, &[cmd, back]),
            };
            let Ok(head) = head else { return Err(self.stop()) }; // posto già contato
            self.of[head as usize] = d.slot as u8;
            self.slots[d.slot].replies[i] = reply;
        }
        let since = self.host.now_us();
        let s = &mut self.slots[d.slot];
        (s.n, s.left, s.signal, s.extra, s.since) = (d.n, d.n, signal, extra, since);
        self.rung = since;
        self.link.ring();
        Ok(())
    }

    /// Tutti i comandi di uno slot sono tornati: vero se sono andati bene.
    fn finish(&mut self, i: usize) -> bool {
        let base = i * self.step();
        let s = &mut self.slots[i];
        let b = &self.mem.bytes()[base..][..CTRL];
        let ok = s.replies[..s.n].iter().all(|&r| {
            let r = &b[r as usize..];
            matches!(u32::from_le_bytes([r[0], r[1], r[2], r[3]]), gpu::OK_NODATA | gpu::OK_DISPLAY_INFO)
        });
        if let Some(e) = s.extra.take() {
            self.host.free(e);
        }
        if let (true, Some(p)) = (ok, s.signal.take()) {
            self.lines.signal(p);
        }
        ok
    }

    fn stop(&mut self) -> Error {
        self.link.stop();
        self.lost = true;
        for s in &mut self.slots {
            s.left = 0;
            if let Some(e) = s.extra.take() {
                self.host.free(e);
            }
        }
        Error::Lost
    }

    /// Manda all'host il testo TGSI di un programma. Se l'host non lo capisce il contesto si
    /// guasta: se ne accorge la prova di conformità.
    fn build(&mut self, code: Code<'_>) -> Result<Prog, Error> {
        let mut size = (code.ops().len() * 80 + 2048).min(TEXT);
        loop {
            // Metà per il comando, metà per scrivere il testo.
            let mut m = self.host.dma(2 * size + 128).ok_or(Error::NoSpace)?;
            let half = m.len() / 8 * 4;
            let (cmd, text) = m.bytes().split_at_mut(half);
            let handle = self.ids + 1;
            // SAFETY: la metà del comando comincia all'inizio della pagina.
            let mut s = Stream::new(unsafe { from_raw_parts_mut(cmd.as_mut_ptr() as *mut u32, half / 4) });
            let made = tgsi::emit(code, text).and_then(|n| {
                let text = core::str::from_utf8(&text[..n]).map_err(|_| haiku_gpu::Error::Unsupported)?;
                s.compute_shader(handle, text, code.group() * 4).map(|s| s.bytes()).ok_or(haiku_gpu::Error::Space)
            });
            match made {
                Ok(len) => {
                    let data = Seg { addr: m.bus, len, write: false };
                    let sent = self.room().and_then(|mut d| {
                        self.add(&mut d, V::Submit { ctx: CTX, bytes: len }, Some(data))?;
                        Ok(d)
                    });
                    match sent {
                        Ok(d) => self.push(d, None, Some(m))?,
                        Err(e) => {
                            self.host.free(m);
                            return Err(e);
                        }
                    }
                    self.id();
                    return Ok(Prog { handle, block: code.block(), bufs: code.bufs(), uses: shape::uses(code), fills: shape::fills(code) });
                }
                Err(e) => {
                    self.host.free(m);
                    if e != haiku_gpu::Error::Space || size == TEXT {
                        return Err(Error::Program(e));
                    }
                    size = (size * 4).min(TEXT);
                }
            }
        }
    }

    /// Risorsa buffer sull'host, a zero o appoggiata alla RAM data.
    fn resource(&mut self, len: u64, ram: Option<&[(u64, u32)]>) -> Result<u32, Error> {
        if !self.three() {
            return Ok(0);
        }
        if len == 0 || len > HOST - self.used.min(HOST) {
            return Err(Error::NoSpace);
        }
        let (id, bytes) = (self.id(), len as u32);
        let mut d = self.room()?;
        self.add(&mut d, V::Buffer3d { id, bytes }, None)?;
        if let Some(runs) = ram {
            self.attach(&mut d, id, runs)?;
        }
        self.add(&mut d, V::CtxAttach { ctx: CTX, id }, None)?;
        if ram.is_none() {
            let (mut s, addr) = self.stream(d.slot);
            let n = bytes / 4;
            launch(&mut s, &self.fill, &[0, 0, n], [(id, 0, bytes)].into_iter(), 0, n.div_ceil(4)).and_then(|_| s.barrier().map(|_| ())).ok_or(Error::NoSpace)?;
            self.add(&mut d, V::Submit { ctx: CTX, bytes: s.bytes() }, Some(Seg { addr, len: s.bytes(), write: false }))?;
        }
        self.push(d, None, None)?;
        self.used += len;
        Ok(id)
    }

    /// La GPU sta per leggere `s`, o per scriverne una parte: prima serve ciò che ha la CPU.
    fn wants(&self, s: Span, up: &mut Moves) -> Result<(), Error> {
        let a = self.mems.get(s.mem.0)?;
        if a.ram.is_some() && (a.dirty || a.own.is_none()) && s.len > 0 { up.add(s) } else { Ok(()) }
    }

    /// La GPU scrive `s`: se la CPU vede quella memoria, il risultato torna in RAM.
    fn writes(&self, s: Span, down: &mut Moves) -> Result<(), Error> {
        if self.mems.get(s.mem.0)?.ram.is_some() && s.len > 0 { down.add(s) } else { Ok(()) }
    }

    /// Un comando già controllato, nel flusso virgl.
    fn encode(&self, c: &Cmd<'_>, s: &mut Stream, up: &mut Moves, down: &mut Moves) -> Result<(), Error> {
        let id = |m: Mem| self.mems.get(m.0).map(|a| a.id);
        // Un tratto qualunque come buffer: inizio allineato e parole da saltare.
        let buf = |s: Span| {
            let base = s.off & !(ALIGN - 1);
            Ok(((id(s.mem)?, base as u32, (s.end() - base) as u32), (s.off - base) as u32 / 4))
        };
        let done = match *c {
            Cmd::Present { .. } => return Ok(()),
            // Senza calcolo non c'è niente da aspettare.
            Cmd::Barrier { .. } if !self.three() => return Ok(()),
            _ if !self.three() => return Err(Error::Unsupported),
            Cmd::Copy { src, dst } => {
                self.wants(src, up)?;
                self.writes(dst, down)?;
                src.len == 0 || s.copy((id(dst.mem)?, dst.off as u32), (id(src.mem)?, src.off as u32), src.len as u32).is_some()
            }
            Cmd::Fill { dst, value } => {
                self.writes(dst, down)?;
                let ((b, skip), n) = (buf(dst)?, dst.len as u32 / 4);
                launch(s, &self.fill, &[value, skip, n], [b].into_iter(), 0, n.div_ceil(4)).is_some()
            }
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                self.wants(src, up)?;
                for y in 0..rows as u64 {
                    // Tra una riga e l'altra ci può essere roba d'altri: si riporta solo la riga.
                    self.writes(Span { mem: dst.mem, off: dst.off + y * dp as u64, len: line as u64 }, down).or_else(|_| {
                        self.wants(dst, up)?;
                        self.writes(dst, down)
                    })?;
                }
                let ((a, sat), (b, dat), n) = (buf(src)?, buf(dst)?, line / 4 * rows);
                launch(s, &self.rect, &[line / 4, n, sp / 4, sat, dp / 4, dat], [a, b].into_iter(), 0, n).is_some()
            }
            Cmd::Dispatch { pipe, params, bufs, first, threads } => {
                let p = self.pipes.get(pipe.0)?;
                for (i, (b, u)) in bufs.iter().zip(p.uses).enumerate() {
                    let n = (threads as u64).next_multiple_of(p.block as u64);
                    let (from, to) = u.range(first, n, b.len);
                    let s = Span { mem: b.mem, off: b.off + from, len: to - from };
                    if p.fills >> i & 1 == 0 || !u.apart(first, n) {
                        self.wants(s, up)?;
                    }
                    if u != Uso::Legge {
                        self.writes(s, down)?;
                    }
                }
                let mut b = [(0, 0, 0); BUFS];
                for (b, s) in b.iter_mut().zip(bufs) {
                    *b = buf(*s)?.0;
                }
                launch(s, p, params, b[..p.bufs].iter().copied(), first, threads).is_some()
            }
            Cmd::DispatchUpTo { .. } => return self.encode(&c.plain(), s, up, down),
            Cmd::Barrier { .. } => s.barrier().is_some(),
            Cmd::Timestamp { .. } => return Err(Error::Unsupported),
        };
        if done { Ok(()) } else { Err(Error::NoSpace) }
    }

    /// Porta un rettangolo sullo schermo. La risorsa 2D resta una sola per schermo: cambia la
    /// memoria su cui si appoggia, e ciò che sta fuori dal rettangolo resta com'era.
    fn show(&mut self, d: &mut Draft, sc: &mut Scan, src: Span, pitch: u32, r: Rect) -> Result<(), Error> {
        let (_, bus) = self.mems.get(src.mem.0)?.ram.filter(|r| r.1 != APART).ok_or(Error::Unsupported)?;
        let (w, h, old) = (pitch / 4, (src.len / pitch.max(4) as u64) as u32, sc.id);
        let fresh = old == 0 || (sc.w, sc.h) != (w, h);
        if fresh {
            (sc.id, sc.w, sc.h, sc.from) = (self.id(), w, h, None);
            self.add(d, V::Create2d { id: sc.id, w, h }, None)?;
        }
        let id = sc.id;
        if sc.from != Some((src.mem, src.off)) {
            if sc.from.is_some() {
                self.add(d, V::Detach { id }, None)?;
            }
            self.add(d, V::Attach { id, addr: bus + src.off, len: src.len as u32 }, None)?;
            sc.from = Some((src.mem, src.off));
        }
        let all = Rect { x: 0, y: 0, w, h };
        if fresh {
            self.add(d, V::Scanout { scanout: sc.out, id, r: all }, None)?;
            if old != 0 {
                self.add(d, V::Unref { id: old }, None)?;
            }
        }
        let r = if fresh { all } else { r };
        if r.w * r.h > 0 {
            self.add(d, V::Transfer { id, r, offset: r.offset(pitch) }, None)?;
            self.add(d, V::Flush { id, r }, None)?;
        }
        Ok(())
    }
}

impl<H: Host, L: Link> Gpu for VirtioGpu<'_, H, L> {
    fn info(&self) -> &Info {
        &self.info
    }

    fn screens(&self) -> &[Screen] {
        &self.screens[..self.lit]
    }

    fn alloc(&mut self, bytes: u64, heap: Heap) -> Result<Mem, Error> {
        let len = bytes.checked_next_multiple_of(4).filter(|&n| n > 0 && n <= HOST).ok_or(Error::NoSpace)?;
        let local = heap == Heap::Local && self.three();
        let own = if local { None } else { Some(self.host.dma(len as usize).ok_or(Error::NoSpace)?) };
        let ram = own.as_ref().map(|d| (d.at(), d.bus));
        let run = ram.map(|r| [(r.1, len as u32)]);
        let made = self.resource(len, run.as_ref().map(|r| &r[..])).and_then(|id| Ok((id, self.mems.add(Area { id, len, ram, own: None, dirty: true })?)));
        match made {
            Ok((_, id)) => {
                self.mems.get_mut(id)?.own = own;
                Ok(Mem(id))
            }
            Err(e) => {
                if let Some(d) = own {
                    self.host.free(d);
                }
                Err(e)
            }
        }
    }

    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        let [p] = parts else { return Err(Error::Unsupported) };
        if (p.addr | p.len) % 4 != 0 || p.len == 0 || p.len as u64 > HOST {
            return Err(Error::Range);
        }
        let mut runs = Vec::new();
        // La memoria dei programmi è di seguito per la CPU, non in RAM: si va una pagina alla volta.
        let bus = self.host.bus(p.addr, p.len).unwrap_or(APART);
        if bus != APART {
            runs.push((bus, p.len as u32));
        } else {
            let mut at = p.addr;
            while at < p.addr + p.len {
                let n = (4096 - at % 4096).min(p.addr + p.len - at);
                let bus = self.host.bus(at, n).ok_or(Error::Range)?;
                match runs.last_mut() {
                    Some((b, len)) if *b + *len as u64 == bus => *len += n as u32,
                    _ => runs.push((bus, n as u32)),
                }
                at += n;
            }
        }
        let id = self.resource(p.len as u64, Some(&runs))?;
        self.mems.add(Area { id, len: p.len as u64, ram: Some((p.addr, bus)), own: None, dirty: true }).map(Mem)
    }

    fn free(&mut self, m: Mem) -> Result<(), Error> {
        let a = self.mems.take(m.0)?;
        let mut scans = self.scans;
        let draft = self.room().and_then(|mut d| {
            for sc in scans.iter_mut().filter(|s| s.from.is_some_and(|f| f.0 == m)) {
                self.add(&mut d, V::Detach { id: sc.id }, None)?;
                sc.from = None;
            }
            if a.id != 0 {
                self.add(&mut d, V::Unref { id: a.id }, None)?;
            }
            Ok(d)
        });
        self.scans = scans;
        if a.id != 0 {
            self.used -= a.len;
        }
        match (draft, a.own) {
            (Ok(d), own) => self.push(d, None, own),
            // Dispositivo spento: la memoria torna subito.
            (Err(_), Some(own)) => {
                self.host.free(own);
                Ok(())
            }
            (Err(_), None) => Ok(()),
        }
    }

    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let a = self.mems.get_mut(m.0).ok()?;
        let (at, _) = a.ram?;
        a.dirty = true;
        // SAFETY: RAM nostra o importata, valida fino a `free`; il prestito tiene fermo il driver.
        Some(unsafe { from_raw_parts_mut(at as *mut u8, a.len as usize) })
    }

    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        if !self.three() {
            return Err(Error::Unsupported);
        }
        let p = self.build(code)?;
        self.pipes.add(p).map(Pipe)
    }

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        let p = self.pipes.take(p.0)?;
        let mut d = self.room()?;
        let (mut s, addr) = self.stream(d.slot);
        s.destroy_shader(p.handle).ok_or(Error::NoSpace)?;
        self.add(&mut d, V::Submit { ctx: CTX, bytes: s.bytes() }, Some(Seg { addr, len: s.bytes(), write: false }))?;
        self.push(d, None, None)
    }

    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        if queue != 0 {
            return Err(Error::Unsupported);
        }
        if !self.lines.all(wait) {
            return Err(Error::Busy);
        }
        let mut d = self.draft()?;
        let (mut up, mut down, mut scans) = (Moves::default(), Moves::default(), self.scans);
        let (mut s, addr) = self.stream(d.slot);
        for c in cmds {
            c.check(|m| self.mems.get(m.0).map(|a| a.len), |p| self.pipes.get(p.0).map(|p| (p.block, p.bufs)))?;
            self.encode(c, &mut s, &mut up, &mut down)?;
        }
        if down.0[0].is_some() {
            s.barrier().ok_or(Error::NoSpace)?;
        }
        let ends = |g: &Self, m: Span| Ok((g.mems.get(m.mem.0)?.id, m.off as u32, m.len as u32));
        for m in up.0.iter().flatten() {
            let (id, off, bytes) = ends(self, *m)?;
            self.add(&mut d, V::ToHost3d { ctx: CTX, id, off, bytes }, None)?;
        }
        if s.bytes() > 0 {
            self.add(&mut d, V::Submit { ctx: CTX, bytes: s.bytes() }, Some(Seg { addr, len: s.bytes(), write: false }))?;
        }
        for m in down.0.iter().flatten() {
            let (id, off, bytes) = ends(self, *m)?;
            self.add(&mut d, V::FromHost3d { ctx: CTX, id, off, bytes }, None)?;
        }
        for c in cmds {
            if let Cmd::Present { screen, src, pitch, rect: r } = *c {
                let sc = scans[..self.lit].get_mut(screen as usize).ok_or(Error::Range)?;
                self.show(&mut d, sc, src, pitch, Rect { x: r.x as u32, y: r.y as u32, w: r.w as u32, h: r.h as u32 })?;
            }
        }
        if d.n == 0 {
            if self.slots.iter().all(|s| s.left == 0) {
                self.lines.signal(signal);
                return Ok(());
            }
            self.add(&mut d, V::DisplayInfo, None)?; // niente da fare, ma in fila
        }
        self.push(d, Some(signal), None)?;
        self.scans = scans;
        for m in up.0.iter().flatten() {
            let a = self.mems.get_mut(m.mem.0)?;
            a.dirty &= m.len < a.len;
        }
        Ok(())
    }

    fn poll(&mut self) -> Result<(), Error> {
        if self.lost {
            return Err(Error::Lost);
        }
        loop {
            let head = match self.q.pop(&Phys) {
                Ok(None) => break,
                Ok(Some((head, _))) => head,
                Err(_) => return Err(self.stop()),
            };
            let i = self.of[head as usize] as usize;
            self.slots[i].left -= 1;
            if self.slots[i].left == 0 && !self.finish(i) {
                return Err(self.stop());
            }
        }
        let now = self.host.now_us();
        let Some(first) = self.slots.iter().filter(|s| s.left > 0).map(|s| s.since).min() else { return Ok(()) };
        if now.saturating_sub(first) > LIMIT_US {
            return Err(self.stop());
        }
        if self.three() && now.saturating_sub(self.rung) > NUDGE_US {
            self.rung = now;
            self.link.ring();
        }
        Ok(())
    }

    /// Dopo S3 l'host ha scordato memorie, programmi e contesto. Spenta, lascia lo schermo alla parte VGA.
    fn wake(&mut self) -> Result<(), Error> {
        Err(self.stop())
    }
}
