//! Il driver della Adreno 320 contro un Nexus 7 finto: corrente, orologi e riavvii del chip, protezione
//! della memoria (con le voci vecchie tenute a mente finché non si dice di dimenticarle), microcodici, fila
//! dei comandi letti dai bit, la cache della GPU che il processore non vede, e i programmi eseguiti dal
//! simulatore dei gruppi di fili. Ciò che il tablet non perdonerebbe, o che nessuno sa se perdona, ferma la
//! prova. I valori attesi vengono dai sorgenti di Linux, di Android e di Mesa, non dal driver.

mod banco;
#[path = "../../hgpu/tests/fiber/mod.rs"]
mod fiber;

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use banco::caso::Rng;
use banco::{all, lines, load, run, until, words, HIGH, PITCH, WIDE};
use fiber::{Far, Ram, Wave};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Span};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::{conform, cpu, ir3, Program};
use haiku_gpudrv::adreno::{Adreno, Card, Regs};
use haiku_gpudrv::Frame;

banco!(Fake);

const PAGE: u32 = 4096;
const GPU: u32 = 0x0430_0000;
/// Le due unità che proteggono la memoria.
const UNITS: [u32; 2] = [0x07c0_0000, 0x07d0_0000];

// Il chip: l'interruttore della corrente, l'orologio della GPU coi suoi due banchi, gli altri orologi, chi
// tiene ferma una parte, la sorgente a 384 MHz e chi la chiede.
const MMCC: u32 = 0x0400_0000;
const SWITCH: u32 = MMCC + 0x188;
const CORE: u32 = MMCC + 0x80;
const SOURCE: u32 = MMCC + 0x8c;
const AHB: u32 = MMCC + 0x08;
const AXI: u32 = MMCC + 0x244;
const VOTE: u32 = 0x0090_34c0;
const PLL: u32 = 0x0090_3158;

/// I registri del chip che il driver scrive, e i bit che sono suoi: gli altri servono a qualcun altro.
const CHIP: [(u32, u32); 12] = [
    (SWITCH, 1 << 9 | 1 << 8 | 1 << 5 | 31),
    (CORE, !0),
    (MMCC + 0x84, !0),
    (MMCC + 0x88, !0),
    (SOURCE, !0),
    (AHB, 1 << 26 | 1 << 15 | 1 << 6 | 1 << 3),
    (MMCC + 0x38, 1 << 27 | 1 << 12),
    (AXI, 3 << 24),
    (MMCC + 0x208, 1 << 17),
    (MMCC + 0x20c, 1 << 31 | 1 << 10),
    (MMCC + 0x210, 1 << 12),
    (VOTE, 1 << 8),
];
/// Gli orologi: chi li accende, chi li lascia fermare da soli, chi dice se sono fermi. La GPU; i suoi
/// registri, la memoria interna, i registri della protezione, la strada per la RAM.
const CLOCKS: [[(u32, u32); 3]; 5] = [
    [(CORE, 1 << 2 | 1), (CORE, 0), (MMCC + 0x1c8, 1 << 4)],
    [(AHB, 1 << 3), (MMCC + 0x38, 1 << 27), (MMCC + 0x1dc, 1 << 4)],
    [(AHB, 1 << 6), (MMCC + 0x38, 1 << 12), (MMCC + 0x1dc, 1 << 10)],
    [(AHB, 1 << 15), (AHB, 1 << 26), (MMCC + 0x1dc, 1 << 22)],
    [(AXI, 1 << 25), (AXI, 1 << 24), (MMCC + 0x240, 1 << 30)],
];
/// Chi tiene ferma una parte: strada per la RAM, registri, motore; la protezione.
const RESETS: [(u32, u32); 4] = [(MMCC + 0x208, 17), (MMCC + 0x20c, 10), (MMCC + 0x210, 12), (MMCC + 0x20c, 31)];

/// Un tablet com'è quando parte il driver: i registri di `CHIP`, se la sorgente è accesa; i fili che la GPU
/// vuole insieme; dove comincia la RAM libera.
struct Kind {
    chip: [u32; 12],
    pll: bool,
    wave: u32,
    ram: u32,
}

const KINDS: [Kind; 4] = [
    // Tutto spento e tenuto fermo, uscite bloccate.
    Kind { chip: [1 << 5, 0, 0x77, 0x55, 0, 1, 1 << 27 | 1 << 12 | 1, 1 << 24, 1 << 17 | 1, 1 << 31 | 1 << 10, 1 << 12 | 1 << 2, 0], pll: false, wave: 16, ram: 0x8a00_1000 },
    // Lasciato acceso da chi avvia il tablet, sul secondo banco: metà di 384 MHz.
    Kind { chip: [1 << 9 | 1 << 8 | 3, 1 << 11 | 5 << 5 | 5, 0, 0x1d, 14 << 14 | 2, 1 << 15 | 1 << 6 | 1 << 3 | 1, 1 << 27, 3 << 24, 0, 1 << 3, 0, 1 << 8], pll: true, wave: 8, ram: 0x9000_4000 },
    // Con la corrente, ma l'orologio aspetta una sorgente spenta; la RAM è quella più in alto.
    Kind { chip: [1 << 8, 1 << 29 | 1 << 11 | 1 << 4 | 1 << 2 | 1, 0x1c, 0, 1 << 23 | 3, 0, 0, 0, 0, 0, 0, 1], pll: true, wave: 16, ram: 0xd000_3000 },
    // Senza corrente; la sorgente serve già a qualcun altro.
    Kind { chip: [0, 1 << 11, 0, 0, 0, 0, 0, 0, 0, 0, 1 << 12, 0], pll: true, wave: 8, ram: 0x8800_0000 },
];

/// I registri con cui la GPU deve partire: i numeri della 320 in Linux, più quelli di questo driver.
const READY: [(u32, u32); 31] = [
    // La porta sulla RAM: aperta, sedici letture e scritture per volta, le due strade a turno.
    (0x3080, 0),
    (0x302a, 0xff),
    (0x302c, 0x1010_1010),
    (0x302d, 0x1010_1010),
    (0x3030, 0x1010_1010),
    (0x3031, 0x1010_1010),
    (0x3034, 0x1010_1010),
    (0x3035, 0x1010_1010),
    (0x3036, 0x303),
    (0x303c, 0x30),
    (0x305e, 0x3c),
    (0x305f, 0x3c_003c),
    (0x301c, 0xff),
    (0x301d, 0xa4),
    // Quando si dice ferma, gli errori sui suoi registri, i contatori: il primo conta i giri dell'orologio.
    (0x88, !0),
    (0x12, 0x10),
    (0x33, 0x10),
    (0x20, 1),
    (0x21, 0xa6ff_ffff),
    (0x100, 3 << 16),
    (0x80, 1),
    (0x86, 0),
    // Cache a righe da 64 byte; niente interruzioni.
    (0xe82, 1),
    (0x63, 0),
    (0x10, 0xbffd_ffff),
    // La fila: 1024 parole, e a che punto è lo dice solo nel suo registro. Dove comincia si vede dopo.
    (0x1c1, 9 | 2 << 8 | 1 << 27),
    (0x1fc, 1 << 27 | 1 << 25),
    (0x1d5, 2 | 6 << 8 | 14 << 16),
    // Dove si è fermato chi ha caricato i due programmi.
    (0x1f8, 9220 / 4 - 1),
    (0x1c9, 1156 / 4 - 1),
    (0x1f6, 0),
];

