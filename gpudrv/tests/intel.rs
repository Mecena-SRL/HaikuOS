//! Il driver Intel contro una scheda finta: registri che rispondono solo da svegli, riavvio, anello e
//! contesti, tabelle delle pagine (con le voci vecchie tenute a mente finché non si dice di
//! dimenticarle), comandi letti dai bit e programmi eseguiti dal simulatore dell'unità. Ciò che una
//! scheda vera non perdonerebbe ferma la prova.
//!
//! `TRACCIA=file` scrive ogni comando e stato letto, da confrontare con le descrizioni di Mesa.

#[path = "../../hgpu/tests/caso/mod.rs"]
mod caso;
#[path = "../../hgpu/tests/sim/mod.rs"]
mod sim;

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write;
use std::rc::Rc;

use caso::{Rng, Taste};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Mem, Part, Point, Screen, Span, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::surface::Rect;
use haiku_gpu::{conform, kernels, Program};
use haiku_gpudrv::intel::{Card, Frame, Intel, Regs};
use sim::{read, Ins, Ram, Thread};

const BAR: u32 = 16 << 20;
const PAGE: u64 = 4096;
/// Lo schermo del firmware: dove sta nella tabella globale, e la sua misura.
const FRAME: Frame = Frame { at: 0x20_0100, pitch: 1280, w: 300, h: 200 };

/// Una scheda da imitare e ciò che il driver ne deve capire.
struct Kind {
    name: &'static str,
    ver: u32,
    gmch: u32,
    /// Fusibili, orologio e frequenze.
    fixed: &'static [(u32, u32)],
    eus: u32,
    threads: u32,
    power: u32,
    tick: u32,
    speeds: [u32; 2],
    apart: bool,
}

const BIG: Kind = Kind { name: "Skylake GT2", ver: 9, gmch: 3 << 6, fixed: &[(0x9120, 1 << 25 | 8 << 20), (0xa26c, 4), (0x145998, 6 << 16 | 23)], eus: 24, threads: 168, power: 0x8000_0088, tick: 83333, speeds: [18 << 23, 69 << 23], apart: false };
const LOW: Kind = Kind { name: "Apollo Lake", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0x9134, 0xc0c0c0), (0xa26c, 6), (0x138170, 45 << 16 | 6)], eus: 18, threads: 108, power: 0x8000_0b88, tick: 52083, speeds: [6 << 23, 45 << 23], apart: true, ..BIG };
const OLD: Kind = Kind { name: "Broadwell GT2", ver: 8, fixed: &[(0x9120, 1 << 25), (0x145998, 6 << 16 | 19)], power: 0, tick: 80000, speeds: [6 << 24, 19 << 24], ..BIG };
const NEW: Kind = Kind { name: "Ice Lake", ver: 11, fixed: &[(0x9138, 1), (0xd00, 0x14), (0x145998, 2 << 16 | 22)], eus: 64, threads: 448, power: 0x8004_2088, tick: 52083, speeds: [6 << 23, 66 << 23], ..BIG };

const KINDS: [Kind; 12] = [
    OLD,
    // Un'unità spenta, nella terza sottofetta della seconda fetta.
    Kind { name: "Broadwell GT3", fixed: &[(0x9120, 3 << 25), (0x9138, 1 << 8), (0x145998, 6 << 16 | 19)], eus: 47, threads: 329, ..OLD },
    Kind { name: "Cherry Trail", gmch: 1 << 8, fixed: &[(0x182168, 0)], eus: 16, threads: 112, speeds: [0; 2], apart: true, ..OLD },
    BIG,
    Kind { name: "Skylake GT4", fixed: &[(0x9120, 7 << 25 | 8 << 20), (0xa26c, 4), (0x145998, 6 << 16 | 23)], eus: 72, threads: 504, power: 0x8005_8088, ..BIG },
    LOW,
    Kind { name: "Kaby Lake GT2", ..BIG },
    Kind { name: "Gemini Lake", fixed: &[(0x9120, 1 << 25 | 12 << 20), (0x9134, 0xc0c0), (0xa26c, 6), (0x138170, 45 << 16 | 6)], eus: 12, threads: 72, power: 0x8000_0a88, ..LOW },
    Kind { name: "Coffee Lake GT2", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0x9134, 1 << 3), (0xa26c, 4), (0x145998, 7 << 16 | 23)], eus: 23, threads: 161, speeds: [21 << 23, 69 << 23], ..BIG },
    // L'orologio diviso da un cristallo a parte: 24 MHz + 1/2.
    Kind { name: "Comet Lake GT2", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0xa26c, 1), (0x44074, 1 << 12 | 23), (0x145998, 7 << 16 | 23)], tick: 40816, speeds: [21 << 23, 69 << 23], ..BIG },
    NEW,
    Kind { name: "Elkhart Lake", eus: 32, threads: 224, apart: true, ..NEW },
];

/// Registri che si leggono e scrivono e basta, e quelli a maschera.
const FREE: &[u32] = &[
    0x20a0, 0x20a8, 0x20b0, 0x20b4, 0x20b8, 0x2098, 0x2080, 0x2064, 0x2068, 0x206c, 0x2074, 0x2030, 0x2034, 0x203c, 0x2234, 0x4024, 0x4080, 0x4090, 0x4094, 0x40a0, 0x4ab0, 0x4ab8, 0x4b10, 0x4b14, 0x4b80, 0x4dd4,
    0x4ddc, 0x40e0, 0x40e4, 0x40e8, 0x40ec, 0x40f0, 0x40f4, 0x40f8, 0x40fc, 0x9400, 0x940c, 0x9424, 0x9430, 0x9434, 0x94d4, 0x94e4, 0x9524, 0x9550, 0x0fdc, 0xa008, 0xa024, 0xa090, 0xa094, 0xa210, 0xb000, 0xb004,
    0xb008, 0xb100, 0xb118, 0xb11c, 0xb140, 0xb404, 0xb43c, 0x7034, 0x9120, 0x9134, 0x9138, 0x913c, 0xa26c, 0x44074, 0x0d00,
];
const MASKED: &[u32] = &[
    0x2050, 0x2090, 0x209c, 0x20c0, 0x20d0, 0x20d4, 0x20e0, 0x20e4, 0x20ec, 0x229c, 0x2580, 0x5588, 0x7000, 0x7004, 0x7014, 0x7018, 0x7300, 0xe100, 0xe180, 0xe184, 0xe188, 0xe18c, 0xe194, 0xe420, 0xe48c, 0xe4f0,
    0xe4f4, 0xe5f4,
];

/// RAM presa dal driver: dove sta per la CPU, e che cosa c'è davvero nella RAM quando la CPU ha
/// scritto solo nella sua cache.
struct Block {
    cpu: usize,
    len: usize,
    ram: Vec<u32>,
}

/// Ciò che un contesto porta con sé.
#[derive(Clone, Default)]
struct State {
    regs: HashMap<u32, u32>,
    gpgpu: bool,
    based: bool,
    vfe: bool,
    curbe: Vec<u32>,
    desc: u32,
}

