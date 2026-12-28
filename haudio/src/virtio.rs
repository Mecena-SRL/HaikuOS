//! Audio delle macchine virtuali (specifica pubblica virtio 1.2, §5.14), su PCI e su virtio-mmio. Chi ospita dichiara
//! i suoi flussi: ognuno è una porta. L'anello è diviso in tratti: ogni tratto va in coda appena è pronto, torna quando
//! è passato, e la posizione è quanti ne sono tornati.

use alloc::{boxed::Box, vec::Vec};

use haiku_virtio::{negotiate, status as st, Mem as Ram, Queue, Seg};

use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Mem, Port};

/// Identificativo PCI (produttore `haiku_virtio::VENDOR`) e tipo di dispositivo su virtio-mmio.
pub const PCI: u16 = 0x1059;
pub const TYPE: u32 = 25;

/// Dove sono i registri, nel `Bus`.
#[derive(Clone, Copy)]
pub enum Way {
    /// virtio-mmio, versione 2.
    Mmio,
    /// PCI: struttura comune, campanelli e distanza dall'uno all'altro, configurazione.
    Pci { common: usize, bell: usize, step: usize, conf: usize },
}

#[derive(Clone, Copy)]
enum Reg {
    Status,
    OffersPart,
    Offers,
    AcceptsPart,
    Accepts,
    Queue,
    Most,
    Size,
    On,
    Desc,
    Driver,
    Device,
}

impl Way {
    /// Posto e byte di un registro.
    fn at(self, r: Reg) -> (usize, u8) {
        const MMIO: [usize; 12] = [0x70, 0x14, 0x10, 0x24, 0x20, 0x30, 0x34, 0x38, 0x44, 0x80, 0x90, 0xA0];
        const PCI: [(usize, u8); 12] = [(0x14, 1), (0, 4), (4, 4), (8, 4), (0xC, 4), (0x16, 2), (0x18, 2), (0x18, 2), (0x1C, 2), (0x20, 4), (0x28, 4), (0x30, 4)];
        match self {
            Way::Mmio => (MMIO[r as usize], 4),
            Way::Pci { common, .. } => (common + PCI[r as usize].0, PCI[r as usize].1),
        }
    }
}

/// Richieste, e la risposta buona.
const INFO: u32 = 0x100;
const PARAMS: u32 = 0x101;
const PREPARE: u32 = 0x102;
const RELEASE: u32 = 0x103;
const START: u32 = 0x104;
const STOP: u32 = 0x105;
const OK: u32 = 0x8000;

/// Come si chiamano qui le frequenze, e i formati di `Fmt::ALL`.
const HZ: [u32; 14] = [5_512, 8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 64_000, 88_200, 96_000, 176_400, 192_000, 384_000];
const FMTS: [u8; 8] = [4, 3, 5, 11, 15, 17, 19, 20];

/// Le code usate: comandi, uscite, ingressi. Gli avvisi (1) non servono.
const QUEUES: [u32; 3] = [0, 2, 3];
const DEEP: usize = 64;
/// La memoria comune: una coda ogni `EACH` byte, poi domanda e risposta.
const EACH: usize = 2048;
const ASK: usize = 3 * EACH;
const REPLY: usize = ASK + 64;
const STREAMS: usize = 16;

/// Tratti di un anello, da due millesimi e mezzo: con tre descrittori l'uno stanno in una coda.
const PARTS: u64 = 20;

/// Memoria vista dalla CPU.
struct Flat;

// SAFETY: indirizzi dentro la memoria data da `Bus::dma`, viva finché c'è la scheda; accessi allineati (`Queue`).
impl Ram for Flat {
    fn r16(&self, a: u64) -> u16 {
        unsafe { (a as *const u16).read_volatile() }
    }
    fn r32(&self, a: u64) -> u32 {
        unsafe { (a as *const u32).read_volatile() }
    }
    fn w16(&mut self, a: u64, v: u16) {
        unsafe { (a as *mut u16).write_volatile(v) }
    }
    fn w32(&mut self, a: u64, v: u32) {
        unsafe { (a as *mut u32).write_volatile(v) }
    }
    fn w64(&mut self, a: u64, v: u64) {
        unsafe { (a as *mut u64).write_volatile(v) }
    }
}