/// I registri di un'unità della protezione quando la GPU la usa.
const GUARD: [(u32, u32); 19] = [
    // Accesa, col formato corto semplice; cerca nelle tabelle ciò che non sa, anche per una prova.
    (0x00, 1),
    (0x04, 3 << 12 | 3 << 16),
    (0x08, 0),
    (0x14, 0),
    (0x18, 0),
    (0x24, 0),
    (0x3c, 0),
    (0x44, 0),
    (0x48, 0),
    (0x4c, 1),
    (0xf_f800, 0),
    // Per tutti: niente prove, niente filtri.
    (0xf_fe00, 0),
    (0xf_fe8c, 0),
    (0xf_ff80, 1 << 6),
    (0xf_ff8c, 0),
    (0xf_fffc, 0),
    // Chi sta dove, che risposta ha dato l'ultima prova, dove è successo l'ultimo errore.
    (0x10, 0),
    (0x1c, 0),
    (0x28, 0),
];

/// Che cosa non va in un tablet rotto.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Broken {
    Clock(usize),
    Source,
    Unit(usize),
    Reader,
    Door,
}

/// Un'unità della protezione, con le voci che tiene a mente e la risposta che sta per dare.
struct Unit {
    regs: HashMap<u32, u32>,
    tlb: HashMap<u32, u32>,
    /// Ricorda ancora voci di chi c'era prima, che si dimenticano solo tutte insieme.
    old: bool,
    answer: Option<(u64, u32)>,
}

/// Una riga della cache: quali parole ha, e quali non sono ancora in RAM.
struct Line {
    at: u32,
    have: u16,
    dirty: u16,
    w: [u32; 16],
}
const LINES: usize = 256;

/// La GPU, da quando non è più tenuta ferma.
struct Core {
    regs: HashMap<u32, u32>,
    /// I due programmi di chi legge i comandi.
    codes: [Vec<u32>; 2],
    /// La fila, letta e scritta fin qui; lo slot, da dove e per quante parole ancora.
    get: u32,
    put: u32,
    slot: Option<(u32, u32)>,
    ready: bool,
    /// I registri dei lanci; costanti, programma e memorie date per il prossimo.
    state: HashMap<u32, u32>,
    consts: Vec<Option<u32>>,
    text: Vec<u32>,
    views: Vec<(u32, u32)>,
    cache: Vec<Option<Line>>,
    /// Dall'inizio dello slot: dimenticati programmi e costanti; dimenticata la cache.
    fresh: [bool; 2],
    /// Ciò che aspetta il prossimo `WAIT`: un lancio, la cache che va in RAM, i programmi e le costanti che
    /// arrivano, le parole scritte da chi legge i comandi.
    busy: bool,
    flush: bool,
    settle: bool,
    late: Vec<(u32, u32)>,
    /// Programmi e costanti forse ancora in arrivo; la cache dell'invio prima forse ancora al lavoro.
    lazy: bool,
    after: bool,
    ticks: u64,
}

impl Core {
    fn new() -> Core {
        Core {
            regs: HashMap::new(),
            codes: [vec![], vec![]],
            get: 0,
            put: 0,
            slot: None,
            ready: false,
            state: HashMap::new(),
            consts: vec![None; 2048],
            text: vec![],
            views: vec![],
            cache: (0..LINES).map(|_| None).collect(),
            fresh: [false; 2],
            busy: false,
            flush: false,
            settle: false,
            late: vec![],
            lazy: false,
            after: false,
            ticks: 0,
        }
    }

    /// Chi legge i comandi va avanti.
    fn runs(&self) -> bool {
        self.regs.get(&0x1f6) == Some(&0)
    }

    fn idle(&self) -> bool {
        self.get == self.put && self.slot.is_none() && !(self.busy || self.flush || self.settle) && self.late.is_empty()
    }
}

struct Dev {
    k: &'static Kind,
    broken: Option<Broken>,
    now: u64,
    dice: Rng,
    /// RAM presa: dove sta per la scheda; dove sta per la CPU, e quanta.
    blocks: BTreeMap<u32, (usize, u32)>,
    next: u32,
    quota: Option<usize>,
    chip: HashMap<u32, u32>,
    /// Da quando ci sono corrente e sorgente, da quando gira ogni orologio, da quando è ferma ogni parte.
    power: Option<u64>,
    source: Option<u64>,
    turning: [Option<u64>; 5],
    held: [Option<u64>; 4],
    /// Quando è ripartita l'ultima.
    loose: u64,
    units: [Unit; 2],
    core: Core,
    /// Quando si chiude la porta sulla RAM, che resta com'è anche se la GPU riparte.
    door: Option<u64>,
    /// L'ultimo numero scritto, e dove.
    count: (u32, u32),
    /// Lanci ancora da fare prima di fermarsi per sempre.
    fuse: Option<u32>,
    hung: bool,
    launches: u32,
    /// Fino a dove l'ultimo lancio che ne ha una ha toccato la memoria dei blocchi.
    shared: u32,
    starts: u32,
    laps: u32,
    notes: Vec<String>,
    /// Le pagine dello schermo.
    px: &'static [u32],
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Dev>>);

fn firmware(name: &str) -> Option<&'static [u8]> {
    static BOTH: std::sync::OnceLock<[Vec<u8>; 2]> = std::sync::OnceLock::new();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../firmware/qcom/");
    let names = ["a300_pm4.fw", "a300_pfp.fw"];
    let all = BOTH.get_or_init(|| names.map(|n| std::fs::read(format!("{dir}{n}")).unwrap()));
    names.iter().position(|n| *n == name).map(|i| &all[i][..])
}

impl Dev {
    fn new(k: &'static Kind, broken: Option<Broken>) -> Dev {
        let junk = |r: u32| (r, r.wrapping_mul(0x9e37_79b9) | 3);
        // Ciò che c'era in un'unità prima: tutto a caso.
        let unit = || Unit { regs: GUARD.iter().map(|r| r.0).chain([0x20]).chain((0..32).map(|w| 0xf_f000 + 4 * w)).map(junk).collect(), tlb: (0..1 << 18).step_by(97).map(junk).collect(), old: true, answer: None };
        let mut d = Dev {
            k,
            broken,
            now: 1000,
            dice: Rng(k.ram as u64),
            blocks: BTreeMap::new(),
            next: k.ram,
            quota: None,
            chip: CHIP.iter().map(|r| r.0).zip(k.chip).collect(),
            power: (k.chip[0] >> 8 & 1 == 1).then_some(0),
            source: k.pll.then_some(0),
            turning: [None; 5],
            held: [None; 4],
            loose: 0,
            units: [unit(), unit()],
            core: Core::new(),
            door: Some(0),
            count: (0, 0),
            fuse: None,
            hung: false,
            launches: 0,
            shared: 0,
            starts: 0,
            laps: 0,
            notes: vec![],
            px: &[],
        };
        for i in 0..5 {
            d.turning[i] = d.wants(i).then_some(0);
        }
        d.held = RESETS.map(|(r, b)| (d.chip[&r] >> b & 1 == 1).then_some(0));
        if d.held[2].is_none() {
            // Chi l'ha lasciata accesa l'ha anche avviata.
            d.core.regs.insert(0x1f6, 0);
        }
        d
    }

    // Il chip.

    /// I MHz di un banco dell'orologio della GPU: sorgente, divisa contando `m` giri ogni `n`.
    fn mhz(&self, bank: u32) -> f32 {
        let (zero, less, from, count, md) = [(23, 18, 3, 8, 0x84), (22, 14, 0, 5, 0x88)][bank as usize];
        let (ns, cc, md) = (self.chip[&SOURCE], self.chip[&CORE], self.chip[&(MMCC + md)]);
        let mhz = match ns >> from & 7 {
            0 => 27.0,
            2 if self.source.is_some_and(|t| self.now >= t) => 384.0,
            _ => 0.0,
        };
        match cc >> count & 7 {
            0 => mhz,
            _ if ns >> zero & 1 == 1 => 0.0,
            5 => {
                let (m, not) = (md >> 4 & 15, md & 15);
                let n = m + (!(ns >> less) & 15);
                assert!(n > m && not == !n & 15, "uno su uno, o metà giro");
                mhz * m as f32 / n as f32
            }
            how => panic!("il contatore del banco {bank} va in un modo strano: {how}"),
        }
    }