struct Dev {
    k: &'static Kind,
    now: u64,
    dice: Rng,
    blocks: BTreeMap<u64, Block>,
    next: u64,
    regs: HashMap<u32, u32>,
    /// Ciò che succederà: quando, registro, bit da togliere e da mettere.
    later: Vec<(u64, u32, u32, u32)>,
    /// Il contesto in corso, la tabella più alta, l'anello, e a che punto è.
    ctx: Option<u32>,
    root: u64,
    ring: u32,
    head: u32,
    tail: u32,
    batch: Option<u64>,
    /// Parole di un avviso a metà, e un avviso intero non ancora preso.
    elsp: Vec<u32>,
    asked: Option<u32>,
    event: usize,
    /// Eventi che il driver non vede ancora: da quando li vedrà, e quali.
    news: VecDeque<(u64, u32)>,
    /// Un evento il cui numero è arrivato prima di lui.
    late: Option<(u64, u32)>,
    st: State,
    saved: bool,
    tlb: HashMap<u64, u64>,
    /// L'ultimo comando, se era un `PIPE_CONTROL`.
    last: u32,
    /// Scritture ancora in cache; cache senza roba vecchia; può cambiare contesto.
    dirty: bool,
    clean: bool,
    /// Lanci ancora da fare prima di fermarsi per sempre.
    fuse: Option<u32>,
    hung: bool,
    /// Non risponde quando la si sveglia.
    deaf: bool,
    launches: u32,
    /// Memoria del blocco dell'ultimo lancio.
    slm: u32,
    lite: u32,
    resets: u32,
    notes: Vec<String>,
    /// Quante volte ancora si trova RAM.
    quota: Option<u32>,
    trace: Option<std::fs::File>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Dev>>);

impl Dev {
    fn new(k: &'static Kind) -> Dev {
        let trace = std::env::var("TRACCIA").ok().map(|f| std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap());
        let regs = FREE.iter().chain(MASKED).map(|r| (*r, 0)).chain(k.fixed.iter().copied()).collect();
        Dev {
            k,
            now: 1000,
            dice: Rng(k.name.len() as u64),
            blocks: BTreeMap::new(),
            next: 0x12_3456_7000,
            regs,
            later: vec![],
            ctx: None,
            root: 0,
            ring: 0,
            head: 0,
            tail: 0,
            batch: None,
            elsp: vec![],
            asked: None,
            event: 0,
            news: VecDeque::new(),
            late: None,
            st: State::default(),
            saved: false,
            tlb: HashMap::new(),
            last: 0,
            dirty: false,
            clean: false,
            fuse: None,
            hung: false,
            deaf: false,
            launches: 0,
            slm: 0,
            lite: 0,
            resets: 0,
            notes: vec![],
            quota: None,
            trace,
        }
    }

    /// RAM nuova, con un buco prima della prossima.
    fn ram(&mut self, cpu: usize, len: usize) -> u64 {
        let bus = self.next;
        self.next += (len as u64).next_multiple_of(PAGE) + PAGE;
        self.blocks.insert(bus, Block { cpu, len, ram: if self.k.apart { vec![0xdead_beef; len / 4] } else { vec![] } });
        bus
    }

    fn block(&mut self, bus: u64) -> (&mut Block, usize) {
        let (at, b) = self.blocks.range_mut(..=bus).next_back().expect("fuori dalla RAM");
        let off = (bus - at) as usize;
        assert!(off < b.len, "la scheda tocca {bus:#x}, che non è più del driver");
        (b, off)
    }

    /// Dove sta per la CPU una parola: i dati passano dalla sua cache.
    fn data(&mut self, bus: u64) -> *mut u32 {
        let (b, off) = self.block(bus);
        (b.cpu + off) as *mut u32
    }

    /// Comandi, tabelle e stati si leggono dalla RAM.
    fn peek(&mut self, bus: u64) -> u32 {
        let (b, off) = self.block(bus);
        // SAFETY: dentro il blocco.
        if b.ram.is_empty() { unsafe { ((b.cpu + off) as *const u32).read_volatile() } } else { b.ram[off / 4] }
    }

    fn poke(&mut self, bus: u64, v: u32) {
        let (b, off) = self.block(bus);
        // SAFETY: dentro il blocco.
        unsafe { ((b.cpu + off) as *mut u32).write_volatile(v) };
        if !b.ram.is_empty() {
            b.ram[off / 4] = v;
        }
    }

    fn global(&self, at: u32) -> u64 {
        let e = |k| self.regs.get(&(BAR / 2 + 8 * (at / 4096) + k)).copied().unwrap_or(0);
        assert!(e(0) & 0xfff == 1 && e(4) < 0x80, "tabella globale: {:#x} {:#x}", e(4), e(0));
        (e(4) as u64) << 32 | (e(0) & !0xfff) as u64 | (at % 4096) as u64
    }

    /// Indirizzo in RAM di uno della scheda, e se è senza cache.
    fn local(&mut self, va: u64) -> (u64, bool) {
        let pte = match self.tlb.get(&(va / PAGE)) {
            Some(e) => *e,
            None => {
                assert!(va < 1 << 48);
                let mut t = self.root;
                for level in (0..4).rev() {
                    let at = t + (va / PAGE >> (9 * level) & 511) * 8;
                    let e = self.peek(at) as u64 | (self.peek(at + 4) as u64) << 32;
                    assert!(e < 1 << 39 && if level > 0 { e & 0xfff == 3 } else { matches!(e & 0xfff, 0x83 | 0x1b) }, "voce {e:#x} al livello {level} per {va:#x}");
                    t = if level > 0 { e & !0xfff } else { e };
                }
                self.tlb.insert(va / PAGE, t);
                t
            }
        };
        (pte & !0xfff | va % PAGE, pte & 0xfff == 0x1b)
    }

    /// Pagine che la scheda vede, oltre a quella che c'è dove non c'è niente.
    fn seen(&mut self) -> usize {
        let blank = self.local(1 << 40).0;
        let (mut list, mut done, mut n) = (vec![(self.root, 3)], HashSet::new(), 0);
        while let Some((t, level)) = list.pop() {
            for i in 0..512 {
                let e = self.peek(t + 8 * i) as u64 | (self.peek(t + 8 * i + 4) as u64) << 32;
                if level > 0 && done.insert(e) {
                    list.push((e & !0xfff, level - 1));
                }
                n += (level == 0 && e & !0xfff != blank) as usize;
            }
        }
        n
    }

    fn load(&mut self, va: u64) -> u32 {
        let bus = self.local(va).0;
        self.peek(bus)
    }

