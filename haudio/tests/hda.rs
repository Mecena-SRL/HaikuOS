//! Il driver Intel HDA contro un controller finto con un codec come quello delle schede madri da
//! tavolo (Realtek ALC892): cinque uscite, microfoni, linea, digitale, un miscelatore di ascolto. Poi coi codec
//! dei MacBook Pro del 2012-2013, com'è scritto nelle copie dei loro registri che girano fra chi usa Linux.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Kind, Mem};
use haudio::hda::Hda;

const LINK: &[u8] = &[0x0C, 0x0D, 0x0E, 0x0F, 0x26];
const INS: &[u8] = &[0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x14, 0x15, 0x16, 0x17];
/// Presa: uscita con cuffie, ingresso, presenza, alimentazione del microfono all'80%.
const JACK: u32 = 0x1_133E;

/// nid, tipo e capacità, ingressi, presa, uso scritto dal BIOS.
type Node = (u8, u32, &'static [u8], u32, u32);

const ALC892: &[Node] = &[
    (0x02, 0x0000_041D, &[], 0, 0),
    (0x03, 0x0000_041D, &[], 0, 0),
    (0x04, 0x0000_041D, &[], 0, 0),
    (0x05, 0x0000_041D, &[], 0, 0),
    (0x06, 0x0000_0611, &[], 0, 0),
    (0x08, 0x0010_051B, &[0x23], 0, 0),
    (0x09, 0x0010_051B, &[0x22], 0, 0),
    (0x0B, 0x0020_010B, INS, 0, 0),
    (0x0C, 0x0020_010B, &[0x02, 0x0B], 0, 0),
    (0x0D, 0x0020_010B, &[0x03, 0x0B], 0, 0),
    (0x0E, 0x0020_010B, &[0x04, 0x0B], 0, 0),
    (0x0F, 0x0020_010B, &[0x05, 0x0B], 0, 0),
    (0x14, 0x0040_058D, LINK, JACK, 0x0101_4010), // verde dietro
    (0x15, 0x0040_058D, LINK, JACK, 0x0101_1012), // nera: dietro
    (0x16, 0x0040_058D, LINK, JACK, 0x0101_6011), // arancio: centro e bassi
    (0x17, 0x0040_058D, LINK, JACK, 0x4111_11F0), // non montata
    (0x18, 0x0040_058F, &[], JACK, 0x01A1_9030),  // microfono
    (0x19, 0x0040_058F, &[], JACK, 0x02A1_9040),  // microfono davanti
    (0x1A, 0x0040_058F, &[], JACK, 0x0181_303F),  // linea
    (0x1B, 0x0040_058F, LINK, JACK, 0x0221_4020), // cuffie davanti
    (0x1C, 0x0040_0481, &[], 0x24, 0x4111_11F0),
    (0x1D, 0x0040_0400, &[], 0x20, 0x4005_E601),
    (0x1E, 0x0040_0781, &[0x06], 0x10, 0x0145_1130), // ottica
    (0x22, 0x0020_010B, INS, 0, 0),
    (0x23, 0x0020_010B, INS, 0, 0),
    (0x25, 0x0000_041D, &[], 0, 0),
    (0x26, 0x0020_010B, &[0x25, 0x0B], 0, 0),
];

/// Cirrus CS4206: MacBook Pro 10,1 (e il 13" 10,2, inizio 2013). Altoparlanti su due convertitori, un filo del codec
/// per ogni amplificatore, microfono digitale.
const CS4206: &[Node] = &[
    (0x02, 0x000D_041D, &[], 0, 0),
    (0x03, 0x000D_041D, &[], 0, 0),
    (0x04, 0x000D_041D, &[], 0, 0),
    (0x05, 0x0018_051B, &[0x0C, 0x12], 0, 0),
    (0x06, 0x0018_051B, &[0x0D, 0x0E], 0, 0),
    (0x07, 0x0018_0791, &[0x0F], 0, 0),
    (0x08, 0x0004_0611, &[], 0, 0),
    (0x09, 0x0041_0581, &[0x02], 0x1C, 0x002B_4020),
    (0x0A, 0x0041_0581, &[0x03], 0x54, 0x9010_0112),
    (0x0B, 0x0041_0101, &[0x04], 0x50, 0x9010_0110),
    (0x0C, 0x0041_048B, &[], 0x24, 0x4000_00F0),
    (0x0D, 0x0041_048B, &[], 0x1764, 0x4000_00F0),
    (0x0E, 0x0041_000B, &[], 0x20, 0x90A6_0100),
    (0x0F, 0x0041_0681, &[], 0x24, 0x4000_00F0),
    (0x10, 0x0041_0301, &[0x08], 0x10, 0x004B_E030),
    (0x11, 0x00F0_0040, &[], 0, 0),
    (0x12, 0x0041_000B, &[], 0x20, 0x4000_00F0),
    (0x13, 0x0070_0000, &[], 0, 0),
    (0x14, 0x0004_0611, &[], 0, 0),
    (0x15, 0x0041_0301, &[0x14], 0x10, 0x4000_00F0),
];

/// Cirrus CS4208: MacBook Pro 11,2 (e il 13" 11,1, fine 2013).
const CS4208: &[Node] = &[
    (0x02, 0x000D_043D, &[], 0, 0),
    (0x03, 0x000D_043D, &[], 0, 0),
    (0x04, 0x000D_043D, &[], 0, 0),
    (0x05, 0x000D_043D, &[], 0, 0),
    (0x06, 0x0018_051B, &[0x15, 0x17, 0x19], 0, 0),
    (0x07, 0x0018_051B, &[0x16, 0x18, 0x1A], 0, 0),
    (0x08, 0x0018_051B, &[0x1B], 0, 0),
    (0x09, 0x0018_051B, &[0x1C], 0, 0),
    (0x0A, 0x0004_6631, &[], 0, 0),
    (0x0B, 0x0004_6631, &[], 0, 0),
    (0x0C, 0x0013_6711, &[0x1F], 0, 0),
    (0x0D, 0x0013_6711, &[0x20], 0, 0),
    (0x0E, 0x0004_0631, &[], 0, 0),
    (0x0F, 0x001B_0791, &[0x22], 0, 0),
    (0x10, 0x0040_058D, &[0x02], 0x1C, 0x002B_4020),
    (0x11, 0x0040_0581, &[0x02], 0x54, 0x4000_00F0),
    (0x12, 0x0040_0501, &[0x03], 0x50, 0x9010_0110),
    (0x13, 0x0040_0501, &[0x04], 0x50, 0x9010_0112),
    (0x14, 0x0040_0501, &[0x05], 0x50, 0x4000_00F0),
    (0x15, 0x0040_040B, &[], 0x1720, 0x4000_00F0),
    (0x16, 0x0040_040B, &[], 0x1720, 0x4000_00F0),
    (0x17, 0x0040_048B, &[], 0x24, 0x4000_00F0),
    (0x18, 0x0040_048A, &[], 0x1724, 0x00AB_9040),
    (0x19, 0x0040_000B, &[], 0x20, 0x4000_00F0),
    (0x1A, 0x0040_000B, &[], 0x20, 0x4000_00F0),
    (0x1B, 0x0040_000B, &[], 0x20, 0x4000_00F0),
    (0x1C, 0x0040_000B, &[], 0x20, 0x90A6_0100),
    (0x1D, 0x0040_6301, &[0x0A], 0x10, 0x4000_00F0),
    (0x1E, 0x0040_6301, &[0x0B], 0x10, 0x4000_00F0),
    (0x1F, 0x0040_6201, &[], 0x20, 0x4000_00F0),
    (0x20, 0x0040_6201, &[], 0x20, 0x4000_00F0),
    (0x21, 0x0040_0381, &[0x0E], 0x14, 0x004B_E030),
    (0x22, 0x0040_0281, &[], 0x24, 0x4000_00F0),
    (0x23, 0x0070_0200, &[], 0, 0),
    (0x24, 0x00F0_E2C1, &[], 0, 0),
];

/// Le stesse prese appena uscite dalla fabbrica del codec, come su un Mac il cui firmware non le ha scritte.
const RAW4206: &[(u8, u32)] = &[(0x0A, 0x0101_40F0), (0x0B, 0x9017_00F0), (0x12, 0xB7D6_003E)];
const RAW4208: &[(u8, u32)] = &[
    (0x10, 0x032B_401F), (0x11, 0x9017_0010), (0x12, 0x9017_0011), (0x13, 0x9017_0012), (0x14, 0x9017_0014), (0x15, 0xB7A7_0031), (0x16, 0xB7A7_0051),
    (0x17, 0x038B_3037), (0x18, 0x03AB_4057), (0x19, 0xB7A6_003E), (0x1A, 0xB7A6_005E), (0x1B, 0xB7A6_0070), (0x1C, 0xB7A6_0090), (0x21, 0x034B_40F0),
];

/// Un Mac: numero del codec e del computer, elementi, prese diverse da quelle in elenco, e i fili dell'amplificatore
/// delle cuffie e degli altoparlanti.
#[derive(Clone, Copy)]
struct Apple {
    id: u32,
    board: u32,
    nodes: &'static [Node],
    raw: &'static [(u8, u32)],
    wires: [u32; 2],
}

const EARLY2013: Apple = Apple { id: 0x1013_4206, board: 0x106B_2800, nodes: CS4206, raw: &[], wires: [2, 8] };
const LATE2013: Apple = Apple { id: 0x1013_4208, board: 0x106B_5D00, nodes: CS4208, raw: &[], wires: [0, 1] };

#[derive(Default)]
struct Model {
    apple: Option<Apple>,
    /// Registri propri del codec: (elemento, numero) → valore.
    own: HashMap<(u8, u32), u32>,
    now: u64,
    regs: HashMap<usize, u32>,
    /// Ultimo valore di ogni comando: (nid, comando) → dato; per i volumi la chiave ha lato e ingresso.
    set: HashMap<(u8, u32), u32>,
    pages: Vec<Vec<u64>>,
    rp: usize,
    plugged: Vec<u8>,
    started: HashMap<usize, u64>,
}

impl Model {
    fn r(&self, o: usize) -> u32 {
        *self.regs.get(&o).unwrap_or(&0)
    }
    /// Le risposte di un Mac dove sono diverse.
    fn apple(&mut self, a: Apple, nid: u8, v: u32) -> Option<u32> {
        let node = a.nodes.iter().find(|w| w.0 == nid);
        let (pin, input) = (node.is_some_and(|w| w.1 >> 20 & 15 == 4), node.is_some_and(|w| w.1 >> 20 & 15 == 1));
        Some(match (v >> 8, v & 0xFF) {
            (0xF00, 0) if nid == 0 => a.id,
            (0xF00, 4) if nid == 1 => 0x0002_0000 | a.nodes.len() as u32,
            // Il CS4208 non ha capacità comuni: ognuno dice le sue.
            (0xF00, 0xA | 0xD | 0x12) if nid == 1 => 0,
            (0xF00, 0xA) => if input { 0x001E_01F5 } else { 0x001E_07F0 },
            (0xF00, 0xD) => if input { 0x8003_3F33 } else { 0x0027_0200 },
            (0xF00, 0x12) => if pin { 0x8003_4242 } else { 0x8001_7F73 },
            (0xF1C, _) if a.raw.iter().any(|r| r.0 == nid) => a.raw.iter().find(|r| r.0 == nid)?.1,
            (0xF20, _) if nid == 1 => a.board,
            // I registri propri: prima il numero, poi il valore, e solo se l'elaborazione è accesa.
            (hi, _) if hi >> 8 == 5 => {
                self.set.insert((nid, 5), v & 0xFFFF);
                0
            }
            (hi, _) if hi >> 8 == 4 => {
                assert_eq!(self.set.get(&(nid, 0x703)), Some(&1), "registro scritto a elaborazione spenta");
                self.own.insert((nid, self.set[&(nid, 5)]), v & 0xFFFF);
                0
            }
            _ => return None,
        })
    }
    /// Quali prese si sentono davvero: il convertitore riceve un flusso che gira, tutta la strada è accesa e non muta,
    /// e l'amplificatore del Mac ha corrente.
    fn heard(&self) -> Vec<u8> {
        let a = self.apple.unwrap();
        let get = |nid, k| self.set.get(&(nid, k)).copied().unwrap_or(0);
        let wire = |w: u32| w == 0 || [0x715, 0x716, 0x717].iter().all(|k| get(1, *k) & w == w);
        let sounds = |w: &&Node| {
            let (pin, dac) = (w.0, w.2[0]);
            let tag = get(dac, 0x706) >> 4;
            let run = self.started.keys().any(|sd| self.r(sd + 2) >> 4 == tag);
            let open = |nid: u8, caps: u32| caps & 4 == 0 || self.set.get(&(nid, 0x30F0)).is_some_and(|g| g & 0x80 == 0);
            let dac_caps = a.nodes.iter().find(|x| x.0 == dac).unwrap().1;
            let amp = wire(a.wires[(w.4 >> 20 & 15 == 1) as usize]);
            tag != 0 && run && get(dac, 0x706) & 15 == 0 && open(dac, dac_caps) && open(pin, w.1) && get(pin, 0x707) & 0x40 != 0 && amp
        };
        a.nodes.iter().filter(|w| w.1 >> 20 & 15 == 4 && w.1 & 0x200 == 0 && !w.2.is_empty()).filter(sounds).map(|w| w.0).collect()
    }
    fn answer(&mut self, v: u32) -> u32 {
        let (nid, v) = ((v >> 20 & 0x7F) as u8, v & 0xF_FFFF);
        if let Some(r) = self.apple.and_then(|a| self.apple(a, nid, v)) {
            return r;
        }
        let w = self.apple.map_or(ALC892, |a| a.nodes).iter().find(|w| w.0 == nid);
        match (v >> 8, v & 0xFF) {
            (0xF00, p) => match (nid, p) {
                (0, 0) => 0x10EC_0892,
                (0, 4) => 0x0001_0001,
                (1, 5) => 1,
                (1, 4) => 0x0002_0025,
                (1, 0xA) => 0x000E_0560,
                (1, 0xD) => 0x8000_0000,
                (1, 0x12) => 0x0002_5757,
                (_, 9) => w.map_or(0x00F0_0000, |w| w.1),
                (_, 0xC) => w.map_or(0, |w| w.3),
                (_, 0xE) => w.map_or(0, |w| w.2.len() as u32),
                (_, 0xD) => 0x8003_1F17,
                (_, 0x12) => 0x0002_5757,
                _ => 0,
            },
            (0xF02, i) => w.map_or(0, |w| w.2.iter().skip(i as usize).take(4).enumerate().map(|(k, n)| (*n as u32) << (8 * k)).sum()),
            (0xF1C, _) => w.map_or(0, |w| w.4),
            (0xF09, _) => (self.plugged.contains(&nid) as u32) << 31,
            (0xF05, _) => 0,
            (hi, d) if hi >> 8 == 7 => {
                self.set.insert((nid, hi), d);
                0
            }
            (hi, _) if hi >> 8 == 3 => {
                for side in [15, 14].into_iter().filter(|s| v >> s & 1 != 0) {
                    self.set.insert((nid, 0x3000 | side << 4 | v >> 8 & 15), v & 0xFF);
                }
                0
            }
            (hi, _) if hi >> 8 == 2 => {
                self.set.insert((nid, 2), v & 0xFFFF);
                0
            }
            _ => 0,
        }
    }
    /// Byte passati di un flusso, a scatti di 64.
    fn moved(&self, sd: usize) -> u64 {
        let f = self.r(sd + 0x12);
        let hz = if f >> 14 & 1 != 0 { 44_100 } else { 48_000 } * ((f as u64 >> 11 & 7) + 1) / ((f as u64 >> 8 & 7) + 1);
        let frame = ((f as u64 & 15) + 1) * if f >> 4 & 7 == 1 { 2 } else { 4 };
        self.started.get(&sd).map_or(0, |t| (self.now - t) * hz / 1_000_000 * frame / 64 * 64)
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);

impl Bus for Fake {
    fn read(&self, off: usize, _: u8) -> u32 {
        let mut m = self.0.lock().unwrap();
        m.now += 1;
        match off {
            0 => 0x4401,
            3 => 1,
            0x0E => 1,
            0x58 => m.rp as u32,
            o if o >= 0x80 && o % 0x20 == 4 => (m.moved(o - 4) % m.r(o + 4).max(1) as u64) as u32,
            o if o >= 0x80 && o % 0x20 == 0x10 => 0xBF,
            o => m.r(o),
        }
    }
    fn write(&self, off: usize, _: u8, v: u32) {
        let mut m = self.0.lock().unwrap();
        m.regs.insert(off, v);
        if off == 0x48 && v != 0 {
            // SAFETY: gli anelli stanno nella pagina data da `dma`.
            let base = m.r(0x40) as usize | (m.r(0x44) as usize) << 32;
            let cmd = unsafe { ((base + 4 * v as usize) as *const u32).read_volatile() };
            let a = m.answer(cmd);
            m.rp = (m.rp + 1) % 256;
            unsafe { ((base + 2048 + 8 * m.rp) as *mut [u32; 2]).write_volatile([a, 0]) };
        }
        if off >= 0x80 && off.is_multiple_of(0x20) {
            if v & 2 != 0 {
                let now = m.now;
                m.started.insert(off, now);
            } else {
                m.started.remove(&off);
            }
        }
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let mut m = self.0.lock().unwrap();
        m.pages.push(vec![0; bytes / 8 + 16]);
        let at = (m.pages.last().unwrap().as_ptr() as usize).next_multiple_of(128);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn free(&mut self, _: Mem) {}
    fn now_us(&self) -> u64 {
        let mut m = self.0.lock().unwrap();
        m.now += 1;
        m.now
    }
}

fn card(plugged: &[u8]) -> (Fake, Hda) {
    build(None, plugged)
}

fn build(apple: Option<Apple>, plugged: &[u8]) -> (Fake, Hda) {
    let f = Fake(Arc::default());
    (f.0.lock().unwrap().plugged, f.0.lock().unwrap().apple) = (plugged.to_vec(), apple);
    let h = Hda::new(Box::new(f.clone())).expect("codec");
    (f, h)
}

#[test]
fn riconosce_le_prese_di_una_scheda_madre() {
    let (_, h) = card(&[0x14, 0x1B]);
    assert_eq!(h.name(), "Realtek ALC892");
    let got: Vec<_> = h.ports().iter().map(|p| (p.input, p.kind, p.ch, p.plugged)).collect();
    assert_eq!(
        got,
        [
            // Nera e arancio sono vuote: due canali soli.
            (false, Kind::Line, 0b10, true),
            (false, Kind::Headphones, 0b10, true),
            (false, Kind::Digital, 0b10, true),
            (true, Kind::Line, 0b10, false),
            (true, Kind::Mic, 0b10, false),
            (true, Kind::Mic, 0b10, false),
        ]
    );
}

/// Un film a sei canali va solo dove ci sono casse, e ognuno al suo posto.
#[test]
fn casse_collegate() {
    let film = Config::new(192_000, 6, Fmt::F32);
    // Quali prese, quanti canali escono, e che canali prendono i convertitori di verde, arancio e nera.
    for (plugged, ch, tags) in [
        (&[0x14u8][..], 2, [0x10, 0, 0]),
        (&[0x14, 0x15], 4, [0x10, 0, 0x12]),
        (&[0x14, 0x16], 2, [0x10, 0, 0]),
        (&[0x14, 0x15, 0x16], 6, [0x10, 0x12, 0x14]),
    ] {
        let (f, mut h) = card(plugged);
        let c = h.ports()[0].fit(film).unwrap();
        assert_eq!(c, Config::new(192_000, ch, Fmt::S32), "{plugged:x?}");
        h.open(0, c).unwrap();
        let m = f.0.lock().unwrap();
        assert_eq!([2, 3, 4].map(|n| m.set[&(n, 0x706)]), tags, "{plugged:x?}");
    }
    // Un suono a quattro canali non prende il centro per il dietro.
    assert_eq!(card(&[0x14, 0x15, 0x16]).1.ports()[0].fit(Config { ch: 4, ..film }).unwrap().ch, 6);
}

#[test]
fn accende_tutta_la_strada_e_solo_quella() {
    let (f, mut h) = card(&[0x14, 0x15, 0x16]);
    let port = &h.ports()[0];
    let c = port.fit(Config::new(96_000, 6, Fmt::S24)).unwrap();
    h.open(0, c).unwrap();
    let m = f.0.lock().unwrap();
    let get = |nid, k| m.set.get(&(nid, k)).copied();
    // Davanti, centro e dietro su tre convertitori dello stesso flusso, due canali ciascuno.
    assert_eq!([get(2, 0x706), get(3, 0x706), get(4, 0x706)], [Some(0x10), Some(0x12), Some(0x14)]);
    // 96 kHz = 48 × 2, 24 bit, 6 canali.
    assert_eq!(get(2, 2), Some(1 << 11 | 3 << 4 | 5));
    for (pin, sel, mix) in [(0x14, 0, 0x0C), (0x16, 1, 0x0D), (0x15, 2, 0x0E)] {
        assert_eq!((get(pin, 0x701), get(pin, 0x707), get(pin, 0x70C)), (Some(sel), Some(0x40), Some(2)), "presa {pin:x}");
        // Il convertitore passa, l'ascolto degli ingressi no.
        let (on, off) = (get(mix, 0x30E0).unwrap(), get(mix, 0x30E1).unwrap());
        assert!(on & 0x80 == 0 && off & 0x80 != 0, "miscelatore {mix:x}");
    }
    drop(m);
    // Le cuffie vanno da sole su un quarto convertitore.
    h.open(1, h.ports()[1].fit(Config::new(44_100, 2, Fmt::S16)).unwrap()).unwrap();
    let m = f.0.lock().unwrap();
    assert_eq!((m.set[&(5, 0x706)], m.set[&(5, 2)], m.set[&(0x1B, 0x707)]), (0x20, 1 << 14 | 1 << 4 | 1, 0xC0));
}

#[test]
fn registra_dal_microfono() {
    let (f, mut h) = card(&[0x18]);
    let i = h.ports().iter().position(|p| p.kind == Kind::Mic && p.plugged).unwrap();
    h.open(i, h.ports()[i].fit(Config::new(48_000, 1, Fmt::S16)).unwrap()).unwrap();
    let m = f.0.lock().unwrap();
    // Alimentato, e nel miscelatore davanti all'ingresso passa solo lui.
    assert_eq!(m.set[&(0x18, 0x707)], 0x24);
    let mix = [0x22u8, 0x23].into_iter().find(|n| m.set.contains_key(&(*n, 0x30E0))).unwrap();
    let on: Vec<u32> = (0..10).filter(|i| m.set[&(mix, 0x30E0 | i)] & 0x80 == 0).collect();
    assert_eq!(on, [0]);
}

#[test]
fn passa_la_prova_dei_driver() {
    let (f, mut h) = card(&[]);
    let clock = || f.now_us();
    for port in 0..h.ports().len() {
        let r = haudio::conform::run(&mut h, port, 20, &clock).unwrap();
        assert!(r.tried >= 4 && r.ppm < 10_000, "{r:?}");
    }
    assert!(!h.poll());
    // Cuffie collegate: una presa per volta, se ne accorge entro un giro di prese.
    f.0.lock().unwrap().plugged = vec![0x1B];
    let seen = (0..10).any(|_| {
        f.0.lock().unwrap().now += 100_000;
        h.poll()
    });
    assert!(seen && h.ports()[1].plugged);
}

const MACS: [Apple; 4] = [EARLY2013, Apple { raw: RAW4206, ..EARLY2013 }, LATE2013, Apple { raw: RAW4208, ..LATE2013 }];

/// Altoparlanti, cuffie, ottica e microfoni, anche quando le prese non le ha scritte nessuno.
#[test]
fn riconosce_i_macbook_pro_del_2013() {
    for m in MACS {
        let (_, h) = build(Some(m), &[]);
        let late = m.id == LATE2013.id;
        assert_eq!(h.name(), if late { "Cirrus Logic CS4208" } else { "Cirrus Logic CS4206" });
        let got: Vec<_> = h.ports().iter().map(|p| (p.input, p.kind, p.ch, p.plugged)).collect();
        let mut want = vec![(false, Kind::Speaker, 0b10, true), (false, Kind::Headphones, 0b10, false), (false, Kind::Digital, 0b10, !late), (true, Kind::Mic, 0b10, true)];
        if late {
            want.push((true, Kind::Mic, 0b10, false)); // quello degli auricolari
        }
        assert_eq!(got, want, "{:x}", m.id);
    }
}

/// Tutti gli altoparlanti o le cuffie, mai insieme, anche dopo la sospensione; da chiuso non resta acceso niente.
#[test]
fn accende_gli_amplificatori_dei_mac() {
    for m in MACS {
        let (f, mut h) = build(Some(m), &[]);
        let (speakers, phones) = if m.id == LATE2013.id { (vec![0x12, 0x13], vec![0x10]) } else { (vec![0x0A, 0x0B], vec![0x09]) };
        let heard = || f.0.lock().unwrap().heard();
        let c = h.ports()[0].fit(Config::new(48_000, 2, Fmt::F32)).unwrap();
        for _ in 0..2 {
            h.open(0, c).unwrap();
            assert_eq!(heard(), speakers, "{:x}", m.id);
            h.open(1, c).unwrap();
            h.close(0);
            assert_eq!(heard(), phones, "{:x}", m.id);
            h.close(1);
            assert_eq!((heard(), f.0.lock().unwrap().set[&(1, 0x715)]), (vec![], 0), "{:x}", m.id);
            // Dorme: il codec dimentica tutto.
            let mut m = f.0.lock().unwrap();
            (m.set, m.own, m.rp) = Default::default();
            drop(m);
            h.wake();
        }
    }
}

#[test]
fn registra_dai_microfoni_dei_mac() {
    for m in MACS {
        let (f, mut h) = build(Some(m), &[0x18]);
        let late = m.id == LATE2013.id;
        h.open(3, h.ports()[3].fit(Config::new(48_000, 1, Fmt::S16)).unwrap()).unwrap();
        // Convertitore, ingresso scelto, presa.
        let (adc, sel, pin) = if late { (9, 0, 0x1C) } else { (6, 1, 0x0E) };
        {
            let m = f.0.lock().unwrap();
            assert_eq!([m.set[&(adc, 0x706)], m.set[&(adc, 0x30E0 | sel)], m.set[&(pin, 0x707)], m.set[&(pin, 0x30E0)]], [0x10, 0x33, 0x20, 2]);
            if late {
                assert_eq!((m.own[&(0x24, 0x33)], m.own[&(0x24, 0x34)]), (1, 0x1C01));
                continue;
            }
            // Il piedino diviso col filo 0 è del microfono; quello diviso col filo 1, delle cuffie, no.
            assert_eq!(m.set[&(adc, 0x701)], 1);
            assert_eq!(m.own[&(0x11, 4)] >> 3 & 3, 1);
        }
    }
}

#[test]
fn i_mac_passano_la_prova_dei_driver() {
    for m in [EARLY2013, LATE2013] {
        let (f, mut h) = build(Some(m), &[]);
        let clock = || f.now_us();
        for port in 0..h.ports().len() {
            let r = haudio::conform::run(&mut h, port, 20, &clock).unwrap();
            assert!(r.tried >= 4 && r.ppm < 10_000, "{r:?}");
        }
    }
}