    fn bank(&self) -> u32 {
        self.chip[&CORE] >> 11 & 1
    }

    /// Se un orologio è acceso, ha la sorgente e non si ferma da solo.
    fn wants(&self, i: usize) -> bool {
        let [(on, mask), auto, _] = CLOCKS[i];
        self.chip[&on] & mask == mask && self.chip[&auto.0] & auto.1 == 0 && (i > 0 || self.mhz(self.bank()) > 0.0) && self.broken != Some(Broken::Clock(i))
    }

    /// Se gira da almeno `us`.
    fn turns(&self, i: usize, us: u64) -> bool {
        self.turning[i].is_some_and(|t| self.now >= t + us)
    }

    fn shut(&self) -> bool {
        self.door.is_some_and(|t| self.now >= t)
    }

    /// La GPU sta facendo qualcosa, e può toccare la RAM.
    fn works(&self) -> bool {
        self.core.runs() && !self.core.idle() && !self.shut() && self.broken != Some(Broken::Door)
    }

    fn chip_get(&mut self, at: u32) -> u32 {
        let junk = self.dice.next();
        if at == PLL {
            return junk & !(1 << 16) | (self.source.is_some_and(|t| self.now >= t) as u32) << 16;
        }
        if let Some(v) = self.chip.get(&at) {
            return *v;
        }
        let list: Vec<usize> = (0..5).filter(|i| CLOCKS[*i][2].0 == at).collect();
        assert!(!list.is_empty(), "registro {at:#x} che non c'è");
        list.iter().fold(junk, |v, i| v & !CLOCKS[*i][2].1 | if self.turns(*i, 2) { 0 } else { CLOCKS[*i][2].1 })
    }

    fn chip_set(&mut self, at: u32, v: u32) {
        let mine = CHIP.iter().find(|r| r.0 == at).unwrap_or_else(|| panic!("registro {at:#x} che non c'è")).1;
        let (now, was, works) = (self.now, self.chip[&at], self.works());
        assert_eq!((was ^ v) & !mine, 0, "{at:#x}: bit di qualcun altro");
        let engine = |d: &Dev| (d.chip[&CORE] & 1 << 2, d.bank(), d.mhz(d.bank()));
        let before = engine(self);
        self.chip.insert(at, v);
        // Un orologio che gira si cambia solo passando all'altro banco, già pronto.
        let after = engine(self);
        if before.0 > 0 && after.0 > 0 {
            let good = before.1 != after.1 && before.2 != after.2 && before.2 > 0.0 && after.2 > 0.0 && after.2 <= 128.0;
            assert!(before == after || good, "l'orologio cambia mentre gira: {before:?} {after:?}");
        }
        assert!(before.0 > 0 || after.0 == 0 || after.2 > 0.0, "l'orologio parte senza passo");
        for i in 0..5 {
            self.turning[i] = if self.wants(i) { self.turning[i].or(Some(now)) } else { None };
            assert!(self.turning[i] != Some(now) || self.power.is_some_and(|t| now > t), "un orologio parte prima della corrente");
        }
        assert!(!works || (0..5).all(|i| self.turning[i].is_some()), "un orologio si ferma mentre la GPU lavora");
        match at {
            VOTE if v & 1 << 8 != 0 && self.broken != Some(Broken::Source) => self.source = self.source.or(Some(now + 10)),
            SWITCH => {
                assert!(v & 1 << 8 != 0, "si toglie la corrente");
                self.power = self.power.or(Some(now));
                if was & !v & 1 << 5 != 0 {
                    // Le uscite si aprono con tutto fermo, e piano.
                    assert!(self.power.is_some_and(|t| now > t) && self.held[..3].iter().all(|h| h.is_some()) && after.2 < 28.0);
                }
            }
            _ => {}
        }
        for (i, (r, b)) in RESETS.into_iter().enumerate() {
            let on = self.chip[&r] >> b & 1 == 1;
            match self.held[i] {
                None if on => {
                    assert!(i < 3, "la protezione non si ferma");
                    assert!(!works, "ferma a metà di una scrittura");
                    self.held[i] = Some(now);
                    if i == 2 {
                        (self.core, self.hung) = (Core::new(), false);
                    }
                }
                Some(t) if !on => {
                    // Chi è tenuto fermo deve accorgersene, con gli orologi che vanno piano.
                    let sure = now >= t + 10 && (0..5).all(|i| self.turns(i, 10)) && after.2 < 28.0;
                    assert!(sure && self.chip[&SWITCH] & 1 << 5 == 0 && self.power.is_some(), "la parte {i} riparte troppo presto");
                    (self.held[i], self.loose) = (None, now);
                }
                _ => {}
            }
        }
    }

    /// Senza corrente, orologi o con una parte tenuta ferma, chi tocca i registri resta fermo per sempre.
    fn open(&self, parts: &[usize], clocks: &[usize]) {
        assert!(self.power.is_some() && self.chip[&SWITCH] & (1 << 9 | 1 << 8 | 1 << 5 | 31) == 1 << 8 | 31, "registri senza corrente");
        assert_eq!(self.chip[&CORE] & 0xe0ff_0010, 0xc0ff_0000, "la memoria interna si perde");
        assert!(clocks.iter().all(|i| self.turns(*i, 2)), "registri senza orologio");
        assert!(parts.iter().all(|i| self.held[*i].is_none()) && self.now > self.loose + 30, "registri di una parte ferma, o appena ripartita");
    }

    // La protezione della memoria.

    fn unit_set(&mut self, u: usize, at: u32, v: u32) {
        match at {
            0x800 | 0xf_ff00 => {
                self.units[u].old &= at == 0x800;
                return self.units[u].tlb.clear();
            }
            0x810 => {
                assert_eq!(v % PAGE, 0);
                // Nel primo bit se è andata male; in mezzo, di che tipo di memoria si tratta.
                let bad = (self.broken == Some(Broken::Unit(u))) as u32;
                let bus = self.look(u, v);
                self.units[u].answer = Some((self.now + 3, bus.map_or(1, |b| b | 0x2e8 | bad)));
                return;
            }
            0 => {}
            0x3c => assert_eq!(self.units[u].regs[&0xf_ff80], 1 << 6, "le voci fissate non si cambiano"),
            _ => assert!(at > 0x800 || self.units[u].regs[&0] & 1 == 0, "{at:#x} cambia con la protezione accesa"),
        }
        *self.units[u].regs.get_mut(&at).unwrap_or_else(|| panic!("registro {at:#x} che non c'è")) = v;
    }

    fn unit_get(&mut self, u: usize, at: u32) -> u32 {
        assert!(matches!(at, 0x1c | 0x20 | 0x28));
        let u = &mut self.units[u];
        if let Some((_, v)) = u.answer.filter(|a| self.now >= a.0) {
            u.regs.insert(0x1c, v);
        }
        u.regs[&at]
    }