    fn write(&mut self, what: &str, w: &[u32]) {
        let ver = self.k.ver;
        if let Some(f) = &mut self.trace {
            let line = format!("{ver} {what} {}\n", w.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" "));
            f.write_all(line.as_bytes()).unwrap();
        }
    }

    /// Le richieste di sveglia e dove risponde la scheda.
    fn wakes(&self) -> &'static [(u32, u32)] {
        match (self.k.name, self.k.ver) {
            ("Cherry Trail", _) => &[(0x1300b0, 0x1300b4), (0x1300b8, 0x1300bc)],
            (_, 8) => &[(0xa188, 0x130044)],
            (_, 9) => &[(0xa278, 0xd84), (0xa188, 0x130044), (0xa270, 0xd88)],
            _ => &[(0xa278, 0xd84), (0xa188, 0x130044)],
        }
    }

    fn get(&mut self, at: u32) -> u32 {
        assert!(at % 4 == 0 && at < BAR);
        let open = at >= BAR / 2 || matches!(at, 0x941c | 0x10_1008 | 0x145998 | 0x138170 | 0x182168) || self.wakes().iter().any(|w| w.1 == at);
        if !open {
            let up = self.wakes().iter().all(|w| self.regs.get(&w.1).is_some_and(|v| v & 1 == 1));
            assert!(up, "registro {at:#x} mentre la scheda dorme");
            assert!(self.known(at), "registro {at:#x} che non c'è");
        }
        self.regs.get(&at).copied().unwrap_or(0)
    }

    fn known(&self, at: u32) -> bool {
        FREE.contains(&at) || MASKED.contains(&at) || at == 0x23a0 || self.k.ver > 8 && (0xc800..0xc900).contains(&at) || self.k.ver > 8 && (0xb020..0xb0a0).contains(&at)
    }

    /// Un registro a maschera cambia solo i bit che dice la metà alta.
    fn masked(old: u32, v: u32) -> u32 {
        assert_eq!(v & !(v >> 16) & 0xffff, 0, "bit senza maschera: {v:#x}");
        old & !(v >> 16) | v & 0xffff
    }

    fn set(&mut self, at: u32, v: u32) {
        let n = self.now;
        if let Some(w) = self.wakes().iter().find(|w| w.0 == at) {
            assert!(v >> 16 != 0);
            self.later.retain(|l| l.1 != w.1);
            if self.deaf {
                return;
            }
            self.later.push(if v & 1 == 1 { (n + 5, w.1, 0, 1) } else { (n + 3, w.1, 1, 0) });
            return;
        }
        match at {
            0x941c => {
                assert!(self.regs[&0x20d0] & 6 != 0, "riavvio senza permesso");
                assert!(self.regs[&0x209c] & 1 << 8 != 0, "riavvio con l'anello acceso");
                self.regs.insert(at, v);
                self.later.push((n + 20, at, v, 0));
            }
            0x2230 => {
                self.elsp.push(v);
                if let [0, 0, high, low] = self.elsp[..] {
                    self.ask(low, high);
                }
            }
            0x2510..=0x251c => {
                assert_eq!(at, [0x2518, 0x251c, 0x2510, 0x2514][self.elsp.len()]);
                self.elsp.push(v);
            }
            0x2550 => {
                let [0, 0, low, high] = self.elsp[..] else { panic!("avviso a metà") };
                assert_eq!((v, self.k.ver), (1, 11));
                self.ask(low, high);
            }
            0x23a0 => {
                assert!(self.ctx.is_none() && v >> 16 == 0xffff);
                self.event = (v & 0xff) as usize;
            }
            _ if at >= BAR / 2 || at == 0x10_1008 => _ = self.regs.insert(at, v),
            _ => {
                let old = self.get(at);
                let v = if MASKED.contains(&at) { Self::masked(old, v) } else { v };
                self.regs.insert(at, v);
                if at == 0x209c && v & 1 << 8 != 0 && !self.hung {
                    self.later.push((n + 4, at, 0, 1 << 9));
                }
                if at == 0x20d0 {
                    self.later.push(if v & 1 == 1 { (n + 4, at, 0, 2) } else { (n + 1, at, 2, 0) });
                }
            }
        }
    }

    fn ask(&mut self, low: u32, high: u32) {
        self.elsp.clear();
        assert!(self.asked.is_none(), "avviso mentre la scheda non ha ancora preso quello di prima");
        assert_eq!(low & 0xfff & !(1 << 2), 1 | 3 << 3 | 1 << 8 | if self.k.ver == 8 { 1 << 5 } else { 0 });
        assert!(high != 0);
        assert_eq!(self.regs[&0x229c], if self.k.ver == 11 { 1 << 3 } else { 1 << 15 });
        assert_eq!(self.regs[&0x209c] & 1 << 8, 0, "anello fermo");
        self.asked = Some(low);
    }

    fn reset(&mut self) {
        self.resets += 1;
        for r in FREE.iter().chain(MASKED).filter(|r| !matches!(**r, 0x20d0 | 0x209c) && self.k.fixed.iter().all(|f| f.0 != **r)) {
            self.regs.insert(*r, 0);
        }
        (self.ctx, self.asked, self.batch, self.late, self.hung, self.saved) = (None, None, None, None, false, false);
        (self.st, self.last, self.dirty, self.clean) = (State::default(), 0, false, false);
        self.elsp.clear();
        self.news.clear();
        self.tlb.clear();
        self.later.clear();
    }

    /// Il tempo passa: ogni volta un piccolo passo.
    fn step(&mut self) {
        self.now += if self.hung { 5000 } else { 1 + self.dice.next() as u64 % 3 };
        let (due, later) = self.later.drain(..).partition(|l: &(u64, u32, u32, u32)| l.0 <= self.now);
        self.later = later;
        for (_, at, off, on) in due {
            let v = self.regs.entry(at).or_insert(0);
            *v = *v & !off | on;
            if at == 0x941c {
                self.reset();
            }
        }
        if let Some((at, v)) = self.late.take() {
            return self.poke(at, v);
        }
        if self.news.front().is_some_and(|n| n.0 <= self.now) {
            return self.tell();
        }
        if self.hung || self.dice.next() % 4 == 0 {
            return;
        }
        if let Some(low) = self.asked.take() {
            return self.take(low & !0xfff);
        }
        let Some(ctx) = self.ctx else { return };
        if self.batch.is_some() || self.head != self.tail {
            return self.command();
        }
        // Finito: il contesto torna in memoria.
        let head = self.global(ctx + 4096 + 5 * 4);
        self.poke(head, self.head);
        (self.ctx, self.saved) = (None, true);
        self.send(1 << 3 | 1 << 4);
    }

    /// Un evento: il driver lo vedrà tra un po'.
    fn send(&mut self, what: u32) {
        let wait = self.dice.next() as u64 % 20;
        self.news.push_back((self.now + wait, what));
    }

    /// Un evento arriva nella pagina di stato: prima lui e poi il suo numero, o a volte il contrario.
    fn tell(&mut self) {
        let Some((_, what)) = self.news.pop_front() else { return };
        let (n, last) = if self.k.ver == 11 { (12, 0x2f) } else { (6, 0x1f) };
        self.event = (self.event + 1) % n;
        let page = self.regs[&0x2080];
        let (at, last) = (self.global(page + 4 * (0x10 + 2 * self.event as u32)), self.global(page + 4 * last));
        if self.dice.next() % 3 == 0 { self.late = Some((at, what)) } else { self.poke(at, what) }
        self.poke(last, self.event as u32);
    }

    /// Prende un avviso: carica un contesto, o guarda fin dove è arrivato l'anello di quello in corso.
    fn take(&mut self, ctx: u32) {
        // Lo stato dei registri è una lista di comandi: si legge com'è scritta.
        let (mut regs, mut at) = (HashMap::new(), 0);
        let word = |d: &mut Dev, i: u32| {
            let bus = d.global(ctx + 4096 + 4 * i);
            d.peek(bus)
        };
        loop {
            let c = word(self, at);
            match c {
                0 => at += 1,
                0x0500_0000 | 0x0500_0001 => break,
                _ => {
                    assert_eq!(c & 0xffff_ef00, 0x1100_0000, "contesto, parola {at}: {c:#x}");
                    for i in 0..(c & 0xff).div_ceil(2) {
                        regs.insert(word(self, at + 1 + 2 * i), (word(self, at + 2 + 2 * i), at + 2 + 2 * i));
                    }
                    at += (c & 0xff) + 2;
                }
            }
        }
        // I posti che i915 dà a queste voci.
        for (r, i) in [(0x2244, 3), (0x2034, 5), (0x2030, 7), (0x2038, 9), (0x203c, 0xb), (0x2274, 0x31), (0x2270, 0x33), (0x20c8, 0x43)] {
            assert_eq!(regs[&r].1, i, "registro {r:#x} fuori posto");
        }
        let v = |r: u32| regs[&r].0;
        let tail = v(0x2030);
        assert!(tail < 4096 && tail % 8 == 0);
        if self.ctx == Some(ctx) {
            assert_ne!(tail, self.tail, "stesso avviso due volte");
            self.tail = tail;
            self.lite += 1;
            return self.send(1 << 1 | 1 << 15);
        }
        assert!(self.ctx.is_none());
        assert_eq!((v(0x2110), v(0x20c8), v(0x203c)), (1 << 5, self.k.power, 1));
        let control = Self::masked(0, v(0x2244));
        assert_eq!(control & !1, 1 << 3);
        if control & 1 == 1 {
            self.st = State::default(); // comincia da capo
        } else {
            assert!(self.saved, "un contesto mai salvato");
        }
        self.root = (v(0x2274) as u64) << 32 | v(0x2270) as u64;
        (self.ctx, self.ring, self.head, self.tail) = (Some(ctx), v(0x2038), v(0x2034), tail);
        assert!(self.ring % 4096 == 0);
        self.tlb.clear();
        self.send(1);
    }

    /// Un comando, dall'anello o da uno slot.
    fn command(&mut self) {
        let ver = self.k.ver;
        let (ring, base) = (self.batch.is_none(), self.batch.unwrap_or(self.head as u64));
        let word = |d: &mut Dev, i: u32| {
            if ring {
                let bus = d.global(d.ring + (d.head + 4 * i) % 4096);
                d.peek(bus)
            } else {
                d.load(base + 4 * i as u64)
            }
        };
        let c = word(self, 0);
        let len = match c >> 24 {
            // I vuoti dell'anello passano in un attimo.
            0 if ring => (1..(self.tail.wrapping_sub(self.head) % 4096) / 4).find(|i| word(self, *i) != 0).unwrap_or((self.tail.wrapping_sub(self.head) % 4096) / 4),
            0 | 2 | 4 | 5 | 0x69 => 1,
            _ => (c & 0xff) + 2,
        };
        let w: Vec<u32> = (0..len).map(|i| word(self, i)).collect();
        if c != 0 {
            self.write(if ring { "anello" } else { "slot" }, &w);
        }
        match self.batch {
            Some(b) => self.batch = Some(b + 4 * len as u64),
            None => self.head = (self.head + 4 * len) % 4096,
        }
        let last = std::mem::take(&mut self.last);
        match c {
            0 | 0x0280_0000 => self.last = last,
            0x0400_0000 | 0x0400_0001 => assert!(ring),
            0x0500_0000 => {
                assert!(!ring);
                self.batch = None;
            }
            0x1880_0101 => {
                assert!(ring && w[1] % 64 == 0 && self.clean);
                self.batch = Some(w[1] as u64 | (w[2] as u64) << 32);
            }
            0x7a00_0004 => self.pipe(&w, last),
            0x780e_0000 => assert!(ver < 11 && w[1] == 0),
            0x6904_0002 | 0x6904_0302 => {
                assert_eq!(c & 0x300 != 0, ver > 8);
                assert!(self.clean && !self.dirty, "si cambia motore a cache vuote");
                self.st.gpgpu = true;
            }
            0x7000_0007 => {
                assert!(last & 1 << 20 != 0 && self.st.gpgpu, "MEDIA_VFE_STATE senza aspettare");
                assert_eq!((w[1], w[2], w[4], w[6], w[7], w[8]), (0, 0, 0, 0, 0, 0));
                assert_eq!(w[3], (self.k.threads - 1) << 16 | 2 << 8 | if ver < 11 { 1 << 7 } else { 0 } | if ver == 8 { 1 << 6 } else { 0 });
                assert_eq!(w[5], 2 << 16 | 70);
                self.st.vfe = true;
            }
            0x7001_0002 => {
                assert!(self.st.vfe && w[1] == 0 && w[2] % 64 == 0 && w[2] <= 70 * 32 && w[3] % 64 == 0);
                self.st.curbe = (0..w[2] / 4).map(|i| self.load((w[3] + 4 * i) as u64)).collect();
                self.write("registri", &self.st.curbe.clone());
            }
            0x7002_0002 => {
                assert!(self.st.based && w[1] == 0 && w[2] == 32 && w[3] % 64 == 0);
                self.st.desc = w[3];
            }
            0x7105_000d => self.walk(&w),
            0x7004_0000 => assert_eq!(w[1], 0),
            _ if c >> 8 == 0x11_0000 => {
                assert!(ring && len % 2 == 1);
                for r in w[1..].chunks(2) {
                    assert!(self.known(r[0]), "registro {:#x} che non c'è", r[0]);
                    let old = self.st.regs.get(&r[0]).copied().unwrap_or(0);
                    self.st.regs.insert(r[0], if MASKED.contains(&r[0]) { Self::masked(old, r[1]) } else { r[1] });
                }
            }
            _ if c >> 16 == 0x6101 => {
                assert_eq!(len, [16, 19, 0, 22][ver as usize - 8]);
                let mocs = [0x78, 4, 0, 4][ver as usize - 8];
                for i in 1..len as usize {
                    assert_eq!(w[i], match i {
                        1 | 4 | 6 | 8 | 10 | 16 | 19 => mocs << 4 | 1,
                        3 => mocs << 16,
                        12..=15 => 0xffff_f001,
                        _ => 0,
                    });
                }
                self.st.based = true;
            }
            _ => panic!("comando {c:#x} ({})", if ring { "anello" } else { "slot" }),
        }
    }

    fn pipe(&mut self, w: &[u32], last: u32) {
        let (f, at, v) = (w[1], w[2] as u64 | (w[3] as u64) << 32, w[4] as u64 | (w[5] as u64) << 32);
        let known = 1 | 1 << 2 | 1 << 3 | 1 << 5 | 1 << 7 | 1 << 10 | 1 << 11 | 1 << 12 | 3 << 14 | 1 << 18 | 1 << 20 | 1 << 21 | 1 << 24 | if self.k.ver == 11 { 1 << 28 } else { 0 };
        assert!(f & !known == 0 && f & 1 << 20 != 0, "PIPE_CONTROL {f:#x}");
        assert!(self.k.ver != 8 || f & (1 | 1 << 5 | 1 << 12 | 3 << 14) != 0, "aspettare da solo non vale sulla 8ª");
        self.last = f;
        if f & 1 << 5 != 0 {
            self.dirty = false;
        }
        if f & 1 << 18 != 0 {
            self.tlb.clear();
        }
        let all = 1 << 2 | 1 << 3 | 1 << 10 | 1 << 11 | 1 << 18;
        self.clean |= f & all == all;
        if f >> 14 & 3 == 0 {
            return assert_eq!((at, v), (0, 0));
        }
        assert_eq!(at % 8, 0);
        assert!(self.k.ver != 9 || !self.st.gpgpu || last & 1 << 20 != 0, "scrivere senza prima aspettare");
        let ctx = self.ctx.unwrap();
        let to = match (f & 1 << 21 != 0, f & 1 << 24 != 0) {
            (true, false) => self.global(ctx + at as u32),
            (false, true) => self.global(at as u32),
            (false, false) => self.local(at).0,
            _ => panic!("PIPE_CONTROL {f:#x}"),
        };
        let v = match f >> 14 & 3 {
            1 => v,
            3 => self.now * 1_000_000 / self.k.tick as u64,
            p => panic!("scrittura {p}"),
        };
        if f & 1 << 24 != 0 {
            // Il numero di un invio finito: dopo, tutto deve essere in RAM, e il prossimo ricomincia.
            assert!(!self.dirty, "finito con scritture ancora in cache");
            assert!(f & 1 << 7 != 0);
            self.clean = false;
        }
        self.poke(to, v as u32);
        self.poke(to + 4, (v >> 32) as u32);
    }

    fn walk(&mut self, w: &[u32]) {
        let ver = self.k.ver;
        assert!(self.st.gpgpu && self.st.based && self.st.vfe && self.clean);
        assert_eq!((w[1], w[2], w[3], w[6], w[8], w[9], w[10], w[11], w[12], w[14]), (0, 0, 0, 0, 0, 0, 1, 0, 1, !0));
        if let Some(f) = &mut self.fuse {
            *f -= 1;
            if *f == 0 {
                (self.fuse, self.hung) = (None, true);
                return;
            }
        }
        self.launches += 1;
        self.dirty = true;
        let desc = self.st.desc as u64;
        let d: Vec<u32> = (0..8).map(|i| self.load(desc + 4 * i)).collect();
        self.write("descrittore", &d);
        let (lanes, teams) = (8 << (w[4] >> 30), (w[4] & 63) + 1);
        assert!(lanes < 32 && w[4] & 0x3fff_ffc0 == 0 && w[5] < w[7]);
        assert_eq!((d[2], d[3], d[4] & 0xffff_001f, d[5]), (1 << 19, 0, 0, 1 << 16));
        assert_eq!((d[6] & 0x3ff, d[6] & 0xffc0_fc00), (teams, 0));
        let same = d[7];
        assert!(same * 8 + teams * 8 <= self.st.curbe.len() as u32);
        assert_eq!(self.st.regs[&0x7034], if ver == 11 { 0x8000_0640 } else { 0x6000_0021 });
        let slm = match d[6] >> 16 & 31 {
            0 => 0,
            n if ver == 8 && n.is_power_of_two() => 4096 * n,
            n if ver > 8 && n < 8 => 512 << n,
            n => panic!("memoria del blocco {n}"),
        };
        self.slm = slm;
        // Il programma, fino al messaggio che lo chiude; oltre la fine ci deve essere qualcosa.
        let (mut code, mut at) = (vec![], d[0] as u64 | (d[1] as u64) << 32);
        assert!(at % 64 == 0);
        while !code.last().is_some_and(|i: &Ins| i.eot) {
            let i = (0..4).fold(0, |v, k| v | (self.load(at + 4 * k) as u128) << (32 * k));
            code.push(read(i, ver));
            at += 16;
        }
        self.local(at + PAGE);
        assert_eq!(d[6] >> 21 & 1 == 1, code.iter().any(|i| i.op == 48), "barriera");
        let mut views = [None; 8];
        for i in code.iter().filter(|i| i.cond == 12 && matches!(i.op, 49 | 51) && i.desc & 0xff != 0xfe) {
            let b = (i.desc & 0xff) as usize;
            if views[b].is_none() {
                let s = self.load((d[4] + 4 * b as u32) as u64);
                assert!(s % 64 == 0 && s > 0);
                views[b] = Some(self.view(s));
            }
        }
        let st = std::mem::take(&mut self.st.curbe);
        for group in w[5]..w[7] {
            let mut all: Vec<Thread> = (0..teams)
                .map(|t| {
                    let mut r: Vec<u8> = (0..4096u32).map(|b| (b * 37 + 11 * t) as u8).collect();
                    let mut set = |at: u32, v: u32| r[at as usize..][..4].copy_from_slice(&v.to_le_bytes());
                    set(4, group);
                    set(8, 0x0500_0077);
                    (0..8 * same).for_each(|i| set(32 + 4 * i, st[i as usize]));
                    (0..8).for_each(|i| set(32 * (1 + same) + 4 * i, st[(8 * (same + t) + i) as usize]));
                    let on = if t + 1 == teams { w[13] } else { !0 };
                    Thread::new(r, on & ((1u64 << lanes) - 1) as u32, group % 2 == 0)
                })
                .collect();
            let mut m = Seen { slm: vec![0xbad0_bad0; slm as usize / 4], views, d: self };
            sim::group(&code, &mut all, &mut m);
        }
        self.st.curbe = st;
    }

    /// Una superficie: indirizzo, byte, senza cache.
    fn view(&mut self, at: u32) -> (u64, u64, bool) {
        let s: Vec<u32> = (0..16).map(|i| self.load((at + 4 * i) as u64)).collect();
        self.write("buffer", &s);
        if s[0] >> 29 == 7 {
            return (0, 0, false);
        }
        assert_eq!((s[0], s[7]), (4 << 29 | 0x1ff << 18 | 1 << 16 | 1 << 14, 4 << 25 | 5 << 22 | 6 << 19 | 7 << 16));
        assert!(s[2] & !(0x3fff << 16 | 0x7f) == 0 && s[3] & 0x1f_ffff == 0 && s[4..7].iter().chain(&s[10..]).all(|v| *v == 0));
        let n = (s[2] & 0x7f) as u64 | (s[2] >> 16 & 0x3fff) as u64 * 128 | (s[3] >> 21) as u64 * (1 << 21);
        let mocs = [[0x78, 4, 0, 4], [if self.k.name == "Cherry Trail" { 0 } else { 0x20 }, 0, 0, 6]].map(|m| m[self.k.ver as usize - 8]);
        assert!(s[1] & 0xff_ffff == 0 && mocs.contains(&(s[1] >> 24)) && s[8] % 4 == 0);
        (s[8] as u64 | (s[9] as u64) << 32, n + 1, s[1] >> 24 == mocs[1])
    }
}

