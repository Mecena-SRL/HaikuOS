//! Il driver NVIDIA contro una scheda finta: i piccoli processori, che vogliono ogni pezzo dei firmware
//! veri al suo posto; la memoria della scheda, dove ciò che scrive la CPU arriva tardi e ogni strada vede
//! solo il suo; le tabelle delle pagine, con le voci vecchie tenute a mente; il motore di calcolo, da
//! accendere in ordine; la coda, coi comandi letti dai bit; le cache, che ricordano finché non si dice di
//! dimenticare; i programmi, eseguiti dal simulatore dei gruppi di fili. Ciò che una scheda vera non
//! perdonerebbe ferma la prova. I valori attesi vengono da Linux e dai manuali di NVIDIA, non dal driver. I
//! firmware non si eseguono: si guarda solo se sono quelli, e dove stanno.

extern crate alloc;
mod banco;
mod firmware;
#[path = "../../hgpu/tests/warp/mod.rs"]
mod warp;

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use banco::caso::Rng;
use banco::{HIGH, PITCH, WIDE};
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Isa, Lines, Span};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::conform;
use haiku_gpudrv::nvidia::{knows, Card, Nvidia, Regs};
use haiku_gpudrv::{catalog, Frame};
use warp::{sm70, Far, Ins, Ram, Warp};

banco!(Fake);

const PAGE: u64 = 4096;
const MB: u64 = 1 << 20;

/// Una scheda da imitare.
#[derive(Clone, Copy)]
struct Model {
    /// Il suo nome, e come si presenta.
    chip: (&'static str, u32),
    /// Unità in ogni gruppo.
    gpcs: &'static [u32],
    /// Quanta memoria ha, come lo scrive lei, e quanta è. Un Maxwell la dice un pezzo per volta (`parts`):
    /// quali delle sue due cache sono spente (`!0` = lo è lui), e i MB dei suoi due banchi (zero = spento).
    says: u32,
    parts: &'static [(u32, [u32; 2])],
    size: u64,
    /// Dove comincia lo schermo del firmware.
    frame: u64,
    /// La memoria delle uscite video: testo dell'avvio, stato, comandi; o la RAM, se il primo numero finisce
    /// per tre. Dalle Turing i canali di comandi sono molti: ne usa la memoria della scheda solo `seat`. `blind`:
    /// non ci sono uscite, e quei registri dicono cose a caso.
    video: [u32; 3],
    blind: bool,
    /// La fila di code del calcolo.
    list: u32,
    /// Vale la firma dei prototipi; un pezzo di memoria è chiuso all'accensione.
    proto: bool,
    closed: bool,
    /// SEC2 non sta fra i motori che si accendono e si spengono: ha solo il suo tasto per ripartire.
    alone: bool,
    /// Le code di SEC2: quale usa per i comandi, e quanto sono lunghe.
    queue: (u32, u32),
    /// Byte dello stato di un programma.
    image: u32,
    /// MB che restano ai programmi.
    free: u64,
}

const MODELS: [Model; 18] = [
    Model { chip: ("GP106", 0x1360_00a1), gpcs: &[5, 5], says: 1 << 4 | 7, parts: &[], size: 128 * MB, frame: 4 * MB - 0x1f00, video: [0x5809, 0x4_000b, 0x5a01], blind: false, list: 0, proto: false, closed: false, alone: false, queue: (0, 128), image: 0x6_1000, free: 80 },
    Model { chip: ("GP104", 0x1340_00a1), gpcs: &[5, 4, 5, 5], says: 1 << 30 | 19 << 4 | 4, parts: &[], size: 285 * MB, frame: 210 * MB - 0x100, video: [0xc_e009, 0x7_9009, 0x3_d001], blind: false, list: 11, proto: true, closed: true, alone: false, queue: (1, 64), image: 0xd_4300, free: 46 },
    Model { chip: ("GP108", 0x1380_00a1), gpcs: &[3], says: 3 << 4 | 5, parts: &[], size: 96 * MB, frame: 0x4_1000, video: [0x2_0009, 0x3_0009, 0x4_0001], blind: true, list: 6, proto: false, closed: true, alone: true, queue: (0, 80), image: 0x100, free: 54 },
    Model { chip: ("GP102", 0x1320_00a1), gpcs: &[5, 5, 5, 5, 4, 4], says: 5 << 4 | 5, parts: &[], size: 160 * MB, frame: 96 * MB + 0x700, video: [0x5_a009, 0x5_b009, 0x5_b101], blind: false, list: 3, proto: false, closed: true, alone: false, queue: (0, 128), image: 0x1f_2c00, free: 50 },
    Model { chip: ("GP107", 0x1370_00a1), gpcs: &[3, 2], says: 2 << 4 | 6, parts: &[], size: 128 * MB, frame: 124 * MB, video: [0x9_900b, 0x9_900b, 0x9_9003], blind: false, list: 1, proto: false, closed: false, alone: true, queue: (1, 96), image: 0x5_2a00, free: 84 },
    // GTX 960; GTX 970, con una cache spenta e la memoria che serviva lei più lenta; GTX 980 Ti.
    Model { chip: ("GM206", 0x1260_00a1), gpcs: &[4, 4], says: 0, parts: &[(0, [32, 32]), (0, [64, 0])], size: 128 * MB, frame: MB - 0x1000, video: [0x7_f009, 0x7_e009, 0x7_dff1], blind: false, list: 2, proto: true, closed: false, alone: false, queue: (0, 0), image: 0x7_1800, free: 84 },
    Model { chip: ("GM204", 0x1240_00a1), gpcs: &[4, 3, 3, 3], says: 0, parts: &[(0, [20, 20]), (0, [20, 20]), (2, [20, 20]), (0, [20, 20])], size: 140 * MB, frame: 130 * MB + 0x300, video: [0x5809, 0x4_000b, 0x5a01], blind: false, list: 0, proto: false, closed: false, alone: false, queue: (0, 0), image: 0x9_0000, free: 84 },
    Model { chip: ("GM200", 0x1200_00a1), gpcs: &[4, 4, 4, 4, 3, 3], says: 0, parts: &[(0, [16, 16]), (!0, [77, 77]), (0, [28, 0]), (3, [9, 9]), (0, [0, 32]), (0, [0, 0]), (0, [16, 16]), (0, [16, 16])], size: 140 * MB, frame: 3 * MB, video: [0x2_0009, 0x3_0009, 0x4_0001], blind: true, list: 4, proto: false, closed: false, alone: false, queue: (0, 0), image: 0x3_0400, free: 96 },
    // GTX 1650, GTX 1660 Ti, RTX 2060, RTX 2080 Super, RTX 2080 Ti.
    Model { chip: ("TU117", 0x1670_00a1), gpcs: &[4, 3], says: 2 << 4 | 6, parts: &[], size: 128 * MB, frame: 4 * MB - 0x1f00, video: [0x5809, 0x7_a009, 0x8001], blind: false, list: 0, proto: false, closed: false, alone: false, queue: (0, 128), image: 0x9_5000, free: 74 },
    Model { chip: ("TU116", 0x1680_00a1), gpcs: &[4, 4, 4], says: 1 << 30 | 19 << 4 | 4, parts: &[], size: 285 * MB, frame: 210 * MB - 0x100, video: [0xc_e009, 0x7_9009, 0x3_d001], blind: false, list: 14, proto: true, closed: true, alone: false, queue: (1, 64), image: 0xd_4300, free: 46 },
    Model { chip: ("TU106", 0x1660_00a1), gpcs: &[5, 5, 5], says: 5 << 4 | 5, parts: &[], size: 160 * MB, frame: 96 * MB + 0x700, video: [0x5_a009, 0x5_b009, 0x5_c101], blind: false, list: 2, proto: false, closed: true, alone: true, queue: (0, 80), image: 0x1f_2c00, free: 50 },
    Model { chip: ("TU104", 0x1640_00a1), gpcs: &[4, 4, 4, 4, 4, 4], says: 2 << 4 | 6, parts: &[], size: 128 * MB, frame: 124 * MB, video: [0x5_900b, 0x5_9001, 0x2101], blind: false, list: 3, proto: true, closed: false, alone: false, queue: (1, 96), image: 0x13_2a00, free: 82 },
    Model { chip: ("TU102", 0x1620_00a1), gpcs: &[6, 6, 6, 6, 5, 5], says: 3 << 4 | 6, parts: &[], size: 192 * MB, frame: 3 * MB, video: [0x2_0009, 0x3_0009, 0x4_0001], blind: true, list: 9, proto: false, closed: true, alone: false, queue: (0, 128), image: 0x1a_0400, free: 148 },
    // RTX 3050, RTX 3060, RTX 3070, RTX 3080 Ti dei portatili, RTX 3090.
    Model { chip: ("GA107", 0x1770_00a1), gpcs: &[5, 4], says: 128, parts: &[], size: 128 * MB, frame: 4 * MB - 0x1f00, video: [0x5809, 0x7_a009, 0x8001], blind: false, list: 0, proto: false, closed: false, alone: false, queue: (0, 128), image: 0x9_5000, free: 74 },
    Model { chip: ("GA106", 0x1760_00a1), gpcs: &[5, 5, 4], says: 285, parts: &[], size: 285 * MB, frame: 210 * MB - 0x100, video: [0xc_e009, 0x7_9009, 0x3_d001], blind: false, list: 11, proto: false, closed: true, alone: false, queue: (1, 64), image: 0xd_4300, free: 46 },
    Model { chip: ("GA104", 0x1740_00a1), gpcs: &[4, 4, 4, 4, 4, 3], says: 160, parts: &[], size: 160 * MB, frame: 96 * MB + 0x700, video: [0x5_a009, 0x5_b009, 0x5_c101], blind: false, list: 7, proto: false, closed: true, alone: false, queue: (0, 80), image: 0x1f_2c00, free: 50 },
    Model { chip: ("GA103", 0x1730_00a1), gpcs: &[5, 5, 5, 5, 5, 4], says: 128, parts: &[], size: 128 * MB, frame: 124 * MB, video: [0x5_900b, 0x5_9001, 0x2101], blind: false, list: 8, proto: false, closed: false, alone: false, queue: (1, 96), image: 0x13_2a00, free: 82 },
    Model { chip: ("GA102", 0x1720_00a1), gpcs: &[6, 6, 6, 6, 6, 6, 5], says: 192, parts: &[], size: 192 * MB, frame: 3 * MB, video: [0x2_0009, 0x3_0009, 0x4_0001], blind: true, list: 9, proto: false, closed: true, alone: false, queue: (0, 128), image: 0x1a_0400, free: 148 },
];

impl Model {
    /// È un Maxwell.
    fn old(&self) -> bool {
        self.chip.0.starts_with("GM")
    }

    /// È una Turing, o più nuova.
    fn new(&self) -> bool {
        self.last() || self.chip.0.starts_with("TU")
    }

    /// È un'Ampere.
    fn last(&self) -> bool {
        self.chip.0.starts_with("GA")
    }

    /// Dove un'Ampere tiene i registri della fila del calcolo, quelli delle code che ci stanno, chi ne legge i
    /// comandi; e il numero che vuole sentire al campanello.
    fn run(&self) -> [u32; 4] {
        [0x9d_0000 + 0x2400 * self.list, 0xa1_0000 + 0x2000 * self.list, 0x4_0800 + 0x800 * self.list, 0x15 + self.list]
    }

    /// Con quali bit un'Ampere accende il motore di calcolo, SEC2, NVDEC e altri due, che non c'entrano.
    fn bits(&self) -> [u32; 5] {
        [3, 17, 30, 1, 21].map(|b| 1 << ((b + self.list) % 32))
    }

    /// I fusibili di un'Ampere: da quale versione in poi vale un programma, per le due metà dell'ACR, chi apre la
    /// memoria e chi avvia SEC2.
    fn fuses(&self) -> [(u32, u32); 4] {
        let v = |i: u32| (self.list + i) % 3;
        [(0x82_4140, v(0)), (0x82_41c0, v(1)), (0x82_4134, v(2)), (0x82_4150, v(0).min(1))]
    }

    /// Quale canale delle uscite video, dalle Turing, prende i comandi dalla memoria della scheda: il primo, o uno
    /// dei due di una finestra.
    fn seat(&self) -> u32 {
        [0, 1, 8, 33, 40][self.list as usize % 5]
    }

    /// Quali unità ha ognuno dei blocchi di un gruppo che ne ha `n`: quelle in fila, o in certe schede nuove una
    /// ogni tre.
    fn blocks(&self, n: u32) -> [u32; 3] {
        let one = if self.old() || self.new() { 2 } else { 3 };
        let of = |t: u32| if matches!(self.chip.0, "TU102" | "TU106" | "GA102" | "GA104") { t % 3 } else { t / one };
        [0, 1, 2].map(|b| (0..n).filter(|t| of(*t) == b).map(|t| 1 << t).sum())
    }

    /// Un gruppo ha un blocco di unità solo; e il motore, prima di ricevere i suoi programmi, vuole 50 ms da spento.
    fn small(&self) -> bool {
        matches!(self.chip.0, "GP107" | "GP108")
    }

    /// Un file suo.
    fn file(&self, what: &str) -> &'static [u8] {
        shipped(&format!("{}/{what}.bin", self.chip.0.to_lowercase())).unwrap()
    }
}

/// Chi si accende con quale bit.
const FIFO: u32 = 1 << 8;
const GRID: u32 = 1 << 12;
const PMU: u32 = 1 << 13;
const SEC2: u32 = 1 << 14;
const NVDEC: u32 = 1 << 15;
/// Questo non si spegne mai: ha solo il suo tasto per ripartire.
const GSP: u32 = 1 << 30;
/// I piccoli processori: SEC2, NVDEC, in un Maxwell il PMU, dalle Turing il GSP.
const SMALL: [(&str, u32); 4] = [("SEC2", SEC2), ("NVDEC", NVDEC), ("PMU", PMU), ("GSP", GSP)];
/// Il pezzo di memoria chiuso dai firmware.
const SHUT: u64 = 256 << 10;

/// I registri fuori dai motori: numero, valore iniziale, e quello che devono avere quando parte la coda, se
/// non dipende da dove stanno le cose.
const REGISTERS: [(u32, u32, Option<u32>); 22] = [
    // Interruzioni accese (qui, non dove si spengono), motori accesi, code accese.
    (0x160, 0x5000_0100, Some(0)),
    (0x164, 1, Some(0)),
    (0x200, 0x4000_0121, None),
    (0x204, 0, None),
    (0x1700, 0x30, None),
    (0x1704, 0, None),
    (0x1710, 0, Some(0)),
    (0x2_1c04, 0, None),
    (0x7_0000, 0, Some(0)),
    // Memoria: pagina per gli svuotamenti, tabelle, pagine per gli sbagli, misura, parti e banchi.
    (0x10_0c10, 0, None),
    (0x10_0c80, 0x9000_0001, Some(0x9000_1801)),
    (0x10_0cb8, 0, None),
    (0x10_0cbc, 0, None),
    (0x10_0cc4, 0x6_0001, Some(1)),
    (0x10_0cc8, 0, None),
    (0x10_0ccc, 0, None),
    (0x10_0cd4, 0, None),
    (0x10_0800, 6, None),
    (0x10_0804, 3, None),
    (0x12_006c, 6, None),
    (0x61_9f04, 0, None),
    (0x61_0010, 0, None),
];

/// Registri che dalle Turing stanno altrove: il numero di prima, che è quello di questa scheda finta, e il loro.
const MOVED: [(u32, u32); 17] = [
    // La finestra della CPU; la radice da dimenticare, e il via; il testo dell'avvio; l'ultimo sbaglio in
    // memoria; le code di SEC2.
    (0x1704, 0xb8_0f40),
    (0x1710, 0xb8_0f50),
    (0x10_0cb8, 0xb8_30a0),
    (0x10_0cec, 0xb8_30a4),
    (0x10_0cbc, 0xb8_30b0),
    (0x61_9f04, 0x62_5f04),
    (0x259c, 0xb8_3094),
    (0x2800, 0xb8_3088),
    (0x2804, 0xb8_3080),
    (0x2808, 0xb8_3084),
    (0x280c, 0xb8_3090),
    (0x8_7a00, 0x84_0c00),
    (0x8_7a04, 0x84_0c04),
    (0x8_7a08, 0x84_0c08),
    (0x8_7a0c, 0x84_0c0c),
    (0x8_7a30, 0x84_0c80),
    (0x8_7a34, 0x84_0c84),
];
/// Di questi dalle Turing c'è una copia, 0xf_a000 più avanti.
const TWICE: [u32; 4] = [0x10_0c80, 0x10_0cc4, 0x10_0cc8, 0x10_0ccc];

/// E quelli che non hanno tutti: prima le Turing e le Ampere (la copia di quelli della memoria, le interruzioni, il
/// campanello, i canali delle uscite video), poi il Pascal, poi il Maxwell (la ROM, com'è fatta la memoria).
fn registers(m: &Model) -> Vec<(u32, u32, Option<u32>)> {
    let mut t = REGISTERS.to_vec();
    if m.new() {
        t.retain(|r| r.0 != 0x204);
        t.iter_mut().filter(|r| r.0 == 0x10_0c80).for_each(|r| r.2 = Some(r.1));
        t.extend(TWICE.map(|r| (r + 0xf_a000, 0x5555, None)));
        t.extend([(0x10_0cec, 7, None), (0xb8_1608, 0xf, Some(0)), (0x61_0014, m.video[1] >> 8, None)]);
        // Gli altri canali: spenti, o coi comandi in RAM.
        t.extend((0..9).chain(33..41).map(|k| (0x61_0b24 + 16 * k, if k == m.seat() { m.video[2] } else { (m.size / 2) as u32 >> 8 | [0, 2, 3][k as usize % 3] }, None)));
        if !m.last() {
            t.extend([(0x10_0ce0, m.says, None), (0xb6_5000, 0x12, Some(1 << 31 | 0x12))]);
            return t;
        }
        // Un'Ampere non ha le interruzioni di prima; accende i motori da un'altra parte, ma vuole pieno anche
        // quel registro. Chi fa ripartire i gruppi, quanta memoria c'è, se ha uscite video, i fusibili.
        t.retain(|r| !matches!(r.0, 0x160 | 0x164 | 0x2_1c04 | 0x10_0cd4));
        t.iter_mut().filter(|r| r.0 == 0x200).for_each(|r| r.2 = Some(!0));
        let [_, sec2, dec, one, two] = m.bits();
        t.extend([(0x600, one | if m.closed { sec2 | dec } else { two }, None), (0x41_a610, 1, Some(1)), (0x11_83a4, m.says, None), (0x82_0c04, 6 | m.blind as u32, None)]);
        t.extend(m.fuses().map(|(r, v)| (r, v, None)));
        return t;
    }
    if !m.old() {
        t.extend([(0x10_0c14, 0x4_0007, Some(7)), (0x10_0cec, 7, None), (0x10_0cd0, 0, None), (0x10_0ce0, m.says, None), (0x61_1494, m.video[2], None)]);
        return t;
    }
    t.extend([(0x61_0494, m.video[2], None), (0x8_8050, 0x101, Some(0x101)), (0x2_2438, m.parts.len() as u32, None), (0x2_2450, 2, None), (0x2_2458, 2, None)]);
    let (mut gone, mut off) = (0, 0);
    for (f, (caches, mb)) in (0..).zip(m.parts) {
        gone |= (*caches == !0) as u32 * (1 << f);
        t.push((0x2_1d70 + 4 * f, 0x54 | if *caches == !0 { 0 } else { *caches }, None));
        for (k, mb) in (2 * f..).zip(mb) {
            off |= (*mb == 0) as u32 * (1 << k);
            t.push((0x11_020c + 0x1000 * k, if *mb == 0 { 0xbadf_1100 } else { *mb }, None));
        }
    }
    t.extend([(0x2_1d38, gone, None), (0x2_1c14, off, None)]);
    t
}

/// La fila delle code: ricomincia da capo quando si spegne. Tre lettori di comandi. In un'Ampere non si spegne
/// mai, e ogni fila ha i registri suoi, che dicono anche chi ne legge i comandi: uno, o due.
fn queues(m: &Model) -> Vec<(u32, u32, Option<u32>)> {
    if m.last() {
        let ([run, chan, reader, bell], two) = (m.run(), m.list % 2 == 0);
        let mut t: Vec<_> = [0x259c, 0x2800, 0x2804, 0x2808, 0x280c].map(|r| (r, 0, Some(0))).into();
        t.extend([(4, chan | 11, None), (8, bell << 16 | 0x4321, None), (0x10, 5 << 29 | reader | 0x155, None), (0x14, (two as u32) << 31 | 3 << 26 | (reader + 0x800) | 0x2a, None)].map(|(r, v, w)| (run + r, v, w)));
        // La fila di chi c'era prima; se ferma, se la scheda l'ha guardata, le interruzioni, il campanello.
        t.extend([(0x80, 0x1000, None), (0x84, 0, None), (0x88, 1, None), (0x8c, 0x21, None), (0x90, 0, Some(1)), (0x94, 0x30, Some(0x30)), (0x98, 0, None)].map(|(r, v, w)| (run + r, v, w)));
        t.extend([(0x100, 0x1_0100, 0), (0x120, 0x1307, 0), (0x128, 5, 0), (0x174, 0, 0), (0x200, 0, 0), (0x224, 0, 0), (0x300, 7, 1 << 31 | 7)].map(|(r, v, w)| (run + r, v, Some(w))));
        for q in (reader..).step_by(0x800).take(1 + two as usize) {
            t.extend([(0x108, 0x40, Some(0)), (0x148, 1, Some(0)), (0x15c, 0x11, None), (0x170, 0, Some(!0)), (0x180, 1, Some(!0))].map(|(r, v, w)| (q + r, v, w)));
        }
        t.push((chan, 0, Some(2)));
        return t;
    }
    let mut t = vec![(0x2004, 3, None), (0x2100, 0x100, Some(0)), (0x2140, 0, Some(0x7fff_ffff))];
    t.extend([0x252c, 0x256c, 0x259c, 0x2630, 0x2640, 0x2800, 0x2804, 0x2808, 0x280c].map(|r| (r, 0, Some(0))));
    if m.new() {
        t.extend((0..64).map(|k| (0x2b00 + 4 * k, 0, None)));
    } else {
        t.extend([(0x2254, 0, None), (0x2270, 0, None), (0x2274, 0, None), (0x2a04, 0x4000_0000, Some(!0))]);
        t.extend((0..16).map(|k| (0x2284 + 8 * k, 0, None)));
    }
    for q in [0x4_0000, 0x4_2000, 0x4_4000] {
        t.extend([(0x108, 0x40, 0), (0x10c, 0, 0xffff_feff), (0x12c, 7, 0xf_4240), (0x13c, 0x1000_0103, 3), (0x148, 1, 0), (0x14c, 0, !0)].map(|(r, v, w)| (q + r, v, Some(w))));
    }
    t.extend([(0x80_0000, 0, None), (0x80_0004, 0, Some(1))]);
    t
}