    /// Dove sta in RAM un indirizzo della GPU, secondo un'unità; niente se non lo vede. Con una voce impara
    /// anche quelle vicine, comprese le vuote.
    fn look(&mut self, u: usize, va: u32) -> Option<u32> {
        let page = va / PAGE;
        if !self.units[u].tlb.contains_key(&page) {
            let r = &self.units[u].regs;
            assert!(!self.units[u].old, "voci di chi c'era prima");
            assert!(GUARD.iter().filter(|g| !matches!(g.0, 0x10 | 0x1c | 0x28)).all(|(at, v)| r[at] == *v), "protezione a metà: {r:x?}");
            assert!((0..32).all(|w| r[&(0xf_f000 + 4 * w)] == 3 << 22), "qualcuno sta altrove");
            let top = r[&0x10];
            assert_eq!(top % (16 << 10), 0, "tabella storta");
            let table = self.peek(top + 4 * (va >> 20));
            if table == 0 {
                return None;
            }
            assert_eq!(table & 0x3ff, 1, "voce {table:#x} della tabella alta");
            for p in page & !7..=page | 7 {
                let e = self.peek(table - 1 + 4 * (p & 255));
                assert!(e == 0 || e & 0xfff == 0xc72, "voce {e:#x}");
                self.units[u].tlb.insert(p, e);
            }
        }
        Some(self.units[u].tlb[&page]).filter(|e| *e != 0).map(|e| e & !0xfff | va % PAGE)
    }

    /// Le voci delle tabelle basse che mostrano qualcosa.
    fn seen(&self) -> Vec<u32> {
        let top = self.units[0].regs[&0x10];
        if !self.blocks.range(..=top).next_back().is_some_and(|(bus, b)| top - bus < b.1) {
            return vec![];
        }
        // SAFETY: ogni tabella sta tutta in un blocco vivo.
        let row = |at: u32, n: usize| unsafe { std::slice::from_raw_parts(self.spot(at), n) };
        row(top, 4096).iter().filter(|t| **t != 0).flat_map(|t| row(t - 1, 256)).copied().filter(|e| *e != 0).collect()
    }

    // La RAM, e la cache della GPU.

    fn spot(&self, bus: u32) -> *mut u32 {
        let (at, (cpu, len)) = self.blocks.range(..=bus).next_back().expect("fuori dalla RAM");
        assert!(bus % 4 == 0 && bus - at < *len, "la GPU tocca {bus:#x}, che non è più del driver");
        (cpu + (bus - at) as usize) as *mut u32
    }

    fn peek(&self, bus: u32) -> u32 {
        // SAFETY: dentro un blocco vivo.
        unsafe { self.spot(bus).read_volatile() }
    }

    /// Dove sta in RAM una parola della GPU: chi chiede passa da un'unità o dall'altra.
    fn bus(&mut self, va: u32) -> u32 {
        assert!(!self.shut(), "la porta sulla RAM è chiusa");
        let u = self.dice.next() as usize % 2;
        self.look(u, va).unwrap_or_else(|| panic!("la GPU tocca {va:#x}, che non vede"))
    }

    fn fetch(&mut self, va: u32) -> u32 {
        let bus = self.bus(va);
        self.peek(bus)
    }

    fn poke(&mut self, va: u32, v: u32) {
        let bus = self.bus(va);
        // SAFETY: dentro un blocco vivo.
        unsafe { self.spot(bus).write_volatile(v) };
    }

    /// Chi legge i comandi scrive in RAM senza dirlo alla cache, che quella riga non la deve avere.
    fn under(&mut self, va: u32, v: u32) {
        assert!(self.core.cache[(va / 64) as usize % LINES].as_ref().is_none_or(|l| l.at != va & !63), "{va:#x} sta anche nella cache");
        self.poke(va, v);
    }

    /// Porta in RAM ciò che una riga ha di nuovo.
    fn save(&mut self, i: usize) {
        if let Some((at, w)) = self.core.cache[i].as_mut().map(|l| (l.at, (0..16).filter(|k| l.dirty >> k & 1 == 1).map(|k| (k, l.w[k as usize])).collect::<Vec<_>>())) {
            w.into_iter().for_each(|(k, v)| self.poke(at + 4 * k, v));
            self.core.cache[i].as_mut().unwrap().dirty = 0;
        }
    }

    /// La riga di un indirizzo; per farle posto un'altra va in RAM.
    fn line(&mut self, va: u32) -> &mut Line {
        let (at, i) = (va & !63, (va / 64) as usize % LINES);
        if self.core.cache[i].as_ref().is_none_or(|l| l.at != at) {
            self.save(i);
            self.core.cache[i] = Some(Line { at, have: 0, dirty: 0, w: [0; 16] });
        }
        self.core.cache[i].as_mut().unwrap()
    }

    fn load(&mut self, va: u32) -> u32 {
        let k = va as usize / 4 % 16;
        if self.line(va).have >> k & 1 == 0 {
            let bus = self.bus(va & !63);
            let w: [u32; 16] = core::array::from_fn(|k| self.peek(bus + 4 * k as u32));
            let l = self.line(va);
            (0..16).filter(|k| l.dirty >> k & 1 == 0).for_each(|k| l.w[k] = w[k]);
            l.have = !0;
        }
        self.line(va).w[k]
    }

    fn store(&mut self, va: u32, v: u32) {
        let (k, l) = (va as usize / 4 % 16, self.line(va));
        l.w[k] = v;
        l.have |= 1 << k;
        l.dirty |= 1 << k;
    }

    fn clean(&self) -> bool {
        self.core.cache.iter().flatten().all(|l| l.dirty == 0)
    }

    // I registri della GPU.

    fn get(&mut self, r: u32) -> u32 {
        self.open(&[0, 1, 2], &[0, 1, 2, 4]);
        match r {
            0x30 => (self.core.runs() && !self.core.idle()) as u32 * 0x8000_0006 | 1,
            0x1c4 => self.core.get,
            0x1c5 => self.core.put,
            0x3081 => if self.shut() && self.broken != Some(Broken::Door) { 0x3f } else { 0x15 },
            // Si guardano solo quando è ferma.
            0x458 | 0x459 | 0x64 | 0x47f | 0x1f7 => r,
            _ => panic!("registro {r:#x} che non si legge"),
        }
    }

    fn set(&mut self, r: u32, v: u32) {
        self.open(&[0, 1, 2], &[0, 1, 2, 4]);
        match r {
            0x3080 if v == 0 => self.door = None,
            0x3080 => {
                assert_eq!(v, 0x3f);
                // Chi sembrava fermo finisce proprio adesso, e poi non scrive più nessuno.
                if self.hung {
                    self.poke(self.count.0, self.count.1 + 1);
                }
                self.door = Some(self.now + 4);
            }
            0x1c5 => {
                assert!(self.core.runs() && v < 1024 && v % 16 == 0);
                self.laps += (v < self.core.put) as u32;
                self.core.put = v;
                return;
            }
            _ => {
                assert!(r == 0x1c0 || r == 0x1fa || r == 0x1ca || READY.iter().any(|w| w.0 == r), "registro {r:#x} che non si scrive");
                assert!(!self.core.runs(), "registro {r:#x} con la GPU già partita");
            }
        }
        match r {
            // Una parola di microcodice va dove dice il registro prima, che poi va avanti.
            0x1fa | 0x1ca => {
                let (i, at) = if r == 0x1fa { (0, 0x1f8) } else { (1, 0x1c9) };
                let n = self.core.regs.get_mut(&at).unwrap();
                assert_eq!(*n as usize, self.core.codes[i].len());
                *n += 1;
                self.core.codes[i].push(v);
            }
            _ => _ = self.core.regs.insert(r, v),
        }
        if r == 0x1f6 {
            for (r, v) in READY {
                assert_eq!(self.core.regs.get(&r), Some(&v), "registro {r:#x}");
            }
            for (code, name) in self.core.codes.iter().zip(["a300_pm4.fw", "a300_pfp.fw"]) {
                let want = firmware(name).unwrap().chunks(4).skip(1).map(|w| u32::from_le_bytes(w.try_into().unwrap()));
                assert!(code.iter().copied().eq(want), "{name}");
            }
            self.starts += 1;
        }
    }