/// La memoria vista da un gruppo.
struct Seen<'a> {
    slm: Vec<u32>,
    views: [Option<(u64, u64, bool)>; 8],
    d: &'a mut Dev,
}

impl Ram for Seen<'_> {
    fn word(&mut self, table: u32, at: u32) -> Option<&mut u32> {
        assert_eq!(at % 4, 0);
        if table == 0xfe {
            return Some(&mut self.slm[at as usize / 4]);
        }
        let (va, len, plain) = self.views[table as usize].unwrap();
        if at as u64 + 4 > len {
            return None;
        }
        let (bus, p) = self.d.local(va + at as u64);
        assert_eq!(p, plain, "cache sbagliata");
        // SAFETY: dentro un blocco vivo; il driver non lo sta leggendo.
        Some(unsafe { &mut *self.d.data(bus) })
    }
}

impl Fake {
    fn new(k: &'static Kind) -> Fake {
        Fake(Rc::new(RefCell::new(Dev::new(k))))
    }

    /// RAM di un altro programma, che la scheda può vedere.
    fn lend(&self, words: usize) -> &'static mut [u32] {
        let mut h = self.clone();
        let d = h.dma(4 * words).unwrap();
        // SAFETY: appena presa, resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(d.at() as *mut u32, words) }
    }
}

