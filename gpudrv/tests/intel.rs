//! Il driver Intel contro una scheda finta: registri che rispondono solo da svegli, riavvio, anello e
//! contesti, tabelle delle pagine (con le voci vecchie tenute a mente finché non si dice di
//! dimenticarle), comandi letti dai bit e programmi eseguiti dal simulatore dell'unità. Ciò che una
//! scheda vera non perdonerebbe ferma la prova.
//!
//! `TRACCIA=file` scrive ogni comando e stato letto, da confrontare con le descrizioni di Mesa.

mod banco;
#[path = "intel/screen.rs"]
mod screen;
#[path = "intel/seven.rs"]
mod seven;
#[path = "../../hgpu/tests/sim/mod.rs"]
mod sim;
#[path = "intel/xe.rs"]
mod xe;

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write;
use std::rc::Rc;

use banco::caso::Rng;
use banco::{all, lines, run, until, words, HIGH, PITCH, WIDE};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Part, Span, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::Program;
use haiku_gpudrv::intel::{Card, Intel, Regs};
use haiku_gpudrv::Frame;
use sim::{read, Ins, Ram, Thread, SYNC};

banco!(Fake);

const PAGE: u64 = 4096;

/// Lo schermo del firmware: dove sta nella tabella globale (su una scheda oltre i primi 256 MB), e la sua
/// misura. Dalla 12,5 è il posto nella memoria della scheda; di una, nella parte che nessuno può usare.
fn frame(k: &Kind) -> Frame {
    let at = match k.name {
        "Haswell GT2" => 0x1800_0100,
        "Arc A380" => 0x100,
        "Arc A750" => 0x1_fb00_0100,
        "Meteor Lake" => 0x80_0100,
        _ => 0x20_0100,
    };
    Frame { at, pitch: PITCH, w: WIDE, h: HIGH }
}

/// Una scheda da imitare e ciò che il driver ne deve capire.
#[derive(Clone, Copy)]
struct Kind {
    name: &'static str,
    /// Il numero PCI, che conta solo per le Arc.
    device: u16,
    ver: u32,
    gmch: u32,
    /// Fusibili, orologio e frequenze.
    fixed: &'static [(u32, u32)],
    eus: u32,
    threads: u32,
    /// Quanti ne ha la sottofetta più piccola; un blocco non ne vuole più di 64.
    team: u32,
    power: u32,
    tick: u32,
    speeds: [u32; 2],
    apart: bool,
    /// Byte della memoria di una Arc che la CPU vede.
    window: u64,
}

const BIG: Kind = Kind { name: "Skylake GT2", device: 0, ver: 9, gmch: 3 << 6, fixed: &[(0x9120, 1 << 25 | 8 << 20), (0xa26c, 4), (0x145998, 6 << 16 | 23)], eus: 24, threads: 168, team: 56, power: 0x8000_0088, tick: 83333, speeds: [18 << 23, 69 << 23], apart: false, window: 0 };
const LOW: Kind = Kind { name: "Apollo Lake", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0x9134, 0xc0c0c0), (0xa26c, 6), (0x138170, 45 << 16 | 6)], eus: 18, threads: 108, team: 36, power: 0x8000_0b88, tick: 52083, speeds: [6 << 23, 45 << 23], apart: true, ..BIG };
const OLD: Kind = Kind { name: "Broadwell GT2", ver: 8, fixed: &[(0x9120, 1 << 25), (0x145998, 6 << 16 | 19)], power: 0, tick: 80000, speeds: [6 << 24, 19 << 24], ..BIG };
const NEW: Kind = Kind { name: "Ice Lake", ver: 11, fixed: &[(0x9138, 1), (0xd00, 0x14), (0x145998, 2 << 16 | 22)], eus: 64, threads: 448, power: 0x8004_2088, tick: 52083, speeds: [6 << 23, 66 << 23], ..BIG };
const XE: Kind = Kind { name: "Tiger Lake GT2", ver: 12, fixed: &[(0x913c, 0x3f), (0xd00, 0x14), (0x145998, 2 << 16 | 26)], eus: 96, threads: 672, team: 64, power: 0x8004_1000, tick: 52083, speeds: [6 << 23, 78 << 23], ..BIG };

const KINDS: [Kind; 27] = [
    seven::IVY,
    Kind { name: "Ivy Bridge GT1", gmch: 1 << 8 | 9 << 3, fixed: &[(0x145998, 7 << 16 | 21)], eus: 6, threads: 36, team: 36, speeds: [7 << 25, 21 << 25], ..seven::IVY },
    seven::HAS,
    Kind { name: "Haswell GT1", fixed: &[(0x911c, 0xfffc_ffff), (0x145998, 4 << 16 | 21)], eus: 10, threads: 70, speeds: [4 << 24, 21 << 24], ..seven::HAS },
    // Due unità spente in ogni sottofetta.
    Kind { name: "Haswell GT2", fixed: &[(0x911c, 1 << 16), (0x145998, 4 << 16 | 22)], eus: 16, threads: 112, team: 56, ..seven::HAS },
    OLD,
    // Un'unità spenta, nella terza sottofetta della seconda fetta.
    Kind { name: "Broadwell GT3", fixed: &[(0x9120, 3 << 25), (0x9138, 1 << 8), (0x145998, 6 << 16 | 19)], eus: 47, threads: 329, team: 49, ..OLD },
    Kind { name: "Cherry Trail", gmch: 1 << 8, fixed: &[(0x182168, 0)], eus: 16, threads: 112, speeds: [0; 2], apart: true, ..OLD },
    BIG,
    Kind { name: "Skylake GT4", fixed: &[(0x9120, 7 << 25 | 8 << 20), (0xa26c, 4), (0x145998, 6 << 16 | 23)], eus: 72, threads: 504, power: 0x8005_8088, ..BIG },
    LOW,
    Kind { name: "Kaby Lake GT2", ..BIG },
    Kind { name: "Gemini Lake", fixed: &[(0x9120, 1 << 25 | 12 << 20), (0x9134, 0xc0c0), (0xa26c, 6), (0x138170, 45 << 16 | 6)], eus: 12, threads: 72, power: 0x8000_0a88, ..LOW },
    Kind { name: "Coffee Lake GT2", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0x9134, 1 << 3), (0xa26c, 4), (0x145998, 7 << 16 | 23)], eus: 23, threads: 161, team: 49, speeds: [21 << 23, 69 << 23], ..BIG },
    // L'orologio diviso da un cristallo a parte: 24 MHz + 1/2.
    Kind { name: "Comet Lake GT2", fixed: &[(0x9120, 1 << 25 | 8 << 20), (0xa26c, 1), (0x44074, 1 << 12 | 23), (0x145998, 7 << 16 | 23)], tick: 40816, speeds: [21 << 23, 69 << 23], ..BIG },
    NEW,
    Kind { name: "Elkhart Lake", eus: 32, threads: 224, apart: true, ..NEW },
    XE,
    // Manca la prima sottofetta; oltre la sesta la 12ª non dice niente di vero.
    Kind { name: "Rocket Lake", fixed: &[(0x913c, 6 | 1 << 6), (0xd00, 4), (0x145998, 7 << 16 | 26)], eus: 32, threads: 224, tick: 83333, speeds: [21 << 23, 78 << 23], ..XE },
    // Due coppie di unità spente in ogni sottofetta.
    Kind { name: "Alder Lake", fixed: &[(0x913c, 3), (0x9134, 0xc0), (0xd00, 0x14), (0x145998, 6 << 16 | 29)], eus: 24, threads: 168, speeds: [18 << 23, 87 << 23], ..XE },
    xe::ARC,
    xe::SMALL,
    xe::HOLES,
    xe::LATER,
    xe::HIGHEST,
    xe::ULTRA,
    xe::ARROW,
];