    /// Il tempo passa: ogni volta un piccolo passo, e ogni tanto un comando.
    fn step(&mut self) {
        let us = match self.dice.next() % 64 {
            _ if self.hung => 5000,
            // Ogni tanto il processore è via per un po'; se no fa in tempo a guardare più volte nello stesso
            // microsecondo.
            0 => 2000,
            n => (n % 8 == 1) as u64,
        };
        self.now += us;
        if self.core.runs() {
            self.core.ticks += (us as f32 * self.mhz(self.bank())) as u64;
            if !self.hung && !self.shut() && !self.core.idle() && self.broken != Some(Broken::Reader) && self.dice.next() % 4 > 0 {
                self.command();
            }
        }
    }

    /// Un comando, dalla fila o da uno slot. I registri e i comandi coi nomi di Mesa.
    fn command(&mut self) {
        let ring = self.core.slot.is_none();
        let word = |d: &mut Dev, i: u32| match d.core.slot {
            Some((at, _)) => d.fetch(at + 4 * i),
            None => d.fetch(d.core.regs[&0x1c0] + (d.core.get + i) % 1024 * 4),
        };
        let left = self.core.slot.map_or((self.core.put + 1024 - self.core.get) % 1024, |s| s.1);
        let c = word(self, 0);
        let len = if c >> 30 == 2 { 1 } else { (c >> 16 & 0x3fff) + 2 };
        assert!(len <= left, "comando {c:#x} a metà");
        let w: Vec<u32> = (1..len).map(|i| word(self, i)).collect();
        match &mut self.core.slot {
            Some((_, n)) if *n == len => self.core.slot = None,
            Some((at, n)) => (*at, *n) = (*at + 4 * len, *n - len),
            None => self.core.get = (self.core.get + len) % 1024,
        }
        let op = match c >> 30 {
            2 => return assert_eq!((c, ring), (2 << 30, true)),
            0 => {
                assert!(!ring && c >> 15 & 1 == 0, "registri dalla fila, o uno solo tante volte");
                return (0..).zip(w).for_each(|(i, v)| self.register((c & 0x7fff) + i, v));
            }
            3 => c >> 8 & 0xff,
            _ => panic!("comando {c:#x}"),
        };
        assert_eq!(c & 0xc000_00ff, 3 << 30);
        assert!(self.core.ready != (op == 0x48), "comando {op:#x} prima del tempo");
        match (op, &w[..], ring) {
            // CP_ME_INIT, coi numeri di Linux.
            (0x48, w, true) => {
                assert_eq!(w, [0x3f7, 0, 0, 0, 0x80, 0x100, 0x180, 0x6600, 0x150, 0x14e, 0x154, 1, 0, 0, 0, 0, 0]);
                self.core.ready = true;
            }
            // CP_INDIRECT_BUFFER_PFD
            (0x37, &[at, n], true) => {
                assert!(at % 32 == 0 && n > 0 && n < 1 << 20 && self.core.idle_but_ring());
                (self.core.slot, self.core.fresh) = (Some((at, n)), [false; 2]);
            }
            // CP_WAIT_FOR_IDLE
            (0x26, &[0], _) => self.wait(),
            // CP_INVALIDATE_STATE
            (0x3b, &[0x7fff], false) => {
                self.still(op);
                assert!(!self.core.after, "si ricomincia senza aspettare l'invio prima");
                (self.core.state, self.core.text, self.core.views) = (HashMap::new(), vec![], vec![]);
                self.core.consts.fill(None);
                self.core.fresh[0] = true;
            }
            // CP_EVENT_WRITE: HLSQ_FLUSH, CACHE_FLUSH, CACHE_FLUSH_TS.
            (0x46, &[7], true) => self.core.settle = true,
            (0x46, &[6], true) => {
                self.still(op);
                assert!(!self.core.settle, "la cache prima che sia tutto fermo");
                self.core.flush = true;
            }
            (0x46, &[4, at, n], true) => {
                self.still(op);
                assert!(!self.core.flush && self.clean(), "finito con scritture ancora in cache");
                assert!(!self.core.lazy && self.core.late.is_empty(), "finito con qualcosa in arrivo");
                assert_ne!(self.fetch(at), n, "chi aspetta lo crede già finito");
                self.under(at, n);
                (self.count, self.core.after) = ((at, n), true);
            }
            // CP_LOAD_STATE per SB_FRAG_SHADER: il programma dalla RAM, o le costanti da qui.
            (0x30, &[how, at], false) if at & 3 == 0 => {
                self.still(op);
                assert_eq!(how & 0x3f_ffff, 4 << 16 | 6 << 19);
                assert!(how >> 22 <= 128 && self.core.state.contains_key(&0x2205), "programma troppo lungo, o prima dei registri");
                self.core.text = (0..how >> 22 << 3).map(|i| self.load(at + 4 * i)).collect();
                self.core.lazy = true;
            }
            (0x30, &[how, 1, ref v @ ..], false) => {
                self.still(op);
                assert_eq!((how >> 16 & 63, how >> 22), (6 << 3, v.len() as u32 / 2));
                assert!(v.len() % 4 == 0 && v.len() <= 512 && self.core.state.contains_key(&0x2205));
                self.core.consts[(how & 0xffff) as usize * 2..][..v.len()].iter_mut().zip(v).for_each(|(c, v)| *c = Some(*v));
                self.core.lazy = true;
            }
            // CP_REG_TO_MEM: l'orologio, metà per volta.
            (0x3e, &[r @ (0x92 | 0x93), at], false) => {
                self.still(op);
                self.core.late.push((at, (self.core.ticks >> (32 * (r - 0x92))) as u32));
            }
            // CP_RUN_OPENCL
            (0x31, &[0], false) => {
                self.still(op);
                self.core.busy = true;
                if let Some(f) = &mut self.fuse {
                    *f -= 1;
                    if *f == 0 {
                        (self.fuse, self.hung) = (None, true);
                    }
                }
            }
            _ => panic!("comando {op:#x} {w:x?}, {}", if ring { "dalla fila" } else { "da uno slot" }),
        }
    }

    /// Mentre un lancio lavora non si tocca niente.
    fn still(&self, what: u32) {
        assert!(!self.core.busy, "{what:#x} mentre un lancio lavora");
    }

    fn wait(&mut self) {
        if std::mem::take(&mut self.core.busy) {
            self.walk();
        }
        if std::mem::take(&mut self.core.flush) {
            (0..LINES).for_each(|i| self.save(i));
        }
        if std::mem::take(&mut self.core.settle) {
            self.core.lazy = false;
        }
        for (at, v) in std::mem::take(&mut self.core.late) {
            self.under(at, v);
        }
        self.core.after = false;
    }

    fn register(&mut self, r: u32, v: u32) {
        self.still(r);
        match r {
            // UCHE_CACHE_INVALIDATE: tutta, e ciò che non è in RAM si perde.
            0xea0 => assert_eq!(v, 0),
            0xea1 => {
                assert_eq!(v, 1 << 31 | 1 << 28);
                assert!(self.clean(), "la cache si dimentica ciò che non è in RAM");
                self.core.cache.iter_mut().for_each(|l| *l = None);
                self.core.fresh[1] = true;
            }
            // SP_GLOBAL_MEM: prima dove comincia una memoria, poi quanto è lunga.
            0xe23 => _ = self.core.state.insert(r, v),
            0xe22 => {
                let at = self.core.state.remove(&0xe23).expect("una misura senza indirizzo");
                self.core.views.push((at, v));
            }
            0xee0 | 0xf03 | 0x2072 | 0x20c0 | 0x2200..=0x2207 | 0x220a..=0x2212 | 0x2214..=0x2217 | 0x221a | 0x22c0 | 0x22d6..=0x22d8 | 0x22df..=0x22e6 | 0x22ec | 0x22f0..=0x22f3 | 0x22ff => _ = self.core.state.insert(r, v),
            _ => panic!("registro {r:#x} che un lancio non usa"),
        }
    }