impl Host for Fake {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.next_multiple_of(4096);
        if let Some(q) = &mut self.0.borrow_mut().quota {
            *q = q.checked_sub(1)?;
        }
        // SAFETY: misura non nulla; il blocco resta vivo fino a `free`.
        unsafe {
            let at = alloc_zeroed(Layout::from_size_align(len, 4096).ok()?) as usize;
            let bus = self.0.borrow_mut().ram(at, len);
            Some(Dma::new(at, len, bus))
        }
    }
    fn free(&mut self, d: Dma) {
        let b = self.0.borrow_mut().blocks.remove(&d.bus).unwrap();
        assert_eq!((b.cpu, b.len), (d.at(), d.len()));
        // SAFETY: preso da `dma` con la stessa misura.
        unsafe { dealloc(b.cpu as *mut u8, Layout::from_size_align(b.len, 4096).unwrap()) };
    }
    fn bus(&self, at: usize, len: usize) -> Option<u64> {
        self.0.borrow().blocks.iter().find(|(_, b)| at >= b.cpu && at + len <= b.cpu + b.len).map(|(bus, b)| bus + (at - b.cpu) as u64)
    }
    fn clean(&self, at: usize, len: usize) {
        let mut d = self.0.borrow_mut();
        assert!(d.k.apart);
        let b = d.blocks.values_mut().find(|b| at >= b.cpu && at + len <= b.cpu + b.len).expect("pulita RAM che non c'è");
        // La CPU porta in RAM righe intere da 64 byte.
        for i in (at - b.cpu) / 64 * 16..(at - b.cpu + len).div_ceil(64) * 16 {
            // SAFETY: dentro il blocco.
            b.ram[i] = unsafe { ((b.cpu + 4 * i) as *const u32).read_volatile() };
        }
    }
    fn now_us(&self) -> u64 {
        let mut d = self.0.borrow_mut();
        d.step();
        d.now
    }
}