fn is_queue(at: u32) -> bool {
    matches!(at, 0x2000..=0x2fff | 0x4_0000..=0x5_ffff | 0x80_0000..=0x80_7fff | 0x9d_0000..=0xa4_ffff)
}
fn is_grid(at: u32) -> bool {
    matches!(at, 0x40_0000..=0x41_ffff | 0x48_0000..=0x48_ffff | 0x50_0000..=0x5f_ffff)
}
/// Di una memoria enorme se ne tengono due pezzi: l'inizio, e da `FAR`, dove comincia il posto del driver.
const KEPT: u64 = 100 * MB;
const FAR: u64 = 5 << 30;
fn spot(far: usize, i: usize) -> usize {
    if i < KEPT as usize / 4 { i } else { i - far }
}
fn junk(i: usize) -> u32 {
    (i as u32).wrapping_mul(0x5bd1_e995) | 1
}
fn pair(lo: u32, hi: u32) -> u64 {
    lo as u64 | (hi as u64) << 32
}

/// I motori, come la scheda li elenca a 0x22700: tipo, numero, registri, bit, fila di code. Fra quelli che
/// servono, altri che non c'entrano. In una Turing NVDEC sta altrove, e SEC2 anche, ma qui non lo dice. Un'Ampere
/// li elenca a 0x22800, sempre in quest'ordine, e della fila di code dice i registri.
fn units(m: &Model) -> Vec<u32> {
    let mut t = vec![0];
    if m.last() {
        for (i, (kind, n, at, bit, list)) in [(19, 0, 0x10_4000, 21, 5), (16, 1, 0x84_c000, 1, 12), (14, 0, 0x1c_8000, 9, 7), (0, 0, 0x40_0000, 3, m.list), (20, 0, 0x11_0000, 12, 0), (13, 0, 0x8_7000, 17, 13), (16, 0, 0x83_0000, 30, 12)].into_iter().enumerate() {
            let mut w = vec![kind << 24 | n << 16 | 0x1500 | i as u32, 1 << 30 | at | (bit + m.list) % 32, Model { list, ..*m }.run()[0] | (i as u32 + m.list) % 3, 0x7700_1234];
            // Il GSP non ha una fila; e solo certi motori dicono altro.
            w.truncate(if kind == 20 { 2 } else { 3 + i % 2 });
            let end = w.len() - 1;
            w[..end].iter_mut().for_each(|w| *w |= 1 << 31);
            t.extend(w);
            t.extend(vec![0; i % 3]);
        }
        return t;
    }
    let dec = if m.new() { 0x83_0000 } else { 0x8_4000 };
    for (i, (kind, n, at, bit, list)) in [(19, 0, 0x10_4000, 21, 5), (16, 1, dec + 0x1000, 22, 9), (0, 0, 0x40_0000, 12, m.list), (14, 0, 0x1c_8000, 18, 7), (13, 0, 0x8_7000, 14, 8), (16, 0, dec, 15, 9)].into_iter().enumerate() {
        let mut two = [n << 26 | at | 5 << 3 | 1 << 2 | 1, bit << 9 | 3 << 15 | list << 21 | 2 << 26 | if kind == 13 && m.alone { 0x38 } else { 0x3c } | 2];
        two.rotate_left(i % 2);
        // Di quello di calcolo non sempre dice dove sta.
        t.extend(two.into_iter().filter(|v| kind > 0 || !m.proto || v & 3 == 2).map(|v| v | 1 << 31));
        t.extend([kind << 2 | 3, 0]);
    }
    t.resize(64, 0);
    t
}

// I firmware.

/// Quelli che vanno nel sistema.
fn all() -> &'static BTreeMap<String, &'static [u8]> {
    static ALL: OnceLock<BTreeMap<String, &'static [u8]>> = OnceLock::new();
    ALL.get_or_init(|| firmware::open("nvidia", &["ga", "gm", "gp", "tu"]))
}

fn shipped(name: &str) -> Option<&'static [u8]> {
    all().get(name).copied()
}

fn word(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}
fn words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| c.iter().rev().fold(0, |v, b| v << 8 | *b as u32)).collect()
}
fn round(n: usize) -> usize {
    n.next_multiple_of(256)
}

/// Un pezzo di `NET_img`, dove un'Ampere tiene quasi tutto ciò che è del motore di calcolo (`netlist_image`).
fn net(m: &Model, id: usize) -> &'static [u8] {
    let b = m.file("gr/NET_img");
    let r = b[8..].chunks(12).take(word(b, 4)).find(|r| word(r, 0) == id).unwrap();
    &b[word(r, 8)..][..word(r, 4)]
}

/// Un elenco per il motore di calcolo: un file, o in un'Ampere uno o più pezzi di `NET_img`.
fn list(m: &Model, name: &str) -> Vec<u8> {
    if !m.last() {
        return m.file(&format!("gr/sw_{name}")).to_vec();
    }
    let ids = match name {
        "nonctx" => 48..=51,
        "ctx" => 5..=5,
        "bundle_init" => 4..=4,
        "veid_bundle_init" => 28..=28,
        "bundle64_init" => 34..=34,
        "method_init" => 7..=7,
        _ => panic!("{name}?"),
    };
    ids.flat_map(|id| net(m, id)).copied().collect()
}

/// Di un programma un'Ampere ha più firme, dalla versione più nuova, e un fusibile dice quale vale; se è a zero,
/// l'ultima (`ga100_flcn_fw_signature`). Anche la versione del programma, chi lo esegue, il suo numero.
fn chosen(m: &Model, b: &'static [u8]) -> (&'static [u8], [u32; 3]) {
    let h = |i: usize| word(b, word(b, 12) + 4 * i);
    let about = [0, 4, 8].map(|i| word(b, h(4) + i) as u32);
    let fuse = match about[1] {
        1 => 0x82_4140,
        4 => 0x82_4100,
        0x400 => 0x82_41c0,
        who => panic!("chi è {who:#x}?"),
    } + 4 * (about[2] - 1);
    let (n, burnt) = (word(b, h(6)), m.fuses().iter().find(|f| f.0 == fuse).unwrap().1);
    let i = if burnt == 0 { n - 1 } else { (about[0] - burnt) as usize };
    (b[h(0) + word(b, h(3))..].chunks(h(1) / n).nth(i).unwrap(), about)
}

/// Un programma protetto, con la firma al suo posto: `nvfw_hs_header` e `nvfw_hs_load_header`, o in un'Ampere
/// `nvfw_hs_header_v2` e `nvfw_hs_load_header_v2`.
struct Signed {
    image: Vec<u8>,
    base: usize,
    open: usize,
    data: [usize; 2],
    shut: [usize; 2],
    /// Ciò che vuole sapere chi controlla la firma in un'Ampere: dove sta fra i dati, chi esegue il programma, il
    /// suo numero.
    brom: [u32; 3],
}

fn signed(m: &Model, name: &str, proto: bool) -> Signed {
    let b = m.file(name);
    let h = |i: usize| word(b, word(b, 12) + 4 * i);
    let l = |i: usize| word(b, h(if m.last() { 7 } else { 6 }) + 4 * i);
    let mut image = b[word(b, 16)..][..word(b, 20)].to_vec();
    if m.last() {
        let (sign, [_, who, id]) = chosen(m, b);
        let spot = word(b, h(2));
        image[spot..][..sign.len()].copy_from_slice(sign);
        return Signed { image, base: 0, open: 0, data: [l(2), l(3)], shut: [l(5), l(6)], brom: [(spot - l(2)) as u32, who, id] };
    }
    let (from, n) = if proto { (h(0), h(1)) } else { (h(2), h(3)) };
    // Nel formato più vecchio, il posto della firma sta proprio lì.
    let see = |v: usize| if word(b, 0) == 0x3b1d_14f0 { v } else { word(b, v) };
    image[see(h(4))..][..n].copy_from_slice(&b[from + see(h(5))..][..n]);
    Signed { image, base: l(0), open: l(1), data: [l(2), l(3)], shut: [l(5), l(5 + l(4))], brom: [0; 3] }
}

/// Chi avvia un programma: il codice (`nvfw_bl_desc`) e il numero del suo primo pezzo.
fn starter(b: &'static [u8]) -> (&'static [u8], usize) {
    let h = word(b, 12);
    (&b[word(b, 16) + word(b, h + 8)..][..word(b, h + 12)], word(b, h))
}

/// Un programma che l'ACR controlla: l'immagine, la firma, ciò che dice la sua voce (`lsb_header_tail`, coi
/// due posti a zero) e le istruzioni di chi lo avvia (`flcn_bl_dmem_desc`, con gli indirizzi contati
/// dall'inizio dell'immagine).
struct Light {
    image: Vec<u8>,
    sign: &'static [u8],
    tail: [usize; 12],
    note: Vec<usize>,
}

fn light(m: &Model, who: u32) -> Light {
    if who == 7 {
        let about = m.file("sec2/desc");
        // `nvfw_ls_desc_head`: dall'inizio di chi avvia in poi. In un'Ampere, `nvfw_ls_desc_v2`, prima dice che
        // chi avvia è protetto.
        let d = |i: usize| word(about, 0x50 + 4 * (i + m.last() as usize));
        assert!(!m.last() || word(about, 0x50) == 1);
        let image = m.file("sec2/image").to_vec();
        let (boot, app, size) = (round(d(1)), d(4), round(d(5)));
        let code = round(d(11)) + boot;
        return Light {
            sign: m.file("sec2/sig"),
            tail: [0, code, size + boot - code, boot, d(2), 0, 256, app + d(9), d(10), app + d(11), d(12), 0],
            note: vec![6, app, 0, d(9), d(10), 0, 0, d(7), app + d(11), 0, d(12), 1, 0x100_0000],
            image,
        };
    }
    let name = if who == 2 { "fecs" } else { "gpccs" };
    let get = |what: &str| m.file(&format!("gr/{name}_{what}"));
    let (bl, to, inst, data) = if m.last() {
        // `nvkm_acr_lsfw_load_bl_sig_net`: dove va chi avvia non è scritto nel file.
        let (b, i) = (get("bl"), 2 * (who as usize - 2));
        (&b[word(b, 12)..][..word(b, 16)], if who == 2 { 0x7e00 } else { 0x3400 }, net(m, i + 1), net(m, i))
    } else {
        let (bl, tag) = starter(get("bl"));
        (bl, tag << 8, get("inst"), get("data"))
    };
    let mut image = vec![];
    let ends = [bl, inst, data].map(|part| {
        image.extend(part);
        image.resize(round(image.len()), 0);
        image.len()
    });
    let (boot, code, data) = (ends[0], ends[1] - ends[0], ends[2] - ends[1]);
    Light {
        image,
        sign: get("sig"),
        tail: [0, ends[1], data, boot, to, 0, 256, boot, code, ends[1], data, if who == 3 { 8 } else { 0 }],
        note: vec![0, boot, 0, 0, code, 0, 0, 0, ends[1], 0, data],
    }
}

/// Il programma della ventola: dove vanno la parte aperta, quella protetta e i dati; comincia quattro byte dopo.
type Fan = [(usize, Vec<u32>); 3];

/// La ROM di un Maxwell, col programma della ventola e i valori che smorzano gli sbalzi, coi loro registri. Ha
/// quattro immagini, a volte un'intestazione davanti: la prima ha l'indice, e gli indirizzi oltre la sua fine
/// continuano nella terza.
fn rom(m: &Model) -> (Vec<u8>, Fan, Vec<(u32, u32)>) {
    let mut dice = Rng(m.size);
    let mut noise = |n: usize| (0..n / 4).map(|_| dice.next()).collect::<Vec<u32>>();
    let bytes = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // Tipo, firme, byte veri; byte e fine come dice lei; se NVIDIA li corregge.
    let images = [(0, 0xaa55, 0x5249_4350, 0x1400, 0x1000, 1, true), (3, 0xaa55, 0x5249_4350, 0x800, 0x800, 0, false), (0xe0, 0x4e56, 0x5344_504e, 0x2200, 0x400, 1, true), (0x70, 0xbb77, 0x5349_4752, 0x600, 0x600, 0, true)];
    let version = ["GM200", "GM204", "GM206"].iter().position(|n| *n == m.chip.0).unwrap();
    let start = if version > 0 { 0x1400 } else { 0 };
    let mut b = bytes(&noise(0x8000));
    let mut put = |at: usize, n: usize, v: &[usize]| b[at..].chunks_mut(n).zip(v).for_each(|(b, v)| b.copy_from_slice(&v.to_le_bytes()[..n]));
    if version > 0 {
        put(0, 4, &[0x4947_564e, 1 << 31 | 0x54 << 16 | version << 8]);
        put(0x58, 4, &[start]);
    }
    let (mut at, mut base) = (start, vec![]);
    for (kind, sign, about, real, says, last, fixed) in images {
        base.push(at);
        put(at, 2, &[sign]);
        put(at + 0x18, 2, &[0x54]);
        put(at + 0x54, 4, &[about]);
        put(at + 0x5e, 2, &[0x1a]);
        put(at + 0x64, 2, &[says / 512]);
        put(at + 0x68, 1, &[kind, last << 7]);
        // La correzione, al primo multiplo di 16.
        put(at + 0x70, 4, &[if fixed { 0x4544_504e } else { 0 }]);
        put(at + 0x78, 2, &[real / 512, 0]);
        at += real;
    }
    // L'indice, e le tabelle: i programmi del PMU, e gli sbalzi.
    let (one, three, far) = (base[0], base[2], |at: usize| images[0].3 + at);
    put(one + 0x203, 1, b"\xff\xb8BIT".map(|c| c as usize).as_slice());
    put(one + 0x20c, 1, &[6, 3]);
    for (i, (id, version, n, at)) in [(b'B', 1, 0x10, 0x300), (b'P', 2, 0x70, 0x400), (b'p', 2, 4, 0x480)].into_iter().enumerate() {
        put(one + 0x20f + 6 * i, 1, &[id as usize, version]);
        put(one + 0x211 + 6 * i, 2, &[n, at]);
    }
    put(one + 0x480, 4, &[0x500]);
    put(one + 0x500, 1, &[1, 5, 6, 4]);
    for (i, (kind, at)) in [(4, far(0x80)), (1, 0), (1, far(0x300)), (0x85, far(0x40))].into_iter().enumerate() {
        put(one + 0x505 + 6 * i, 1, &[kind]);
        put(one + 0x507 + 6 * i, 4, &[at]);
    }
    let fan = [(0x100, noise(0x200)), (0x300, noise(0x1d4)), (0x80, noise(0x9c))];
    let about = three + 0x300;
    put(about + 8, 4, &[0x104, 0x9c, 0x40, 0x77, 0xc0, 0x2c0, 0x1d4, 0x400, 0x80, 0x9c]);
    for ((_, w), at) in fan.iter().zip([0, 0x200, 0x400]) {
        put(about + 0x30 + at, 4, &w.iter().map(|w| *w as usize).collect::<Vec<_>>());
    }
    // Al massimo cinque voci servono; poi i valori comuni a tutte.
    let (n, more) = [(5, 3), (6, 1), (3, 2)][version];
    let v = noise(4 * (n + more));
    put(one + 0x460, 4, &[far(0x1000)]);
    put(three + 0x1000, 1, &[0x10, 12, n, more]);
    put(three + 0x100c, 4, &v.iter().map(|w| *w as usize).collect::<Vec<_>>());
    let at = [(0x41_9ed8, 0x41_9ee0), (0x41_9ad0, 0x41_9ad4), (0x41_9ae0, 0x41_9ae4), (0x41_9af0, 0x41_9af4), (0x41_9af8, 0x41_9afc)];
    // Dell'ultima si legge una pagina per sapere com'è fatta; dopo di lei più niente.
    b.truncate(base[3] + PAGE as usize);
    let calm = at.iter().zip(&v[..n]).flat_map(|((how, what), v0)| [(*how, *v0)].into_iter().chain(v[n..].iter().map(|v| (*what, *v)))).collect();
    (b, fan, calm)
}

/// Le coppie di un elenco, e quelle di uno a tre colonne.
fn pairs(b: &[u8], step: usize) -> Vec<(u32, u32)> {
    b.chunks(step).map(|c| (word(c, 0) as u32, word(c, step - 4) as u32)).collect()
}

/// A che punto è un piccolo processore.
#[derive(Clone, Copy, PartialEq, Default)]
enum Job {
    /// Vuoto, o con dentro ciò che scrive il driver.
    #[default]
    Idle,
    /// Ha il suo programma controllato, e aspetta il via.
    Ready,
    Up,
    /// Comanda la ventola.
    Fan,
}

/// Uno di `SMALL`.
#[derive(Default)]
struct Falcon {
    /// Il suo tasto per ripartire è giù; da quando le memorie sono a zero, e se qualcuno ha cominciato ad
    /// aspettarle, come Linux.
    held: bool,
    clean: u64,
    touched: bool,
    /// In un'Ampere: da quando si aspetta che si fermi, e se ha detto che è fermo.
    asked: Option<u64>,
    still: bool,
    regs: HashMap<u32, u32>,
    /// Pezzi di programma: il loro numero, se è protetto, le parole.
    text: BTreeMap<u32, (u32, bool, Vec<u32>)>,
    tag: Option<u32>,
    data: Vec<u32>,
    far: Vec<u32>,
    /// Lo spazio di indirizzi che vede, e a che punto è chi glielo dà: 5 = fatto.
    space: Option<u64>,
    bound: u32,
    job: Job,
}

/// I registri di uno di loro, appena acceso. Quelli da 0x1000 in su un'Ampere li tiene a parte.
fn small(k: usize, m: &Model) -> HashMap<u32, u32> {
    let mut t: HashMap<u32, u32> = [0x4, 0x8, 0x14, 0x40, 0x44, 0x84, 0x104, 0x1c0].map(|r| (r, 0)).into();
    t.extend([(0x100, 0x10), (0x10c, 1), (0x240, 0x3000), (0x48, 0x103)]);
    if m.last() {
        // Si prende i programmi dalla RAM (0x118 ne dice la fine), e chi controlla la firma vuole sapere quattro
        // cose. SEC2 e GSP hanno dentro due processori: qui è scelto quello che non serve.
        t.extend([(0x600, 0x1_0002), (0x624, 3), (0x110, 7), (0x114, 7), (0x118, 2), (0x11c, 7), (0x128, 0x1f), (0xac0, 0)]);
        t.extend([0x1180, 0x1198, 0x119c, 0x1210].map(|r| (r, 0x5555)));
        t.extend((k != 1).then_some((0x1668, 0x11)));
        t.extend([0xa00, 0xa04, 0xa08, 0xa0c, 0xa30, 0xa34].map(|r| (r, 0)).into_iter().filter(|_| k == 0));
        return t;
    }
    t.extend([(0x58, 0), (0x90, 0), (0x180, 0), (0x108, 0x90 | 0x80 << 9)]);
    // Il fusibile che dice quale firma vale: il GSP non ce l'ha.
    t.extend([0x408, 0xd00, 0xc08].get(k).map(|r| (*r, 0x1234 | (m.proto as u32) << 20)));
    if k == 2 {
        t.extend([0x200, 0x20c, 0x480, 0xe00, 0xe04, 0xe08, 0xe0c, 0xe10].map(|r| (r, 0x7777)));
    } else {
        t.extend([(0x54, 0), (0xa4, 0), (0xac0, 0), (0x604, 7), (0x624, 0)]);
    }
    if k < 2 {
        t.extend([0xa00, 0xa04, 0xa08, 0xa0c, 0xa30, 0xa34].map(|r| (r, 0)));
    }
    t
}