    /// Un lancio.
    fn walk(&mut self) {
        self.launches += 1;
        assert_eq!(self.core.fresh, [true; 2], "programmi, costanti e cache di un altro invio");
        let consts: Vec<u32> = self.core.consts.iter().map_while(|c| *c).collect();
        assert!(self.core.consts[consts.len()..].iter().all(|c| c.is_none()), "costanti con un buco");
        self.core.consts.fill(None);
        let (mut text, views) = (std::mem::take(&mut self.core.text), std::mem::take(&mut self.core.views));
        let st = self.core.state.clone();
        let s = |r: u32| *st.get(&r).unwrap_or_else(|| panic!("registro {r:#x} mai scritto"));
        // Le costanti a quattro a quattro: oltre 256 si prendono anche quelle dei vertici. Il programma a
        // quattro istruzioni per volta: da 128 resta in RAM e passa da una cache.
        let (c, units, quads) = (consts.len() as u32 / 4, s(0x22ff), self.k.wave / 16);
        let (both, long) = ((c > 256) as u32, (units >= 128) as u32);
        let len = if long > 0 { 192 } else { units };
        let (width, groups, regs) = (s(0x220a) >> 2 & 0x3ff, s(0x2215), s(0x22e0) >> 10 & 63);
        let own = s(0x2211) & 0xfff;
        let lost = s(0x2212) & 0xfff;
        for (r, v) in [
            // HLSQ: un contesto solo, si calcola, i fili a sedici o a otto; nessun registro per i pixel.
            (0x2200, 1 << 31 | 1 << 28 | both << 27 | 1 << 26 | 1 << 25 | long << 9 | 1 << 8 | quads << 6 | quads << 4),
            (0x2201, 252 << 24 | 252 << 16),
            (0x2202, 31 << 26 | 252 << 18 | 252 << 2),
            (0x2203, 0xfcfc_fcfc),
            (0x2204, 0),
            (0x2205, len << 24 | c),
            (0x2206, 0),
            (0x2207, 0),
            // Tre dimensioni, e si usa la prima: fili di un gruppo, fili in tutto, da dove; gruppi.
            (0x220a, 1 << 22 | 1 << 12 | width << 2 | 3),
            (0x220b, width * groups),
            (0x220c, 0),
            (0x220d, 1),
            (0x220e, 0),
            (0x220f, 1),
            (0x2210, 0),
            (0x2216, 1),
            (0x2217, 1),
            // Dove va ciò che la GPU dice di un gruppo: il posto nel registro zero, il resto fra le costanti.
            (0x2211, lost << 12 | own),
            (0x2212, lost << 12 | lost),
            (0x2214, lost << 12 | lost),
            (0x221a, lost),
            // SP: come sopra, più registri di un filo e niente memoria privata.
            (0x22c0, 1 << 20 | both << 18),
            (0x22e0, len << 24 | 1 << 23 | quads << 21 | quads << 20 | regs << 10 | 1 << 2 | long << 1 | 1),
            (0x22e1, 3 << 20 | (c - 1) << 10 | c),
            (0x22e2, long * 64 << 25),
            (0x22d6, 0),
            (0x22d7, 0),
            (0x22d8, 0),
            (0x22df, 0),
            (0x22e4, 0),
            (0x22e5, 0),
            (0x22e6, 0),
            (0x22ec, 0),
            (0x22f0, 0),
            (0x22f1, 0),
            (0x22f2, 0),
            (0x22f3, 0),
            // RB e GRAS: si calcola, senza passare dalla memoria interna. Due numeri senza nome.
            (0x20c0, 3 << 8 | 1 << 7),
            (0x2072, 0),
            (0xee0, 0),
            (0xf03, 2),
        ] {
            assert_eq!(s(r), v, "registro {r:#x} di un lancio");
        }
        assert!(width > 0 && groups > 0 && (1..=32).contains(&regs) && own % 4 == 0 && lost % 4 == 0 && own != lost);
        if long > 0 {
            assert!(text.is_empty());
            text = (0..8 * units).map(|i| self.load(s(0x22e3) + 4 * i)).collect();
        }
        assert_eq!(text.len() as u32, 8 * units);
        let code = fiber::decode(&text);
        let wave = self.k.wave;
        let waves = width.div_ceil(wave);
        if code.iter().any(|i| i.name == "bar") {
            assert!(waves <= 16 && waves.div_ceil(2) * regs * wave / 8 <= 64, "i fili di un blocco non ci stanno");
        }
        let mut seen = Seen { views, own: [1, 2, 3].map(|i| consts[i]), group: 0, blocks: HashMap::new(), d: self };
        for n in 0..groups {
            // I gruppi vanno in un ordine qualsiasi.
            seen.group = if seen.d.launches % 2 == 0 { n } else { groups - 1 - n };
            let mut args = consts.clone();
            args[lost as usize..][..4].fill(0xbad_bad0);
            args[own as usize..][..4].copy_from_slice(&[seen.group, 0, 0, 0xbad_bad0]);
            let mut every: Vec<Wave> = (0..waves).map(|w| Wave::new(regs as usize, w as usize, wave as usize, (0..wave).filter(|l| w * wave + l < width).fold(0, |m, l| m | 1 << l))).collect();
            let id = seen.group;
            fiber::group(&code, &mut every, &mut Ram { args, far: &mut seen, ulp: 0, fresh: HashMap::new() }, id);
        }
        if let Some(end) = seen.blocks.keys().max() {
            self.shared = end + 4 - consts[1];
        }
    }
}

impl Core {
    /// Niente in corso, a parte la fila.
    fn idle_but_ring(&self) -> bool {
        !(self.busy || self.flush || self.settle || self.lazy) && self.late.is_empty()
    }
}

/// La memoria vista da un gruppo: solo quella che il lancio ha detto di usare.
struct Seen<'a> {
    views: Vec<(u32, u32)>,
    /// Memoria dei blocchi, parola sempre a zero, parola che nessuno legge.
    own: [u32; 3],
    group: u32,
    /// Di chi è ogni parola della memoria dei blocchi.
    blocks: HashMap<u32, u32>,
    d: &'a mut Dev,
}

impl Seen<'_> {
    fn check(&mut self, at: u32) {
        let v = self.views.iter().find(|v| at.wrapping_sub(v.0) < v.1).unwrap_or_else(|| panic!("{at:#x} non è fra le memorie del lancio"));
        assert!(at - v.0 + 4 <= v.1);
        if v.0 == self.own[0] {
            assert_eq!(*self.blocks.entry(at).or_insert(self.group), self.group, "{at:#x} è di un altro blocco");
        }
    }
}

impl Far for Seen<'_> {
    fn load(&mut self, at: u32, atom: bool) -> u32 {
        self.check(at);
        assert!(at != self.own[1] || !atom, "un'atomica sulla parola a zero");
        assert!(at != self.own[2] || atom, "si legge ciò che nessuno deve leggere");
        self.d.load(at)
    }
    fn store(&mut self, at: u32, v: u32, _: bool) {
        self.check(at);
        assert_ne!(at, self.own[1], "si scrive la parola a zero");
        self.d.store(at, v)
    }
}

impl Fake {
    fn new(k: &'static Kind, broken: Option<Broken>) -> Fake {
        Fake(Rc::new(RefCell::new(Dev::new(k, broken))))
    }

    /// A quanti MHz va la GPU.
    fn mhz(&self) -> f32 {
        let d = self.0.borrow();
        d.mhz(d.bank())
    }
}