impl Regs for Fake {
    fn r32(&self, at: u32) -> u32 {
        self.0.borrow_mut().get(at)
    }
    fn w32(&mut self, at: u32, v: u32) {
        self.0.borrow_mut().set(at, v)
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().notes.push(line.to_string())
    }
}

type G<'a> = Intel<'a, Fake, Fake>;

/// Una scheda accesa, con lo schermo del firmware (la sua memoria).
fn power(f: &Fake, lines: &'static Lines) -> (G<'static>, &'static mut [u32]) {
    let k = f.0.borrow().k;
    let px = f.lend((FRAME.pitch as usize * FRAME.h as usize + 4096) / 4);
    let bus = f.bus(px.as_ptr() as usize, 4).unwrap();
    for i in 0..px.len() as u32 / 1024 {
        let at = BAR / 2 + 8 * (FRAME.at as u32 / 4096 + i);
        let v = bus + i as u64 * PAGE | 1;
        f.0.borrow_mut().regs.extend([(at, v as u32), (at + 4, (v >> 32) as u32)]);
    }
    let card = Card { name: k.name, gmch: k.gmch, bar: BAR, screen: Some(FRAME) };
    let g = Intel::new(f.clone(), f.clone(), lines, card).unwrap_or_else(|e| panic!("{}: {e:?}\n{}", k.name, f.0.borrow().notes.join("\n")));
    (g, px)
}

fn lines() -> &'static Lines {
    Box::leak(Box::default())
}

fn all(mem: Mem, words: usize) -> Span {
    Span { mem, off: 0, len: 4 * words as u64 }
}

fn words(g: &mut G, m: Mem) -> Vec<u32> {
    g.map(m).unwrap().chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// Guarda finché il punto non arriva, e raccoglie gli errori che la scheda dice intanto.
fn until(g: &mut G, lines: &Lines, p: Point) -> Vec<Error> {
    let mut errors = vec![];
    while !lines.reached(p) && errors.last() != Some(&Error::Lost) {
        errors.extend(g.poll().err());
    }
    errors
}

#[test]
fn conformita_su_ogni_famiglia() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let i = *g.info();
        assert_eq!((i.name, i.units as u32, i.tick_ps), (k.name, k.eus, k.tick));
        assert_eq!(g.screens(), [Screen { w: FRAME.w, h: FRAME.h }]);
        for _ in 0..3 {
            let done = conform::run(&mut g, lines, 3, &|| f.now_us());
            assert_eq!(done, Ok(()), "{}: {}", k.name, f.0.borrow().notes.join("\n"));
        }
        let d = f.0.borrow();
        assert_eq!((d.notes.len(), d.resets), (0, 2), "{}: {}", k.name, d.notes.join("\n"));
    }
}

/// Programmi a caso, dal registro alla memoria: gli stessi risultati dell'interprete.
#[test]
fn programmi_a_caso() {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(120u64);
    let mut cards: Vec<_> = KINDS.iter().map(|k| (Fake::new(k), lines())).map(|(f, l)| (power(&f, l).0, l)).collect();
    for seed in 0..n {
        let i = seed as usize % KINDS.len();
        let (g, lines) = &mut cards[i];
        let c = caso::caso(seed, Taste { wild: true, loose: true, group: seed / 12 % 3 == 1, rows: seed / 12 % 3 == 2 });
        let threads = [64u32, 100, 128][seed as usize % 5 % 3].next_multiple_of(c.p.block);
        let start = c.start(threads);
        let bufs = [&c.input, &start[0], &start[1]].map(|v| {
            let m = g.alloc(4 * v.len() as u64, Heap::Shared).unwrap();
            g.map(m).unwrap().chunks_exact_mut(4).zip(v).for_each(|(b, v)| b.copy_from_slice(&v.to_le_bytes()));
            all(m, v.len())
        });
        let (pipe, p) = (g.pipeline(c.p.code().unwrap()).unwrap(), lines.next(0));
        // Uno su due in due pezzi, dal secondo al primo.
        let half = (seed as u32 % 2 * threads / 2).next_multiple_of(c.p.block).min(threads);
        let (params, bufs) = (&c.params(threads)[..], &bufs[..]);
        let part = |first, threads| Cmd::Dispatch { pipe, params, bufs, first, threads };
        g.submit(0, &[part(half, threads - half), part(0, half)], &[], p).unwrap();
        assert_eq!(until(g, lines, p), []);
        let got = [words(g, bufs[1].mem), words(g, bufs[2].mem)];
        assert_eq!(c.differ(&c.want(threads), &got, 0.0), None, "seme {seed}, {}", KINDS[i].name);
        bufs.iter().for_each(|b| g.free(b.mem).unwrap());
        g.drop_pipeline(pipe).unwrap();
    }
}