/// Il motore di calcolo, da quando è acceso.
#[derive(Default)]
struct Grid {
    regs: HashMap<u32, u32>,
    /// Quanto era rimasto spento.
    rest: u64,
    /// Ciò che gli è stato scritto, in ordine.
    log: Vec<(u32, u32)>,
    /// I comandi interni: quale, il valore, e la sua metà alta se qualcuno l'ha già scritta.
    bundles: Vec<(u32, u32, Option<u32>)>,
    methods: Vec<(u32, u32)>,
    /// Fin quando lavora, e fin quando non prende un altro comando interno.
    busy: u64,
    pending: u64,
    /// I suoi due processori: caricati, partiti (un bit l'uno), pronti; quando si è toccato chi li fa ripartire.
    loaded: u32,
    going: u32,
    up: bool,
    pressed: HashMap<u32, u64>,
    /// Quando gli si è chiesto di fermarsi.
    asked: u64,
    /// Chi ha legato, e dove sta il suo stato salvato.
    who: Option<u64>,
    saved: Option<u64>,
}

/// RAM presa dal driver.
struct Block {
    cpu: usize,
    len: usize,
}

/// Dove sta una parola per la scheda: in RAM, o nella sua memoria (contata a parole).
#[derive(Clone, Copy)]
enum Place {
    Out(*mut u32),
    Own(usize),
}
use Place::{Out, Own};

/// Chi tocca la memoria, e come: `Boss` sono i processori della scheda.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Read,
    Write,
    Run,
    Boss,
}

/// Una voce delle tabelle è valida; e, dal Pascal, come porta a un'altra tabella nella memoria della scheda.
const VALID: u64 = 1;
const DIR: u64 = 1 << 1;
/// L'indirizzo dentro una voce, dal Pascal.
fn to(e: u64) -> u64 {
    (e & 0x3f_ffff_ffff_ff00) << 4
}

/// Ciò che mostra una voce: dove, se in RAM, se solo a chi comanda, se da leggere e basta.
#[derive(Clone, Copy)]
struct Leaf {
    at: u64,
    out: bool,
    kept: bool,
    fixed: bool,
}

/// Dove un'Ampere tiene i registri che i piccoli processori prima non avevano, e di chi sono.
const SIDES: [(u32, usize); 3] = [(0x84_1000, 0), (0x84_9c00, 1), (0x11_1000, 3)];
fn side(at: u32) -> Option<(usize, u32)> {
    SIDES.iter().find(|s| (s.0..s.0 + 0x700).contains(&at)).map(|s| (s.1, at - s.0 + 0x1000))
}

struct Launch {
    qmd: [u32; 64],
    /// Non finirà mai.
    stuck: bool,
}

/// Un programma letto dai bit: per un Maxwell o un Pascal, o dalle Turing in poi.
enum Text {
    Old(Vec<Ins>),
    New(Vec<sm70::Ins>),
}

struct Dev {
    m: &'static Model,
    now: u64,
    /// Quando una Turing o un'Ampere finisce di accendersi: prima non le si parla.
    awake: u64,
    clock: u64,
    dice: Rng,
    /// Ciò che succederà, quando, e a quale motore: se si spegne non succede più.
    later: Vec<(u64, u32, Box<dyn FnOnce(&mut Dev)>)>,
    blocks: BTreeMap<u64, Block>,
    next: u64,
    quota: Option<usize>,
    /// La memoria della scheda, mischiata coi resti di chi c'era prima; ciò che la CPU ci ha scritto e non è
    /// ancora arrivato, e da quale strada (vero = la finestra).
    vram: Vec<u32>,
    /// Parole che mancano fra i due pezzi di una memoria enorme.
    far: usize,
    wet: Vec<(usize, u32, bool)>,
    pending: HashMap<usize, u32>,
    regs: HashMap<u32, u32>,
    /// I motori accesi; da quando uno è acceso o spento.
    lit: u32,
    since: HashMap<u32, u64>,
    /// La finestra della CPU: quanto è grande, con quali tabelle, e la pagina aperta.
    reach: u64,
    view: Option<u64>,
    page: u64,
    /// Voci delle tabelle e pagine già tradotte; se c'era posto per dimenticarne.
    lists: HashMap<(u64, u64), [u64; 8]>,
    tlb: HashMap<(u64, u64), Option<Leaf>>,
    /// Le radici dimenticate almeno una volta: delle altre può sapere cose di chi c'era prima.
    fresh: BTreeSet<u64>,
    space_left: bool,
    falcons: [Falcon; 4],
    /// Le tabelle date a chi ha eseguito l'ACR.
    helper: u64,
    /// La ROM, e ciò che c'è dentro.
    rom: Vec<u8>,
    fan: Option<Fan>,
    calm: Vec<(u32, u32)>,
    /// La memoria chiusa all'accensione, e quella chiusa dai firmware.
    closed: bool,
    shut: (u64, u64),
    grid: Grid,
    /// Non risponde più, da questo passo.
    deaf: Option<&'static str>,

    /// La coda: lo spazio e chi la usa; invii presi e messi; lo slot in corso e quante parole ne restano.
    on: Option<(u64, u64)>,
    top: u64,
    door: u64,
    ring: u64,
    get: u64,
    put: u64,
    batch: Option<(u64, u64)>,
    /// Il comando che aspetta i lanci ha già fatto dimenticare le cache; in questo slot i descrittori già letti
    /// sono stati dimenticati, come fa sempre Mesa.
    early: bool,
    clear: bool,
    class: u32,
    host: [u32; 4],
    /// Dove ha scritto l'ultimo invio finito, e quale.
    count: Option<(Place, u32)>,
    state: HashMap<u32, u32>,
    running: Vec<Launch>,
    /// Ciò che la coda ha scritto e non è ancora in RAM.
    posted: Vec<(Place, Vec<u32>)>,
    fuse: Option<u32>,
    /// Le cache: dati letti, dati scritti, argomenti, programmi, descrittori.
    near: HashMap<u64, u32>,
    dirty: BTreeMap<u64, u32>,
    consts: HashMap<u64, u32>,
    code: HashMap<u64, Rc<Text>>,
    skeds: HashMap<u64, [u32; 64]>,
    /// Byte di memoria del blocco dell'ultimo lancio che ne aveva.
    shared: u32,
    cuts: u32,
    taken: u64,
    writes: u32,
    notes: Vec<String>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Dev>>);

impl Dev {
    fn new(m: &'static Model) -> Dev {
        let mut regs: HashMap<u32, u32> = registers(m).into_iter().chain(queues(m)).map(|(r, v, _)| (r, v)).collect();
        let units = units(m);
        regs.insert(0x2_24fc, (units.len() as u32) << 20 | 0x5_1234);
        regs.extend((if m.last() { 0x2_2800 } else { 0x2_2700 }..).step_by(4).zip(units));
        let on = if m.old() { PMU } else if m.closed { NVDEC | if m.alone { 0 } else { SEC2 } } else { 0 };
        regs.extend([(0, m.chip.1), (0x61_9f04, m.video[0]), (0x61_0010, m.video[1] & if m.new() { 0xf } else { !0 })]);
        regs.extend((!m.last()).then_some((0x2_1c04, m.blind as u32)));
        let (rom, fan, calm) = if m.old() { rom(m) } else { Default::default() };
        Dev {
            m,
            now: 1000,
            awake: if m.new() { 1900 } else { 0 },
            clock: 0,
            dice: Rng(m.size + m.list as u64),
            later: vec![],
            blocks: BTreeMap::new(),
            next: 0x12_3456_7000,
            quota: None,
            vram: vec![0; if m.size > FAR { 2 * KEPT } else { m.size } as usize / 4],
            far: if m.size > FAR { ((FAR - KEPT) / 4) as usize } else { 0 },
            wet: vec![],
            pending: HashMap::new(),
            regs,
            lit: 0x4000_0121 | on,
            since: HashMap::new(),
            reach: 256 * MB,
            view: None,
            page: 0,
            lists: HashMap::new(),
            tlb: HashMap::new(),
            fresh: BTreeSet::new(),
            space_left: false,
            // Con ancora dentro i resti del firmware del computer.
            falcons: [0, 1, 2, 3].map(|k| Falcon { text: [(0, (0, false, vec![]))].into(), regs: small(k, m), job: if k == 2 { Job::Fan } else { Job::Idle }, ..Falcon::default() }),
            helper: 0,
            rom,
            fan: Some(fan).filter(|_| m.old()),
            calm,
            closed: m.closed,
            shut: (0, 0),
            grid: Grid::default(),
            deaf: None,
            on: None,
            top: 0,
            door: 0,
            ring: 0,
            get: 0,
            put: 0,
            batch: None,
            early: false,
            clear: false,
            class: 0,
            host: [0; 4],
            count: None,
            state: HashMap::new(),
            running: vec![],
            posted: vec![],
            fuse: None,
            near: HashMap::new(),
            dirty: BTreeMap::new(),
            consts: HashMap::new(),
            code: HashMap::new(),
            skeds: HashMap::new(),
            shared: 0,
            cuts: 0,
            taken: 0,
            writes: 0,
            notes: vec![],
        }
    }

    fn after(&mut self, unit: u32, us: u64, f: impl FnOnce(&mut Dev) + 'static) {
        let us = us + self.dice.next() as u64 % (us + 1);
        self.later.push((self.now + us, unit, Box::new(f)));
    }

    fn hears(&self, what: &str) -> bool {
        self.deaf != Some(what)
    }

    // La memoria.

    fn peek(&self, i: usize) -> u32 {
        self.vram[spot(self.far, i)] ^ junk(i)
    }
    fn poke(&mut self, i: usize, v: u32) {
        self.vram[spot(self.far, i)] = v ^ junk(i);
    }

    /// Ciò che in memoria non è del driver: l'inizio e la fine, le uscite video, il pezzo chiuso.
    fn secret(&self, at: u64, len: u64) -> bool {
        let mut no = vec![(0, 256 << 10), (self.m.size - MB, self.m.size), self.shut];
        if !self.m.blind {
            no.extend(self.m.video.iter().zip([MB, 64 << 10, PAGE]).filter(|(v, _)| **v & 3 == 1).map(|(v, n)| ((*v as u64 & !0xf) << 8, ((*v as u64 & !0xf) << 8) + n)));
        }
        no.iter().any(|(from, to)| at < *to && at + len > *from)
    }

    /// La CPU scrive o legge nella memoria della scheda, da una delle due strade.
    fn write(&mut self, at: u64, v: u32, bar: bool) {
        assert!(at % 4 == 0 && !self.closed && !self.secret(at, 4), "la CPU scrive {at:#x} nella memoria della scheda");
        self.wet.push(((at / 4) as usize, v, bar));
        *self.pending.entry((at / 4) as usize).or_default() += 1;
    }
    fn read(&self, at: u64, bar: bool) -> u32 {
        let i = (at / 4) as usize;
        self.wet.iter().rev().find(|w| w.0 == i && w.2 == bar).map_or(self.peek(i), |w| w.1)
    }

    /// Le prime `n` scritture della CPU arrivano. Una strada può fare prima dell'altra.
    fn land(&mut self, n: usize) {
        let last = self.dice.next() % 2 == 0;
        self.lands(last, n);
    }
    /// Quelle della strada `last` per ultime.
    fn lands(&mut self, last: bool, n: usize) {
        self.wet.sort_by_key(|w| w.2 == last);
        for (i, v, _) in self.wet.drain(..n).collect::<Vec<_>>() {
            self.poke(i, v);
            let left = self.pending.get_mut(&i).unwrap();
            *left -= 1;
            if *left == 0 {
                self.pending.remove(&i);
            }
        }
    }

    /// La scheda legge `n` parole della sua memoria, che devono essere arrivate.
    fn own(&self, at: u64, n: usize) -> Vec<u32> {
        assert!(at % 4 == 0 && at + 4 * n as u64 <= self.m.size);
        let i = (at / 4) as usize;
        assert!((i..i + n).all(|i| !self.pending.contains_key(&i)), "{at:#x} non è ancora arrivata");
        (i..i + n).map(|i| self.peek(i)).collect()
    }

    /// Lo spazio di indirizzi di chi sta a `who`: dove cominciano le tabelle; dal Pascal, nel formato nuovo e
    /// con pagine medie da 64 KB. In una Turing è il primo di 64, e gli altri non ci sono (`gv100_vmm_join`).
    fn space(&self, who: u64) -> u64 {
        assert!(who % PAGE == 0 && !self.secret(who, PAGE));
        let w = self.own(who + 0x200, 4);
        let (top, end) = (pair(w[0], w[1]), pair(w[2], w[3]));
        assert_eq!(top & 0xfff, if self.m.old() { 0 } else { 1 << 10 | 1 << 11 }, "tabelle {top:#x}");
        assert!(end & 0xfff == 0xfff && end < 1 << 49);
        assert!(self.fresh.contains(&(top & !0xfff)), "tabelle con voci di chi c'era prima");
        if self.m.new() {
            let s = self.own(who + 0x298, 2 + 4 * 64);
            assert_eq!((self.own(who + 0x218, 2), &s[..2]), (vec![0; 2], &[1, 0][..]));
            assert!((0..).zip(s[2..].chunks(4)).all(|(i, s)| *s == if i == 0 { [w[0], w[1], 0, 0] } else { [1, 1, 0, 0] }), "i 64 spazi di {who:#x}");
        }
        top & !0xfff
    }

    /// Otto voci in fila, che possono essere vecchie.
    fn voice(&mut self, top: u64, at: u64) -> u64 {
        assert!(at < self.m.size && !self.secret(at, 8), "tabella delle pagine a {at:#x}");
        let (vram, far) = (&self.vram, self.far);
        let read = |i: usize| vram[spot(far, i)] ^ junk(i);
        self.lists.entry((top, at / 64)).or_insert_with(|| core::array::from_fn(|k| { let i = (at / 64 * 16) as usize + 2 * k; pair(read(i), read(i + 1)) }))[(at / 8 % 8) as usize]
    }

    /// La scheda guarda avanti da sé: di un indirizzo qualunque si segna ciò che trova, anche niente.
    fn glance(&mut self, top: u64) {
        let r = self.dice.next() as u64;
        let va = if r % 2 == 0 { (4 << 30) + r % (32 * MB) } else { (16 << 30) + r % self.m.size };
        if self.m.old() {
            let e = self.voice(top, top + 8 * (va >> 27));
            for (t, shift) in [(e & 0xffff_ffff, 17), (e >> 32, 12)].into_iter().filter(|t| t.0 & 0xf == 1) {
                self.voice(top, ((t & !0xf) << 8) + 8 * (va % (128 * MB) >> shift));
            }
            return;
        }
        let mut t = top;
        for (shift, n) in [(47, 4), (38, 512), (29, 512)] {
            let e = self.voice(top, t + 8 * (va >> shift & (n - 1)));
            if e & 0xff != DIR {
                return;
            }
            t = to(e);
        }
        self.voice(top, t + 16 * (va >> 21 & 0xff));
    }

    /// Quanta memoria della scheda mostra una voce grande.
    fn wide(&self) -> u64 {
        if self.m.old() { 128 << 10 } else { 2 * MB }
    }

    /// Dove porta una voce, se è fatta bene: nella scheda a pagine grandi (`big`), in RAM a pagine da 4 KB,
    /// coerente e mai in cache.
    fn leaf(&self, e: u64, big: bool) -> Leaf {
        let (at, how, host, kept, fixed) = if self.m.old() {
            ((e & 0xffff_fff0) << 8, e & !0xffff_fff0, 2 << 33 | 1 << 32, 1 << 1, 1 << 2)
        } else {
            (to(e), e & !0x3f_ffff_ffff_ff00, 2 << 1 | 1 << 3, 1 << 5, 1 << 6)
        };
        if big {
            assert!(how & !(kept | fixed) == VALID && at % self.wide() == 0 && at + self.wide() <= self.m.size, "voce {e:#x}");
        } else {
            assert_eq!(how, VALID | host, "voce {e:#x}");
        }
        Leaf { at, out: !big, kept: how & kept != 0, fixed: how & fixed != 0 }
    }

    /// Ciò che si vede a `va`, e quanta memoria mostra quella voce.
    fn walk(&mut self, top: u64, va: u64) -> (Option<Leaf>, u64) {
        if self.m.old() {
            // Una voce ogni 128 MB: la metà bassa porta alle pagine grandi, l'alta a quelle da 4 KB.
            assert!(va < 512 * 128 * MB);
            let e = self.voice(top, top + 8 * (va >> 27));
            let (t, shift) = if e >> 32 == 0 { (e, 17) } else { (e >> 32, 12) };
            assert!(e == 0 || t & 0xf == 1 && (e as u32 == 0 || e >> 32 == 0), "tabella {e:#x}");
            let p = if e == 0 { 0 } else { self.voice(top, ((t & !0xf) << 8) + 8 * (va % (128 * MB) >> shift)) };
            return ((p > 0).then(|| self.leaf(p, shift == 17)), if p > 0 { 1 << shift } else { PAGE });
        }
        assert!(va < 1 << 49);
        let mut t = top;
        for (shift, n) in [(47, 4), (38, 512), (29, 512)] {
            let e = self.voice(top, t + 8 * (va >> shift & (n - 1)));
            if e == 0 {
                return (None, PAGE);
            }
            assert_eq!(e & 0xff, DIR, "tabella {e:#x}");
            t = to(e);
        }
        let at = t + 16 * (va >> 21 & 0xff);
        let (one, two) = (self.voice(top, at), self.voice(top, at + 8));
        assert!(one == 0 || two == 0);
        if one > 0 {
            return (Some(self.leaf(one, true)), 2 * MB);
        }
        if two == 0 {
            return (None, PAGE);
        }
        assert_eq!(two & 0xff, DIR, "tabella {two:#x}");
        let e = self.voice(top, to(two) + 8 * (va >> 12 & 511));
        ((e > 0).then(|| self.leaf(e, false)), PAGE)
    }

    fn place(&mut self, top: u64, va: u64, how: How) -> Place {
        assert_eq!(va % 4, 0);
        let e = match self.tlb.get(&(top, va / PAGE)) {
            Some(e) => *e,
            None => {
                let (e, len) = self.walk(top, va);
                let e = e.map(|e| Leaf { at: e.at + va % len / PAGE * PAGE, ..e });
                self.tlb.insert((top, va / PAGE), e);
                e
            }
        };
        let e = e.unwrap_or_else(|| panic!("la scheda tocca {va:#x}, che non vede"));
        assert!(!e.kept || how == How::Boss, "un programma tocca {va:#x}, che è del motore");
        assert!(!e.fixed || how != How::Write, "un programma scrive {va:#x}, che è di un programma");
        assert!(e.fixed || how != How::Run, "a {va:#x} c'è un programma che gli altri possono riscrivere");
        let at = e.at + va % PAGE;
        if e.out { self.ram(at) } else { Own((at / 4) as usize) }
    }

    /// Una parola di RAM, che deve essere del driver.
    fn ram(&self, at: u64) -> Place {
        let (bus, b) = self.blocks.range(..=at).next_back().expect("fuori dalla RAM");
        assert!(at - bus < b.len as u64, "la scheda tocca {at:#x}, che non è più del driver");
        Out((b.cpu + (at - bus) as usize) as *mut u32)
    }

    fn load(&self, p: Place) -> u32 {
        match p {
            // SAFETY: dentro un blocco vivo.
            Out(p) => unsafe { p.read_volatile() },
            Own(i) => {
                assert!(!self.pending.contains_key(&i), "{:#x} non è ancora arrivata", 4 * i);
                self.peek(i)
            }
        }
    }
    fn store(&mut self, p: Place, v: u32) {
        match p {
            // SAFETY: dentro un blocco vivo; il driver non lo sta leggendo.
            Out(p) => unsafe { p.write_volatile(v) },
            Own(i) => {
                assert!(!self.secret(4 * i as u64, 4), "la scheda scrive {:#x}, che non è del driver", 4 * i);
                self.poke(i, v)
            }
        }
    }
    fn fetch(&mut self, top: u64, va: u64, how: How) -> u32 {
        let p = self.place(top, va, how);
        self.load(p)
    }

    /// Tutto ciò che mostrano le tabelle da `root` in poi, e a che indirizzo. Dove stanno loro va in `hidden`.
    fn leaves(&self, root: u64, hidden: &mut BTreeSet<u64>) -> Vec<(u64, Leaf)> {
        let mut read = |t: u64, n: u64| {
            for p in (t..t + 8 * n).step_by(PAGE as usize) {
                assert!(hidden.insert(p) && !self.secret(p, PAGE), "tabella {p:#x} due volte");
            }
            (0..).zip(self.own(t, 2 * n as usize).chunks(2).map(|e| pair(e[0], e[1]))).filter(|e: &(u64, u64)| e.1 > 0).collect::<Vec<_>>()
        };
        let mut all = vec![];
        if self.m.old() {
            for (k, e) in read(root, 512) {
                for (t, n, shift) in [(e & 0xffff_ffff, 1024, 17), (e >> 32, 32768, 12)].into_iter().filter(|t| t.0 > 0) {
                    assert_eq!(t & 0xf, 1);
                    all.extend(read((t & !0xf) << 8, n).into_iter().map(|(i, e)| ((k << 27) + (i << shift), self.leaf(e, shift == 17))));
                }
            }
            return all;
        }
        // Una tabella, quale parte dello spazio mostra, a quale livello: il primo ha voci doppie.
        let mut tables = vec![(root, 0, 4)];
        while let Some((t, base, level)) = tables.pop() {
            let (n, shift) = [(512, 12), (512, 20), (512, 29), (512, 38), (4, 47)][level];
            for (k, e) in read(t, n) {
                let at = base + ((k & if level == 1 { !1 } else { !0 }) << shift);
                if level > 0 && (level > 1 || k % 2 == 1) {
                    assert_eq!(e & 0xff, DIR);
                    tables.push((to(e), at, level - 1));
                } else {
                    all.push((at, self.leaf(e, level == 1)));
                }
            }
        }
        all
    }

