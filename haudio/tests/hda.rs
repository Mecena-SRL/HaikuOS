//! Il driver Intel HDA contro un controller finto con un codec come quello delle schede madri da
//! tavolo (Realtek ALC892): cinque uscite, microfoni, linea, digitale, un miscelatore di ascolto.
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
const ALC892: &[(u8, u32, &[u8], u32, u32)] = &[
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

#[derive(Default)]
struct Model {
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
    fn answer(&mut self, v: u32) -> u32 {
        let (nid, v) = ((v >> 20 & 0x7F) as u8, v & 0xF_FFFF);
        let w = ALC892.iter().find(|w| w.0 == nid);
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
    let f = Fake(Arc::default());
    f.0.lock().unwrap().plugged = plugged.to_vec();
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