/// Registri che si leggono e scrivono e basta, e quelli a maschera.
const FREE: &[u32] = &[
    0x20a0, 0x20a8, 0x20b0, 0x20b4, 0x20b8, 0x2098, 0x2080, 0x2064, 0x2068, 0x206c, 0x2074, 0x2030, 0x2034, 0x203c, 0x2234, 0x4024, 0x4080, 0x4090, 0x4094, 0x40a0, 0x4ab0, 0x4ab8, 0x4b10, 0x4b14, 0x4b80, 0x4dd4,
    0x4ddc, 0x40e0, 0x40e4, 0x40e8, 0x40ec, 0x40f0, 0x40f4, 0x40f8, 0x40fc, 0x9400, 0x940c, 0x9424, 0x9430, 0x9434, 0x94d4, 0x94e4, 0x9524, 0x9550, 0x0fdc, 0xa008, 0xa024, 0xa090, 0xa094, 0xa210, 0xb000, 0xb004,
    0xb008, 0xb100, 0xb118, 0xb11c, 0xb140, 0xb404, 0xb43c, 0x7034, 0x9120, 0x9134, 0x9138, 0x913c, 0xa26c, 0x44074, 0x0d00,
];
const MASKED: &[u32] = &[
    0x2050, 0x2090, 0x209c, 0x20c0, 0x20d0, 0x20d4, 0x20e0, 0x20e4, 0x20ec, 0x229c, 0x2580, 0x5588, 0x7000, 0x7004, 0x7014, 0x7018, 0x7300, 0xe100, 0xe180, 0xe184, 0xe188, 0xe18c, 0xe194, 0xe420, 0xe48c, 0xe4f0,
    0xe4f4, 0xe5f4, 0x20c4, 0x20d8, 0x7304,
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
    /// Pronta a disegnare, o a calcolare.
    paint: bool,
    gpgpu: bool,
    based: bool,
    /// Da dove si contano gli indirizzi degli stati.
    base: u32,
    /// Gli indirizzi di partenza sono cambiati, e le cache ricordano quelli di prima.
    stale: bool,
    /// Registri che un lancio può portare; un lancio non ancora chiuso.
    vfe: u32,
    walked: bool,
    /// Le unità della 12ª ognuna per sé.
    alone: bool,
    /// La 12,5: modo di calcolo scelto, byte delle tabelle dei buffer, e ciò che deve ancora dimenticare.
    mode: bool,
    pool: u32,
    forget: u32,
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
    /// La tabella globale, seconda metà della BAR; e se ciò che vi è stato scritto vale già.
    table: Vec<u32>,
    flushed: bool,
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
    /// Il numero del contesto, e se il driver ha aspettato un attimo dopo l'ultima risposta.
    id: u32,
    calm: bool,
    event: usize,
    /// Eventi che il driver non vede ancora: da quando li vedrà, e quali.
    news: VecDeque<(u64, u64)>,
    /// Un evento il cui numero è arrivato prima di lui: quando arriva, dove, in che registri, e quale.
    late: Option<(u64, (u64, u32, u64))>,
    st: State,
    saved: bool,
    tlb: HashMap<u64, u64>,
    /// Le costanti già lette, che valgono finché non si dice di dimenticarle; e se la 9ª ha avuto il
    /// comando vuoto che vuole prima.
    vf: HashMap<u32, u32>,
    null: bool,
    /// L'ultimo comando, se era un `PIPE_CONTROL`.
    last: u32,
    /// Scritture ancora in cache; cache senza roba vecchia; può cambiare contesto.
    dirty: bool,
    clean: bool,
    /// Legge i comandi in anticipo (la 12ª).
    eager: bool,
    /// Lanci ancora da fare prima di fermarsi per sempre.
    fuse: Option<u32>,
    hung: bool,
    /// Dove ha scritto l'ultimo invio finito, e quale.
    count: (u64, u64),
    /// Non risponde quando la si sveglia.
    deaf: bool,
    launches: u32,
    /// Fili per thread dell'ultimo lancio.
    lanes: u32,
    /// Memoria del blocco dell'ultimo lancio.
    slm: u32,
    lite: u32,
    /// Lanci con le unità ognuna per sé.
    single: u32,
    resets: u32,
    notes: Vec<String>,
    /// Quante volte ancora si trova RAM.
    quota: Option<usize>,
    /// Le pagine dello schermo.
    px: &'static [u32],
    /// La 12,5: memoria della scheda, il pezzo del driver, chi sceglie le copie dei registri, e una lista che non
    /// risulta mai finita.
    card: Vec<Vec<u64>>,
    own: (u64, u64),
    sem: bool,
    stuck: bool,
    trace: Option<std::fs::File>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Dev>>);

impl Dev {
    fn new(k: &'static Kind) -> Dev {
        let trace = std::env::var("TRACCIA").ok().map(|f| std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap());
        // Nel primo c'è ciò che vi ha lasciato il firmware.
        let mut regs: HashMap<u32, u32> = if k.ver == 7 { seven::regs(k) } else if k.ver == 13 { xe::regs(k) } else { FREE.iter().chain(MASKED).map(|r| (*r, 0)).chain([(0xfdc, !0)]).chain(k.fixed.iter().copied()).collect() };
        regs.insert(0x43208, 5 | ((k.name != "Cherry Trail") as u32) << 31);
        Dev {
            k,
            now: 1000,
            dice: Rng(k.name.len() as u64 + k.device as u64),
            blocks: BTreeMap::new(),
            next: 0x12_3456_7000,
            regs,
            // Ciò che il firmware ha messo lì per conto suo.
            table: (0..if k.ver == 7 { 512 << 10 } else { 2 << 20 }).map(|i| i << 12 | 1).collect(),
            flushed: false,
            // Su un Core Ultra il selettore può averlo ancora in mano il firmware.
            later: vec![(if k.name == "Meteor Lake" { 1050 } else { 0 }, 0xfd0, 0, 1)],
            ctx: None,
            root: 0,
            ring: 0,
            head: 0,
            tail: 0,
            batch: None,
            elsp: vec![],
            asked: None,
            id: 0,
            calm: true,
            event: 0,
            news: VecDeque::new(),
            late: None,
            st: State::default(),
            saved: false,
            tlb: HashMap::new(),
            vf: HashMap::new(),
            null: false,
            last: 0,
            dirty: false,
            clean: false,
            eager: true,
            fuse: None,
            hung: false,
            count: (0, 0),
            deaf: false,
            launches: 0,
            lanes: 0,
            slm: 0,
            lite: 0,
            single: 0,
            resets: 0,
            notes: vec![],
            quota: None,
            px: &[],
            card: vec![],
            own: (0, 0),
            sem: false,
            stuck: false,
            trace,
        }
    }