    /// Dove sta la fila delle code.
    fn runs(&self) -> u64 {
        let list = if self.m.last() { self.m.run()[0] + 0x80 } else { 0x2b00 + 16 * self.m.list };
        let at = |r| self.regs[&(list + r)];
        if self.m.new() { pair(at(0), at(4)) } else { (self.regs[&0x2270] as u64) << 12 }
    }

    /// Tutto ciò che i programmi vedono: niente di ciò che è solo del driver, e in RAM solo roba sua.
    /// Quante pagine di RAM.
    fn seen(&mut self) -> usize {
        assert!(self.wet.is_empty());
        let (view, who) = (((self.regs[&0x1704] & 0xfff_ffff) as u64) << 12, self.on.unwrap().1);
        let (top, list) = (self.space(who), self.runs());
        let spare = [0x10_0cc8, 0x10_0ccc].map(|r| (self.regs[&r] as u64) << 8);
        let mut hidden: BTreeSet<u64> = [view, who, self.helper, list, self.door, spare[0], spare[1]].into();
        assert_eq!(hidden.len(), 7);
        hidden.extend((self.shut.0..self.shut.1).step_by(PAGE as usize));
        let (mut own, mut n) = (vec![], 0);
        for root in [self.space(view), top] {
            for (va, e) in self.leaves(root, &mut hidden) {
                // Sotto i 4 GB stanno le finestre dove un programma vede la sua memoria.
                assert!(root != top && !e.out || va >= 1 << 32);
                if e.out {
                    assert!(self.blocks.range(..=e.at).next_back().is_some_and(|(bus, b)| e.at - bus < b.len as u64), "vede {:#x}, che non è più del driver", e.at);
                    n += 1;
                } else if root == top {
                    own.push(e.at);
                }
            }
        }
        assert!(own.iter().all(|at| hidden.range(at..&(at + self.wide())).next().is_none()), "i programmi vedono ciò che è del driver");
        // E vedono tutta la memoria libera, lo schermo, e ciò che il driver tiene fra i 10 e i 38 MB.
        let screen = (self.m.frame + PITCH as u64 * HIGH as u64).div_ceil(2 * MB) - self.m.frame / (2 * MB);
        assert_eq!(own.len() as u64 * self.wide(), (self.m.free + 28 + 2 * screen) * MB);
        n
    }
}

// I registri.

impl Dev {
    /// Un motore acceso da abbastanza tempo.
    fn powered(&self, unit: u32, at: u32) {
        assert!(self.lit & unit != 0, "registro {at:#x} di un motore spento");
        assert!(self.since.get(&unit).is_none_or(|t| self.now >= t + 20), "registro {at:#x} di un motore appena acceso");
    }

    /// Il numero di un registro in questa scheda finta: quello che ha in un Pascal. Dalle Turing dov'era prima non
    /// c'è più niente.
    fn name(&self, at: u32) -> u32 {
        if !self.m.new() {
            return at;
        }
        assert!(self.now >= self.awake || matches!(at, 0x11_8128 | 0x11_8234), "registro {at:#x} prima che la scheda sia accesa");
        assert!(!matches!(at, 0x8_4000..=0x8_7fff) && MOVED.iter().all(|m| m.0 != at && (m.0 ^ 0x8_7000 ^ 0x84_0000) != at), "questa scheda non ha {at:#x}");
        let dec = if self.m.last() { 0x84_8000 } else { 0x83_0000 };
        match at {
            _ if MOVED.iter().any(|m| m.1 == at) => MOVED.iter().find(|m| m.1 == at).unwrap().0,
            _ if at & !0xfff == dec => at ^ dec ^ 0x8_4000,
            0x84_0000..=0x84_0fff => at ^ 0x84_0000 ^ 0x8_7000,
            _ => at,
        }
    }

    fn get(&mut self, at: u32) -> u32 {
        let (at, new, last) = (self.name(at), self.m.new(), self.m.last());
        if let (Some((k, r)), true) = (side(at), last) {
            return self.ask(k, r);
        }
        match at {
            0x200 if !last => return self.lit,
            // Come va la sua accensione, che lei dice solo da un certo punto in poi.
            0x11_8128 if new => return 0x5a50 | (self.now + 300 >= self.awake) as u32,
            0x11_8234 if new && self.now + 300 < self.awake => return 0xbadf_51ff,
            0x11_8234 if new => return if self.now >= self.awake { 0x7ff } else { 0x6b5 },
            0x1f_a80c if new => return 0x21 | (self.closed as u32) << 4,
            // Da dove a dove è chiusa la memoria, con altro in fondo.
            0x1f_a81c if last => return (self.shut.0 >> 8) as u32 | 5,
            0x1f_a820 if last => return (self.shut.1.saturating_sub(0x2_0000) >> 8) as u32 | 0x3c,
            0x70_0000..=0x7f_ffff => {
                assert!((self.regs[&0x1710] == 0 || !self.hears("finestra")) && self.since.contains_key(&0), "la finestra fra i registri non è ancora lì");
                return self.read(((self.regs[&0x1700] as u64) << 16) + (at & 0xf_ffff) as u64, false);
            }
            0x1700 => _ = self.since.insert(0, 0),
            // C'è posto per una richiesta (non sempre), e quella di prima è fatta.
            0x10_0c80 if !new => {
                self.space_left = self.hears("tabelle") && self.dice.next() % 2 == 0;
                return self.regs[&at] | (self.space_left as u32) << 20 | ((self.regs[&0x10_0cbc] == 0) as u32) << 15;
            }
            // La ROM, finché la scheda non la tiene per sé.
            0x30_0000..=0x3f_ffff if self.m.old() => {
                assert_eq!(self.regs[&0x8_8050] & 1, 0, "la ROM non si lascia leggere");
                let i = (at & 0xf_ffff) as usize;
                assert!(self.rom.is_empty() || i < self.rom.len(), "letta la ROM oltre la fine");
                return self.rom.get(i..i + 4).map_or(!0, |b| word(b, 0) as u32);
            }
            0x8_4000..=0x8_4fff if !self.m.old() => return self.ask(1, at & 0xfff),
            0x8_7000..=0x8_7fff if !self.m.old() => return self.ask(0, at & 0xfff),
            0x10_a000..=0x10_afff if self.m.old() => return self.ask(2, at & 0xfff),
            0x11_0000..=0x11_0fff if new => return self.ask(3, at & 0xfff),
            _ if is_grid(at) => {
                self.powered(GRID, at);
                return self.graph(at);
            }
            _ if is_queue(at) => self.powered(FIFO, at),
            _ => {}
        }
        *self.regs.get(&at).unwrap_or_else(|| panic!("letto {at:#x}"))
    }

    fn set(&mut self, at: u32, v: u32) {
        self.writes += 1;
        let (at, new, last) = (self.name(at), self.m.new(), self.m.last());
        if let (Some((k, r)), true) = (side(at), last) {
            return self.tell(k, r, v);
        }
        match at {
            0x70_0000..=0x7f_ffff => {
                assert!(self.since.contains_key(&0), "la finestra fra i registri non è ancora lì");
                return self.write(((self.regs[&0x1700] as u64) << 16) + (at & 0xf_ffff) as u64, v, false);
            }
            0x8_4000..=0x8_4fff if !self.m.old() => return self.tell(1, at & 0xfff, v),
            0x8_7000..=0x8_7fff if !self.m.old() => return self.tell(0, at & 0xfff, v),
            0x10_a000..=0x10_afff if self.m.old() => return self.tell(2, at & 0xfff, v),
            0x11_0000..=0x11_0fff if new => return self.tell(3, at & 0xfff, v),
            // I gruppi di un'Ampere ripartono solo mentre il motore è spento, e ci mettono un millisecondo.
            0x41_a610 if last => {
                assert!(self.lit & GRID == 0 && (v == 0 || v == 1 && self.regs[&at] == 0 && self.now >= self.since[&at] + 1000), "i gruppi ripartono male");
                self.since.insert(at, self.now);
            }
            _ if is_grid(at) => {
                self.powered(GRID, at);
                return self.draw(at, v);
            }
            _ if is_queue(at) => {
                self.powered(FIFO, at);
                return if last { self.track(at, v) } else { self.line(at, v) };
            }
            // Chi si può interrompere.
            0x180 | 0x184 => return *self.regs.get_mut(&(at - 0x20)).unwrap() &= !v,
            0xb8_1610 if new => return *self.regs.get_mut(&0xb8_1608).unwrap() &= !v,
            // Il campanello, dalle Turing: quale fila, quale coda. Ciò che è passato dalla finestra arriva prima.
            0xbb_0090 if new => {
                let (on, n) = if last { (self.m.run()[0] + 0x300, self.m.run()[3]) } else { (0xb6_5000, self.m.list) };
                assert!(self.regs[&on] >> 31 == 1 && self.on.is_some() && v == n << 16, "campanello {v:#x}");
                self.lands(false, self.wet.iter().filter(|w| w.2).count());
                return self.after(FIFO, 1, |d| {
                    d.put = d.own(d.door + 0x8c, 1)[0] as u64;
                    assert!(d.put < 512);
                });
            }
            0x200 if !last => return self.power(v),
            0x200 => assert_eq!(v, !0),
            // Un'Ampere accende i motori da qui: gli altri restano accesi.
            0x600 if last => {
                let [grid, sec2, dec, one, two] = self.m.bits();
                let v = v & (grid | sec2 | dec | one | two);
                assert!(self.regs[&at] & (one | two) & !v == 0, "si spegne un motore di altri");
                self.regs.insert(at, v);
                return self.power(0x4000_0121 | [(grid, GRID), (sec2, SEC2), (dec, NVDEC)].iter().filter(|b| v & b.0 != 0).map(|b| b.1).sum::<u32>());
            }
            0x1700 => {
                assert!(v < 1 << 24);
                self.since.remove(&0);
            }
            0x1704 => {
                assert_eq!(v >> 28, 8);
                assert!(self.view.is_none());
                self.regs.insert(0x1710, 3);
                if self.hears("finestra") {
                    self.after(0, 5, move |d| {
                        d.view = Some(d.space(((v & 0xfff_ffff) as u64) << 12));
                        d.regs.insert(0x1710, 0);
                    });
                }
            }
            0x7_0000 => {
                assert_eq!(v, 1);
                self.regs.insert(at, 2);
                return self.after(0, 3, |d| {
                    d.land(d.wet.len());
                    d.regs.insert(0x7_0000, 0);
                });
            }
            // La scheda dimentica una radice, con tutti i livelli.
            0x10_0cbc => {
                assert!(v == 1 << 31 | 1 && self.regs[&at] == 0 && (new || self.space_left || !self.hears("tabelle")), "dimentica {v:#x}");
                let top = pair(self.regs[&0x10_0cb8], self.regs.get(&0x10_0cec).map_or(0, |v| *v));
                assert_eq!(top & 0xf, 0);
                self.regs.insert(0x10_0cbc, v);
                if self.hears("tabelle") {
                    self.after(0, 3, move |d| {
                        d.tlb.retain(|k, _| k.0 != top << 8);
                        d.lists.retain(|k, _| k.0 != top << 8);
                        d.fresh.insert(top << 8);
                        d.regs.insert(0x10_0cbc, 0);
                    });
                }
                return;
            }
            0x10_0c80 if !new => {
                self.regs.insert(at, v & !0xff_8000);
                return;
            }
            0x10_0cd0 if !self.m.old() && !new => {
                assert_eq!(v, 2);
                self.regs.insert(at, 2 | (self.closed as u32) << 4);
                return;
            }
            0x10_0cd4 if !last => {
                let to = match v {
                    2 => self.shut.0,
                    3 => self.shut.1.saturating_sub(0x2_0000),
                    _ => panic!("zona {v}"),
                };
                self.regs.insert(at, (to >> 8) as u32 | v);
                return;
            }
            0 | 0x160 | 0x164 | 0x1710 | 0x10_0c80 | 0x62_0000..=0x62_ffff | 0x82_0000..=0x82_ffff | 0xb8_1608 | 0x2_1c00..=0x2_2fff | 0x10_0800 | 0x10_0804 | 0x10_0ce0 | 0x11_0000..=0x12_ffff | 0x61_0000..=0x61_ffff => panic!("scritto {at:#x}"),
            _ => {}
        }
        assert!(self.regs.insert(at, v).is_some(), "scritto {at:#x}, che non c'è");
    }

    /// Chi è acceso: chi si spegne dimentica tutto.
    fn power(&mut self, v: u32) {
        assert!(v >> 30 & 1 == 1, "le uscite video si spengono");
        let old = self.lit;
        let small = if self.m.old() { PMU } else if self.m.alone { NVDEC } else { SEC2 | NVDEC };
        let new = v & (0x4000_0121 | FIFO | GRID | small | 1 << 18 | 1 << 21 | 1 << 22);
        self.lit = new;
        for unit in [FIFO, GRID, SEC2, NVDEC, PMU].into_iter().filter(|u| (old ^ new) & u != 0) {
            let on = new & unit != 0;
            assert!(!on || self.since.get(&unit).is_none_or(|t| self.now >= t + 20 || unit & (FIFO | GRID) == 0), "riacceso troppo presto");
            let rest = self.now - self.since.insert(unit, self.now).unwrap_or(self.now);
            self.later.retain(|l| l.1 != unit);
            match unit {
                FIFO if !on => {
                    self.halt();
                    self.regs.extend(queues(self.m).into_iter().map(|(r, v, _)| (r, v)));
                }
                GRID if !on => {
                    self.halt();
                    self.grid = Grid::default();
                    self.regs.extend(self.m.last().then_some((0x41_a610, 2)));
                }
                GRID => {
                    assert!(!self.m.last() || self.regs[&0x41_a610] == 1, "i gruppi non sono ripartiti");
                    self.grid.rest = rest;
                }
                SEC2 => self.blank(0),
                NVDEC => self.blank(1),
                PMU => self.blank(2),
                _ => {}
            }
        }
    }

    /// Un registro della fila delle code.
    fn line(&mut self, at: u32, v: u32) {
        let old = *self.regs.get(&at).unwrap_or_else(|| panic!("scritto {at:#x}, che non c'è"));
        // La fila è nuova: la scheda la guarda, e poi lo dice.
        let look = |d: &mut Dev, state: u32, bit: u32| {
            d.regs.insert(state, bit);
            if d.hears("fila") {
                d.after(FIFO, 30, move |d| {
                    d.board();
                    d.regs.insert(state, 0);
                });
            }
        };
        let v = match at {
            // Una Turing vuole l'indirizzo in due metà, e per ultimo quante voci ha.
            0x2b00..=0x2bff => {
                assert_eq!((at - 0x2b00) / 16, self.m.list);
                match at % 16 {
                    8 => {
                        assert_eq!(v, 2);
                        look(self, at + 4, 1 << 15);
                    }
                    12 => panic!("scritto {at:#x}"),
                    _ => assert_eq!(self.regs[&(at | 12)], 0, "la fila si sposta mentre la scheda la guarda"),
                }
                v
            }
            // Si azzerano scrivendoci uno.
            0x2100 | 0x4_0108 | 0x4_0148 | 0x4_2108 | 0x4_2148 | 0x4_4108 | 0x4_4148 => old & !v,
            0x80_0000 => {
                assert!(self.on.is_none(), "slegata mentre lavora");
                v
            }
            // Bit 10: via; bit 11: ferma. La scheda si segna a che punto era.
            0x80_0004 => {
                if let (Some((_, who)), true) = (self.on, v >> 11 & 1 == 1) {
                    (0..128).for_each(|i| self.poke((who / 4) as usize + i, 0x5555_5555));
                }
                (old | v >> 10) & 1 & !(v >> 11)
            }
            0x2274 => {
                let n = v >> 20;
                assert_eq!((v & 0xf_ffff, n), (2, self.m.list), "fila {v:#x}");
                look(self, 0x2284 + 8 * n, 1 << 20);
                v
            }
            0x2004 | 0x2284..=0x2304 | 0x2640 | 0x2800..=0x280c | 0x252c => panic!("scritto {at:#x}"),
            _ => v,
        };
        self.regs.insert(at, v);
    }

    /// Lo stesso, in un'Ampere: la fila non si spegne mai, e nemmeno chi legge i comandi delle sue code.
    fn track(&mut self, at: u32, v: u32) {
        let [run, chan, reader, _] = self.m.run();
        let reg = move |d: &Dev, r: u32| d.regs[&(run + r)];
        // Le interruzioni si accendono da una parte e si spengono da un'altra.
        if let Some(off) = [0x140, 0x148].iter().position(|r| run + r == at) {
            return *self.regs.get_mut(&(run + [0x120, 0x128][off])).unwrap() &= !v;
        }
        let old = *self.regs.get(&at).unwrap_or_else(|| panic!("scritto {at:#x}, che non c'è"));
        let new = match at.wrapping_sub(run) {
            // Si azzerano scrivendoci uno.
            0x100 => old & !v,
            _ if at >= reader && matches!(at & 0x7ff, 0x108 | 0x148) => old & !v,
            0x120 | 0x128 => old | v,
            _ if at >= reader && matches!(at & 0x7ff, 0x170 | 0x180) => old | v,
            // La fila nuova: dove, e per ultimo quante voci ha. La scheda la guarda quando è libera di andare.
            0x80 | 0x84 | 0x88 => {
                assert!(reg(self, 0x8c) >> 15 & 1 == 0 || !self.hears("fila"), "la fila si sposta mentre la scheda la guarda");
                if at == run + 0x88 {
                    assert!(matches!(v, 0 | 2));
                    self.regs.insert(run + 0x8c, 1 << 15 | 0x21);
                }
                v
            }
            // Il campanello di una coda appena partita.
            0x90 => {
                assert_eq!((v, self.regs[&chan]), (0, 2));
                1
            }
            0x94 => {
                assert_eq!((v ^ old) & !1, 0);
                v
            }
            // Chi legge i comandi lasci ciò che sta facendo.
            0x98 => {
                assert_eq!(v, 0);
                1 << 21 | (self.dice.next() % 2) << 20
            }
            0x300 => {
                assert_eq!((v ^ old) << 1, 0);
                v
            }
            // La coda: parte, solo se è nuova; si ferma; torna nuova, solo quando chi legge i comandi l'ha lasciata.
            _ if at == chan => match v {
                2 => {
                    assert_eq!(old, 0, "una coda già usata");
                    self.regs.insert(run + 0x90, 0);
                    2
                }
                3 => 8,
                _ => {
                    let gone = self.on.is_none() && reg(self, 0x98) >> 20 == 0 && self.regs[&(reader + 0x15c)] >> 13 & 7 == 0;
                    assert!(v == !0 && gone, "la coda è ancora di chi legge i comandi");
                    0
                }
            },
            _ => panic!("scritto {at:#x}"),
        };
        self.regs.insert(at, new);
        // Una fila vuota la prende con comodo.
        if matches!(at.wrapping_sub(run), 0x88 | 0x94) && self.hears("fila") {
            self.after(FIFO, if reg(self, 0x88) == 0 { 50_000 } else { 30 }, move |d| {
                if reg(d, 0x94) & 1 == 0 && reg(d, 0x8c) >> 15 & 1 == 1 {
                    if reg(d, 0x88) == 2 {
                        d.board();
                    }
                    d.regs.insert(run + 0x8c, 0x21);
                }
            });
        }
    }

    /// Chi legge i comandi di un'Ampere lascia la coda, se glielo si è chiesto, appena niente gira più: scrive
    /// ciò che restava da scrivere, e nella sua pagina a che punto era.
    fn quit(&mut self) {
        let [run, _, reader, _] = self.m.run();
        if self.regs[&(run + 0x98)] >> 20 == 0 || !self.running.is_empty() {
            return;
        }
        if let Some((_, who)) = self.on.take() {
            self.post(self.posted.len());
            (0..128).for_each(|i| self.poke((who / 4) as usize + i, 0x5555_5555));
            self.blur();
            // Lo dice in due posti, in un ordine qualunque.
            if self.dice.next() % 2 == 0 {
                self.regs.insert(reader + 0x15c, 0x11);
                return;
            }
            self.after(0, 20, move |d| _ = d.regs.insert(reader + 0x15c, 0x11));
        }
        self.regs.insert(run + 0x98, 0);
    }

    // I piccoli processori.

    fn blank(&mut self, k: usize) {
        // Si spegne o riparte solo dopo aver chiuso le sue porte e le sue interruzioni; in un'Ampere anche dopo che
        // ha detto di essere fermo, o dopo un po' che si aspetta.
        let (f, (name, unit)) = (&self.falcons[k], SMALL[k]);
        let done = !self.m.last() || f.still || f.asked.is_some_and(|t| self.now >= t + 150);
        assert!(k < 3 && self.lit & unit != 0 || done && (f.regs[&0x48] & 3, f.regs[&0x14]) == (0, !0), "{name} spento mentre lavora");
        let wait = if self.hears(name) { self.dice.next() as u64 % 60 } else { 1 << 40 };
        self.later.retain(|l| l.1 != unit);
        let mut regs = small(k, self.m);
        // Dopo, in un'Ampere può essere scelto l'uno o l'altro dei due processori.
        if self.m.last() && self.dice.next() % 2 == 0 {
            regs.entry(0x1668).and_modify(|v| *v = 1);
        }
        let held = self.falcons[k].held;
        self.falcons[k] = Falcon { held, clean: self.now + wait, regs, data: vec![0xdead_beef; 0x2000], far: vec![0; 0x800], ..Falcon::default() };
    }