struct Line {
    q: Queue<DEEP>,
    /// La porta di ogni catena in volo.
    who: [u8; DEEP],
    /// Dove si suona, e che cosa.
    bell: (usize, u8, u32),
}

const NOBODY: u8 = 0xFF;

struct Run {
    /// L'anello, l'esito di ogni tratto, il numero del flusso.
    mem: Mem,
    part: u64,
    /// Byte di un tratto.
    bytes: usize,
    rate: u32,
    sent: u64,
    got: u64,
    /// Quanto la scheda dice di avere ancora in pancia, in µs.
    late: u32,
}

pub struct Virtio {
    bus: Box<dyn Bus>,
    way: Way,
    mem: Mem,
    lines: Vec<Line>,
    ports: Vec<Port>,
    ids: Vec<u32>,
    runs: Vec<Option<Run>>,
}

impl Virtio {
    pub fn new(mut bus: Box<dyn Bus>, way: Way) -> Option<Virtio> {
        let mem = bus.dma(4 * EACH)?;
        let mut c = Virtio { bus, way, mem, lines: Vec::new(), ports: Vec::new(), ids: Vec::new(), runs: Vec::new() };
        if !(c.start() && c.list()) {
            // Spenta non tocca più la memoria.
            c.put(Reg::Status, 0);
            let Virtio { mut bus, mem, .. } = c;
            bus.free(mem);
            return None;
        }
        Some(c)
    }

    fn get(&self, r: Reg) -> u32 {
        let (at, size) = self.way.at(r);
        self.bus.read(at, size)
    }

    fn put(&self, r: Reg, v: u32) {
        let (at, size) = self.way.at(r);
        self.bus.write(at, size, v);
    }

    /// Accende il dispositivo e le code, da zero.
    fn start(&mut self) -> bool {
        self.lines.clear();
        self.put(Reg::Status, 0);
        let (status, size) = self.way.at(Reg::Status);
        if !wait(&*self.bus, 200_000, |b| b.read(status, size) == 0) {
            return false;
        }
        let mut on = (st::ACK | st::DRIVER) as u32;
        self.put(Reg::Status, on);
        let mut offers = 0;
        for i in 0..2 {
            self.put(Reg::OffersPart, i);
            offers |= (self.get(Reg::Offers) as u64) << (32 * i);
        }
        let Ok(accepts) = negotiate(offers, 0) else { return false };
        for i in 0..2 {
            self.put(Reg::AcceptsPart, i);
            self.put(Reg::Accepts, (accepts >> (32 * i)) as u32);
        }
        on |= st::FEATURES_OK as u32;
        self.put(Reg::Status, on);
        if self.get(Reg::Status) & st::FEATURES_OK as u32 == 0 {
            return false;
        }
        for (i, &n) in QUEUES.iter().enumerate() {
            self.put(Reg::Queue, n);
            let size = self.get(Reg::Most).min(DEEP as u32);
            let Ok(q) = Queue::new(size as u16, (self.mem.at + i * EACH) as u64, &mut Flat) else { return false };
            self.put(Reg::Size, size);
            let (d, a, u) = q.addrs();
            for (r, at) in [(Reg::Desc, d), (Reg::Driver, a), (Reg::Device, u)] {
                let (reg, bus) = (self.way.at(r).0, at - self.mem.at as u64 + self.mem.bus);
                self.bus.write(reg, 4, bus as u32);
                self.bus.write(reg + 4, 4, (bus >> 32) as u32);
            }
            let bell = match self.way {
                Way::Mmio => (0x50, 4, n),
                Way::Pci { common, bell, step, .. } => (bell + step * self.bus.read(common + 0x1E, 2) as usize, 2, n),
            };
            self.put(Reg::On, 1);
            self.lines.push(Line { q, who: [NOBODY; DEEP], bell });
        }
        self.put(Reg::Status, on | st::DRIVER_OK as u32);
        true
    }