#[test]
fn schermo() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, px) = power(&f, lines);
        px.fill(7);
        let (from, pitch) = (FRAME.at as usize % 4096 / 4, FRAME.pitch as usize / 4);
        // Un'immagine più grande dello schermo, che comincia a metà di una memoria.
        let (w, h) = (330, 230);
        let m = g.alloc(4 * (w * h + 5) as u64, Heap::Shared).unwrap();
        g.map(m).unwrap().chunks_exact_mut(4).enumerate().for_each(|(i, b)| b.copy_from_slice(&(i as u32 * 3).to_le_bytes()));
        let src = Span { mem: m, off: 20, len: 4 * (w * h) as u64 };
        let mut want = px.to_vec();
        for (n, r) in [(10, 20, 100, 50), (290, 190, 40, 40), (299, 199, 1, 1), (300, 0, 30, 9), (0, 200, 9, 30), (5, 5, 0, 0), (0, 0, 300, 200)].into_iter().enumerate() {
            let rect = Rect { x: r.0, y: r.1, w: r.2, h: r.3 };
            for y in r.1 as usize..(r.1 + r.3).min(FRAME.h) as usize {
                for x in r.0 as usize..(r.0 + r.2).min(FRAME.w) as usize {
                    want[from + y * pitch + x] = 3 * (5 + y * w + x) as u32;
                }
            }
            let p = lines.next(0);
            g.submit(0, &[Cmd::Present { screen: 0, src, pitch: 4 * w as u32, rect }], &[], p).unwrap();
            assert_eq!(until(&mut g, lines, p), []);
            assert!(px == want, "{}: rettangolo {n}", k.name);
        }
        let rect = Rect { x: 0, y: 0, w: 1, h: 1 };
        assert_eq!(g.submit(0, &[Cmd::Present { screen: 1, src, pitch: 4 * w as u32, rect }], &[], lines.next(0)), Err(Error::Range));
    }
}

/// Un lancio che non finisce mai: la scheda riparte, i lavori dopo di lui si fanno, l'errore si dice
/// una volta. Se succede tre volte di fila si rinuncia.
#[test]
fn riparte_da_un_programma_senza_fine() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let mems = [(); 6].map(|_| g.alloc(4000, Heap::Local).unwrap());
        f.0.borrow_mut().fuse = Some(3);
        for (i, m) in mems.iter().enumerate() {
            g.submit(0, &[Cmd::Fill { dst: all(*m, 1000), value: i as u32 + 1 }], &[], Point { line: 0, value: i as u64 + 1 }).unwrap();
        }
        assert_eq!(until(&mut g, lines, Point { line: 0, value: 6 }), [Error::Program(haiku_gpu::Error::Budget)], "{}", k.name);
        for (i, m) in mems.iter().enumerate() {
            assert!(words(&mut g, *m).iter().all(|v| *v == if i == 2 { 0 } else { i as u32 + 1 }), "{}: {i}", k.name);
        }
        assert_eq!(f.0.borrow().resets, 4);
        assert!(f.0.borrow().notes[0].contains("all'invio 4")); // il primo prepara il contesto
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
        let mut errors = vec![];
        while errors.last() != Some(&Error::Lost) {
            f.0.borrow_mut().fuse = Some(1);
            let p = lines.next(0);
            g.submit(0, &[Cmd::Fill { dst: all(mems[0], 1000), value: 9 }], &[], p).unwrap();
            errors.extend(until(&mut g, lines, p));
        }
        let budget = Error::Program(haiku_gpu::Error::Budget);
        assert_eq!(errors, [budget, budget, Error::Lost]);
        assert_eq!(g.submit(0, &[], &[], lines.next(0)), Err(Error::Lost));
        g.free(mems[0]).unwrap();
    }
}

/// Molti invii di fila, ognuno sul risultato di quello prima: otto alla volta, in ordine, mentre
/// l'anello gira più volte.
#[test]
fn fila_piena() {
    let mut p = Program::<64>::new();
    let (g0, n, three, four) = (p.gid(), p.param(0), p.konst(3), p.konst(4));
    let at = p.mul(g0, four);
    let v = p.load(0, at);
    let v = p.mad(v, three, n);
    p.store(0, at, v);
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let (m, pipe) = (g.alloc(400, Heap::Shared).unwrap(), g.pipeline(p.code().unwrap()).unwrap());
        let (mut want, mut busy) = (0u32, 0);
        let fence = Cmd::Barrier { after: Work::ALL, before: Work::ALL };
        for n in 1..=100u32 {
            want = want.wrapping_mul(3).wrapping_add(n);
            let cmds = [fence, Cmd::Dispatch { pipe, params: &[n], bufs: &[all(m, 100)], first: 0, threads: 100 }];
            while let Err(e) = g.submit(0, &cmds, &[], Point { line: 0, value: n as u64 }) {
                assert_eq!(e, Error::Busy);
                assert_eq!(n as u64 - 1 - lines.next(0).value + 1, 8);
                busy += 1;
                g.poll().unwrap();
            }
        }
        assert_eq!(until(&mut g, lines, Point { line: 0, value: 100 }), []);
        assert_eq!(words(&mut g, m), [want; 100], "{}", k.name);
        let d = f.0.borrow();
        assert!(busy > 0 && d.lite > 10 && d.resets == 2, "{busy} {}", d.lite);
    }
}