    /// È acceso, e le sue memorie sono a zero? Prima di allora si toccano solo i registri per aspettarlo; in
    /// un'Ampere anche quello per scegliere quale processore serve, e poi quelli per fermarlo.
    fn ready(&self, k: usize, r: u32) -> bool {
        let (f, last) = (&self.falcons[k], self.m.last());
        let on = (self.lit & SMALL[k].1 != 0 || k == 0 && self.m.alone) && !f.held;
        let mine = on && f.regs.get(&0x1668).is_none_or(|v| *v == 1);
        let calm = mine && (self.now >= f.clean || last && matches!(r, 0x14 | 0x48)) || !self.hears(SMALL[k].0);
        assert!(calm || r == 0x40 || r == if last { 0xf4 } else { 0x10c } || matches!(r, 0x3c0 | 0x1668) && matches!(k, 0 | 3), "registro {r:#x} di {k} prima che sia pronto");
        on
    }

    fn ask(&mut self, k: usize, r: u32) -> u32 {
        let (on, now, m) = (self.ready(k, r), self.now, self.m);
        let f = &mut self.falcons[k];
        let dirty = now < f.clean || !f.touched;
        match r {
            0x3c0 => return f.held as u32,
            _ if !on => return 0xbadf_1000,
            // Se le memorie sono a zero, e se è fermo, dopo che glielo si è chiesto: non sempre lo dice.
            0xf4 if m.last() => {
                if (f.regs[&0x48] & 3, f.regs[&0x14]) == (0, !0) {
                    f.still |= now >= *f.asked.get_or_insert(now) + 40 && m.list % 2 == 0;
                }
                return 1 << 10 | (dirty as u32) << 12 | (f.still as u32) << 31;
            }
            0x10c if !m.last() => return f.regs[&r] | if dirty { 6 } else { 0 },
            0xdc if k != 2 && !m.last() => return f.bound << 12,
            0x1c4 | 0xac4 => {
                let p = f.regs.get_mut(&(r - 4)).unwrap();
                assert_eq!(*p >> 24, 2);
                let i = (*p & 0xffff) as usize / 4;
                *p += 4;
                return if r == 0x1c4 { f.data[i] } else { f.far[i] };
            }
            _ => {}
        }
        *f.regs.get(&r).unwrap_or_else(|| panic!("letto {r:#x} di {k}"))
    }

    fn tell(&mut self, k: usize, r: u32, v: u32) {
        let on = self.ready(k, r);
        let unit = SMALL[k].1;
        let f = &mut self.falcons[k];
        match r {
            // Giù almeno per 10 microsecondi. Da spento non lo sente.
            0x3c0 if v == 1 => return (f.held, f.clean) = (true, self.now + 10),
            0x3c0 => {
                assert!(v == 0 && f.held && self.now >= f.clean);
                f.held = false;
                return if k == 3 || self.m.alone || self.lit & SEC2 != 0 { self.blank(k) };
            }
            _ if !on => return,
            0x40 => f.touched = true,
            // Serve l'altro processore: ci mette un po'.
            0x1668 => {
                assert_eq!((v, f.regs.insert(r, 0)), (0, Some(0x11)));
                return self.after(unit, 5, move |d| _ = d.falcons[k].regs.insert(r, 1));
            }
            // Si prende 256 byte di RAM, com'è, e li mette dove gli si dice: programma protetto, o dati.
            0x110 | 0x114 | 0x11c | 0x128 if self.m.last() => assert_eq!(f.regs[&0x118], 2, "cambia mentre copia"),
            0x118 if self.m.last() => {
                let at = |r| f.regs[&r];
                assert!(matches!(v, 0x614 | 0x600) && at(0x118) == 2 && (at(0x10c), at(0x600) & 0x1_0007, at(0x624) >> 7) == (0, 5, 1), "copia {v:#x}");
                f.regs.insert(r, v);
                if self.hears("RAM") {
                    self.after(unit, 5, move |d| d.haul(k));
                }
                return;
            }
            4 => {
                assert!(v & 0x10 == 0 || !self.m.new(), "Linux qui non lo fa");
                return *f.regs.get_mut(&8).unwrap() &= !v;
            }
            0x184 => {
                let p = f.regs[&0x180];
                assert_eq!(p >> 24 & !0x10, 1);
                let (block, shut) = ((p & 0xffff) / 256, p >> 28 == 1);
                if p % 256 == 0 {
                    let tag = f.tag.take().expect("un pezzo di programma senza numero");
                    assert!(f.text.insert(block, (tag, shut, vec![])).is_none(), "pezzo {block} due volte");
                }
                f.text.get_mut(&block).unwrap().2.push(v);
                f.regs.insert(0x180, p + 4);
                return;
            }
            0x188 => return f.tag = Some(v),
            0x1c4 | 0xac4 => {
                let p = f.regs.get_mut(&(r - 4)).unwrap();
                assert_eq!(*p >> 24, 1);
                let i = (*p & 0xffff) as usize / 4;
                *p += 4;
                if r == 0x1c4 { f.data[i] = v } else { f.far[i] = v }
                return;
            }
            // Chi dà lo spazio di indirizzi, in due tempi. Il PMU dice a che punto è solo se glielo si chiede.
            0x200 if k == 2 => {
                assert_eq!(v, 0x30e);
                f.regs.insert(0x20c, 0xf000_0fff | f.bound << 12);
            }
            0xa4 | 0x480 => {
                let at = |r| f.regs[&r];
                assert_eq!((at(0x48) & 1, at(0x90) >> 16 & 1), (1, 1));
                if k == 2 {
                    assert_eq!([0xe00, 0xe04, 0xe08, 0xe0c, 0xe10].map(at), [4, 0, 4, 5, 6]);
                } else {
                    assert_eq!((at(0x604) & 7, v), (0, 8));
                }
                f.regs.insert(r, v);
                if self.hears("spazio") {
                    self.after(unit, 100, move |d| {
                        d.falcons[k].bound = 5;
                        // Il PMU non avvisa.
                        d.falcons[k].regs.insert(8, if k == 2 { 0 } else { 8 });
                    });
                }
                return;
            }
            0x58 if self.deaf != Some("spazio") => {
                assert_eq!((v, f.bound, f.regs[&8]), (2, 5, 0));
                let who = f.regs[&if k == 2 { 0x480 } else { 0x54 }];
                assert_eq!(who >> 28, 4);
                return self.after(unit, 100, move |d| {
                    d.helper = ((who & 0xfff_ffff) as u64) << 12;
                    d.falcons[k].space = Some(d.space(d.helper));
                    d.falcons[k].bound = 0;
                });
            }
            0x100 | 0x130 => {
                assert_eq!((v, f.regs[&0x100], f.regs[&0x84]), (2, 0x10 | if r == 0x130 { 0x40 } else { 0 }, self.m.chip.1), "via da {r:#x}");
                f.regs.insert(0x100, 0);
                return match (k, f.job) {
                    (1, Job::Idle) => self.scrub(),
                    (2, Job::Idle) if f.space.is_none() => self.cool(),
                    (_, Job::Idle) => self.seal(k),
                    (0, Job::Ready) => self.wake(),
                    _ => panic!("è già partito"),
                };
            }
            0xa00 | 0xa08 => {
                assert!(f.job == Job::Up && r == 0xa00 + 8 * self.m.queue.0);
                f.regs.insert(r, v);
                if self.hears("SEC2 risponde") {
                    self.after(unit, 200, |d| d.serve());
                }
                return;
            }
            0xa34 => assert!(f.job == Job::Up),
            8 | 0x84.. if !matches!(r, 0x84 | 0x90 | 0x104 | 0x10c | 0x180 | 0x1c0 | 0x200 | 0x600 | 0x604 | 0x624 | 0xac0 | 0xe00..=0xe10 | 0x110..=0x128 | 0x1180..=0x1210) => panic!("scritto {r:#x} di {k}"),
            _ => {}
        }
        assert!(f.regs.insert(r, v).is_some(), "scritto {r:#x} di {k}, che non c'è");
    }

    /// Il pezzo di RAM che un processore di un'Ampere si è preso arriva; il numero di uno di programma è quello del
    /// suo posto in RAM.
    fn haul(&mut self, k: usize) {
        let [bus, up, to, from, how] = [0x110, 0x128, 0x114, 0x11c, 0x118].map(|r| self.falcons[k].regs[&r]);
        let at = (pair(bus, up) << 8) + from as u64;
        assert!(from % 256 == 0 && to % 256 == 0);
        let w: Vec<u32> = (0..64).map(|i| self.load(self.ram(at + 4 * i))).collect();
        let f = &mut self.falcons[k];
        if how >> 4 & 1 == 1 {
            assert!(f.text.insert(to / 256, (from / 256, true, w)).is_none(), "pezzo {} due volte", to / 256);
        } else {
            f.data[to as usize / 4..][..64].copy_from_slice(&w);
        }
        f.regs.insert(0x118, 2);
    }

    /// Un programma parte da `at`: ogni pezzo dove deve stare, e i dati. Se è protetto deve dire com'è andata.
    fn starts(&self, k: usize, at: usize, text: &[(usize, usize, bool, &[u8])], data: &[u32]) {
        let f = &self.falcons[k];
        let shut = f.space.is_some() || k == 1 || self.m.last();
        assert_eq!((f.regs[&0x104], f.regs[&0x40], f.regs[&0x44]), (at as u32, if shut { 0xcafe_beef } else { 0 }, 0));
        let mut want = BTreeMap::new();
        for (at, tag, shut, code) in text {
            assert!(at % 256 == 0 && code.len() % 256 == 0);
            want.extend(code.chunks(256).enumerate().map(|(i, b)| ((at / 256 + i) as u32, ((tag + i) as u32, *shut, words(b)))));
        }
        assert!(f.text == want, "programma di {k}: {:x?} al posto di {:x?}", f.text.keys(), want.keys());
        assert_eq!(f.data[..data.len()], *data);
    }

    fn halts(&mut self, k: usize, how: u32, job: Job) {
        let ok = self.hears("firma");
        let f = &mut self.falcons[k];
        f.regs.extend([(0x100, how), (0x40, !ok as u32 * 0x1d)]);
        *f.regs.get_mut(&8).unwrap() |= 0x10;
        f.job = job;
    }

    /// Lo stesso, per un programma protetto di un'Ampere: tutto protetto, dal secondo pezzo del file in poi; e chi
    /// controlla la firma sa quello che vuole sapere. Dà i dati che ha trovato, e quelli del file.
    fn proves(&self, k: usize, g: &Signed) -> [Vec<u32>; 2] {
        assert_eq!(g.shut[0], 256);
        self.starts(k, 256, &[(0, 1, true, &g.image[256..][..g.shut[1]])], &[]);
        let f = &self.falcons[k];
        assert_eq!([0x1210, 0x119c, 0x1198, 0x1180].map(|r| f.regs[&r]), [g.brom[0], g.brom[1], g.brom[2], 1]);
        let want = words(&g.image[g.data[0]..][..g.data[1]]);
        [f.data[..want.len()].to_vec(), want]
    }

    /// NVDEC libera la memoria chiusa all'accensione.
    fn scrub(&mut self) {
        let g = signed(self.m, "nvdec/scrubber", self.m.proto);
        if self.m.last() {
            let [got, want] = self.proves(1, &g);
            assert!(got == want, "non è chi libera la memoria");
        } else {
            let shut = round(g.shut[0]);
            self.starts(1, g.base, &[(g.base, g.base / 256, false, &g.image[..g.open]), (shut, shut / 256, true, &g.image[g.shut[0]..][..g.shut[1]])], &words(&g.image[g.data[0]..][..g.data[1]]));
            let f = &self.falcons[1].regs;
            assert_eq!((f[&0x10c], f[&0x624]), (0, 0x80));
        }
        if self.hears("NVDEC risponde") {
            self.after(NVDEC, 900, |d| {
                d.closed = !d.hears("NVDEC libera");
                d.halts(1, 0x10, Job::Up);
            });
        }
    }

    /// Il PMU torna alla ventola, col programma che sta nella ROM.
    fn cool(&mut self) {
        let [open, shut, data] = self.fan.as_ref().expect("e chi comanda la ventola?");
        let bytes = |p: &(usize, Vec<u32>)| {
            let mut b: Vec<u8> = p.1.iter().flat_map(|w| w.to_le_bytes()).collect();
            b.resize(round(b.len()), 0);
            b
        };
        let (a, b) = (bytes(open), bytes(shut));
        self.starts(2, open.0 + 4, &[(open.0, open.0 / 256, false, &a), (shut.0, shut.0 / 256, true, &b)], &[]);
        let f = &mut self.falcons[2];
        assert!(f.regs[&0x10c] == 0 && f.data[data.0 / 4..][..data.1.len()] == data.1);
        f.job = Job::Fan;
    }

    /// Qualcuno comanda la ventola; se nella ROM non c'è chi può farlo, il PMU è spento e lei resta com'è.
    fn cooled(&self) -> bool {
        if self.fan.is_some() { self.falcons[2].job == Job::Fan } else { self.lit & PMU == 0 }
    }

    /// SEC2 fa partire l'ACR, che controlla gli altri e li chiude. In un Maxwell lo fa il PMU, e per
    /// ricominciare prima si riapre, con un altro programma. Dalle Turing SEC2 chiude e basta: a caricarlo è poi il
    /// GSP, con un programma che ha solo la firma delle schede in vendita.
    fn seal(&mut self, k: usize) {
        let (old, last) = (k == 2, k == 3);
        let open = old && self.shut.1 > 0;
        let what = if open { "unload" } else if last { "asb" } else if self.m.new() { "ahesasc" } else { "load" };
        let g = signed(self.m, &format!("acr/ucode_{what}"), self.m.proto && !last);
        // Il programma: un'Ampere lo ha già dentro, le altre se lo prendono dalla RAM. Dove cominciano i dati.
        let ([got, mut want], from) = if self.m.last() { (self.proves(k, &g), 0) } else { (self.lifts(k, &g), g.data[0]) };
        if open {
            assert!(got == want, "non è chi riapre la memoria");
            if self.hears("ACR") {
                self.after(PMU, 2_000, |d| {
                    d.shut = if d.hears("firma") { (0, 0) } else { d.shut };
                    d.halts(2, 0x10, Job::Up);
                });
            }
            return;
        }
        if last {
            assert!(got == want, "non è chi carica SEC2");
            assert!(self.shut.1 > 0 && self.falcons[0].regs[&0x100] == 0x10);
            if self.hears("GSP risponde") {
                self.after(GSP, 3_000, |d| {
                    assert!(d.m.alone || d.lit & SEC2 != 0, "SEC2 è spento");
                    d.falcons[0] = Falcon { clean: d.now, touched: true, regs: small(0, d.m), far: vec![0; 0x800], data: vec![0; 0x2000], job: Job::Ready, ..Falcon::default() };
                    d.falcons[0].regs.extend([(0x100, 0x50), (0x84, d.m.chip.1)]);
                    d.falcons[0].regs.entry(0x1668).and_modify(|v| *v = 1);
                    d.halts(3, 0x10, Job::Up);
                });
            }
            return;
        }
        // `flcn_acr_desc`: quale zona chiudere, chi ci può leggere e scrivere; nel Pascal anche dove sta la copia.
        let d = (from + if old { 0x200 } else { 0x210 }) / 4;
        let (start, stop, copy) = (got[d + 4], got[d + 5], if old { got[d + 4] } else { got[d + 10] });
        for (i, v) in [(0, 1), (3, 2), (4, start), (5, stop), (6, 1), (7, 0xf), (8, 0xc), (9, 2), (10, copy)] {
            if i < 10 || !old {
                want[d + i] = v;
            }
        }
        assert!(got == want, "l'ACR non è quello");
        let [start, stop, copy] = [start, stop, copy].map(|v| (v as u64) << 8);
        assert!(start % 0x2_0000 == 0 && stop - start == SHUT && !self.secret(start, SHUT));
        if !old {
            assert!((copy + SHUT <= start || copy >= stop) && !self.secret(copy, SHUT));
            assert!(self.own(start, SHUT as usize / 4).iter().all(|w| *w == 0), "resti nella memoria da chiudere");
        }
        self.book(copy, start);
        if !self.hears("ACR") {
            return;
        }
        self.after(SMALL[k].1, 5_000, move |d| {
            for i in 0..SHUT as usize / 4 {
                let v = d.peek((copy / 4) as usize + i);
                d.poke((start / 4) as usize + i, v);
            }
            if !d.hears("firma") {
                return d.halts(k, 0x10, Job::Up);
            }
            d.shut = if d.hears("zona") { (start, stop) } else { (start + 0x2_0000, stop) };
            if old {
                // Carica subito FECS e GPCCS.
                d.powered(GRID, 0);
                assert_eq!(d.grid.loaded, 0);
                d.grid.loaded = 3 << 2;
                d.halts(k, 0x10, Job::Up);
            } else if d.m.new() {
                d.halts(k, 0x10, Job::Up);
            } else {
                d.halts(k, 0x50, Job::Ready);
            }
        });
    }

    /// Il programma protetto che un processore, dallo spazio di indirizzi che gli si è dato, si prende dalla RAM;
    /// lo fa chi lo avvia. Dà ciò che trova, e il file.
    fn lifts(&mut self, k: usize, g: &Signed) -> [Vec<u32>; 2] {
        let (code, tag) = starter(self.m.file("acr/bl"));
        let f = &self.falcons[k];
        let top = f.space.expect("non ha uno spazio di indirizzi");
        let va = pair(f.data[9], f.data[10]);
        let from = va + g.data[0] as u64;
        // `flcn_bl_dmem_desc_v1`, e niente per il programma (`flcn_bl_dmem_desc_v2`, sui chip più nuovi).
        let mut note = vec![0; 8];
        note.extend([1, va as u32, (va >> 32) as u32, g.base as u32, g.open as u32, round(g.shut[0]) as u32, g.shut[1] as u32, 0, from as u32, (from >> 32) as u32, g.data[1] as u32, 0, 0]);
        let end = ((f.regs[&0x108] & 0x1ff) << 8) as usize;
        self.starts(k, tag << 8, &[(end - code.len(), tag, false, code)], &note);
        let got = (0..g.image.len() as u64 / 4).map(|i| {
            let p = self.place(top, va + 4 * i, How::Read);
            assert!(matches!(p, Out(_)));
            self.load(p)
        }).collect();
        [got, words(&g.image)]
    }

    /// I programmi da chiudere: `wpr_header`, `lsb_header`, e ciò che ci sta dentro; nel Maxwell senza versioni
    /// e con firme più corte. Dalle Turing li carica tutti il GSP, a richiesta, e c'è un posto in più, vuoto. In
    /// un'Ampere ogni pezzo dice prima che cos'è e quanto è lungo, e SEC2 porta anche la firma di chi lo avvia.
    /// `real`: dove finiranno.
    fn book(&mut self, copy: u64, real: u64) {
        let (old, new, last) = (self.m.old(), self.m.new(), self.m.last());
        // Parole di ogni riga dell'elenco, della firma e di ciò che le va dietro; quante righe.
        let (one, n, size, rows) = if last { (8, 562, 1234, 21) } else if old { (5, 19, 31, 11) } else { (6, 48, 60, 11) };
        let (mut used, mut who) = (vec![(0, rows * 4 * one)], vec![]);
        if new {
            let (at, want) = if last { (0x300, vec![2 << 16 | 3, 0x14, !0, 0, 0]) } else { (0x200, vec![!0]) };
            assert_eq!(self.own(copy + at, want.len()), want);
            used.push((at as usize, 0x100));
        }
        let titled = |d: &Dev, at: u64, kind: u32, n: usize| {
            let mut w = d.own(at, n);
            if last {
                assert_eq!(w.drain(..2).collect::<Vec<_>>(), [2 << 16 | kind, 4 * n as u32]);
            }
            w
        };
        for k in 0..=rows as u64 {
            let h: Vec<usize> = titled(self, copy + 4 * one as u64 * k, 2, one).into_iter().map(|w| w as usize).collect();
            if h[0] == !0u32 as usize {
                break;
            }
            let l = light(self.m, h[0] as u32);
            if old {
                assert_eq!(h[2..], [0, 0, 1]);
            } else {
                assert_eq!(h[2..], [if new { 1 } else { 7 }, (new || h[0] != 7) as usize, word(l.sign, if last { 2176 } else { 0x50 }), 1]);
            }
            let lsb = titled(self, copy + h[1] as u64, 4, size + 2 * last as usize);
            assert!(h[1] % 256 == 0 && lsb[..n] == words(l.sign), "firma di {}", h[0]);
            let (image, note) = (lsb[n] as usize, lsb[n + 5] as usize);
            let mut tail = l.tail.to_vec();
            (tail[0], tail[5]) = (image, note);
            if last {
                tail = [&tail[..7], &[0, tail[7], round(tail[8]), tail[9], round(tail[10]), 0, 0, tail[11], 0, 0, 0]].concat();
            }
            let mut tail: Vec<u32> = tail.into_iter().map(|v| v as u32).collect();
            if last && h[0] == 7 {
                let (sign, [version, who, id]) = chosen(self.m, self.m.file("sec2/hs_bl_sig"));
                tail.extend([1, 1 << 16, who, id, version]);
                tail.extend(words(sign));
            }
            tail.resize(size - n, 0);
            assert!(lsb[n..] == tail, "voce di {}: {:x?} al posto di {:x?}", h[0], &lsb[n..][..24.min(size - n)], &tail[..24.min(size - n)]);
            assert!(image % 4096 == 0 && note % 256 == 0);
            assert!(self.own(copy + image as u64, l.image.len() / 4) == words(&l.image), "programma di {}", h[0]);
            let mut want = vec![0; 8];
            want.extend(l.note.iter().map(|v| *v as u32));
            for i in [9, 16] {
                let at = real + image as u64 + want[i] as u64;
                (want[i], want[i + 1]) = (at as u32, (at >> 32) as u32);
            }
            want.resize(64, 0);
            assert_eq!(self.own(copy + note as u64, 64), want, "istruzioni di {}", h[0]);
            used.extend([(h[1], 4 * (size + 2 * last as usize)), (image, l.image.len()), (note, 256)]);
            who.push(h[0]);
        }
        used.sort();
        assert!(used.windows(2).all(|u| u[0].0 + u[0].1 <= u[1].0) && used.last().unwrap().0 < SHUT as usize);
        who.sort();
        assert_eq!(who, if old { vec![2, 3] } else { vec![2, 3, 7] });
    }