    /// Chiede i flussi. Falso se non ce n'è uno che si possa usare.
    fn list(&mut self) -> bool {
        let conf = if let Way::Pci { conf, .. } = self.way { conf } else { 0x100 };
        let n = self.bus.read(conf + 4, 4).min(STREAMS as u32);
        if n == 0 || !self.ask(&[INFO, 0, n, 32]) {
            return false;
        }
        for id in 0..n {
            let word = |i: usize| self.mem.get(REPLY + 4 + 32 * id as usize + 4 * i);
            let (fmts, hz, kind) = (word(2), word(4), word(6));
            let (input, low, high) = (kind & 0xFF == 1, (kind >> 8 & 0xFF).max(1), (kind >> 16 & 0xFF).min(32));
            let has: Vec<u32> = HZ.iter().enumerate().filter(|(i, _)| hz >> i & 1 != 0).map(|(_, r)| *r).collect();
            let port = Port {
                input,
                kind: if input { Kind::Mic } else { Kind::Speaker },
                ch: if low > high { 0 } else { u32::MAX >> (32 - high) & u32::MAX << (low - 1) },
                loose: false,
                rates: rates(&has),
                fmts: Fmt::ALL.iter().filter(|f| fmts >> FMTS[**f as usize] & 1 != 0).fold(0, |m, f| m | f.bit()),
                plugged: true,
                fifo: 0,
            };
            if port.ch != 0 && port.rates != 0 && port.fmts != 0 {
                self.ports.push(port);
                self.ids.push(id);
                self.runs.push(None);
            }
        }
        !self.ports.is_empty()
    }

    /// Un comando, e se è andato bene. La risposta resta in `REPLY`.
    fn ask(&mut self, words: &[u32]) -> bool {
        for (i, w) in words.iter().enumerate() {
            self.mem.put(ASK + 4 * i, *w);
        }
        self.mem.put(REPLY, 0);
        let seg = |at, len: usize, write| Seg { addr: self.mem.bus + at as u64, len: len as u32, write };
        let more = if words[0] == INFO { 32 * words[2] as usize } else { 0 };
        let Some(l) = self.lines.first_mut() else { return false };
        let Ok(mine) = l.q.push(&mut Flat, &[seg(ASK, 4 * words.len(), false), seg(REPLY, 4 + more, true)]) else { return false };
        self.bus.write(l.bell.0, l.bell.1, l.bell.2);
        let end = self.bus.now_us() + 500_000;
        while !matches!(l.q.pop(&Flat), Ok(Some((h, _))) if h == mine) {
            if self.bus.now_us() > end {
                return false;
            }
            core::hint::spin_loop();
        }
        self.mem.get(REPLY) == OK
    }

    /// Raccoglie i tratti passati.
    fn drain(&mut self, input: bool) {
        let Some(l) = self.lines.get_mut(1 + input as usize) else { return };
        while let Ok(Some((h, _))) = l.q.pop(&Flat) {
            let who = core::mem::replace(&mut l.who[h as usize], NOBODY);
            let Some(Some(r)) = self.runs.get_mut(who as usize) else { continue };
            let say = r.mem.get(PARTS as usize * r.bytes + 8 * (r.got % PARTS) as usize + 4) as u64;
            r.late = (say * r.part * 1_000_000 / (r.bytes as u64 * r.rate as u64)).min(1_000_000) as u32;
            r.got += 1;
        }
    }
}