#[test]
fn memorie_e_programmi() {
    for k in [&LOW, &OLD, &NEW] {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let fill = |g: &mut G, dst: Span, value: u32| {
            let p = lines.next(0);
            g.submit(0, &[Cmd::Fill { dst, value }], &[], p).unwrap();
            assert_eq!(until(g, lines, p), []);
        };
        // RAM d'altri che comincia e finisce in mezzo a una pagina.
        let (a, b) = (f.lend(4096), f.lend(4096));
        let part = |s: &[u32]| Part { addr: s.as_ptr() as usize, len: 4 * s.len() };
        // SAFETY: `a` e `b` restano fino alla fine e la scheda li usa da sola.
        let m = unsafe { g.import(&[part(&a[3..1500])]) }.unwrap();
        fill(&mut g, Span { mem: m, off: 8, len: 4 * 1494 }, 5);
        assert!(a.iter().enumerate().all(|(i, v)| *v == if (5..1499).contains(&i) { 5 } else { 0 }));
        assert_eq!(g.map(m).map(|m| m.len()), Some(4 * 1497));
        g.free(m).unwrap();
        // Pezzi sparsi, che per la scheda stanno in fila.
        // SAFETY: come sopra.
        let m = unsafe { g.import(&[part(&b[1000..1024]), part(&a[2048..3072]), part(&b[..7])]) }.unwrap();
        assert!(g.map(m).is_none());
        fill(&mut g, all(m, 24 + 1024 + 7), 6);
        assert!(b[1000..1024].iter().chain(&a[2048..3072]).chain(&b[..7]).all(|v| *v == 6) && b[7] == 0 && b[999] == 0 && a[3072] == 0);
        g.free(m).unwrap();
        // SAFETY: rifiutati, non li usa nessuno.
        let bad = [&[][..], &[part(&a[..5]), part(&b[..5])], &[part(&a[..0])]].map(|p| unsafe { g.import(p) });
        assert_eq!(bad, [Err(Error::Range); 3]);
        // Uno stesso posto che cambia RAM mentre la scheda lavora: la voce vecchia non deve servire.
        let other = g.alloc(100_000, Heap::Local).unwrap();
        for n in 1..50u32 {
            let m = g.alloc(4096 * (1 + n as u64 % 5), Heap::Shared).unwrap();
            assert!(words(&mut g, m).iter().all(|v| *v == 0));
            let (p, q) = (Point { line: 1, value: 2 * n as u64 }, Point { line: 1, value: 2 * n as u64 + 1 });
            g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: n }], &[], p).unwrap();
            while g.submit(0, &[Cmd::Fill { dst: all(other, 25_000), value: n }], &[], q) == Err(Error::Busy) {
                g.poll().unwrap();
            }
            assert_eq!(until(&mut g, lines, p), []);
            assert!(words(&mut g, m)[..1024].iter().all(|v| *v == n));
            g.free(m).unwrap();
        }
        assert_eq!(until(&mut g, lines, Point { line: 1, value: 99 }), []);
        g.free(other).unwrap();
        // Tutto ciò che si è preso torna indietro, anche quando non c'è più posto.
        let count = || {
            let mut d = f.0.borrow_mut();
            (d.blocks.len(), d.seen())
        };
        let before = count();
        let mut p = Program::<64>::new();
        kernels::copy(&mut p);
        let mut pipes = vec![];
        let full = loop {
            match g.pipeline(p.code().unwrap()) {
                Ok(p) => pipes.push(p),
                Err(e) => break e,
            }
        };
        let mut mems = vec![];
        let none = loop {
            match g.alloc(5000, Heap::Local) {
                Ok(m) => mems.push(m),
                Err(e) => break e,
            }
        };
        assert_eq!((full, pipes.len(), none, mems.len()), (Error::NoSpace, 64, Error::NoSpace, 128));
        pipes.into_iter().for_each(|p| g.drop_pipeline(p).unwrap());
        mems.into_iter().for_each(|m| g.free(m).unwrap());
        assert_eq!((g.alloc(0, Heap::Local), g.alloc((1 << 30) + 1, Heap::Local)), (Err(Error::NoSpace), Err(Error::NoSpace)));
        assert_eq!(count(), before);
        // SAFETY: come sopra.
        let m = unsafe { g.import(&[part(&a[1000..1050])]) }.unwrap();
        g.free(m).unwrap();
        assert_eq!(count(), before);
    }
}

/// Se la RAM finisce a metà di un lavoro, ciò che si era preso torna indietro.
#[test]
fn ram_finita() {
    let live = [false, true].map(|poor| {
        let f = Fake::new(&BIG);
        let (mut g, _) = power(&f, lines());
        let mut p = Program::<64>::new();
        kernels::copy(&mut p);
        // Così grande che servono più tabelle.
        for n in 0.. {
            f.0.borrow_mut().quota = poor.then_some(n);
            if g.alloc(5 << 20, Heap::Local).and_then(|m| g.free(m)).is_ok() {
                break;
            }
        }
        for n in 0.. {
            f.0.borrow_mut().quota = poor.then_some(n);
            if g.pipeline(p.code().unwrap()).and_then(|p| g.drop_pipeline(p)).is_ok() {
                break;
            }
        }
        let n = f.0.borrow().blocks.len();
        n
    });
    assert_eq!(live[0], live[1]);
}

/// La memoria del blocco, di ogni misura, e l'orologio senza barriere in mezzo.
#[test]
fn blocco_e_orologio() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let (m, t) = (g.alloc(256, Heap::Shared).unwrap(), g.alloc(16, Heap::Shared).unwrap());
        for group in [1u32, 256, 257, 512, 1024, 2000, 8192] {
            let mut p = Program::<64>::new();
            (p.block, p.group) = (64, group);
            // Il primo filo lascia un numero in fondo alla memoria del blocco, e lo leggono tutti.
            let (l, zero, end, four, g0, b) = (p.lid(), p.konst(0), p.konst(4 * (group - 1)), p.konst(4), p.gid(), p.group());
            let first = p.eq(l, zero);
            p.begin_if(first);
            let v = p.add(b, four);
            p.gstore(end, v);
            p.end_if();
            p.barrier();
            let (v, at) = (p.gload(end), p.mul(l, four));
            let v = p.mad(g0, end, v);
            p.store(0, at, v);
            let pipe = g.pipeline(p.code().unwrap()).unwrap();
            let q = lines.next(0);
            let clock = |off| Cmd::Timestamp { dst: Span { mem: t, off, len: 8 } };
            let run = Cmd::Dispatch { pipe, params: &[], bufs: &[all(m, 64)], first: 192, threads: 64 };
            g.submit(0, &[clock(0), run, clock(8)], &[], q).unwrap();
            assert_eq!(until(&mut g, lines, q), []);
            let want: Vec<u32> = (0..64).map(|i| (192 + i) * 4 * (group - 1) + 3 + 4).collect();
            assert_eq!(words(&mut g, m), want, "{}: {group}", k.name);
            assert_eq!(f.0.borrow().slm, (4 * group).next_power_of_two().max(if k.ver == 8 { 4096 } else { 1024 }));
            let t = words(&mut g, t);
            assert!(t[1] == 0 && t[3] == 0 && t[0] < t[2]);
            g.drop_pipeline(pipe).unwrap();
        }
    }
}

#[test]
fn frequenza_e_silenzio() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let (mut g, _) = power(&f, lines);
        let m = g.alloc(4096, Heap::Local).unwrap();
        for _ in 0..2 {
            let p = lines.next(0);
            // Niente da fare è un invio come gli altri.
            g.submit(0, &[Cmd::Fill { dst: Span { mem: m, off: 0, len: 0 }, value: 1 }], &[], p).unwrap();
            assert_eq!(f.0.borrow().regs[&0xa008], k.speeds[1]);
            assert_eq!(until(&mut g, lines, p), []);
            f.0.borrow_mut().now += 200_000;
            g.poll().unwrap();
            assert_eq!(f.0.borrow().regs[&0xa008], k.speeds[0]);
        }
        assert_eq!(f.0.borrow().launches, 0);
    }
    // Una scheda che non si sveglia, e una che non c'è.
    let f = Fake::new(&BIG);
    f.0.borrow_mut().deaf = true;
    let card = Card { name: BIG.name, gmch: BIG.gmch, bar: BAR, screen: None };
    assert_eq!(G::new(f.clone(), f.clone(), lines(), card).err(), Some(Error::Lost));
    assert_eq!(G::new(f.clone(), f.clone(), lines(), Card { name: "Cannon Lake", ..card }).err(), Some(Error::Unsupported));
}