impl Host for Fake {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.next_multiple_of(4096);
        let mut d = self.0.borrow_mut();
        if let Some(q) = &mut d.quota {
            *q = q.checked_sub(1)?;
        }
        // Un buco prima del prossimo pezzo.
        let bus = d.next;
        d.next = bus.checked_add(len as u32 + PAGE).expect("il tablet finto non ha più indirizzi");
        // SAFETY: misura non nulla; il blocco resta vivo fino a `free`.
        unsafe {
            let at = alloc_zeroed(Layout::from_size_align(len, 4096).ok()?) as usize;
            d.blocks.insert(bus, (at, len as u32));
            Some(Dma::new(at, len, bus as u64))
        }
    }
    fn free(&mut self, own: Dma) {
        let mut d = self.0.borrow_mut();
        let (bus, len) = (own.bus as u32, own.len() as u32);
        assert_eq!(d.blocks.get(&bus), Some(&(own.at(), len)));
        // Nessuno deve più mostrarla alla GPU, né ricordarsela.
        let mine = |e: &u32| *e != 0 && (e & !0xfff).wrapping_sub(bus) < len;
        assert!(!d.seen().iter().any(mine), "RAM resa mentre la GPU la vede");
        assert!(d.held[2].is_some() || !d.units.iter().any(|u| u.tlb.values().any(mine)), "RAM resa mentre la GPU se la ricorda");
        d.blocks.remove(&bus);
        // SAFETY: preso da `dma` con la stessa misura.
        unsafe { dealloc(own.at() as *mut u8, Layout::from_size_align(own.len(), 4096).unwrap()) };
    }
    fn bus(&self, at: usize, len: usize) -> Option<u64> {
        self.0.borrow().blocks.iter().find(|(_, b)| at >= b.0 && at + len <= b.0 + b.1 as usize).map(|(bus, b)| *bus as u64 + (at - b.0) as u64)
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
        if let Some(u) = UNITS.iter().position(|u| at & !0xf_ffff == *u) {
            d.open(&[3], &[3, 4]);
            return d.unit_get(u, at & 0xf_ffff);
        }
        if at & !0x1_ffff == GPU { d.get((at - GPU) / 4) } else { d.chip_get(at) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        let mut d = self.0.borrow_mut();
        if let Some(u) = UNITS.iter().position(|u| at & !0xf_ffff == *u) {
            d.open(&[3], &[3, 4]);
            return d.unit_set(u, at & 0xf_ffff, v);
        }
        if at & !0x1_ffff == GPU { d.set((at - GPU) / 4, v) } else { d.chip_set(at, v) }
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().notes.push(line.to_string())
    }
}

type G = Adreno<'static, Fake, Fake>;

impl banco::Fake for Fake {
    type Gpu = G;
    const KINDS: usize = KINDS.len();
    /// La scheda parte da un reciproco che arrotonda a modo suo.
    const DIV: bool = false;
    const BLOCK: u32 = 128;

    fn new(kind: usize) -> Fake {
        Fake::new(&KINDS[kind], None)
    }

    fn power(&self, lines: &'static Lines) -> Result<G, Error> {
        let px = self.lend((PITCH as usize * HIGH as usize + 4096) / 4);
        px.fill(7);
        // Lo schermo comincia in mezzo a una pagina, e finisce poco dopo l'inizio di un'altra.
        let screen = Some(Frame { at: self.bus(px.as_ptr() as usize, 4).unwrap() + 2816, pitch: PITCH, w: WIDE, h: HIGH });
        let wave = self.0.borrow().k.wave;
        self.0.borrow_mut().px = px;
        let g = G::new(self.clone(), self.clone(), lines, Card { screen, wave, firmware: &firmware })?;
        assert_eq!((g.info().units, g.info().local, g.info().tick_ps), (4, 0, 7813));
        Ok(g)
    }

    fn name(&self) -> &'static str {
        "Adreno 320"
    }

    fn lend(&self, words: usize) -> &'static mut [u32] {
        let d = self.clone().dma(4 * words).unwrap();
        // SAFETY: appena presa, resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(d.at() as *mut u32, words) }
    }

    fn pixels(&self) -> Vec<u32> {
        self.0.borrow().px[(2816 - 256) / 4..][..PITCH as usize / 4 * HIGH as usize + 128].to_vec()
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
        let d = self.0.borrow();
        (d.blocks.len(), d.seen().len())
    }

    fn silent(&self) -> bool {
        self.0.borrow().held[..3].iter().all(|h| h.is_some())
    }

    fn notes(&self) -> Vec<String> {
        self.0.borrow().notes.clone()
    }

    fn restarts(&self) -> u32 {
        self.0.borrow().starts - 1
    }

    fn busy(&self) {
        assert!(self.0.borrow().laps > 2)
    }

    fn group(&self, bytes: u32) {
        assert_eq!(self.0.borrow().shared, bytes)
    }
}

/// Ciò che non va si dice, e si rinuncia senza toccare registri che fermerebbero tutto.
#[test]
fn tablet_rotti() {
    for k in &KINDS {
        let clocks = (0..5).map(|i| (Broken::Clock(i), "un orologio non parte")).chain((!k.pll).then_some((Broken::Source, "un orologio non parte")));
        let units = (0..2).map(|u| (Broken::Unit(u), "la protezione della memoria non risponde"));
        for (what, says) in clocks.chain(units).chain([(Broken::Reader, "ferma all'invio 0")]) {
            let f = Fake::new(k, Some(what));
            assert_eq!(banco::Fake::power(&f, lines()).err(), Some(Error::Lost), "{what:?}");
            let d = f.0.borrow();
            assert!(d.notes[0].starts_with(says), "{what:?}: {:?}", d.notes);
            assert!((d.starts == 0 || !d.core.runs()) && d.launches == 0 && d.now < 1_000_000);
        }
        // Si rompe dopo, e la GPU che si ferma non riparte più.
        for what in (0..5).map(Broken::Clock).chain((0..2).map(Broken::Unit)).chain([Broken::Reader]) {
            let (f, lines) = (Fake::new(k, None), lines());
            let mut g = banco::Fake::power(&f, lines).unwrap();
            let (m, p) = (g.alloc(4096, Heap::Local).unwrap(), lines.next(0));
            banco::Fake::fuse(&f, 1);
            g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: 1 }], &[], p).unwrap();
            while !f.0.borrow().hung {
                g.poll().unwrap();
            }
            f.0.borrow_mut().broken = Some(what);
            assert_eq!(until(&mut g, lines, p), [Error::Lost], "{what:?}");
            g.free(m).unwrap();
        }
        // La porta sulla RAM non si chiude: si dice, e si riparte lo stesso.
        let (f, lines) = (Fake::new(k, Some(Broken::Door)), lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let (m, p) = (g.alloc(4096, Heap::Local).unwrap(), lines.next(0));
        banco::Fake::fuse(&f, 1);
        g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: 1 }], &[], p).unwrap();
        assert_eq!(until(&mut g, lines, p), [Error::Program(haiku_gpu::Error::Budget)]);
        assert!(f.0.borrow().notes.iter().any(|n| n == "la porta sulla RAM non si chiude"));
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
    }
    // Senza i microcodici giusti non si comincia nemmeno.
    let short = |name: &str| firmware(name).map(|f| &f[4..]);
    let half = |name: &str| firmware(name).filter(|_| name == "a300_pm4.fw");
    let long = |name: &str| firmware(name).map(|f| &*[f, &[0; 4]].concat().leak());
    for firmware in [&short as &dyn Fn(&str) -> _, &half, &long] {
        let f = Fake::new(&KINDS[0], None);
        assert_eq!(G::new(f.clone(), f.clone(), lines(), Card { screen: None, wave: 16, firmware }).err(), Some(Error::Unsupported));
        let d = f.0.borrow();
        assert_eq!(d.notes, ["microcodice mancante o rovinato"]);
        assert!(d.blocks.is_empty() && CHIP.iter().zip(KINDS[0].chip).all(|(r, v)| d.chip[&r.0] == v));
    }
}