impl Card for Virtio {
    fn name(&self) -> &str {
        "Audio virtuale"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        let (id, input) = (*self.ids.get(port).ok_or(Error::Unsupported)?, self.ports[port].input);
        let hz = HZ.iter().position(|r| *r == c.rate).ok_or(Error::Unsupported)? as u32;
        let part = (c.rate / 400).next_multiple_of(8) as usize;
        let bytes = part * c.frame();
        let ring = PARTS as usize * bytes;
        let mut mem = self.bus.dma(ring + 8 * PARTS as usize + 4).ok_or(Error::NoSpace)?;
        mem.put(ring + 8 * PARTS as usize, id);
        let how = c.ch as u32 | (FMTS[c.fmt as usize] as u32) << 8 | hz << 16;
        if !self.ask(&[PARAMS, id, ring as u32, bytes as u32, 0, how]) || !self.ask(&[PREPARE, id]) {
            self.bus.free(mem);
            return Err(Error::Lost);
        }
        // Un tratto torna solo quando è finito: ce ne vuole sempre un altro dietro.
        self.ports[port].fifo = part as u16;
        self.runs[port] = Some(Run { mem, part: part as u64, bytes, rate: c.rate, sent: 0, got: 0, late: 0 });
        if input {
            self.commit(port, 0);
        }
        if !self.ask(&[START, id]) {
            self.close(port);
            return Err(Error::Lost);
        }
        Ok(())
    }

    fn close(&mut self, port: usize) {
        if self.runs[port].is_none() {
            return;
        }
        let (id, input) = (self.ids[port], self.ports[port].input);
        self.ask(&[STOP, id]);
        self.ask(&[RELEASE, id]);
        // Rilasciata, rende tutto ciò che aveva in coda.
        let end = self.bus.now_us() + 100_000;
        while self.runs[port].as_ref().is_some_and(|r| r.got < r.sent) && self.bus.now_us() < end {
            self.drain(input);
        }
        if let Some(r) = self.runs[port].take() {
            if r.got == r.sent {
                self.bus.free(r.mem);
            } else if let Some(l) = self.lines.get_mut(1 + input as usize) {
                // Quella memoria può ancora toccarla la scheda: si lascia a lei.
                l.who.iter_mut().filter(|w| **w == port as u8).for_each(|w| *w = NOBODY);
            }
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.runs[port].as_mut().map_or(&mut [], |r| {
            let n = PARTS as usize * r.bytes;
            &mut r.mem.bytes()[..n]
        })
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        self.drain(self.ports[port].input);
        self.runs[port].as_ref().map(|r| r.got * r.part).ok_or(Error::Unsupported)
    }

    fn commit(&mut self, port: usize, upto: u64) {
        let input = self.ports[port].input;
        let (Some(r), Some(l)) = (&mut self.runs[port], self.lines.get_mut(1 + input as usize)) else { return };
        // In uscita vanno i tratti scritti per intero; in ingresso tornano vuoti quelli già letti.
        let ready = (upto / r.part + if input { PARTS } else { 0 }).min(r.got + PARTS);
        let first = r.sent;
        while r.sent < ready {
            let (i, ring) = ((r.sent % PARTS) as usize, PARTS as usize * r.bytes);
            let seg = |at: usize, len: usize, write| Seg { addr: r.mem.bus + at as u64, len: len as u32, write };
            let chain = [seg(ring + 8 * PARTS as usize, 4, false), seg(i * r.bytes, r.bytes, input), seg(ring + 8 * i, 8, true)];
            let Ok(h) = l.q.push(&mut Flat, &chain) else { break };
            l.who[h as usize] = port as u8;
            r.sent += 1;
        }
        if r.sent != first {
            self.bus.write(l.bell.0, l.bell.1, l.bell.2);
        }
    }

    fn after(&self, port: usize) -> u32 {
        self.runs[port].as_ref().map_or(0, |r| r.late)
    }

    fn wake(&mut self) {
        self.start();
    }
}