    /// Dove stanno le due code di SEC2: comandi e risposte.
    fn desk(&self) -> [u32; 2] {
        [0x100, 0x400]
    }

    /// SEC2 si presenta (`nv_sec2_init_msg`).
    fn wake(&mut self) {
        // Senza la richiesta dell'ACR, che si è fermato, ancora in sospeso.
        let r = &self.falcons[0].regs;
        assert_eq!((r[&0x14], r[&8] & 0x10), (!0, 0));
        if !self.hears("SEC2 parla") {
            return;
        }
        self.after(SEC2, 9_000, |d| {
            let ([ask, answer], (i, n)) = (d.desk(), d.m.queue);
            let bad = !d.hears("SEC2 parla bene") as u32;
            let list = [[1 << 24 | ask, i << 16 | n], [1 << 24 | answer, 1 << 24 | n]];
            let [a, b] = if i == 0 { list } else { [list[1], list[0]] };
            let f = &mut d.falcons[0];
            f.job = Job::Up;
            f.regs.extend([0xa00, 0xa04].map(|r| (r + 8 * i, 1 << 24 | ask)));
            // In un'Ampere in fondo ci sono otto parole in più (`nv_sec2_init_msg_v1`).
            let len = if d.m.last() { 64 } else { 32 };
            f.regs.extend([(0xa30, (1 << 24 | answer) + len), (0xa34, 1 << 24 | answer)]);
            let mut hello = vec![len << 8 | 1 + bad, 0x5a5a_0200, a[0], a[1], b[0], b[1], 0x777, 0x888];
            hello.resize(len as usize / 4, 0x999);
            f.far[answer as usize / 4..][..hello.len()].copy_from_slice(&hello);
        });
    }

    /// SEC2 fa ciò che gli si chiede: carica FECS e GPCCS (`nv_sec2_acr_bootstrap_falcon_cmd`, che in un'Ampere
    /// ha due parole in più, e una la risposta).
    fn serve(&mut self) {
        let ([ask, answer], (i, n), last) = (self.desk(), self.m.queue, self.m.last());
        let (long, back) = if last { (24, 20) } else { (16, 16) };
        let (wrote, read) = (0xa00 + 8 * i, 0xa04 + 8 * i);
        while self.falcons[0].regs[&wrote] != self.falcons[0].regs[&read] {
            let f = &mut self.falcons[0];
            let at = f.regs[&read] & 0xff_ffff;
            assert!(at % 4 == 0 && at >= ask && at + 4 <= ask + n);
            let c: Vec<u32> = f.far[at as usize / 4..][..long as usize / 4].to_vec();
            if c[0] & 0xffff == 4 << 8 {
                f.regs.insert(read, 1 << 24 | ask);
                continue;
            }
            assert!(at + long <= ask + n && c[0] & 0xff_ffff == 3 << 16 | long << 8 | if self.m.new() { 7 } else { 8 } && c[1..3] == [0, 0] && matches!(c[3], 2 | 3) && c[4..].iter().all(|w| *w == 0), "comando {c:x?}");
            f.regs.insert(read, (1 << 24 | at) + long);
            let ok = self.hears("FECS");
            self.powered(GRID, 0);
            assert!(self.grid.loaded & 1 << c[3] == 0 && (!self.m.small() || self.grid.rest >= 50_000));
            self.grid.loaded |= (ok as u32) << c[3];
            // La risposta, dall'inizio della coda se in fondo non ci sta.
            let f = &mut self.falcons[0];
            let mut at = f.regs[&0xa30] & 0xff_ffff;
            if at + back > answer + n {
                at = answer;
            }
            let reply = [c[0] & !0xff_ff00 | back << 8, 0, !ok as u32 * 7, c[3], 0x999];
            f.far[at as usize / 4..][..back as usize / 4].copy_from_slice(&reply[..back as usize / 4]);
            f.regs.insert(0xa30, (1 << 24 | at) + back);
        }
    }
}

// Il motore di calcolo.

/// Byte davanti allo stato di un programma, che il motore tiene per sé.
const AHEAD: u64 = 0x8_0000;

impl Dev {
    /// Un registro del motore, com'è appena acceso.
    fn fresh(&self, at: u32) -> u32 {
        // I registri di un gruppo e di una sua unità: solo quelli che ci sono.
        if let (Some(r), true) = (at.checked_sub(0x50_0000), at < 0x54_0000) {
            let (g, r) = ((r / 0x8000) as usize, r % 0x8000);
            let n = *self.m.gpcs.get(g).unwrap_or_else(|| panic!("registro {at:#x} di un gruppo che non c'è"));
            assert!(r < 0x4000 || (r - 0x4000) / 0x800 < n, "registro {at:#x} di un'unità che non c'è");
            // Unità del gruppo, e quali per ognuno dei suoi blocchi: tre, due in un Maxwell, o uno.
            let blocks = self.m.blocks(n);
            return match r {
                0x2608 => n,
                0xc30..=0xc3f => {
                    let (b, all) = ((r - 0xc30) as usize / 4, if self.m.old() { 2 } else if self.m.small() { 1 } else { 3 });
                    assert!(r % 4 == 0 && b < all, "registro {at:#x} di un blocco che non c'è");
                    blocks[b]
                }
                0xc50 => blocks.iter().enumerate().map(|(b, m)| ((*m > 0) as u32) << b).sum(),
                _ => at.wrapping_mul(0x9e37_79b1),
            };
        }
        match at {
            0x40_9604 => self.m.gpcs.len() as u32 | 6 << 16,
            0x40_9100 | 0x41_a100 => 0x10,
            0x40_0700 | 0x40_060c | 0x40_4170 => 0,
            _ => at.wrapping_mul(0x9e37_79b1),
        }
    }

    fn graph(&mut self, at: u32) -> u32 {
        match at {
            0x40_060c => (self.now < self.grid.busy) as u32,
            // Un comando interno ancora da prendere.
            0x40_0700 => (self.now < self.grid.pending) as u32 * 4,
            0x40_9100 | 0x41_a100 => 0x10 | (self.grid.loaded >> if at == 0x40_9100 { 2 } else { 3 } & 1) << 6,
            _ => self.grid.regs.get(&at).copied().unwrap_or_else(|| self.fresh(at)),
        }
    }

    fn draw(&mut self, at: u32, v: u32) {
        self.fresh(at);
        assert!(at != 0x41_81d0 || !self.m.old(), "un Maxwell non ha {at:#x}");
        self.grid.log.push((at, v));
        self.grid.regs.insert(at, v);
        let (now, last) = (self.now, self.m.last());
        let lazy = now + self.dice.next() as u64 % 4;
        let g = &mut self.grid;
        match at {
            0x40_9100 | 0x41_a100 => panic!("{at:#x} parte da un'altra porta"),
            0x40_9130 | 0x41_a130 => {
                let who = if at == 0x40_9130 { 2 } else { 3 };
                assert!(v == 2 && g.loaded >> who & 1 == 1 && g.going >> who & 1 == 0, "via a {who}");
                g.going |= 1 << who;
                if g.going == 3 << 2 {
                    assert_eq!([0x40_9800, 0x40_910c, 0x41_a10c].map(|r| g.regs[&r]), [0; 3]);
                    if self.hears("FECS parte") {
                        self.after(GRID, 300, |d| {
                            d.grid.up = true;
                            *d.grid.regs.get_mut(&0x40_9800).unwrap() |= 1;
                        });
                    }
                }
            }
            0x40_9504 => self.method(v),
            // Sempre acceso, o quando serve.
            0x40_4170 if v > 0 => {
                assert!(matches!(v, 0x12 | 0x10) && g.pressed.values().all(|t| now >= t + 10));
                self.after(GRID, 20, move |d| _ = d.grid.regs.insert(0x40_4170, v & 2));
            }
            // Chi dà gli stati riparte, in due tempi, col motore sempre acceso; in un'Ampere, con altri valori, anche
            // quello dei gruppi.
            0x40_9614 | 0x41_a614 if last || at == 0x40_9614 => {
                let before = g.pressed.insert(at, now);
                let [down, up] = if at == 0x41_a614 { [0x20, 0xa20] } else if last { [0x10, 0x110] } else { [0x70, 0x770] };
                assert_eq!((g.regs[&0x40_4170], v), (2, if before.is_none() { down } else { up }));
                assert!(before.is_none_or(|t| now >= t + 10));
            }
            // I comandi interni: aperti a motore fermo, uno per volta, chiusi. Quello che dice di fermarsi si
            // aspetta fino in fondo.
            0x40_0208 => assert!(v == 0 || v == 1 << 31 && self.now >= g.busy.max(g.pending), "comandi interni mentre lavora"),
            0x40_0200 => {
                assert!(!self.m.new() || g.regs[&0x40_0088] & 0x6_0000 == 0);
                let stop = g.bundles.last().is_some_and(|b| b.0 & 0xffff == 0xe100);
                assert!(g.regs[&0x40_0208] == 1 << 31 && now >= g.pending && (!stop || now >= g.busy), "comando interno {v:#x} troppo presto");
                g.bundles.push((v, g.regs[&0x40_0204], g.regs.get(&0x40_020c).copied()));
                g.pending = lazy + 1;
                if v & 0xffff == 0xe100 {
                    g.busy = g.pending + 5;
                }
            }
            0x40_0088 | 0x40_0204 | 0x40_020c | 0x40_4154 => {}
            0x40_4488 if v > 0 => {
                assert_eq!(v >> 31, 1);
                g.methods.push((v & !(1 << 31), g.regs[&0x40_448c]));
            }
            _ if !(0x40_9000..0x40_a000).contains(&at) => g.busy = lazy,
            _ => {}
        }
    }

    /// Una richiesta a FECS.
    fn method(&mut self, m: u32) {
        let g = &self.grid;
        let (data, asked) = (g.regs[&0x40_9500], g.regs[&0x40_9800]);
        assert!(g.up, "FECS non è partito");
        if !self.hears("FECS risponde") {
            return;
        }
        let who = ((data & 0xfff_ffff) as u64) << 12;
        match m {
            0x21 => assert_eq!(data, 0x7fff_ffff),
            // Quanto sono grandi lo stato di un programma, e altre due cose.
            0x10 | 0x16 | 0x25 => {
                assert_eq!((data, asked), (0, 0));
                let n = [if self.hears("misura") { self.m.image } else { 8 << 20 }, 0x5000, 0x7800][(m > 0x10) as usize + (m > 0x16) as usize];
                self.after(GRID, 50, move |d| _ = d.grid.regs.insert(0x40_9800, n));
            }
            // Lega chi usa il motore.
            3 => {
                let p = self.own(who + 0x210, 2);
                assert!(data >> 28 == 8 && asked & 0x30 == 0 && p[0] & 0xfff == 4 && g.pressed.values().all(|t| self.now >= t + 10));
                assert_eq!((g.regs[&0x40_9614], g.regs[&0x40_4170], g.regs[&0x40_802c]), (if self.m.last() { 0x110 } else { 0x770 }, 0, 1));
                assert!(!self.m.last() || g.regs[&0x41_a614] == 0xa20);
                let top = self.space(who);
                let at = self.at(top, pair(p[0], p[1]) - 4 - AHEAD);
                assert!(self.own(at, (AHEAD + self.m.image as u64) as usize / 4).iter().all(|w| *w == 0), "resti nello stato da cui si parte");
                self.after(GRID, 50, move |d| {
                    d.grid.who = Some(who);
                    *d.grid.regs.get_mut(&0x40_9800).unwrap() |= if d.hears("lega") { 0x10 } else { 0x20 };
                });
            }
            // Salva lo stato da cui parte un programma: tutto quello che Linux scrive prima, in ordine.
            9 => {
                assert_eq!((data >> 28, asked & 3, g.who), (8, 0, Some(who)));
                self.pools();
                self.after(GRID, 200, move |d| {
                    let (p, top) = (d.own(who + 0x210, 2), d.space(who));
                    let at = pair(p[0], p[1]) - 4;
                    for i in 0..d.m.image as u64 / 4 {
                        let p = d.place(top, at + 4 * i, How::Boss);
                        assert!(matches!(p, Own(_)));
                        d.store(p, 0x6666_6666);
                    }
                    d.grid.saved = Some(at);
                    d.grid.regs.insert(0x40_9b00, 1 << 31 | 5);
                    *d.grid.regs.get_mut(&0x40_9800).unwrap() |= 1;
                });
            }
            // Ferma tutto: ci riesce solo se niente gira senza fine.
            4 => {
                assert_eq!((data, g.regs[&0x40_9804], g.regs[&0x40_0500] & 1), (!0, !0, 0));
                self.grid.asked = self.now;
                if !self.running.iter().any(|l| l.stuck) {
                    self.after(GRID, 50, |d| _ = d.grid.regs.insert(0x40_9804, 1));
                }
            }
            _ => panic!("richiesta {m:#x} a FECS"),
        }
    }

    /// Ciò che il motore ha ricevuto da quando è acceso: gli elenchi di NVIDIA, interi e in ordine, le
    /// tabelle uguali a quelle di tutti, e i suoi buffer.
    fn pools(&mut self) {
        let g = &self.grid;
        let list = |name: &str, step| pairs(&list(self.m, name), step);
        let find = |from: usize, want: &[(u32, u32)]| from + g.log[from..].windows(want.len()).position(|w| w == want).expect("un elenco non è arrivato intero");
        let mut at = find(0, &list("nonctx", 8));
        if self.m.old() {
            at = if self.calm.is_empty() { at } else { find(at, &self.calm) };
            // Undici li dà già l'elenco di NVIDIA.
            assert_eq!(g.log.iter().filter(|w| matches!(w.0, 0x41_9ad0..=0x41_9afc | 0x41_9ed8..=0x41_9ee0)).count(), 11 + self.calm.len());
        }
        find(at, &list("ctx", 12));
        let r = |r: u32| g.regs[&r] as u64;
        let (old, new, last) = (self.m.old(), self.m.new(), self.m.last());
        // La metà alta di una Turing la azzera già l'elenco di prima.
        let high = (new && !last).then_some(0);
        let mut bundles: Vec<_> = list("bundle_init", 8).into_iter().map(|(at, v)| (at, v, high)).collect();
        if new {
            // Per ognuno dei 64 spazi di una coda, tranne l'attesa; poi altri, che hanno anche una metà alta.
            for (at, v) in list("veid_bundle_init", 8) {
                bundles.extend((0..if at & 0xffff == 0xe100 { 1 } else { 64 }).map(|i| (at + (i << 20), v, high)));
            }
            if last {
                bundles.extend(self::list(self.m, "bundle64_init").chunks(12).map(words).map(|w| (w[0], w[2], Some(w[1]))));
            } else {
                bundles.push((0x1000, 4, high));
                bundles.extend((0x2020..0x2060).map(|at| (at, 0, high)));
                bundles.push((0x1_e100, 1, high));
            }
            assert_eq!(r(0x40_0088) & 0x6_0000, 0x6_0000);
        }
        let wrong = g.bundles.iter().zip(&bundles).position(|(a, b)| a != b);
        assert!(g.bundles == bundles && g.methods == list("method_init", 8), "comando interno {wrong:?} di {}: {:x?} al posto di {:x?}", g.bundles.len(), wrong.map(|i| g.bundles[i]), wrong.map(|i| bundles[i]));
        // Le misure di questo chip; e il più grande alla fine vuole un ritocco in più.
        let stop = g.log.iter().rfind(|w| !(0x40_9000..0x40_a000).contains(&w.0)).unwrap().0;
        let (most, end) = match self.m.chip.0 {
            _ if old => (0x400_1000, 0x41_9a3c),
            _ if last => (0x4a1, 0x40_4488),
            _ if new => (0x700, 0x40_0080),
            "GP102" => (0x320, 0x40_8840),
            _ if self.m.small() => (0x540, 0x41_9a3c),
            _ => (0x320, 0x41_9a3c),
        };
        assert_eq!((r(0x40_5830), stop), (most, end));
        // Quello degli attributi in un Maxwell è grande quanto dicono le unità (`gf100_grctx_generate_attrib_cb_size`).
        let attrib = if old { (0x600 + 0x1800) * 0x20 * self.m.gpcs.iter().sum::<u32>() as u64 } else { (r(if new { 0x41_9e04 } else { 0x41_9b04 }) & 0x7fff_ffff) << 7 };
        let mask = if new { 0xf800_1fff } else { 0xf000_1fff };
        assert_eq!([r(0x41_8880), r(0x41_88b4), r(0x41_88b8), r(0x41_88b0)], [0x10_0c80, 0x10_0cc8, 0x10_0ccc, 0x10_0cc4].map(|r| (self.regs[&r] & if r == 0x10_0c80 { mask } else { !0 }) as u64));
        assert_eq!((r(0x40_0208), r(0x40_0500) & 1), (0, 1));
        let who = g.who.unwrap();
        let p = self.own(who + 0x210, 2);
        // Le pagine comuni, i comandi interni, gli attributi; e lo stato, con ciò che gli sta davanti.
        let mut pools = vec![(r(0x40_800c) << 8, 0x2_0000), (r(0x40_8004) << 8, (r(0x40_8008) & 0xffff) << 8), ((r(0x41_8810) & 0x7fff_ffff) << 12, attrib), (pair(p[0], p[1]) - 4 - AHEAD, AHEAD + self.m.image as u64)];
        let ahead = pools[3].0;
        if new {
            // Gli attributi si dicono due volte; e c'è un altro buffer, che nouveau chiama «unknown».
            assert_eq!((r(0x41_9e00), r(0x41_9034), r(0x40_8074), r(0x40_8078)), (pools[2].0 >> 12, r(0x40_8070), 0x800, 0));
            pools.push((r(0x40_8070) << 8, 0x8_0000));
        }
        let (top, mut used) = (self.space(who), vec![]);
        for (at, len) in pools {
            for va in (at..at + len).step_by(PAGE as usize) {
                let Own(i) = self.place(top, va, How::Boss) else { panic!("un buffer del motore in RAM") };
                let e = self.tlb[&(top, va / PAGE)];
                assert!(e.unwrap().kept, "un programma può toccare {va:#x}, che è del motore");
                used.push(i);
            }
        }
        let n = used.len();
        used.sort();
        used.dedup();
        assert_eq!(used.len(), n, "due buffer del motore nello stesso posto");
        let head = self.at(top, ahead);
        assert_eq!(self.own(head + 0x1c, 1), [1]);
    }

    /// Dove sta nella memoria della scheda ciò che il motore vede a `va`.
    fn at(&mut self, top: u64, va: u64) -> u64 {
        let Own(i) = self.place(top, va, How::Boss) else { panic!("{va:#x} in RAM") };
        4 * i as u64
    }

    // La coda.