    /// Lo schermo del firmware è RAM, che la tabella globale mostra già.
    fn show(&mut self, px: &'static [u32]) {
        let bus = *self.blocks.iter().find(|b| b.1.cpu == px.as_ptr() as usize).unwrap().0;
        self.px = px;
        if self.k.ver == 13 {
            // Tranne qui: è memoria della scheda, o che il firmware ha tolto alla RAM.
            let b = self.blocks.remove(&bus).unwrap();
            self.blocks.insert(xe::CARD + frame(self.k).at / PAGE * PAGE, b);
            return;
        }
        for i in 0..px.len() / 1024 {
            let (at, v) = (frame(self.k).at as usize / 4096 + i, bus + i as u64 * PAGE | 1);
            if self.k.ver == 7 {
                self.table[at] = v as u32 | (v >> 32 << 4) as u32 | if seven::ivy(self.k) { 2 } else { 1 << 11 };
            } else {
                self.table[2 * at..][..2].copy_from_slice(&[v as u32, (v >> 32) as u32]);
            }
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
        if bus >= xe::CARD {
            self.fetch(bus);
        }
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

    fn reg(&self, at: u32) -> u32 {
        self.regs.get(&at).copied().unwrap_or(0)
    }

    /// Byte della BAR 0.
    fn bar(&self) -> u32 {
        8 * self.table.len() as u32
    }

    fn global(&self, at: u32) -> u64 {
        if self.k.ver == 7 {
            return self.entry(at / 4096).0 | (at % 4096) as u64;
        }
        if self.k.ver == 13 {
            return self.global13(at);
        }
        let i = at as usize / 4096 * 2;
        let (lo, hi) = (self.table[i], self.table[i + 1]);
        assert!(self.flushed && lo & 0xfff == 1 && hi < 0x80, "tabella globale: {hi:#x} {lo:#x}");
        (hi as u64) << 32 | (lo & !0xfff) as u64 | (at % 4096) as u64
    }

    /// Indirizzo in RAM di uno della scheda, e se è senza cache.
    fn local(&mut self, va: u64) -> (u64, bool) {
        let pte = match self.tlb.get(&(va / PAGE)) {
            Some(e) => *e,
            None if self.k.ver == 7 => self.walk7(va),
            None if self.k.ver == 13 => self.walk13(va),
            None => {
                assert!(va < 1 << 48);
                // Come usano la cache le voci 4 (con) e 3 (senza) della tabella PAT.
                let pat = |i: u32| match self.k.ver {
                    12 => self.reg(0x4800 + 4 * i),
                    11 => self.reg(0x40e0 + 4 * i),
                    _ => self.reg(0x40e0 + i / 4 * 4) >> (i % 4 * 8) & 0xff,
                };
                // Chi non vede la cache della CPU deve chiederle.
                let shared = if self.k.apart && self.k.ver < 11 { pat(4) == 0x40 } else { pat(4) & 3 == 3 };
                assert!(shared && pat(3) & 0x43 == 0, "tabella PAT: {:#x} {:#x}", pat(4), pat(3));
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
        if self.k.ver == 7 {
            return self.seen7();
        }
        let (blank, home) = (self.blank(), if xe::arc(self.k) { xe::CARD } else { 0 });
        let (mut list, mut done, mut n) = (vec![(self.root, 3)], HashSet::new(), 0);
        while let Some((t, level)) = list.pop() {
            for i in 0..512 {
                let at = home + t + 8 * i;
                let e = self.peek(at) as u64 | (self.peek(at + 4) as u64) << 32;
                if level > 0 && e & 1 << 7 != 0 {
                    self.private(e);
                    n += 1;
                } else if level > 0 && done.insert(e) {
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
        let ver = if self.k.ver == 7 { 75 - 5 * seven::ivy(self.k) as u32 } else { self.k.ver };
        if let Some(f) = &mut self.trace {
            let line = format!("{ver} {what} {}\n", w.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" "));
            f.write_all(line.as_bytes()).unwrap();
        }
    }

    /// La pagina di dove non c'è niente; sulla 7ª sta in fondo alla tabella.
    fn blank(&mut self) -> u64 {
        if self.k.ver == 7 { self.entry(self.top() - 1).0 } else { self.local(1 << 40).0 }
    }

    /// Le richieste di sveglia e dove risponde la scheda.
    fn wakes(&self) -> &'static [(u32, u32)] {
        match (self.k.name, self.k.ver) {
            (_, 7) => seven::wakes(self.k),
            ("Cherry Trail", _) => &[(0x1300b0, 0x1300b4), (0x1300b8, 0x1300bc)],
            (_, 8) => &[(0xa188, 0x130044)],
            (_, 9) => &[(0xa278, 0xd84), (0xa188, 0x130044), (0xa270, 0xd88)],
            (_, 13) => xe::wakes(self.k),
            _ => &[(0xa278, 0xd84), (0xa188, 0x130044)],
        }
    }

    fn get(&mut self, at: u32) -> u32 {
        assert!(at % 4 == 0 && at < self.bar());
        if at >= self.bar() / 2 {
            return self.table[(at - self.bar() / 2) as usize / 4];
        }
        // Ciò che risponde anche se dorme; i registri della memoria solo dove una memoria c'è.
        let open = match at {
            0x941c | 0x10_1008 | 0x145998 | 0x138000 | 0x138170 | 0x182168 => true,
            0x10_1010 | 0x10_80c0 | 0x10_80c4 => self.k.fixed.iter().any(|f| f.0 == at),
            _ => self.wakes().iter().any(|w| w.1 == at),
        };
        let up = self.wakes().iter().all(|w| self.regs.get(&w.1).is_some_and(|v| v & 1 == 1));
        if at == 0xa180 && !up {
            return 0; // Ivy Bridge, addormentata: non dice quale richiesta vuole
        }
        if !open && !(self.k.ver == 7 && self.open7(at)) {
            assert!(up, "registro {at:#x} mentre la scheda dorme");
            assert!(self.known(at), "registro {at:#x} che non c'è");
            if self.reg(0x13805c) != 0 {
                return 0; // la 7ª, sveglia a metà
            }
        }
        self.calm |= at == 0x23a0;
        self.reg(at)
    }

    fn known(&self, at: u32) -> bool {
        let v = self.k.ver;
        match at {
            0x43208 => self.k.name != "Cherry Trail",
            _ if v == 7 => seven::known(self.k, at),
            _ if v == 13 => xe::known(self.k, at),
            0x2370..=0x23a0 => true,
            0x23c0..=0x23ef | 0x8000 | 0xa2a0 => v > 9,
            0xb020..=0xb09f => v > 8,
            0xc800..=0xc8ff => v > 8 && v < 12,
            0x4dd4 | 0x7034 => v < 12,
            // La 12ª ha altrove la tabella MOCS, i tipi di memoria, la cache L3 e gli errori.
            0x4000..=0x40ff if v == 12 => true,
            0x20c4 | 0x20d8 | 0x4800..=0x481f | 0x7304 | 0xb134 | 0xceb8..=0xcec7 | 0xcf68 => v == 12,
            _ => FREE.contains(&at) || MASKED.contains(&at),
        }
    }

    fn halves(&self, at: u32) -> bool {
        match self.k.ver {
            7 => MASKED.contains(&at) || seven::MASKED.contains(&at),
            13 => xe::MASKED.contains(&at),
            _ => MASKED.contains(&at),
        }
    }

    /// Un registro a maschera cambia solo i bit che dice la metà alta.
    fn masked(old: u32, v: u32) -> u32 {
        assert_eq!(v & !(v >> 16) & 0xffff, 0, "bit senza maschera: {v:#x}");
        old & !(v >> 16) | v & 0xffff
    }

    fn set(&mut self, at: u32, v: u32) {
        let n = self.now;
        if at >= self.bar() / 2 {
            let i = (at - self.bar() / 2) as usize / 4;
            (self.table[i], self.flushed) = (v, false);
            return;
        }
        if self.k.ver == 7 && self.set7(at, v) {
            return;
        }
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
                assert!(self.k.ver == 7 || self.regs[&0x20d0] & 6 != 0, "riavvio senza permesso");
                assert!(self.regs[&0x209c] & 1 << 8 != 0, "riavvio con l'anello acceso");
                let waits = self.reg(0x8000) & !self.reg(0xa2a0) << 9;
                assert!(self.k.ver < 11 || self.k.ver == 13 && !xe::arc(self.k) || self.regs[&0x229c] & 1 << 10 != 0 && waits >> 9 & 31 == 0, "riavvio con i comandi ancora in moto");
                self.regs.insert(at, v);
                self.later.push((n + 20, at, v, 0));
            }
            0x2230 if self.k.ver < 11 => {
                self.elsp.push(v);
                if let [0, 0, high, low] = self.elsp[..] {
                    self.ask(low, high);
                }
            }
            0x2510..=0x251c if self.k.ver > 9 => {
                assert_eq!(at, [0x2518, 0x251c, 0x2510, 0x2514][self.elsp.len()]);
                self.elsp.push(v);
            }
            0x2550 if self.k.ver > 9 => {
                let [0, 0, low, high] = self.elsp[..] else { panic!("avviso a metà") };
                assert_eq!(v, 1);
                self.ask(low, high);
            }
            0x23a0 => {
                assert!(self.ctx.is_none() && v >> 16 == 0xffff);
                self.event = (v & 0xff) as usize;
            }
            0x10_1008 => self.flushed = v == 1,
            // Chi ha scelto le copie dei registri le lascia scegliere agli altri.
            0xfd0 if self.k.ver == 13 && !xe::arc(self.k) => {
                assert!(v == 1 && std::mem::take(&mut self.sem));
                self.regs.insert(at, 1);
            }
            _ => {
                if self.k.ver == 13 {
                    self.chosen(at, true);
                }
                let old = self.get(at);
                let v = if self.halves(at) { Self::masked(old, v) } else { v };
                // Un bit che il firmware della 12ª può essersi tenuto.
                self.regs.insert(at, if at == 0x9424 && (self.k.ver == 12 || self.k.name == "Arc A380") { v | 2 } else { v });
                if at == 0x209c && v & 1 << 8 != 0 && !self.hung {
                    self.later.push((n + 4, at, 0, 1 << 9));
                }
                if at == 0x209c && v & 1 << 8 != 0 && self.k.ver > 9 && (self.k.ver < 13 || xe::arc(self.k)) && self.dice.next() % 2 == 0 {
                    // Aveva chiesto una sveglia, che deve ancora arrivare.
                    self.regs.extend([(0x8000, 1 << 25 | 1 << 9), (0xa2a0, 0)]);
                    self.later.push((n + 300, 0xa2a0, 0, 1));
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
        if self.k.ver == 13 {
            return self.ask13(low, high);
        }
        assert_eq!(low & 0xfff & !(1 << 2), 1 | 3 << 3 | 1 << 8 | if self.k.ver == 8 { 1 << 5 } else { 0 });
        assert_eq!(high & !(0x3ff << 5), 0);
        assert!(high != 0);
        assert_eq!(self.regs[&0x229c], if self.k.ver > 9 { 1 << 3 } else { 1 << 15 });
        // Chi risponde quando si legge un registro che ogni sottofetta ha per sé.
        let steer = self.reg(0xfdc) >> 24 & if self.k.ver > 9 { 0x7f } else { 0xf };
        assert_eq!(steer, match self.k.ver { 8 => 0xf, 12 => self.reg(0x913c).trailing_zeros(), _ => 0 });
        if self.k.ver == 12 {
            assert!(self.calm, "avviso subito dopo una risposta");
            assert!((0x4000..0x4100).step_by(4).all(|r| matches!(self.reg(r), 5 | 0x37)), "tabella MOCS rovinata");
        }
        (self.id, self.calm) = (high >> 5, false);
        assert_eq!(self.regs[&0x209c] & 1 << 8, 0, "anello fermo");
        self.asked = Some(low);
    }

    fn reset(&mut self) {
        // Chi sembrava fermo finisce proprio adesso, e con lui tutti gli altri.
        if self.hung {
            self.poke(self.count.0, self.count.1 as u32 + 1 + self.tail.wrapping_sub(self.head) % 4096 / 256);
        }
        self.resets += 1;
        // Chi ferma il motore resta com'è, e sveglia, e lo schermo; tutto il resto no, tabelle comprese.
        let fixed: Vec<u32> = self.k.fixed.iter().map(|f| f.0).chain([0x10_1008]).collect();
        let woke: Vec<u32> = self.wakes().iter().map(|w| w.1).collect();
        // La 7ª può anche tenersi l'anello com'era.
        let keeps = self.k.ver == 7 && self.dice.next() % 2 == 0;
        self.regs.retain(|r, _| matches!(r, 0x20d0 | 0x209c | 0x229c | 0xfdc | 0x43208) || keeps && matches!(r, 0x2030 | 0x2034 | 0x203c) || fixed.contains(r) || woke.contains(r));
        if self.k.ver == 7 {
            seven::regs(self.k).into_iter().for_each(|(r, v)| _ = self.regs.entry(r).or_insert(v));
        } else if self.k.ver == 13 {
            xe::regs(self.k).into_iter().for_each(|(r, v)| _ = self.regs.entry(r).or_insert(v));
        } else {
            FREE.iter().chain(MASKED).for_each(|r| _ = self.regs.entry(*r).or_insert(0));
        }
        (self.ctx, self.asked, self.batch, self.late, self.hung, self.saved) = (None, None, None, None, false, false);
        (self.st, self.last, self.dirty, self.clean, self.eager, self.calm) = (State::default(), 0, false, false, true, true);
        self.elsp.clear();
        self.news.clear();
        self.tlb.clear();
        self.vf.clear();
        self.later.clear();
        // Chi altri sceglie le copie dei registri ha da fare ancora un po'.
        (self.sem, self.null) = (false, false);
        self.later.push((self.now + self.dice.next() as u64 % 60, 0xfd0, 0, 1));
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
        if let Some((when, e)) = self.late {
            if when <= self.now {
                self.late = None;
                self.arrive(e, true);
            }
            return;
        }
        if self.news.front().is_some_and(|n| n.0 <= self.now) {
            return self.tell();
        }
        if self.hung || self.dice.next() % 4 == 0 {
            return;
        }
        if self.k.ver == 7 {
            return self.step7();
        }
        if let Some(low) = self.asked.take() {
            return self.take(low & !0xfff, low & 1 << 2 != 0);
        }
        let Some(ctx) = self.ctx else { return };
        if self.batch.is_some() || self.head != self.tail {
            return self.command();
        }
        // Finito: il contesto torna in memoria.
        let head = self.global(ctx + 4096 + 5 * 4);
        self.poke(head, self.head);
        (self.ctx, self.saved) = (None, true);
        if self.k.ver == 13 {
            return self.leave13(ctx);
        }
        self.send(1 << 3 | 1 << 4);
    }

    /// Un evento: il driver lo vedrà tra un po'. Fino alla 11ª è ciò che è successo; la 12ª dice chi
    /// arriva (parola bassa) e chi se ne va (alta), con 0x7ff per nessuno e il bit 0 per una lista nuova.
    fn send(&mut self, what: u32) {
        let (me, none) = ((self.id as u64) << 15, 0x7ff << 15);
        let what = match what {
            _ if self.k.ver < 12 => (self.id as u64) << 32 | what as u64,
            1 => none << 32 | me | (self.dice.next() % 2) as u64,
            0x18 => me << 32 | none,
            _ => (me | 5) << 32 | me | 1,
        };
        let wait = self.dice.next() as u64 % 20;
        self.news.push_back((self.now + wait, what));
    }

    /// Un evento in due registri, e se va bene anche nella pagina di stato.
    fn arrive(&mut self, (at, r, what): (u64, u32, u64), page: bool) {
        for (i, v) in [what as u32, (what >> 32) as u32].into_iter().enumerate() {
            self.regs.insert(r + 4 * i as u32, v);
            if page {
                self.poke(at + 4 * i as u64, v);
            }
        }
    }

    /// Prima arriva l'evento e poi il suo numero, o a volte il contrario; alla 12ª a volte nella pagina
    /// arriva solo il numero.
    fn tell(&mut self) {
        let Some((_, what)) = self.news.pop_front() else { return };
        let (n, last) = if self.k.ver > 9 { (12, 0x2f) } else { (6, 0x1f) };
        self.event = (self.event + 1) % n;
        let i = self.event as u32;
        let r = [0x2370, 0x2390][i as usize / 6] + 8 * i;
        let page = self.regs[&0x2080];
        let (at, last) = (self.global(page + 4 * (0x10 + 2 * i)), self.global(page + 4 * last));
        let e = (at, r, what);
        match self.dice.next() % 12 {
            n @ 0..=3 => self.late = Some((self.now + 2 * n as u64, e)),
            n => self.arrive(e, n > 4 || self.k.ver < 12),
        }
        self.poke(last, i);
    }

    /// I registri di un contesto, e dove sono: una lista di comandi, che si legge com'è scritta.
    fn image(&mut self, ctx: u32) -> HashMap<u32, (u32, u32)> {
        let (mut regs, mut at) = (HashMap::new(), 0);
        let word = |d: &mut Dev, i: u32| {
            let bus = d.global(ctx + 4096 + 4 * i);
            d.peek(bus)
        };
        loop {
            let c = word(self, at);
            match c {
                0 => at += 1,
                0x0500_0000 | 0x0500_0001 => {
                    assert_eq!(c & 1 == 1, self.k.ver > 9);
                    break;
                }
                _ => {
                    assert_eq!(c & 0xffff_ef00, 0x1100_0000 | ((self.k.ver > 9) as u32) << 19, "contesto, parola {at}: {c:#x}");
                    for i in 0..(c & 0xff).div_ceil(2) {
                        let r = word(self, at + 1 + 2 * i);
                        regs.insert(self.inner(r), (word(self, at + 2 + 2 * i), at + 2 + 2 * i));
                    }
                    at += (c & 0xff) + 2;
                }
            }
        }
        // I posti che i915 dà a queste voci.
        for (r, i) in [(0x2244, 3), (0x2034, 5), (0x2030, 7), (0x2038, 9), (0x203c, 0xb), (0x2274, 0x31), (0x2270, 0x33), (0x20c8, 0x43)] {
            assert!(self.k.ver == 13 && r == 0x20c8 || regs[&r].1 == i, "registro {r:#x} fuori posto");
        }
        regs
    }

    /// Prende un avviso: carica un contesto, o guarda fin dove è arrivato l'anello di quello in corso.
    fn take(&mut self, ctx: u32, force: bool) {
        if self.k.ver == 13 {
            return self.take13(ctx);
        }
        let regs = self.image(ctx);
        assert!(regs.contains_key(&if self.k.ver == 12 { 0x22b4 } else { 0x211c }));
        let v = |r: u32| regs[&r].0;
        let tail = v(0x2030);
        assert!(tail < 4096 && tail % 8 == 0);
        if self.ctx == Some(ctx) {
            assert_ne!(tail, self.tail, "stesso avviso due volte");
            assert!(!force, "si ricarica un contesto in corso");
            self.tail = tail;
            self.lite += 1;
            return self.send(1 << 1 | 1 << 15);
        }
        assert!(self.ctx.is_none());
        assert_ne!(force, self.saved);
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
        // Questo la 12ª non lo ricorda.
        self.st.regs.remove(&0x20d8);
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
            _ if ver == 13 && self.command13(ring, &w, last) => {}
            0x0280_0100 | 0x0280_0101 => {
                assert!(ring && ver > 11);
                (self.eager, self.last) = (c & 1 == 0, last);
            }
            0x0400_0000 | 0x0400_0001 => assert!(ring && ver > 7),
            0x0500_0000 => {
                assert!(!ring);
                self.batch = None;
            }
            0x1880_0101 | 0x1880_0000 => {
                assert_eq!(c & 1 == 0, ver == 7);
                assert!(ring && w[1] % 64 == 0 && self.clean && self.eager);
                self.batch = Some(w[1] as u64 | (w.get(2).copied().unwrap_or(0) as u64) << 32);
            }
            0x7a00_0003 if ver == 7 => self.pipe7(&w, last),
            0x7a00_0004 => self.pipe(&w, last),
            0x7a00_0204 if ver == 12 => self.pipe(&w, last),
            0x780e_0000 => assert!(ver > 7 && ver < 11 && w[1] == 0),
            _ if c >> 16 == 0x6904 => {
                let gpgpu = c & 3 == 2;
                assert_eq!(c & !2, 0x6904_0000 | [0, 0, 0x300, 0, 0x300, 0x1310][ver as usize - 7]);
                assert!(self.clean && !self.dirty, "si cambia motore a cache vuote");
                // La 12ª passa dal disegno, per gli indirizzi, e ne esce con le sue cache vuote.
                let empty = 1 << 20 | 1 << 13 | 1 << 12 | 1 << 5 | 1;
                assert!(if gpgpu { ver < 12 || self.st.based && last & empty == empty } else { ver == 12 && !self.st.based });
                (self.st.paint, self.st.gpgpu) = (!gpgpu, gpgpu);
            }
            0x7000_0006 | 0x7000_0007 => {
                assert!(last & 1 << 20 != 0 && self.st.gpgpu && !self.st.stale, "MEDIA_VFE_STATE senza aspettare");
                if ver == 7 {
                    return self.st = State { vfe: self.vfe7(&w), curbe: vec![], desc: 0, ..std::mem::take(&mut self.st) };
                }
                assert_eq!((c & 1, w[1], w[2], w[4], w[6], w[7], w[8]), (1, 0, 0, 0, 0, 0, 0));
                let alone = ver == 12 && w[3] & 1 << 6 != 0;
                assert_eq!(w[3], (self.k.threads - 1) << 16 | 2 << 8 | if ver < 11 { 1 << 7 } else { 0 } | if ver == 8 || alone { 1 << 6 } else { 0 });
                assert_eq!(w[5], 2 << 16 | 70);
                // I registri e il descrittore di prima non valgono più.
                self.st = State { vfe: 70, alone, curbe: vec![], desc: 0, ..std::mem::take(&mut self.st) };
            }
            0x7001_0002 => {
                assert!(w[1] == 0 && w[2] % 64 == 0 && w[2] <= self.st.vfe * 32 && w[3] % 64 == 0);
                let at = self.st.base + w[3];
                self.st.curbe = (at..at + w[2]).step_by(4).map(|a| self.vf.get(&a).copied().unwrap_or_else(|| self.load(a as u64))).collect();
                self.vf.extend((at..).step_by(4).zip(self.st.curbe.iter().copied()));
                self.write("registri", &self.st.curbe.clone());
            }
            0x7002_0002 => {
                assert!(self.st.based && !self.st.walked && w[1] == 0 && w[2] == 32 && w[3] % 64 == 0);
                self.st.desc = self.st.base + w[3];
            }
            0x7105_0009 if ver == 7 => {
                assert_eq!((w[1], w[5], w[6], w[7], w[8], w[10]), (0, 0, 1, 0, 1, !0));
                self.walk([w[2], w[3], w[4], w[9]]);
            }
            0x7105_000d => {
                assert_eq!((w[1], w[2], w[3], w[6], w[8], w[9], w[10], w[11], w[12], w[14]), (0, 0, 0, 0, 0, 0, 1, 0, 1, !0));
                self.walk([w[4], w[5], w[7], w[13]]);
            }
            0x7004_0000 => {
                assert_eq!(w[1], 0);
                self.st.walked = false;
            }
            _ if c >> 8 == 0x11_0000 => {
                assert!(ring && len % 2 == 1);
                for r in w[1..].chunks(2) {
                    assert!(self.known(r[0]), "registro {:#x} che non c'è", r[0]);
                    let old = self.st.regs.get(&r[0]).copied().unwrap_or(0);
                    self.st.regs.insert(r[0], if self.halves(r[0]) { Self::masked(old, r[1]) } else { r[1] });
                }
            }
            0x6101_0008 if ver == 7 => {
                let at = w[2] & !0xfff;
                assert_eq!(w[1..], [0x111, at | 0x101, at | 0x101, 0x101, 0x101, 0xffff_f001, 0xffff_f001, 0, 0xffff_f001]);
                (self.st.based, self.st.stale, self.st.base) = (true, true, at);
            }
            _ if c >> 16 == 0x6101 => {
                assert_eq!(len, [16, 19, 0, 22, 22][ver as usize - 8]);
                assert_eq!(self.st.paint, ver == 12);
                let mocs = [0x78, 4, 0, 4, 4][ver as usize - 8];
                for i in 1..len as usize {
                    assert_eq!(w[i], match i {
                        1 | 4 | 6 | 8 | 10 | 16 | 19 => mocs << 4 | 1,
                        3 => mocs << 16,
                        12..=15 => 0xffff_f001,
                        _ => 0,
                    });
                }
                (self.st.based, self.st.stale) = (true, true);
            }
            _ => panic!("comando {c:#x} ({})", if ring { "anello" } else { "slot" }),
        }
    }

    fn pipe(&mut self, w: &[u32], last: u32) {
        let (f, at, v) = (w[1], w[2] as u64 | (w[3] as u64) << 32, w[4] as u64 | (w[5] as u64) << 32);
        let (ver, hdc) = (self.k.ver, w[0] & 1 << 9 != 0);
        if ver == 9 && f == 0 {
            self.null = true;
            return assert_eq!((at, v), (0, 0));
        }
        let known = 1 | 1 << 2 | 1 << 4 | 1 << 5 | 1 << 7 | 1 << 10 | 1 << 11 | 1 << 12 | 3 << 14 | 1 << 18 | 1 << 20 | 1 << 21 | 1 << 24;
        let more = [1 << 3, 1 << 3, 0, 1 << 3 | 1 << 28 | 1 << 29, 1 << 13 | 1 << 29][ver as usize - 8];
        assert!(f & !(known | more) == 0 && f & 1 << 20 != 0, "PIPE_CONTROL {f:#x}");
        assert!(ver != 8 || f & (1 | 1 << 5 | 1 << 12 | 3 << 14) != 0, "aspettare da solo non vale sulla 8ª");
        // La 12ª: niente cache del disegno mentre calcola, e la profondità si svuota da ferma.
        assert!(ver < 12 || if self.st.gpgpu { f & (1 | 1 << 12 | 1 << 13) == 0 } else { f >> 13 & 1 >= f & 1 }, "PIPE_CONTROL {f:#x}");
        self.last = f;
        if f & 1 << 5 != 0 && (ver < 12 || hdc) {
            self.dirty = false;
        }
        if f & 1 << 18 != 0 {
            self.tlb.clear();
        }
        if f & 1 << 4 != 0 {
            assert!(ver != 9 || std::mem::take(&mut self.null), "manca il comando vuoto di prima");
            self.vf.clear();
        }
        // Le costanti la 12ª le dimentica svuotando ciò che scrivono i programmi.
        let old = 1 << 2 | 1 << 10 | 1 << 11 | if ver < 12 { 1 << 3 } else { 0 };
        let all = old | 1 << 18 | if ver > 9 { 1 << 29 } else { 0 };
        self.clean |= f & all == all && (ver < 12 || hdc && !self.eager);
        self.st.stale &= f & old != old || ver == 12 && !hdc;
        assert!(f >> 14 & 3 == 0 || ver != 9 || !self.st.gpgpu || last & 1 << 20 != 0, "scrivere senza prima aspettare");
        self.post(f, at, v)
    }

    /// Ciò che un `PIPE_CONTROL` scrive quando ha finito: un numero, l'ora, o niente.
    fn post(&mut self, f: u32, at: u64, v: u64) {
        if f >> 14 & 3 == 0 {
            return assert_eq!((at, v), (0, 0));
        }
        assert_eq!(at % 8, 0);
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
            self.count = (to, v);
        }
        self.poke(to, v as u32);
        self.poke(to + 4, (v >> 32) as u32);
    }

    /// Un lancio in più; vero se è quello che non finirà mai.
    fn burnt(&mut self) -> bool {
        self.fuse = self.fuse.map(|f| f - 1);
        if self.fuse == Some(0) {
            (self.fuse, self.hung) = (None, true);
            return true;
        }
        self.launches += 1;
        self.dirty = true;
        false
    }

    /// Un programma, fino al messaggio che lo chiude; dalla 12ª in poi la scheda legge anche l'istruzione dopo.
    fn text(&mut self, mut at: u64) -> Vec<Ins> {
        let (ver, ivy, mut code) = (self.k.ver, seven::ivy(self.k), vec![]);
        assert!(at % 64 == 0);
        while !code.iter().rev().nth((ver > 11) as usize).is_some_and(|i: &Ins| i.eot) {
            let i = (0..4).fold(0, |v, k| v | (self.load(at + 4 * k) as u128) << (32 * k));
            code.push(read(i, ver, ivy));
            at += 16;
        }
        // Poi una pagina vuota, la stessa che si trova dove le tabelle non hanno niente, a ogni livello.
        for far in [PAGE, 4 << 20, 2 << 30].into_iter().take(if ver == 7 { 2 } else { 3 }) {
            assert_eq!(self.local((at - 16) / PAGE * PAGE + far).0 & !0xfff, self.blank(), "{far:#x} oltre il programma");
        }
        code
    }

    /// Un lancio: corsie e thread di un gruppo, primo gruppo e quello dopo l'ultimo, corsie accese
    /// dell'ultimo thread.
    fn walk(&mut self, [how, from, to, on]: [u32; 4]) {
        let (ver, ivy) = (self.k.ver, seven::ivy(self.k));
        assert!(self.st.gpgpu && self.st.based && self.st.vfe > 0 && self.clean);
        self.st.walked = true;
        if self.burnt() {
            return;
        }
        let desc = self.st.desc as u64;
        let mut d: Vec<u32> = (0..8).map(|i| self.load(desc + 4 * i)).collect();
        self.write("descrittore", &d);
        if ver == 7 {
            // La stessa cosa, con l'indirizzo in una parola sola.
            assert_eq!(d[7], 0);
            d.insert(1, 0);
        }
        let (lanes, teams) = (8 << (how >> 30), (how & 63) + 1);
        assert!(lanes < 32 && how & 0x3fff_ffc0 == 0 && from < to && teams <= self.k.team);
        self.lanes = lanes;
        assert_eq!((d[2], d[3], d[4] & 0xffff_001f, d[5] & 0xffff), (match ver { 7 => 0, 12 => 3 << 19, _ => 1 << 19 }, 0, 0, 0));
        assert_eq!((d[6] & 0x3ff, d[6] & 0xffc0_fc00), (teams, 0));
        // Registri uguali per tutti i thread, e di ognuno: solo Ivy Bridge ne vuole più di uno.
        let (same, own) = (d[7], d[5] >> 16);
        assert!((same == 0 || !ivy) && (own == 1 || ivy) && 8 * (same + teams * own) <= self.st.curbe.len() as u32);
        if ver == 7 {
            self.ready7();
        } else {
            let (at, v) = [(0x7034, 0x6000_0021), (0x7034, 0x6000_0021), (0, 0), (0x7034, 0x8000_0640), (0xb134, 0xd000_0020)][ver as usize - 8];
            assert_eq!(self.st.regs[&at], v);
        }
        assert!(ver < 12 || self.st.regs.get(&0x20d8) == Some(&(1 << 6)), "una richiesta che si fida delle cache");
        let slm = match d[6] >> 16 & 31 {
            0 => 0,
            n if ver <= 8 && n.is_power_of_two() => 4096 * n,
            n if ver > 8 && n < 8 => 512 << n,
            n => panic!("memoria del blocco {n}"),
        };
        self.slm = slm;
        let code = self.text(d[0] as u64 | (d[1] as u64) << 32);
        assert_eq!(d[6] >> 21 & 1 == 1, code.iter().any(|i| i.op == 48 || i.op == SYNC && i.cond == 14), "barriera");
        let mut views = [None; 9];
        // Ivy Bridge ha la memoria su un'altra porta, insieme ad altro.
        let port = |i: &&Ins| if ivy { i.cond == 10 && matches!(i.desc >> 14 & 15, 5 | 6 | 13) } else { i.cond == 12 };
        for i in code.iter().filter(port).filter(|i| matches!(i.op, 49 | 51) && i.desc & 0xff != 0xfe) {
            let b = (i.desc & 0xff) as usize;
            if views[b].is_none() {
                let s = self.load((self.st.base + d[4] + 4 * b as u32) as u64);
                assert!(s % 64 == 0 && s > 0);
                views[b] = Some(if ver == 7 { self.view7(self.st.base + s) } else { self.view(s) });
            }
        }
        let (st, alone) = (std::mem::take(&mut self.st.curbe), self.st.alone);
        assert!(!alone || d[6] >> 21 & 1 == 1, "unità ognuna per sé senza bisogno");
        self.single += alone as u32;
        for group in from..to {
            let mut all: Vec<Thread> = (0..teams)
                .map(|t| {
                    let mut r: Vec<u8> = (0..4096u32).map(|b| (b * 37 + 11 * t) as u8).collect();
                    let mut set = |at: u32, v: u32| r[at as usize..][..4].copy_from_slice(&v.to_le_bytes());
                    set(4, group);
                    set(8, 0x0500_0077);
                    (0..8 * same).for_each(|i| set(32 + 4 * i, st[i as usize]));
                    (0..8 * own).for_each(|i| set(32 * (1 + same) + 4 * i, st[(8 * (same + own * t) + i) as usize]));
                    let on = if t + 1 == teams { on } else { !0 };
                    let new = Thread::new(r, on & ((1u64 << lanes) - 1) as u32, group % 2 == 0);
                    // Appaiato a un thread che può fare tutt'altra strada.
                    let pair = if alone { 0 } else { ((group * 64 + t + 1) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) };
                    if ver == 12 { new.late(pair, false) } else { new }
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
        let new = self.k.ver == 13;
        assert_eq!((s[0], s[7]), (4 << 29 | 0x1ff << 18 | 1 << 16 | if new { 3 } else { 1 } << 14, 4 << 25 | 5 << 22 | 6 << 19 | 7 << 16));
        assert!(s[2] & !(0x3fff << 16 | 0x7f) == 0 && s[3] & 0x1f_ffff == 0 && s[4..7].iter().chain(&s[10..]).all(|v| *v == 0));
        let n = (s[2] & 0x7f) as u64 | (s[2] >> 16 & 0x3fff) as u64 * 128 | (s[3] >> 21) as u64 * (1 << 21);
        let mocs = if new { xe::mocs(self.k) } else { [[0x78, 4, 0, 4, 4], [if self.k.name == "Cherry Trail" { 0 } else { 0x20 }, 0, 0, 6, 6]].map(|m| m[self.k.ver as usize - 8]) };
        assert!(s[1] & 0xff_ffff == 0 && mocs.contains(&(s[1] >> 24)) && s[8] % 4 == 0);
        if self.k.ver > 8 && !new {
            // La riga che nomina: la cache di tutti e la L3, o nessuna.
            let i = s[1] >> 25;
            let row = (self.reg(if self.k.ver == 12 { 0x4000 } else { 0xc800 } + 4 * i), self.reg(0xb020 + i / 2 * 4) >> (16 * (i % 2)) & 0xffff);
            assert!(if s[1] >> 24 == mocs[0] { matches!(row, (0x37 | 0x39 | 0x3b, 0x30)) } else { matches!(row, (5 | 9, 0x10)) }, "riga MOCS {i}: {row:x?}");
        }
        (s[8] as u64 | (s[9] as u64) << 32, n + 1, s[1] >> 24 == mocs[1])
    }
}

/// La memoria vista da un gruppo.
struct Seen<'a> {
    slm: Vec<u32>,
    views: [Option<(u64, u64, bool)>; 9],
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
        self.0.borrow().blocks.range(..xe::CARD).find(|(_, b)| at >= b.cpu && at + len <= b.cpu + b.len).map(|(bus, b)| bus + (at - b.cpu) as u64)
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
        let mut d = self.0.borrow_mut();
        let at = d.inner(at);
        if d.k.ver == 13 {
            d.land();
            d.chosen(at, false);
        }
        let v = d.get(at);
        // Dove si chiede di scegliere le copie: leggerlo libero vuol dire averlo preso, ma il firmware può arrivare prima.
        if at == 0xfd0 && v & 1 == 1 && !xe::arc(d.k) {
            d.regs.insert(at, 0);
            if v == 1 && d.dice.next() % 2 == 0 {
                let when = d.now + 5 + d.dice.next() as u64 % 40;
                d.later.push((when, at, 0, 3));
                return 0;
            }
            d.sem = true;
        }
        assert!(at != 0xe420 || d.k.ver < 13, "un registro che si può solo scrivere");
        v
    }
    fn w32(&mut self, at: u32, v: u32) {
        let mut d = self.0.borrow_mut();
        let at = d.inner(at);
        d.set(at, v)
    }
    fn reach(&mut self, at: u64, len: usize) -> Option<usize> {
        self.0.borrow_mut().reach(at, len)
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().notes.push(line.to_string())
    }
}

type G = Intel<'static, Fake, Fake>;

impl banco::Fake for Fake {
    type Gpu = G;
    const KINDS: usize = KINDS.len();
    const BLOCK: u32 = 512;

    fn new(kind: usize) -> Fake {
        Fake::new(&KINDS[kind])
    }

    fn power(&self, lines: &'static Lines) -> Result<G, Error> {
        let k = self.0.borrow().k;
        let px = self.lend((PITCH as usize * HIGH as usize + 4096) / 4);
        px.fill(7);
        self.0.borrow_mut().show(px);
        let bar = self.0.borrow().bar();
        let g = G::new(self.clone(), self.clone(), lines, Card { name: k.name, device: k.device, gmch: k.gmch, bar, screen: Some(frame(k)) })?;
        assert_eq!((g.info().units as u32, g.info().tick_ps), (k.eus, k.tick));
        Ok(g)
    }

    fn name(&self) -> &'static str {
        self.0.borrow().k.name
    }

    fn lend(&self, words: usize) -> &'static mut [u32] {
        let d = self.clone().dma(4 * words).unwrap();
        // SAFETY: appena presa, resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(d.at() as *mut u32, words) }
    }

    fn pixels(&self) -> Vec<u32> {
        let d = self.0.borrow();
        d.px[frame(d.k).at as usize % 4096 / 4 - 64..][..PITCH as usize / 4 * HIGH as usize + 128].to_vec()
    }

    fn fuse(&self, n: u32) {
        self.0.borrow_mut().fuse = Some(n)
    }

    fn sleep(&self, us: u64) {
        self.0.borrow_mut().now += us
    }

    fn quota(&self, n: Option<usize>) {
        self.0.borrow_mut().quota = n
    }

    fn held(&self) -> (usize, usize) {
        let mut d = self.0.borrow_mut();
        (d.blocks.range(..xe::CARD).count(), d.seen())
    }

    fn silent(&self) -> bool {
        let d = self.0.borrow();
        d.ctx.is_none() && d.asked.is_none() && d.elsp.is_empty() && d.regs[&0x209c] & 1 << 8 != 0
    }

    /// La tabella globale è di nuovo quella del firmware, con lo schermo rimesso da `Panel`. La memoria di una Arc si
    /// è spenta.
    fn s3(&self) -> bool {
        let mut d = self.0.borrow_mut();
        if xe::arc(d.k) {
            return false;
        }
        let new = Dev::new(d.k);
        let old = std::mem::replace(&mut *d, new);
        (d.now, d.blocks, d.next) = (old.now, old.blocks, old.next);
        d.show(old.px);
        true
    }

    fn notes(&self) -> Vec<String> {
        self.0.borrow().notes.clone()
    }

    /// Ogni volta il driver riavvia due volte; la prima è l'accensione.
    fn restarts(&self) -> u32 {
        self.0.borrow().resets / 2 - 1
    }

    fn busy(&self) {
        assert!(self.0.borrow().lite > 10)
    }

    fn group(&self, bytes: u32) {
        let d = self.0.borrow();
        assert_eq!(d.slm, bytes.next_power_of_two().max(if d.k.ver <= 8 { 4096 } else { 1024 }))
    }
}

#[test]
fn frequenza_e_silenzio() {
    for k in &KINDS {
        let (f, lines, fault) = (Fake::new(k), lines(), if k.ver > 11 { 0xcec4 } else { 0x4094 });
        // Un errore rimasto dal firmware non deve sembrare nostro.
        f.0.borrow_mut().regs.insert(fault, 1);
        let mut g = banco::Fake::power(&f, lines).unwrap();
        assert_eq!(f.0.borrow().regs[&fault], 0);
        let m = g.alloc(4096, Heap::Shared).unwrap();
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
    // Una scheda che non si sveglia dopo S3, una che non si sveglia mai, e una che non c'è.
    let f = Fake::new(&BIG);
    let mut g = banco::Fake::power(&f, lines()).unwrap();
    g.sleep();
    banco::Fake::s3(&f);
    f.0.borrow_mut().deaf = true;
    assert_eq!(g.wake(), Err(Error::Lost));
    f.0.borrow_mut().deaf = false;
    assert_eq!((g.wake(), g.poll()), (Err(Error::Lost), Err(Error::Lost)));
    let f = Fake::new(&BIG);
    f.0.borrow_mut().deaf = true;
    let card = Card { name: BIG.name, device: 0, gmch: BIG.gmch, bar: 16 << 20, screen: None };
    assert_eq!(G::new(f.clone(), f.clone(), lines(), card).err(), Some(Error::Lost));
    assert_eq!(G::new(f.clone(), f.clone(), lines(), Card { name: "Cannon Lake", ..card }).err(), Some(Error::Unsupported));
}

/// Ciò che il firmware ha messo nella tabella globale, dove la vede anche la CPU, resta com'è; ciò che
/// ha acceso e ci darebbe noia si spegne.
#[test]
fn tabella_del_firmware() {
    for k in &KINDS {
        let f = Fake::new(k);
        banco::Fake::power(&f, lines()).unwrap();
        let (d, words, at) = (f.0.borrow(), if k.ver == 7 { 1 } else { 2 }, frame(k).at);
        let screen = |i: usize| k.ver < 13 && (at / PAGE..(at + (PITCH * HIGH as u32) as u64).div_ceil(PAGE)).contains(&((i / words) as u64));
        for (i, e) in d.table[..words << 16].iter().enumerate().filter(|e| !screen(e.0)) {
            assert_eq!(*e, (i as u32) << 12 | 1, "{}", k.name);
        }
        let bus = *d.blocks.iter().find(|b| b.1.cpu == d.px.as_ptr() as usize).unwrap().0;
        assert!(k.ver == 13 || d.table[(at / PAGE) as usize * words] & !0xfff == bus as u32, "{}", k.name);
        // Lo schermo non passa più dalla copia compressa.
        assert_eq!(d.regs[&0x43208], 5, "{}", k.name);
        // La 7ª ha solo questa: ciò che resta è del driver, fino in fondo.
        assert!(k.ver > 7 || d.blocks.contains_key(&d.entry(d.top() - 1).0), "{}", k.name);
    }
}

/// Un programma pieno di registri va a 8 fili per thread; un blocco che non sta in una sottofetta lo
/// prende un'altra scheda; oltre l'ultimo indirizzo non si va.
#[test]
fn limiti() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k), lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let m = g.alloc(8192, Heap::Shared).unwrap();
        for (block, n) in [(64, 70), (1024, 1), (1024, 70)] {
            let lanes = if n > 1 { 8 } else { 16 };
            let mut p = Program::<512>::new();
            p.block = block;
            let (l, four) = (p.lid(), p.konst(4));
            let at = p.mul(l, four);
            let v: Vec<_> = (0..n)
                .map(|i| {
                    let i = p.konst(4 * i);
                    let at = p.add(at, i);
                    p.load(0, at)
                })
                .collect();
            p.barrier();
            let sum = v.into_iter().fold(l, |a, b| p.add(a, b));
            p.store(0, at, sum);
            let pipe = match g.pipeline(p.code().unwrap()) {
                Err(e) => {
                    assert!(e == Error::Program(haiku_gpu::Error::TooBig) && block > lanes * k.team, "{}: {e:?}", k.name);
                    continue;
                }
                Ok(pipe) => pipe,
            };
            run(&mut g, lines, &[Cmd::Fill { dst: all(m, 2048), value: 3 }, Cmd::Barrier { after: Work::ALL, before: Work::ALL }]);
            run(&mut g, lines, &[Cmd::Dispatch { pipe, params: &[], bufs: &[all(m, 2048)], first: 0, threads: block }]);
            assert_eq!(words(&mut g, lines, m, block as usize), (0..block).map(|i| i + 3 * n).collect::<Vec<_>>(), "{}", k.name);
            assert_eq!(f.0.borrow().lanes, lanes);
        }
        if k.ver == 7 {
            // Gli stessi 16 MB, visti da tanti posti.
            let ram = banco::Fake::lend(&f, 4 << 20);
            let part = Part { addr: ram.as_ptr() as usize, len: 16 << 20 };
            // SAFETY: `ram` resta fino alla fine.
            let n = (0..).take_while(|_| unsafe { g.import(&[part]) }.is_ok()).count();
            // Tutta la tabella, meno 256 MB o più del firmware, 32 di programmi e ciò che serve al driver.
            let top = (f.0.borrow().top() as usize * 4096 - (frame(k).at as usize).max(256 << 20) - (32 << 20)) >> 24;
            assert!((top - 2..=top).contains(&n), "{}: {n} su {top}", k.name);
        }
    }
}