/// Chi non vuole aspettare una GPU che non finisce la lascia, e un altro driver ricomincia da lì.
#[test]
fn lasciata() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k, None), lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let m = g.alloc(4096, Heap::Local).unwrap();
        banco::Fake::fuse(&f, 1);
        g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: 1 }], &[], lines.next(0)).unwrap();
        while !f.0.borrow().hung {
            g.poll().unwrap();
        }
        g.off();
        assert!(banco::Fake::silent(&f));
        let mut g = banco::Fake::power(&f, lines).unwrap();
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
    }
}

/// Senza lavoro va piano, e torna a correre appena ne arriva. L'orologio ha 64 bit.
#[test]
fn riposo() {
    for k in &KINDS {
        let (f, lines) = (Fake::new(k, None), lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let m = g.alloc(4096, Heap::Local).unwrap();
        for _ in 0..3 {
            let p = lines.next(0);
            g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: 1 }], &[], p).unwrap();
            assert_eq!(f.mhz(), 128.0);
            assert_eq!(until(&mut g, lines, p), []);
            g.poll().unwrap();
            assert_eq!(f.mhz(), 128.0);
            banco::Fake::sleep(&f, 150_000);
            g.poll().unwrap();
            assert_eq!(f.mhz(), 27.0);
        }
        f.0.borrow_mut().core.ticks = 7 << 32;
        run(&mut g, lines, &[Cmd::Timestamp { dst: Span { mem: m, off: 40, len: 8 } }]);
        assert_eq!(words(&mut g, lines, m, 13)[9..], [1, words(&mut g, lines, m, 11)[10], 7, 1]);
    }
}

/// Quando la GPU non ha più indirizzi non si prende niente, e si usa fino all'ultimo.
#[test]
fn finestra_piena() {
    for k in &KINDS[..2] {
        let (f, lines) = (Fake::new(k, None), lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let mut p = Program::<64>::new();
        haiku_gpu::kernels::copy(&mut p);
        let mut size = 256 << 20;
        let mut last = None;
        while size >= 4096 {
            match g.alloc(size, Heap::Shared) {
                Ok(m) => last = Some((m, size)),
                Err(e) => {
                    assert_eq!(e, Error::NoSpace);
                    size /= 2;
                }
            }
        }
        let before = banco::Fake::held(&f);
        assert_eq!(g.pipeline(p.code().unwrap()).err(), Some(Error::NoSpace));
        assert_eq!(banco::Fake::held(&f), before);
        let (m, size) = last.unwrap();
        run(&mut g, lines, &[Cmd::Fill { dst: all(m, size as usize / 4), value: 3 }]);
        assert_eq!(words(&mut g, lines, m, 1024), [3; 1024]);
        g.free(m).unwrap();
        g.pipeline(p.code().unwrap()).unwrap();
    }
}

/// Un programma con otto memorie, un'opera ogni volta diversa per `n` volte, e `n` costanti.
fn long(n: u32, fixed: bool) -> Box<Program<8192>> {
    let mut p = Box::new(Program::<8192>::new());
    let (g, two) = (p.gid(), p.konst(2));
    let (at, mut v) = (p.shl(g, two), g);
    for b in 0..7 {
        let w = p.load(b, at);
        v = p.xor(v, w);
    }
    for i in 0..n {
        let c = if fixed { p.konst(0x1000_0000 + i) } else { at };
        v = if i % 2 == 0 { p.xor(v, c) } else { p.add(v, c) };
    }
    p.store(7, at, v);
    p
}

/// Programmi e costanti che non ci stanno più nella memoria della GPU, e lanci in più pezzi.
#[test]
fn lanci_grandi() {
    for (i, k) in KINDS.iter().enumerate() {
        let (f, lines) = (Fake::new(k, None), lines());
        let g = &mut banco::Fake::power(&f, lines).unwrap();
        let input: Vec<Vec<u32>> = (0..7u32).map(|b| (0..128).map(|i| (b * 128 + i).wrapping_mul(0x9e37_79b9)).collect()).collect();
        let check = |g: &mut G, p: &Program<8192>| {
            let mut want: Vec<Vec<u32>> = input.iter().cloned().chain([vec![0; 128]]).collect();
            let mems: Vec<_> = want.iter().map(|v| load(g, lines, Heap::Shared, v)).collect();
            cpu::run(p, &[], &mut want.iter_mut().map(|v| &mut v[..]).collect::<Vec<_>>(), 128).unwrap();
            let (pipe, bufs) = (g.pipeline(p.code().unwrap()).unwrap(), mems.iter().map(|m| all(*m, 128)).collect::<Vec<_>>());
            run(g, lines, &[Cmd::Dispatch { pipe, params: &[], bufs: &bufs, first: 0, threads: 128 }]);
            assert!(mems.iter().zip(&want).all(|(m, v)| words(g, lines, *m, 128) == *v));
            g.drop_pipeline(pipe).unwrap();
            mems.into_iter().for_each(|m| g.free(m).unwrap());
        };
        // Quante volte quattro istruzioni: fino a 127 stanno nella GPU.
        let units = |n: u32| ir3::emit(long(n, false).code().unwrap(), k.wave).unwrap().code.len() / 8;
        let edge = (0..).find(|n| units(*n) == 126).unwrap();
        (edge..).take_while(|n| units(*n) < 131).for_each(|n| check(g, &long(n, false)));
        // Quante volte quattro costanti: fino a 256 bastano quelle dei calcoli, e 2048 parole è il massimo.
        let vecs = |n: u32| {
            let own = f.0.borrow().k.wave; // la misura non dipende dai fili
            ir3::emit(long(n, true).code().unwrap(), own).unwrap().consts(0, [0; 3], &[], 128, &[(0, 0); 8]).len() / 4
        };
        let edge = (900..).find(|n| vecs(*n) == 255).unwrap();
        for n in [edge, edge + 4, edge + 8, 1500, 2048 - 12 - 1 - 16] {
            check(g, &long(n, true));
        }
        // Blocchi con 32 KB di memoria: una megabyte ne tiene trentadue, e gli altri aspettano.
        let mut p = Program::<64>::new();
        (p.block, p.group) = (64, 8192);
        let (l, b, g0, two, n) = (p.lid(), p.group(), p.gid(), p.konst(2), p.konst(127));
        let far = p.mul(l, n);
        let far = p.shl(far, two);
        let v = p.mad(b, n, l);
        p.gstore(far, v);
        p.barrier();
        let v = p.gload(far);
        let at = p.shl(g0, two);
        p.store(0, at, v);
        let (threads, first) = (64 * (70 + i as u32), 64 * 5);
        let m = g.alloc(4 * (first + threads) as u64, Heap::Local).unwrap();
        let (pipe, before) = (g.pipeline(p.code().unwrap()).unwrap(), f.0.borrow().launches);
        run(g, lines, &[Cmd::Dispatch { pipe, params: &[], bufs: &[all(m, (first + threads) as usize)], first, threads }]);
        assert_eq!(f.0.borrow().launches - before, 3);
        let mut want = vec![0; (first + threads) as usize];
        cpu::run(&p, &[], &mut [&mut want], first + threads).unwrap();
        want[..first as usize].fill(0);
        assert_eq!(words(g, lines, m, want.len()), want);
        // Più comandi di quanti ne stanno in uno slot: non parte niente, e poi si va avanti.
        let fill = |value| Cmd::Fill { dst: all(m, 64), value };
        assert_eq!(g.submit(0, &(0..400).map(fill).collect::<Vec<_>>(), &[], lines.next(0)), Err(Error::NoSpace));
        run(g, lines, &(0..100).map(fill).collect::<Vec<_>>());
        assert_eq!(words(g, lines, m, 64), [99; 64]);
    }
}