    /// La fila delle code è nuova: un gruppo di una coda sola, che parte se tutto è al suo posto.
    fn board(&mut self) {
        let (list, new, last) = (self.runs(), self.m.new(), self.m.last());
        assert!(list < 1 << 40 && list % PAGE == 0 && self.on.is_none());
        let l = self.own(list, 8);
        // Dalle Turing vuole anche la pagina dove la CPU dice fin dove ha scritto (`gv100_runl_insert_chan`).
        let who = if new {
            assert_eq!(l[..4], [128 << 24 | 3 << 16 | 1, 1, 0, 0]);
            pair(l[6], l[7])
        } else {
            assert_eq!(l[..3], [1 << 26 | 128 << 18 | 3 << 14 | 0x2000, 0, 0]);
            (l[3] as u64) << 12
        };
        // Un'Ampere non ha un registro che dica di chi è la coda.
        assert!(last || self.regs[&0x80_0000] as u64 == 1 << 31 | who >> 12);
        assert!(!self.m.old() || self.cooled() && self.shut.1 > 0);
        for (r, _, want) in registers(self.m).into_iter().chain(queues(self.m)) {
            assert!(want.is_none_or(|w| self.regs[&r] == w), "registro {r:#x}: {:#x} al posto di {want:x?}", self.regs[&r]);
        }
        assert!(if new { TWICE.iter().all(|r| self.regs[r] == self.regs[&(r + 0xf_a000)]) } else { self.regs[&0x204] == (1 << self.regs[&0x2004]) - 1 });
        // La pagina a perdere è in RAM, le due per gli sbagli nella scheda, del driver.
        let blank = (self.regs[&0x10_0c10] as u64) << 8;
        assert!(self.blocks.iter().any(|(bus, b)| blank >= *bus && blank + PAGE <= bus + b.len as u64));
        let spare = [0x10_0cc8, 0x10_0ccc].map(|r| (self.regs[&r] as u64) << 8);
        assert!(spare[0] != spare[1] && spare.iter().all(|p| p % PAGE == 0 && !self.secret(*p, PAGE)));
        // `gk104_chan_ramfc_write`, `gv100_chan_ramfc_write`, `ga100_chan_ramfc_write`: ciò che manca è zero. Dalle
        // Turing si dice qui che c'è lo stato del motore (`gv100_ectx_bind`); in un'Ampere anche a chi vanno le
        // interruzioni, come lo dice il motore (`ga102_gr_nonstall`), e non dove la CPU dice fin dove ha scritto.
        let (c, top) = (self.own(who, 128), self.space(who));
        let (door, ring) = (if new { pair(l[4], l[5]) } else { pair(c[2], c[3]) }, pair(c[0x12], c[0x13] & 0xffff));
        let mut known = vec![(0x10, 0xface), (0x48, c[0x12]), (0x4c, 9 << 16 | c[0x13] & 0xffff), (0x84, 0x2040_0000), (0x94, 0x3000_0001)];
        known.extend(if last { [(0x08, 0), (0x0c, 0), (0xf8, 1 << 31 | self.graph(0x40_0160) & 0xfff)] } else { [(0x08, door as u32), (0x0c, (door >> 32) as u32), (0xf8, 0x1000_3080)] });
        known.extend(if new { &[(0x30, 0x7fff_f902), (0xac, 1 << 16), (0xf4, 0x1000)][..] } else { &[(0x30, 0xffff_f902), (0x9c, 0x100), (0xac, 0x1f), (0xb8, 0xf800_0000), (0xfc, 0x1000_0010)] });
        for (i, w) in c.iter().enumerate() {
            assert_eq!(*w, known.iter().find(|k| k.0 == 4 * i).map_or(0, |k| k.1), "stato della coda, parola {i:#x}");
        }
        // Dove la CPU dice fin dove ha scritto: la stessa pagina, vista dalla finestra.
        if !new {
            let page = self.regs[&0x2254];
            assert_eq!(page >> 28, 1);
            let Own(i) = self.place(self.view.unwrap(), ((page & 0xfff_ffff) as u64) << 12, How::Read) else { panic!() };
            assert_eq!(4 * i as u64, door);
        }
        assert!(door % 512 == 0 && self.own(door, 128).iter().all(|w| *w == 0));
        assert!(ring % 8 == 0 && (0..2).all(|k| matches!(self.place(top, ring + 2048 * k, How::Read), Out(_))));
        // Lo stato da cui parte è quello salvato, senza registri da ritoccare; e nessuno usa il motore.
        let p = self.own(who + 0x210, 2);
        assert_eq!((self.grid.saved, self.grid.regs[&0x40_9b00] >> 31), (Some(pair(p[0], p[1]) - 4), 0));
        let at = self.at(top, pair(p[0], p[1]) - 4);
        let head = [(0x10, 0), (0x14, 0), (0x18, 0), (0x1c, 1), (0x20, 0), (0x28, 0), (0x2c, 0), (0xf4, 0), (0xf8, 0)];
        assert!(head.iter().all(|(i, v)| self.own(at + i, 1) == [*v]));
        (self.on, self.top, self.door, self.ring) = (Some((top, who)), top, door, ring);
        self.regs.extend(last.then_some((self.m.run()[2] + 0x15c, 1 << 13)));
        (self.get, self.put, self.batch, self.early, self.class) = (0, 0, None, false, 0);
        self.state.clear();
    }

    /// La coda o il motore si spengono. Linux prima ferma la fila, la coda e il motore, e gli dà tempo.
    fn halt(&mut self) {
        if self.on.is_none() {
            return;
        }
        let (g, last) = (&self.grid, self.m.last());
        if last {
            let [run, chan, ..] = self.m.run();
            assert!(self.regs[&(run + 0x94)] & 1 == 1 && self.regs[&chan] == 8 && self.regs[&(run + 0x98)] >> 20 > 0, "spenta mentre lavora");
            assert!(self.running.iter().any(|l| l.stuck), "spenta senza aspettare chi sta finendo");
            self.since.insert(chan, self.now);
        } else {
            assert!(self.regs[&0x2630] >> self.m.list & 1 == 1 && self.regs[&0x80_0004] & 1 == 0, "spenta mentre lavora");
        }
        assert!(g.regs[&0x40_0500] & 1 == 0 && g.regs[&0x40_9504] == 4, "motore spento mentre lavora");
        assert!(g.regs[&0x40_9804] == 1 || self.now >= g.asked + 100_000, "motore spento troppo presto");
        // Chi sembrava fermo finisce proprio adesso, e con lui tutti gli altri; in un'Ampere anche un po' dopo,
        // quando chi legge i comandi lascia la coda.
        let late = self.count.filter(|_| self.running.iter().any(|l| l.stuck)).map(|(p, n)| (p, vec![n + 1 + (self.put.wrapping_sub(self.get) % 512) as u32]));
        self.posted = late.into_iter().collect();
        self.running.clear();
        self.cuts += 1;
        if !last {
            self.post(self.posted.len());
            self.on = None;
            self.blur();
        }
    }

    /// Le cache dimenticano tutto.
    fn blur(&mut self) {
        self.near.clear();
        self.dirty.clear();
        self.consts.clear();
        self.code.clear();
        self.skeds.clear();
    }

    /// Dove porta la pagina aperta della finestra della CPU: niente, se la scheda non la sposta sulle tabelle.
    fn glass(&mut self, at: u32) -> Option<usize> {
        assert!(self.view.is_some() || !self.hears("finestra"), "la finestra non è ancora sulle tabelle");
        if !self.hears("finestra giusta") {
            return None;
        }
        match self.place(self.view?, self.page + at as u64, How::Read) {
            Own(i) => Some(i),
            Out(_) => panic!("la finestra mostra la RAM"),
        }
    }

    /// La CPU scrive nella finestra. Nella pagina della coda, è il segnale che c'è altro da fare; una Turing
    /// la guarda solo quando suona il campanello.
    fn bell(&mut self, at: u32, v: u32) {
        let (Some(i), new) = (self.glass(at), self.m.new()) else { return };
        let here = if new { 4 * i as u64 / PAGE == self.door / PAGE } else { self.page >> 12 == (self.regs[&0x2254] & 0xfff_ffff) as u64 };
        if self.on.is_none() || !here {
            return self.write(4 * i as u64, v, true);
        }
        assert!(at == 0x8c && 4 * i as u64 == self.door + 0x8c && v < 512 && v as u64 != self.put, "campanello {v} a {at:#x}");
        if new {
            return self.write(4 * i as u64, v, true);
        }
        self.put = v as u64;
    }

    /// Il tempo passa: ogni volta un piccolo passo.
    fn tick(&mut self) {
        let stuck = self.running.iter().any(|l| l.stuck);
        let busy = self.on.is_some() && (self.batch.is_some() || self.get != self.put || !self.running.is_empty() || !self.posted.is_empty());
        self.now += if stuck { 5000 } else if busy { 1 + self.dice.next() as u64 % 3 } else { 5 };
        while let Some(i) = (0..self.later.len()).filter(|i| self.later[*i].0 <= self.now).min_by_key(|i| self.later[*i].0) {
            let (_, _, f) = self.later.remove(i);
            f(self);
        }
        if self.dice.next() % 16 == 0 {
            self.land(self.wet.len() / 2);
            if let Some(top) = self.on.map(|o| o.0).or(self.falcons.iter().find_map(|f| f.space)) {
                self.glance(top);
            }
        }
        // Chi legge i comandi di un'Ampere, se gli si è detto di lasciare la coda, non ne prende altri. Se il motore
        // era fermo, se ne accorge un po' dopo che è stato spento.
        let [run, chan, ..] = self.m.run();
        let leaves = self.m.last() && self.regs[&(run + 0x98)] >> 20 > 0;
        if leaves && self.dice.next() % 8 == 0 && self.since.get(&chan).is_none_or(|t| self.now >= t + 5000) {
            self.quit();
        }
        for k in 0..if self.on.is_some() { 6 } else { 0 } {
            self.clock = self.now * 1000 + k;
            match self.dice.next() % 8 {
                0 => {}
                1 | 2 if self.running.iter().any(|l| !l.stuck) => {
                    let ready: Vec<usize> = (0..self.running.len()).filter(|i| !self.running[*i].stuck).collect();
                    let l = self.running.swap_remove(ready[self.dice.next() as usize % ready.len()]);
                    self.launch(l.qmd);
                }
                3 if !self.posted.is_empty() => self.post(1),
                _ if !leaves && (self.batch.is_some() || self.get != self.put) => self.command(),
                _ => {}
            }
        }
    }

    /// Le prime `n` scritture della coda arrivano.
    fn post(&mut self, n: usize) {
        for (p, w) in self.posted.drain(..n).collect::<Vec<_>>() {
            for (k, v) in w.into_iter().enumerate() {
                let p = match p {
                    // SAFETY: dentro lo stesso blocco: non attraversa una pagina.
                    Out(p) => Out(unsafe { p.add(k) }),
                    Own(i) => Own(i + k),
                };
                self.store(p, v);
            }
        }
    }

    /// Un comando di uno slot, o il prossimo slot.
    fn command(&mut self) {
        let (top, _) = self.on.unwrap();
        let Some((at, left)) = self.batch else {
            // `NVC06F_GP_ENTRY`: dove, quante parole; niente privilegi, niente sottoprogrammi.
            let e = [0, 4].map(|k| self.fetch(top, self.ring + 8 * self.get + k, How::Read));
            assert!(e[0] % 4 == 0 && e[1] >> 8 & 3 == 0 && e[1] >> 31 == 0 && e[1] >> 10 > 0, "invio {e:x?}");
            self.batch = Some((pair(e[0], e[1] & 0xff), (e[1] >> 10) as u64));
            self.clear = false;
            self.get = (self.get + 1) % 512;
            self.taken += 1;
            self.poke((self.door / 4) as usize + 0x22, self.get as u32);
            return;
        };
        let h = self.fetch(top, at, How::Read);
        let (n, to, first) = ((h >> 16 & 0x1fff) as u64, h >> 13 & 7, (h & 0xfff) << 2);
        assert!(h >> 29 == 1 && h >> 12 & 1 == 0 && n > 0 && n < left, "comando {h:#x}");
        let w: Vec<u32> = (0..n).map(|i| self.fetch(top, at + 4 + 4 * i, How::Read)).collect();
        let waits = match first {
            0x10 => w[3] >> 20 & 1 == 0,
            0x50 | 0x21c => true,
            _ => false,
        };
        if waits && !self.running.is_empty() {
            // Ciò che c'è da dimenticare lo si dimentica subito: chi gira ancora rilegge dati che cambieranno.
            if first == 0x21c && !self.early {
                self.early = true;
                self.forget(w[0] & !4);
            }
            return;
        }
        self.batch = Some((at + 4 + 4 * n, left - 1 - n)).filter(|b| b.1 > 0);
        for (at, v) in (first..).step_by(4).zip(w) {
            match at {
                // Alla coda, da qualunque parte si parli.
                0x10..=0x18 => self.host[(at as usize - 0x10) / 4] = v,
                0x1c => {
                    let (at, n) = (pair(self.host[1], self.host[0]), self.host[2]);
                    assert_eq!((v, at % 16, at >> 40), (2, 0, 0), "semaforo {v:#x}");
                    let p = self.place(top, at, How::Write);
                    if n > 0 {
                        self.count = Some((p, n));
                    }
                    self.posted.push((p, vec![n, 0, self.clock as u32, (self.clock >> 32) as u32]));
                }
                0x50 => self.post(self.posted.len()),
                ..0x100 if at != 0 => panic!("comando {at:#x} alla coda"),
                _ => {
                    assert_eq!(to, 1);
                    self.compute(top, at, v);
                }
            }
        }
    }

    /// Le cache dei programmi dimenticano (`INVALIDATE_SHADER_CACHES`).
    fn forget(&mut self, v: u32) {
        assert_eq!(v & !0x1017, 0, "cache {v:#x}");
        if v & 1 == 1 {
            self.code.clear();
        }
        if v >> 4 & 1 == 1 {
            self.near.clear();
        }
        if v >> 12 & 1 == 1 {
            self.consts.clear();
        }
    }

    /// Un comando al motore di calcolo (`clc1c0.h`, dalle Turing `clc5c0.h`, per un'Ampere `clc7c0.h`).
    fn compute(&mut self, top: u64, at: u32, v: u32) {
        let (new, last) = (self.m.new(), self.m.last());
        assert!(at == 0 || self.class == if self.m.old() { 0xb1c0 } else if last { 0xc7c0 } else if new { 0xc5c0 } else { 0xc1c0 }, "a quale motore?");
        match at {
            0 => self.class = v,
            0x21c => {
                assert!(self.running.is_empty());
                if !std::mem::take(&mut self.early) {
                    self.forget(v & !4);
                }
                // Mesa chiede sempre le due cose insieme.
                assert!(v & 0x14 != 4);
                if v >> 2 & 1 == 1 {
                    for (va, v) in std::mem::take(&mut self.dirty) {
                        let p = self.place(top, va, How::Write);
                        self.store(p, v);
                    }
                }
            }
            0x1698 => self.forget(v & !4),
            0x2b4 => _ = self.state.insert(at, v),
            0x2a0 | 0x2a4 | 0x7b0 | 0x7b4 if new => _ = self.state.insert(at, v),
            0x214 | 0x77c | 0x790 | 0x794 | 0x2e4..=0x2f8 | 0x1608 | 0x160c if !new => _ = self.state.insert(at, v),
            // I descrittori dei lanci già letti non valgono più.
            0x298 if new => {
                assert_eq!(v, 0);
                self.skeds.clear();
                self.clear = true;
            }
            // Un lancio, dal suo descrittore; bit 0: quello che se ne sapeva non vale più. In un'Ampere è un altro
            // comando, e lo dice sempre (`INVALIDATE_COPY_SCHEDULE`).
            _ if at == if last { 0x2c0 } else { 0x2bc } => {
                let at = (self.state.remove(&0x2b4).unwrap() as u64) << 8;
                assert!((v == 3 || v == 2 && !last) && (self.clear || !new));
                if v & 1 == 1 {
                    self.skeds.remove(&at);
                }
                let qmd = match self.skeds.get(&at) {
                    Some(q) => *q,
                    None => core::array::from_fn(|i| self.fetch(top, at + 4 * i as u64, How::Read)),
                };
                self.skeds.insert(at, qmd);
                let stuck = self.fuse == Some(1);
                self.fuse = self.fuse.and_then(|f| f.checked_sub(1)).filter(|f| *f > 0);
                self.running.push(Launch { qmd, stuck });
            }
            _ => panic!("comando {at:#x} al calcolo"),
        }
    }

    /// Un programma dalla memoria. Chi lo esegue legge anche un po' più avanti.
    fn program(&mut self, top: u64, at: u64) -> Rc<Text> {
        if let Some(c) = self.code.get(&at) {
            return c.clone();
        }
        let mut va = at;
        let mut next = |d: &mut Dev| {
            va += 4;
            d.fetch(top, va - 4, How::Run)
        };
        let last = self.m.last();
        let c = Rc::new(if self.m.new() {
            Text::New(sm70::decode(&sm70::fetch(last, || core::array::from_fn(|_| next(self))), last))
        } else {
            Text::Old(warp::decode(&warp::fetch(|| core::array::from_fn(|_| next(self)))))
        });
        self.place(top, va + 2044, How::Read);
        self.code.insert(at, c.clone());
        c
    }

    fn launch(&mut self, mut q: [u32; 64]) {
        let (top, _) = self.on.unwrap();
        // Ogni campo una volta sola: ciò che resta deve essere zero.
        let mut take = |lo: usize, n: u32| {
            let (m, i) = (((1u64 << n) - 1) as u32, lo % 32);
            let v = q[lo / 32] >> i & m;
            q[lo / 32] &= !(m << i);
            v
        };
        let (new, last) = (self.m.new(), self.m.last());
        let (at, groups, shared, width) = (if new { pair(take(1536, 32), take(1568, 17)) } else { take(256, 32) as u64 }, take(384, 32), take(544, 18), take(592, 16));
        // Alla fine tutto è visto da tutti; un buffer costante solo.
        assert_eq!([take(416, 16), take(608, 16), take(624, 16), take(368, 2), take(378, 1), take(640, 1)], [1; 6]);
        assert!(last || take(366, 1) == 1);
        let (bars, regs, room, args, len) = if new {
            // Versione 2.2, in un'Ampere 3.0; memoria in cache; quanta di quella del blocco dà un'unità, in pezzi da
            // 4 KB più uno: il meno che basta, il più, e quanto ne vorrebbe.
            assert_eq!([take(576, 4), take(580, 4), take(448, 16), take(134, 1)], if last { [0, 3, 1, 1] } else { [2, 2, 1, 1] });
            let [least, most, want] = [562, 569, 657].map(|at| (take(at, if last { 6 } else { 7 }) - 1) << 12);
            assert!(shared <= least && least <= want && want <= most && most == if last { 100 } else { 64 } << 10, "{shared}: da {least} a {most}, meglio {want}");
            // Un'Ampere la divide solo in questi modi: basta il primo dove ci sta.
            assert!(!last || [0, 8, 16, 32, 64, 100].into_iter().find(|k| k << 10 >= shared) == Some(least >> 10));
            (take(if last { 763 } else { 955 }, 5), take(648, 9), 0, pair(take(1024, 32), take(1056, 17)), 4 * take(1075, 13))
        } else if self.m.old() {
            // Versione 1.7: quanta memoria del blocco serve (16, 32 o 48 KB), quali istruzioni.
            assert_eq!([take(576, 4), take(580, 4), take(432, 16), take(669, 3), take(1528, 8)], [7, 1, 1, shared.div_ceil(16 << 10).clamp(1, 3), 0x30]);
            let len = take(975, 17);
            assert_eq!(len % 16, 0);
            (take(1467, 5), take(1496, 8), take(1504, 24), pair(take(928, 32), take(960, 8)), len / 4)
        } else {
            // Versione 2.1; memoria in cache.
            assert_eq!([take(576, 4), take(580, 4), take(448, 16), take(134, 1)], [1, 2, 1, 1]);
            (take(955, 5), take(984, 8), take(992, 24), pair(take(1024, 32), take(1056, 17)), 4 * take(1075, 13))
        };
        assert!(q == [0; 64] && at % 128 == 0 && groups > 0 && shared % 256 == 0 && args % 256 == 0 && len > 0, "descrittore {q:x?}");
        assert!((1..=1024).contains(&width) && regs * width.next_multiple_of(128) <= 65536);
        // Le finestre dove un programma vede la sua memoria, e le pile dei rami: 64 gruppi di fili per unità. Dalle
        // Turing non ci sono pile, e i programmi possono stare ovunque.
        let s = |r: u32| *self.state.get(&r).unwrap_or_else(|| panic!("comando {r:#x} mai dato"));
        let mut start = 0;
        if new {
            assert_eq!([s(0x7b0), s(0x7b4), s(0x2a0), s(0x2a4)], [0, 0xff << 24, 0, 0xfe << 24]);
        } else {
            assert_eq!([s(0x77c), s(0x214)], [0xff << 24, 0xfe << 24]);
            let (stack, one) = (pair(s(0x794), s(0x790)), pair(s(0x2e8), s(0x2e4)));
            start = pair(s(0x160c), s(0x1608));
            assert_eq!([s(0x2f0), s(0x2f4), s(0x2ec), s(0x2f8)], [s(0x2e4), s(0x2e8), 0xff, 0xff]);
            assert!(one % 0x8000 == 0 && one == (64 * room as u64).next_multiple_of(0x8000) && stack % 0x2_0000 == 0);
            let n = self.m.gpcs.iter().sum::<u32>() as u64;
            for va in (stack..stack + n * one).step_by(PAGE as usize) {
                assert!(matches!(self.place(top, va, How::Write), Own(_)));
            }
        }
        let code = self.program(top, start + at);
        let waits = match &*code {
            Text::Old(c) => c.iter().any(|i| i.name == "bar"),
            Text::New(c) => c.iter().any(|i| i.name == "bar"),
        };
        assert_eq!(bars, waits as u32);
        // Anche l'orologio è un lancio, senza memoria del blocco.
        if shared > 0 {
            self.shared = shared;
        }
        let args: Vec<u32> = (0..len as u64).map(|i| match self.consts.get(&(args + 4 * i)) {
            Some(v) => *v,
            None => {
                let v = self.fetch(top, args + 4 * i, How::Read);
                self.consts.insert(args + 4 * i, v);
                v
            }
        }).collect();
        let mut far = Eye { d: self, top, own: BTreeMap::new(), near: None };
        for group in 0..groups {
            let mut m = Ram { args: args.clone(), far: &mut far, shared: vec![0xbad0_bad0; shared as usize / 4], ulp: 0, fresh: HashMap::new() };
            // Trentadue fili per volta, gli ultimi anche di meno.
            let warps = (0..width.div_ceil(32)).map(|w| (!0 >> (32 - (width - 32 * w).min(32)), [w, group]));
            match &*code {
                Text::Old(c) => warp::group(c, &mut warps.map(|(on, id)| Warp::new(regs as usize, on, id, room as usize / 16 - 32)).collect::<Vec<_>>(), &mut m),
                Text::New(c) => sm70::group(c, &mut warps.map(|(on, id)| sm70::Warp::new(regs as usize, on, id)).collect::<Vec<_>>(), &mut m),
            }
        }
        let own = far.own;
        self.dirty.extend(own);
    }
}

/// La memoria come la vede un lancio: le sue scritture, ciò che la cache vicina ricorda, il resto.
struct Eye<'a> {
    d: &'a mut Dev,
    top: u64,
    own: BTreeMap<u64, u32>,
    /// Dopo che ha dimenticato, ciò che ha riletto.
    near: Option<HashMap<u64, u32>>,
}

impl Far for Eye<'_> {
    fn load(&mut self, at: u64) -> u32 {
        if let Some(v) = self.own.get(&at) {
            return *v;
        }
        if let Some(v) = self.near.as_ref().unwrap_or(&self.d.near).get(&at) {
            return *v;
        }
        // Ne arrivano 32 byte: con la parola chiesta, anche ciò che altri stanno cambiando lì accanto.
        let v = self.d.fetch(self.top, at, How::Read);
        for at in (at & !31..).step_by(4).take(8) {
            let v = match self.d.place(self.top, at, How::Read) {
                Own(i) => self.d.peek(i),
                p => self.d.load(p),
            };
            self.near.as_mut().unwrap_or(&mut self.d.near).insert(at, v);
        }
        v
    }
    /// Le atomiche si fanno in memoria, dove le vedono tutti.
    fn atom(&mut self, at: u64) -> u32 {
        let p = self.d.place(self.top, at, How::Write);
        if let Some(v) = self.own.remove(&at) {
            self.d.store(p, v);
        }
        self.d.load(p)
    }
    fn store(&mut self, at: u64, v: u32, atom: bool) {
        let p = self.d.place(self.top, at, How::Write);
        if atom {
            self.d.store(p, v);
        } else {
            self.own.insert(at, v);
        }
    }
    fn forget(&mut self) {
        self.near = Some(HashMap::new());
    }
}

impl Host for Fake {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.next_multiple_of(4096);
        let mut d = self.0.borrow_mut();
        if let Some(q) = &mut d.quota {
            *q = q.checked_sub(1)?;
        }
        let bus = d.next;
        // Un buco prima della prossima.
        d.next += len as u64 + PAGE;
        // SAFETY: misura non nulla; il blocco resta vivo fino a `free`.
        unsafe {
            let cpu = alloc_zeroed(Layout::from_size_align(len, 4096).ok()?) as usize;
            d.blocks.insert(bus, Block { cpu, len });
            Some(Dma::new(cpu, len, bus))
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
    fn clean(&self, _: usize, _: usize) {
        panic!("la scheda guarda anche nella cache della CPU")
    }
    fn now_us(&self) -> u64 {
        let mut d = self.0.borrow_mut();
        d.tick();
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
    fn reach(&mut self, at: u64) -> bool {
        let mut d = self.0.borrow_mut();
        d.page = at;
        at % PAGE == 0 && at + PAGE <= d.reach
    }
    fn peek(&self, at: u32) -> u32 {
        let mut d = self.0.borrow_mut();
        d.glass(at).map_or(!0, |i| d.read(4 * i as u64, true))
    }
    fn poke(&mut self, at: u32, v: u32) {
        self.0.borrow_mut().bell(at, v)
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().notes.push(line.to_string())
    }
}

type Driver = Nvidia<'static, Fake, Fake>;

impl Fake {
    fn card(&self) -> Card<'static> {
        let m = self.0.borrow().m;
        Card { name: m.chip.0, screen: Some(Frame { at: m.frame, pitch: PITCH, w: WIDE, h: HIGH }), firmware: &shipped }
    }

    fn start(&self, card: Card<'static>, lines: &'static Lines) -> Result<Driver, Error> {
        Nvidia::new(self.clone(), self.clone(), lines, card)
    }

    /// Lo schermo, e un po' di memoria intorno.
    fn around(&self) -> std::ops::Range<usize> {
        let from = self.0.borrow().m.frame as usize / 4;
        from - 64..from + PITCH as usize / 4 * HIGH as usize + 64
    }
}

impl banco::Fake for Fake {
    type Gpu = Driver;
    const KINDS: usize = MODELS.len();

    fn new(kind: usize) -> Fake {
        Fake(Rc::new(RefCell::new(Dev::new(&MODELS[kind]))))
    }

    fn power(&self, lines: &'static Lines) -> Result<Driver, Error> {
        self.around().for_each(|i| self.0.borrow_mut().poke(i, 7));
        let g = self.start(self.card(), lines)?;
        let mut d = self.0.borrow_mut();
        // Dalle Turing ogni unità ne ha dentro due.
        let units = d.m.gpcs.iter().sum::<u32>() * if d.m.new() { 2 } else { 1 };
        assert_eq!((g.info().units as u32, g.info().tick_ps, g.info().local), (units, 1000, d.m.free * MB));
        assert_eq!(g.info().isa, if d.m.new() { Isa::Sm70 } else { Isa::Sm50 });
        d.seen();
        drop(d);
        Ok(g)
    }

    fn name(&self) -> &'static str {
        self.0.borrow().m.chip.0
    }

    fn lend(&self, words: usize) -> &'static mut [u32] {
        let d = self.clone().dma(4 * words).unwrap();
        // SAFETY: appena presa, resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(d.at() as *mut u32, words) }
    }

    fn pixels(&self) -> Vec<u32> {
        self.around().map(|i| self.0.borrow().peek(i)).collect()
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
        (d.blocks.len(), d.seen())
    }

    fn silent(&self) -> bool {
        let d = self.0.borrow();
        let known = d.tlb.keys().chain(d.lists.keys()).any(|k| k.0 == d.top);
        // La fila di un'Ampere resta accesa, ma vuota.
        let [run, chan, ..] = d.m.run();
        let quiet = !d.m.last() || [chan, run + 0x88].iter().all(|r| d.regs[r] == 0) && d.regs[&(run + 0x8c)] >> 15 & 1 == 0;
        let small = if d.m.old() { d.cooled() && d.shut == (0, 0) } else { (!d.m.alone || d.falcons[0].text.is_empty()) && (!d.m.new() || d.falcons[3].text.is_empty()) };
        d.lit & (GRID | SEC2 | if d.m.last() { 0 } else { FIFO }) == 0 && d.on.is_none() && quiet && small && !known && d.own(d.top, 1024).iter().all(|w| *w == 0)
    }

    fn notes(&self) -> Vec<String> {
        self.0.borrow().notes.clone()
    }

    fn restarts(&self) -> u32 {
        self.0.borrow().cuts
    }

    fn group(&self, bytes: u32) {
        assert_eq!(self.0.borrow().shared, bytes.next_multiple_of(256))
    }
}

/// Ciò che non va si dice, e finché si può la scheda resta com'era.
#[test]
fn non_si_accende() {
    let start = |f: &Fake, card: Card<'static>| {
        let e = f.start(card, banco::lines()).err();
        let d = f.0.borrow();
        (e, d.writes > 0, d.notes.first().cloned().unwrap_or_default())
    };
    let new = |k: usize, change: fn(&mut Dev)| {
        let f = <Fake as banco::Fake>::new(k);
        change(&mut f.0.borrow_mut());
        f
    };
    let no = |f: Fake, card: Option<Card<'static>>, what: &str| {
        let (e, wrote, note) = start(&f, card.unwrap_or(f.card()));
        assert!(e == Some(Error::Unsupported) && !wrote && note.starts_with(what), "{e:?} {wrote} {note}");
    };
    let f = new(0, |_| {});
    no(f.clone(), Some(Card { name: "GP100", ..f.card() }), "");
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).filter(|_| n != "gp106/gr/fecs_sig.bin"), ..f.card() }), "firmware mancante o rovinato: gr/fecs_sig");
    let f = new(0, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).map(|b| if n.contains("ucode") { &b[..0x900] } else { b }), ..f.card() }), "firmware mancante o rovinato: acr/ucode_load");
    no(new(0, |d| d.reach = 6 * MB), None, "manca un pezzo che serve");
    // SEC2 non c'è: al suo posto un altro motore.
    no(new(0, |d| d.regs.values_mut().filter(|v| **v == 13 << 2 | 3).for_each(|v| *v = 14 << 2 | 3)), None, "manca un pezzo che serve");
    // Troppo poca memoria; o qualcuno usa già la finestra.
    no(new(0, |d| _ = d.regs.insert(0x10_0ce0, 5 << 4 | 4)), None, "memoria in un posto inatteso (80 MB");
    no(new(0, |d| _ = d.regs.insert(0x1704, 1 << 31 | 5)), None, "memoria in un posto inatteso");
    // Un Maxwell che non risponde.
    no(new(6, |d| d.regs.extend([0x2_2438, 0x2_2450, 0x2_2458, 0x2_1d38, 0x2_1c14].map(|r| (r, !0)))), None, "memoria in un posto inatteso (0 MB");
    // Una Turing che non finisce di accendersi; o a cui manca ciò che è solo suo; o con la finestra già in uso.
    no(new(8, |d| d.awake = u64::MAX), None, "non ha finito di accendersi");
    let f = new(8, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).filter(|_| n != "tu117/gr/sw_veid_bundle_init.bin"), ..f.card() }), "firmware mancante o rovinato: gr/sw_veid_bundle_init");
    let f = new(8, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).map(|b| if n.contains("asb") { &b[..0x900] } else { b }), ..f.card() }), "firmware mancante o rovinato: acr/ucode_asb");
    no(new(8, |d| _ = d.regs.insert(0x1704, 1 << 31 | 5)), None, "memoria in un posto inatteso");
    // Lo stesso per un'Ampere.
    no(new(13, |d| d.regs.values_mut().filter(|v| **v >> 16 == 0x8d00).for_each(|v| *v ^= 3 << 24)), None, "manca un pezzo che serve");
    no(new(13, |d| d.awake = u64::MAX), None, "non ha finito di accendersi");
    no(new(13, |d| _ = d.regs.insert(0x1704, 1 << 31 | 5)), None, "memoria in un posto inatteso");
    let f = new(13, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).filter(|_| n != "ga107/gr/NET_img.bin"), ..f.card() }), "firmware mancante o rovinato: gr/NET_img");
    let f = new(13, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).filter(|_| n != "ga107/sec2/hs_bl_sig.bin"), ..f.card() }), "firmware mancante o rovinato: sec2/hs_bl_sig");
    let f = new(13, |_| {});
    no(f.clone(), Some(Card { firmware: &|n| shipped(n).map(|b| if n.contains("asb") { &b[..0x900] } else { b }), ..f.card() }), "firmware mancante o rovinato: acr/ucode_asb");
    // Si ferma a metà, da un certo passo in poi. Il secondo modello ha anche la memoria chiusa; 5, 6 e 7 sono
    // Maxwell, e comunque vada la ventola resta a chi la comanda e la memoria si riapre; poi Turing e Ampere.
    for (k, deaf, what) in [
        (1, "NVDEC", "NVDEC non si accende"),
        (1, "NVDEC risponde", "NVDEC rifiuta il programma firmato"),
        (1, "NVDEC libera", "NVDEC non libera la memoria"),
        (1, "firma", "NVDEC rifiuta il programma firmato"),
        (0, "tabelle", "le tabelle delle pagine non rispondono"),
        (0, "finestra", "la finestra sulla memoria non risponde"),
        (0, "finestra giusta", "la finestra sulla memoria non risponde"),
        (0, "SEC2", "SEC2 non si accende"),
        (0, "spazio", "SEC2 non legge le tabelle"),
        (0, "firma", "SEC2 rifiuta il programma firmato"),
        (0, "ACR", "SEC2 rifiuta il programma firmato"),
        (0, "zona", "memoria chiusa da"),
        (0, "SEC2 parla", "SEC2 non si presenta"),
        (0, "SEC2 parla bene", "SEC2 si presenta male"),
        (0, "SEC2 risponde", "il motore di calcolo non parte: SEC2 non risponde"),
        (0, "FECS", "il motore di calcolo non parte: SEC2 non carica i suoi processori"),
        (0, "FECS parte", "il motore di calcolo non parte"),
        (0, "FECS risponde", "il motore di calcolo non parte"),
        (0, "misura", "il motore di calcolo non parte: vuole più memoria del previsto"),
        (0, "lega", "il motore di calcolo non parte"),
        (0, "fila", "la fila delle code non risponde"),
        (6, "tabelle", "le tabelle delle pagine non rispondono"),
        (6, "PMU", "PMU non si accende"),
        (6, "spazio", "PMU non legge le tabelle"),
        (5, "firma", "PMU rifiuta il programma firmato"),
        (6, "ACR", "PMU rifiuta il programma firmato"),
        (6, "zona", "memoria chiusa da"),
        (7, "FECS parte", "il motore di calcolo non parte"),
        (5, "fila", "la fila delle code non risponde"),
        (9, "NVDEC libera", "NVDEC non libera la memoria"),
        (8, "tabelle", "le tabelle delle pagine non rispondono"),
        (8, "finestra", "la finestra sulla memoria non risponde"),
        (8, "ACR", "SEC2 rifiuta il programma firmato"),
        (8, "zona", "memoria chiusa da"),
        (8, "GSP", "GSP non si accende"),
        (8, "GSP risponde", "GSP rifiuta il programma firmato"),
        (8, "SEC2 parla", "SEC2 non si presenta"),
        (8, "SEC2 parla bene", "SEC2 si presenta male"),
        (8, "SEC2 risponde", "il motore di calcolo non parte: SEC2 non risponde"),
        (8, "FECS parte", "il motore di calcolo non parte"),
        (8, "fila", "la fila delle code non risponde"),
        (14, "NVDEC", "NVDEC non si accende"),
        (14, "NVDEC libera", "NVDEC non libera la memoria"),
        (14, "RAM", "NVDEC non legge la RAM"),
        (13, "tabelle", "le tabelle delle pagine non rispondono"),
        (13, "finestra", "la finestra sulla memoria non risponde"),
        (13, "SEC2", "SEC2 non si accende"),
        (13, "RAM", "SEC2 non legge la RAM"),
        (13, "firma", "SEC2 rifiuta il programma firmato"),
        (13, "ACR", "SEC2 rifiuta il programma firmato"),
        (13, "zona", "memoria chiusa da"),
        (13, "GSP", "GSP non si accende"),
        (13, "GSP risponde", "GSP rifiuta il programma firmato"),
        (13, "SEC2 parla", "SEC2 non si presenta"),
        (13, "SEC2 parla bene", "SEC2 si presenta male"),
        (13, "SEC2 risponde", "il motore di calcolo non parte: SEC2 non risponde"),
        (13, "FECS", "il motore di calcolo non parte: SEC2 non carica i suoi processori"),
        (13, "FECS parte", "il motore di calcolo non parte"),
        (13, "misura", "il motore di calcolo non parte: vuole più memoria del previsto"),
        (13, "fila", "la fila delle code non risponde"),
    ] {
        let f = new(k, |_| {});
        f.0.borrow_mut().deaf = Some(deaf);
        let (e, _, note) = start(&f, f.card());
        assert!(e == Some(Error::Lost) && note.starts_with(what), "{deaf}: {e:?} {note}");
        let d = f.0.borrow();
        assert!(!d.m.old() || (d.cooled() || deaf == "PMU") && (d.shut.1 == 0 || deaf == "zona"), "{deaf}: {:x?}", d.shut);
    }
}

/// La ventola di un Maxwell. Se la ROM non dice chi la comanda il driver va lo stesso, e lo scrive; se la
/// memoria chiusa non si riapre la scheda è persa, ma la ventola torna a chi la comandava.
#[test]
fn ventola() {
    let (f, lines) = (<Fake as banco::Fake>::new(5), banco::lines());
    {
        let mut d = f.0.borrow_mut();
        (d.rom, d.fan, d.calm) = (vec![], None, vec![]);
    }
    let mut g = banco::Fake::power(&f, lines).unwrap();
    assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
    assert!(f.0.borrow().cooled() && f.0.borrow().notes[0].starts_with("la ventola resta com'è"));

    let f = <Fake as banco::Fake>::new(6);
    let mut g = banco::Fake::power(&f, lines).unwrap();
    let m = g.alloc(4, Heap::Shared).unwrap();
    f.0.borrow_mut().deaf = Some("firma");
    banco::Fake::fuse(&f, 1);
    let p = lines.next(0);
    g.submit(0, &[Cmd::Fill { dst: banco::all(m, 1), value: 1 }], &[], p).unwrap();
    assert_eq!(banco::until(&mut g, lines, p).last(), Some(&Error::Lost));
    assert!(f.0.borrow().cooled() && f.0.borrow().notes.iter().any(|n| n.starts_with("PMU rifiuta il programma firmato")));

    // Ciò che la ROM scrive in un modo che non si conosce non si usa: le voci dell'indice, le tabelle.
    for (at, v, fan) in [(0x21c, 1, false), (0x21d, 3, false), (0x216, 1, true), (0x217, 0x60, true), (0x2c00, 0x20, true)] {
        let f = <Fake as banco::Fake>::new(5);
        {
            let mut d = f.0.borrow_mut();
            d.rom[0x1400 + at] = v;
            if fan {
                d.calm = vec![];
            } else {
                d.fan = None;
            }
        }
        assert_eq!(conform::run(&mut banco::Fake::power(&f, lines).unwrap(), lines, 3, &|| f.now_us()), Ok(()));
        assert!(f.0.borrow().cooled());
    }
}

/// Una scheda che non è collegata a nessuno schermo, e che non ha nemmeno dove collegarlo.
#[test]
fn senza_schermo() {
    for k in [2, 12, 17] {
        let f = <Fake as banco::Fake>::new(k);
        let lines = banco::lines();
        let mut g = f.start(Card { screen: None, ..f.card() }, lines).unwrap();
        assert!(g.screens().is_empty());
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
    }
}

/// La fila degli invii finisce e ricomincia da capo, e la scheda continua a prenderli.
#[test]
fn la_fila_gira() {
    for k in [2, 11, 16] {
        let f = <Fake as banco::Fake>::new(k);
        let lines = banco::lines();
        let mut g = banco::Fake::power(&f, lines).unwrap();
        let m = g.alloc(4, Heap::Shared).unwrap();
        for n in 1..=1100u32 {
            banco::run(&mut g, lines, &[Cmd::Fill { dst: banco::all(m, 1), value: n }]);
            assert_eq!(g.map(m).unwrap()[..4], n.to_le_bytes());
        }
        assert!(f.0.borrow().taken > 1024);
    }
}

/// Di una scheda con più memoria di quella che le tabelle mostrano si usa ciò che si vede: 16 GB, 12 in un
/// Maxwell. Se si vede tutta, l'ultimo MB non è del driver, che qui sta oltre i 5 GB. E molta RAM, che vuole più di
/// una tabella. Le ultime sono una Titan RTX e una RTX 3090 Ti, con tutte le unità: i buffer del motore al loro
/// massimo.
#[test]
fn memoria_enorme() {
    let video = [(FAR >> 8) as u32 | 9; 3];
    for m in [
        Model { says: 24 << 4 | 10, size: 24 << 30, video, free: (11 << 10) - 2 - 38, ..MODELS[3] },
        Model { parts: &[(0, [1024; 2]); 6], size: 12 << 30, video, blind: false, free: (7 << 10) - 2 - 2 - 38, ..MODELS[7] },
        Model { parts: &[(0, [2048; 2]); 6], size: 24 << 30, video, blind: false, free: (7 << 10) - 2 - 38, ..MODELS[7] },
        Model { gpcs: &[6; 6], says: 24 << 4 | 10, size: 24 << 30, video, blind: false, free: (11 << 10) - 2 - 38, ..MODELS[12] },
        Model { gpcs: &[6; 7], says: 24 << 10, size: 24 << 30, video, blind: false, free: (11 << 10) - 2 - 38, ..MODELS[17] },
    ] {
        let (f, lines) = (Fake(Rc::new(RefCell::new(Dev::new(Box::leak(Box::new(m)))))), banco::lines());
        let mut g = banco::Fake::power(&f, lines).unwrap();
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
        let (big, end) = (g.alloc(130 * MB, Heap::Shared).unwrap(), 130 * MB - PAGE);
        banco::run(&mut g, lines, &[Cmd::Fill { dst: Span { mem: big, off: end, len: PAGE }, value: 7 }]);
        assert!(g.map(big).unwrap()[end as usize..].chunks(4).all(|v| v == 7u32.to_le_bytes()));
        banco::Fake::held(&f);
    }
}

/// Il driver chiede tutti i file che vanno nel sistema, e nessun altro; e il catalogo chiama le schede coi nomi
/// che il driver conosce.
#[test]
fn firmware_veri() {
    let asked = Mutex::new(BTreeSet::new());
    let get = |n: &str| {
        asked.lock().unwrap().insert(n.to_string());
        shipped(n)
    };
    for (k, m) in MODELS.iter().enumerate() {
        let f = <Fake as banco::Fake>::new(k);
        Nvidia::new(f.clone(), f.clone(), banco::lines(), Card { firmware: &get, ..f.card() }).unwrap();
        assert!(knows(m.chip.0) && catalog::nvidia(m.chip.1).unwrap().chip == Some(m.chip.0));
    }
    assert!(!knows("GP100") && !knows("GM107") && !knows("GV100") && !knows("GA100") && !knows("AD102"));
    assert!(asked.into_inner().unwrap().iter().eq(all().keys()));
}
