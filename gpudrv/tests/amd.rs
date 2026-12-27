//! Il driver AMD contro una scheda finta: il processore di sicurezza, che vuole i firmware giusti al
//! momento giusto; la memoria della scheda, dove ciò che scrive la CPU arriva tardi; le tabelle delle
//! pagine, con le voci vecchie tenute a mente; la coda, coi comandi letti dai bit; le cache, che
//! ricordano finché non si dice di dimenticare; i programmi, eseguiti dal simulatore delle onde. Ciò che
//! una scheda vera non perdonerebbe ferma la prova. I valori attesi dei registri vengono dai nomi e dai
//! campi di Linux, non dal driver.

extern crate alloc;
mod banco;
#[path = "amd/early.rs"]
mod early;
#[path = "amd/first.rs"]
mod first;
#[allow(dead_code)]
#[path = "../../scarta/src/lzma.rs"]
mod lzma;
#[path = "../../hgpu/tests/wave/mod.rs"]
mod wave;

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::OnceLock;

use banco::caso::Rng;
use banco::{HIGH, PITCH, WIDE};
use blake2::{Blake2s256, Digest};
use haiku_gpu::hal::{Class, Error, Gpu, Heap, Isa, Lines};
use haiku_gpu::host::{Dma, Host};
use haiku_gpudrv::amd::{knows, Amd, Card, Regs};
use haiku_gpudrv::catalog::{self, Fam, Found};
use haiku_gpudrv::Frame;
use haiku_gpu::rdna;
use early::{Keeper, Power};
use wave::{Ins, Kind, Ram, Wave};

banco!(Fake);

const PAGE: u64 = 4096;
const MB: u64 = 1 << 20;
/// La memoria della scheda, e quella che la CPU ne vede.
const SIZE: u64 = 64 * MB;
const WINDOW: u64 = 48 * MB;
/// Lo schermo del firmware.
const FRAME: Frame = Frame { at: 2 * MB - 0x1f00, pitch: PITCH, w: WIDE, h: HIGH };

type Files = fn(&str) -> Option<&'static [u8]>;

/// La prima GCN; la seconda; prima delle Vega; prima delle RDNA, a sé e dentro un processore; RDNA 1; RDNA 2, a sé e dentro un
/// processore.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Gen {
    Dawn,
    Bare,
    Early,
    Vega,
    Ryzen,
    One,
    Two,
    Inside,
}

/// Una scheda da imitare.
#[derive(Clone, Copy)]
struct Model {
    name: &'static str,
    gen: Gen,
    device: u16,
    revision: u8,
    files: Files,
    /// Come cominciano i nomi dei suoi firmware, e come finiscono quelli che ha diversi dalle sorelle.
    stem: &'static str,
    tail: &'static str,
    /// Coppie di unità in ogni fila; per ogni fila, due per parte, le coppie spente; le file spente. Prima delle RDNA una
    /// fila per parte, e unità da sole.
    pairs: u32,
    off: &'static [u32],
    dark: u32,
    /// Quante sono le regolazioni di fabbrica, e la somma di controllo dei loro registri alla fine.
    gold: (usize, u32),
    /// Picosecondi del suo orologio.
    tick: u32,
    /// Dove comincia la memoria: per chi sta nella scheda e per le tabelle delle pagine.
    base: u64,
    real: u64,
    /// Byte che il processore di sicurezza vuole per sé.
    own: u64,
    /// Prima delle Vega: come si trova chi governa la corrente.
    power: Power,
}

const NAVI: Model = Model { name: "Navi 14", gen: Gen::One, device: 0x7340, revision: 0x43, files: invented, stem: "rdna1/navi14", tail: "", pairs: 6, off: &[1 << 5, 1 << 2], dark: 0, gold: (38, 0x78b6_45e1), tick: 10_000, base: 0x80_0000_0000, real: 0x33_0000_0000, own: 9 * MB / 2, power: Power::Awake };
const NEW: Model = Model { gen: Gen::Two, revision: 0xc1, ..NAVI };
/// La sua memoria è un pezzo di RAM.
const INSIDE: Model = Model { gen: Gen::Inside, base: 0xf4_0000_0000, real: 0x2_6000_0000, ..NEW };
const VEGA: Model = Model { name: "Vega 10", gen: Gen::Vega, device: 0x687f, stem: "vega/vega10", pairs: 16, off: &[1 << 3, 0, 1 << 15 | 1, 0], gold: (44, 0xc9b7_ae74), tick: 37_037, base: 0xf4_0000_0000, real: 0, own: 4 * MB, ..NEW };
const RYZEN: Model = Model { name: "Raven", gen: Gen::Ryzen, device: 0x15dd, revision: 0xc4, stem: "vega/raven", pairs: 11, off: &[0b101], gold: (36, 0xa006_3439), tick: 40_000, real: 0x4_1000_0000, ..VEGA };
const POLARIS: Model = Model { name: "Polaris 10", gen: Gen::Early, device: 0x67df, revision: 0xc7, stem: "gcn3/polaris10", pairs: 9, off: &[0, 1 << 8, 0, 0b11], gold: (29, 0x7427_f3bb), tick: 40_000, power: Power::Guarded, ..VEGA };
const TONGA: Model = Model { name: "Tonga", device: 0x6939, revision: 0, stem: "gcn3/tonga", pairs: 8, off: &[1, 1 << 7, 0, 0b100], gold: (108, 0x8721_0acd), tick: 37_037, ..POLARIS };
const TOPAZ: Model = Model { name: "Topaz", device: 0x6900, stem: "gcn3/topaz", pairs: 6, off: &[0b10], gold: (86, 0xb22_da36), power: Power::Free, ..TONGA };
const BONAIRE: Model = Model { name: "Bonaire", gen: Gen::Bare, device: 0x665c, revision: 0, stem: "gcn2/bonaire", pairs: 7, off: &[1 << 6, 0], gold: (106, 0x7a2d_f969), tick: 37_037, power: Power::Nobody, ..TOPAZ };
const KAVERI: Model = Model { name: "Kaveri", device: 0x130f, revision: 0xd4, stem: "gcn2/kaveri", pairs: 8, off: &[1 << 3 | 1 << 7], gold: (95, 0xd2e4_7c30), tick: 20_833, real: 0x4_1fc0_0000, ..BONAIRE };
/// La Radeon HD 7950.
const TAHITI: Model = Model { name: "Tahiti", gen: Gen::Dawn, device: 0x679a, stem: "gcn1/tahiti", pairs: 8, off: &[1 << 7, 1, 1 << 3, 0b10], gold: (141, 0xdf0_b312), ..BONAIRE };
const MODELS: [Model; 48] = [
    NAVI,
    Model { device: 0x7341, revision: 0, tail: "_wks", off: &[0, 0], real: 0, own: 4 * MB, ..NAVI },
    Model { revision: 0, tail: "_wks", base: 0xf4_0000_0000, ..NAVI },
    Model { name: "Navi 10", device: 0x731f, revision: 0xc4, stem: "rdna1/navi10", pairs: 5, off: &[1 << 4, 0, 1 << 1, 0], gold: (40, 0x2507_6fca), own: 5 * MB + PAGE, ..NAVI },
    Model { name: "Navi 12", device: 0x7360, revision: 0xc7, stem: "rdna1/navi12", pairs: 5, off: &[0; 4], gold: (42, 0xb729_c09f), real: 0, ..NAVI },
    Model { name: "Navi 21", device: 0x73bf, stem: "rdna2/navi21", pairs: 5, off: &[0, 0b110, 0, 0, 0, 0, 1, 0], dark: 0b1100, gold: (48, 0x28ac_12db), own: 7 * MB, ..NEW },
    Model { name: "Navi 22", device: 0x73df, stem: "rdna2/navi22", pairs: 5, off: &[1 << 3, 0, 0, 0], gold: (47, 0x616c_3357), real: 0, ..NEW },
    Model { name: "Navi 23", device: 0x73ff, stem: "rdna2/navi23", pairs: 4, off: &[0, 0, 1 << 3, 0], gold: (41, 0xc33e_3356), ..NEW },
    Model { name: "Navi 24", device: 0x743f, stem: "rdna2/navi24", pairs: 4, off: &[0, 0], gold: (37, 0x9dd4_c755), own: 6 * MB - PAGE, ..NEW },
    Model { name: "VanGogh", device: 0x163f, stem: "rdna2/vangogh", pairs: 4, off: &[0], gold: (30, 0x4d95_9585), ..INSIDE },
    Model { name: "Rembrandt", device: 0x1681, stem: "rdna2/rembrandt", pairs: 3, off: &[1, 0], dark: 0b10, gold: (25, 0xda96_aebc), own: 5 * MB, ..INSIDE },
    Model { name: "Raphael", device: 0x164e, stem: "rdna2/raphael", pairs: 1, off: &[0], gold: (27, 0xc3b5_4a5e), real: 0x10_4000_0000, ..INSIDE },
    Model { name: "Mendocino", device: 0x1506, stem: "rdna2/mendocino", pairs: 1, off: &[0], gold: (27, 0xa533_da8f), ..INSIDE },
    VEGA,
    Model { name: "Vega 12", device: 0x69af, revision: 0xc0, stem: "vega/vega12", pairs: 5, off: &[0; 4], gold: (29, 0x5aae_aa6a), ..VEGA },
    Model { name: "Vega 20", device: 0x66af, stem: "vega/vega20", off: &[1, 1 << 7, 0, 1 << 15], gold: (35, 0xdc22_f7c6), base: 0x80_0000_0000, ..VEGA },
    // Lo stesso Ryzen 2000, coi due firmware che gli può aver messo il computer; il 3000 da portatile e da scrivania; i più
    // piccoli, che hanno il numero PCI e la revisione degli uni o degli altri; il 4000 e il 5000.
    RYZEN,
    Model { revision: 0xc6, tail: "_kicker", off: &[0], ..RYZEN },
    Model { device: 0x15d8, revision: 0xc1, stem: "vega/picasso", ..RYZEN },
    Model { device: 0x15d8, revision: 0xd9, stem: "vega/picasso", tail: "_am4", off: &[0], ..RYZEN },
    Model { device: 0x15d8, revision: 0xcb, stem: "vega/raven2", pairs: 3, off: &[0], gold: (35, 0x28bf_fe46), ..RYZEN },
    Model { name: "Renoir", device: 0x1638, revision: 0xc8, stem: "vega/renoir", pairs: 8, off: &[1 << 6], gold: (12, 0x4983_d560), tick: 10_000, ..RYZEN },
    // La stessa RX 480 coi quattro programmi per chi governa la corrente, e con l'orologio preso da altre parti.
    POLARIS,
    Model { revision: 0xe7, tail: "_k", tick: 100_000, ..POLARIS },
    Model { revision: 0xe1, tail: "_k2", power: Power::Free, ..POLARIS },
    Model { revision: 0, tail: "_sk", ..POLARIS },
    Model { name: "Polaris 11", device: 0x67ef, revision: 0xc0, stem: "gcn3/polaris11", pairs: 8, off: &[0, 0], gold: (27, 0xd095_a1f8), power: Power::Awake, ..POLARIS },
    Model { name: "Polaris 11", device: 0x67ff, revision: 0xef, stem: "gcn3/polaris11", tail: "_k", pairs: 8, off: &[1 << 7, 1], gold: (27, 0xd095_a1f8), tick: 160_000, ..POLARIS },
    Model { name: "Polaris 12", device: 0x699f, stem: "gcn3/polaris12", pairs: 5, off: &[1 << 4, 0], gold: (27, 0xd095_a1f8), base: 0x80_0000_0000, ..POLARIS },
    Model { name: "Polaris 12", device: 0x6981, revision: 0x10, stem: "gcn3/polaris12", tail: "_k", pairs: 5, off: &[0, 0], gold: (27, 0xd095_a1f8), ..POLARIS },
    Model { name: "Vegam", device: 0x694c, revision: 0xc0, stem: "gcn3/vegam", pairs: 6, off: &[0; 4], gold: (27, 0x2ab_3041), ..POLARIS },
    TONGA,
    Model { device: 0x6938, revision: 0xf1, tail: "_k", power: Power::Free, ..TONGA },
    Model { name: "Fiji", device: 0x7300, revision: 0xc8, stem: "gcn3/fiji", pairs: 16, off: &[1 << 15, 0, 3, 0], gold: (61, 0xdf60_1912), ..TONGA },
    TOPAZ,
    Model { revision: 0x83, tail: "_k", off: &[0], ..TOPAZ },
    BONAIRE,
    Model { name: "Hawaii", device: 0x67b0, stem: "gcn2/hawaii", pairs: 11, off: &[0, 1 << 10, 0b11, 0], gold: (127, 0xc9bf_3dbc), tick: 10_000, ..BONAIRE },
    Model { name: "Hawaii", device: 0x67b1, revision: 0x80, stem: "gcn2/hawaii", pairs: 11, off: &[0; 4], gold: (127, 0xc9bf_3dbc), base: 0x80_0000_0000, ..BONAIRE },
    KAVERI,
    Model { name: "Kabini", device: 0x9830, stem: "gcn2/kabini", pairs: 2, off: &[0], gold: (64, 0xd911_e3a4), ..KAVERI },
    Model { name: "Mullins", device: 0x9850, revision: 0x40, stem: "gcn2/mullins", pairs: 2, off: &[0b10], gold: (64, 0x4bff_3fe4), real: 0xc000_0000, ..KAVERI },
    // Il Mac Pro del 2013 e, dopo, il MacBook Pro da 15 pollici del 2015.
    TAHITI,
    Model { device: 0x679e, off: &[0b11, 0b1100_0000, 0b1001, 0b110], gold: (141, 0x93d4_224b), ..TAHITI },
    Model { name: "Pitcairn", device: 0x6810, stem: "gcn1/pitcairn", pairs: 5, off: &[0, 1 << 4, 0, 1], gold: (107, 0x5b0c_9eb2), tick: 10_000, base: 0x80_0000_0000, ..TAHITI },
    Model { name: "Verde", device: 0x6821, revision: 0x83, stem: "gcn1/verde", pairs: 5, off: &[0; 2], gold: (111, 0x6af8_c01a), ..TAHITI },
    Model { name: "Oland", device: 0x6610, revision: 0x81, stem: "gcn1/oland", pairs: 6, off: &[1], gold: (89, 0xfff1_bd1f), ..TAHITI },
    Model { name: "Hainan", device: 0x6665, revision: 0x83, stem: "gcn1/hainan", pairs: 5, off: &[1 << 2], gold: (82, 0x92cc_ef61), ..TAHITI },
];

/// Un blocco che traduce gli indirizzi, coi numeri che hanno nelle intestazioni di Linux VM_L2_CNTL, VM_L2_CNTL5 (0 = non
/// c'è), VM_L2_PROTECTION_FAULT_CNTL2 e MC_VM_FB_OFFSET; PAGE_TABLE_BASE, _START e _END dello spazio 0; SEM, REQ e ACK
/// del motore 17, ADDR_RANGE del motore 0; e quanto distano due spazi, o due motori.
#[derive(Clone, Copy)]
struct Hub {
    vm: u32,
    five: u32,
    fault: u32,
    mc: u32,
    space: [u32; 3],
    broom: [u32; 4],
    step: u32,
}
const GC_9: Hub = Hub { vm: 0x2840, five: 0, fault: 0x2848, mc: 0x296b, space: [0x28eb, 0x290b, 0x292b], broom: [0x28a2, 0x28b4, 0x28c6, 0x28c7], step: 2 };
const GC_10_1: Hub = Hub { five: 0x2861, fault: 0x2849, ..GC_9 };
const GC_10_3: Hub = Hub { vm: 0x281c, five: 0x283c, fault: 0x2825, mc: 0x2947, space: [0x28c7, 0x28e7, 0x2907], broom: [0x287e, 0x2890, 0x28a2, 0x28a3], step: 2 };
const MM_9: Hub = Hub { vm: 0x1a680, five: 0, fault: 0x1a688, mc: 0x1a817, space: [0x1a72b, 0x1a74b, 0x1a76b], broom: [0x1a6e2, 0x1a6f4, 0x1a706, 0x1a707], step: 2 };
const MM_2_0: Hub = Hub { five: 0x1a6a1, fault: 0x1a689, mc: 0x1a857, ..MM_9 };
const MM_2_3: Hub = Hub { vm: 0x1a700, five: 0x1a720, fault: 0x1a709, mc: 0x1a8d7, space: [0x1a940, 0x1a942, 0x1a944], broom: [0x1aa88, 0x1aa89, 0x1aa8a, 0x1aa03], step: 8 };

impl Model {
    /// Chi traduce per il calcolo, e chi per il resto della scheda. Prima delle Vega è uno solo, fatto in un altro modo.
    fn hubs(&self) -> &'static [Hub] {
        match self.gen {
            Gen::Dawn | Gen::Bare | Gen::Early => &[],
            Gen::Vega | Gen::Ryzen => &[GC_9, MM_9],
            Gen::One => &[GC_10_1, MM_2_0],
            Gen::Two => &[GC_10_3, MM_2_0],
            Gen::Inside => &[GC_10_3, MM_2_3],
        }
    }

    fn old(&self) -> bool {
        self.gen < Gen::One
    }

    fn card(&self) -> bool {
        !matches!(self.gen, Gen::Ryzen | Gen::Inside) && !self.is(&["kaveri", "kabini", "mullins"])
    }

    fn is(&self, stems: &[&str]) -> bool {
        stems.iter().any(|s| self.stem.ends_with(s))
    }

    /// SRBM_GFX_CNTL, o GRBM_GFX_CNTL: di quale coda o di quale spazio si parla. Nella prima GCN non si dice.
    fn select(&self) -> u32 {
        if self.early() { 0x391 } else { 0x2022 }
    }

    /// GRBM_GFX_INDEX.
    fn steer(&self) -> u32 {
        if self.first() { 0x200b } else { 0xc200 }
    }

    /// Un blocco di più di 256 fili ferma la scheda, se un altro lancio gli gira accanto.
    fn lonely(&self) -> bool {
        self.first() || self.is(&["bonaire", "kabini", "mullins"])
    }

    /// Le istruzioni che capisce.
    fn isa(&self) -> rdna::Gen {
        match self.gen {
            Gen::Dawn => rdna::Gen::Gcn1,
            Gen::Bare => rdna::Gen::Gcn2,
            Gen::Early => rdna::Gen::Gcn3,
            _ if self.old() => rdna::Gen::Gcn5,
            _ => rdna::Gen::Rdna,
        }
    }

    /// CP_MEC_CNTL, RLC_CP_SCHEDULERS (0 = non c'è), CP_MQD_BASE_ADDR e RLC_GPM_STAT, o RLC_RLCS_BOOTLOAD_STATUS. La
    /// prima GCN non ha niente di tutto questo.
    fn moved(&self) -> [u32; 4] {
        match self.gen {
            Gen::Dawn => [0xffff_0000; 4],
            Gen::Bare => [0x208d, 0, 0x3245, 0x3100],
            Gen::Early | Gen::Vega | Gen::Ryzen => [0x208d, 0xecaa, 0x3245, 0xec40],
            Gen::One => [0x208d, 0xecaa, 0x3209, 0xee8d],
            _ => [0x21b5, 0xeca1, 0x3209, 0xee8d],
        }
    }

    /// Ciò che il processore di sicurezza delle Vega più vecchie lascia sempre scritto nella sua prima casella.
    fn dirt(&self) -> u32 {
        if self.is(&["vega10", "vega12"]) { 0x5a } else { 0 }
    }

    /// GCUTCL2_HARVEST_BYPASS_GROUPS, per chi vuole sapere delle file spente prima di tradurre.
    fn skip(&self) -> Option<u32> {
        ["VanGogh", "Rembrandt"].contains(&self.name).then(|| (0..8).map(|k| (self.dark >> k & 1) * 3 << (2 * k)).sum())
    }

    /// I firmware del calcolo, nell'ordine di Linux (`AMDGPU_UCODE_ID`): il numero, il file, il pezzo.
    fn order(&self) -> Vec<(u32, &'static str, usize)> {
        let base = [(9, "sdma", 0), (10, "sdma1", 0), (3, "ce", 0), (2, "pfp", 0), (1, "me", 0), (4, "mec", 0), (5, "mec", 1), (4, "mec", 0), (6, "mec", 1)];
        let rest = [(27, 6), (28, 7), (29, 8), (65, 9), (66, 10), (22, 1), (20, 2), (21, 3), (26, 4), (48, 5), (8, 0)].map(|(n, k)| (n, "rlc", k));
        let mut all: Vec<_> = base.into_iter().chain(rest).collect();
        if self.stem == "vega/renoir" {
            // Un solo processore dei comandi di calcolo.
            all.drain(7..9);
        }
        all.retain(|&(n, name, k)| match n {
            1..=3 | 9 => !self.old(),
            5 | 6 => self.old(),
            10 => self.gen == Gen::One,
            // Una parte che non c'è non ha i suoi ritardi; le prime Vega non hanno niente da rimettere a posto.
            20..=22 => !piece(self, name, k).is_empty(),
            27..=29 | 65 | 66 => self.gen == Gen::Two && !piece(self, name, k).is_empty(),
            26 | 48 => self.gen > Gen::One && self.name != "VanGogh",
            _ => true,
        });
        all
    }
}

/// Fin dove è arrivato il processore di sicurezza: quattro pezzi, poi il suo sistema è vivo, ascolta le richieste,
/// ha avviato il calcolo.
const ALIVE: usize = 4;
const LISTENS: usize = 5;
const RUNS: usize = 6;

const EVERYONE: u32 = 0xe000_0000;
const READY: u32 = 1 << 31;

/// Un registro: il numero, il valore iniziale, e quello che deve avere quando parte la coda, se non dipende da
/// dove stanno le cose.
type Reg = (u32, u32, Option<u32>);

/// I registri di chi traduce gli indirizzi.
fn paging(h: Hub) -> Vec<Reg> {
    let (vm, fault, mc, old) = (h.vm, h.fault, h.mc, h.five == 0);
    // L2_CNTL5, L2_CNTL..3, FAULT_CNTL2, L2_CNTL4, i limiti delle finestre, CONTEXT0/1_CNTL.
    let mut t: Vec<Reg> = if old { vec![] } else { vec![(h.five, 0x55, Some(0x3fe0))] };
    t.extend([(vm, 0x8_0602, if old { 0x8_0603 } else { 0x8_0e01 }), (vm + 1, 0, 3), (vm + 2, 0x8010_0007, 0x8013_0009), (fault, 0xa_0000, 0xe_0000), (fault + 0xf, 0xc1, 1)].map(|(r, v, w)| (r, v, Some(w))));
    t.extend([(9, !0), (10, 15), (11, 0), (12, 0), (13, 0), (14, 0)].map(|(r, w)| (fault + r, 0x1234, Some(w))));
    t.extend([0x40, 0x41].map(|r| (vm + r, 0x7f_fe80, Some(0x55_5407))));
    // Dove sono le tabelle dei due spazi, dove cominciano e finiscono; chi dimentica, e fin dove.
    let ([base, start, end], [sem, req, ack, range]) = (h.space, h.broom);
    for at in [0, h.step] {
        t.extend([(start, 0), (start + 1, 0), (end, !0), (end + 1, 15)].map(|(r, w)| (r + at, 0x1234, Some(w))));
        t.extend([base, base + 1].map(|r| (r + at, 0, None)));
    }
    t.extend((0..18).flat_map(|k| [(range + k * h.step, 0, Some(!0)), (range + k * h.step + 1, 0, Some(0x1f))]));
    t.extend([sem, req, ack, fault + 4, fault + 5, fault + 6, fault + 7].map(|r| (r, 0, None)));
    // FAULT_STATUS: ognuno il suo, che il driver deve saper dire.
    t.push((fault + 3, fault, None));
    // AGP_TOP, AGP_BOT, AGP_BASE, MX_L1_TLB_CNTL; poi ciò che dipende dalla memoria.
    let tlb = if old { (0x1c, 0x2501, 0x3d59) } else { (0x1c, 0x501, 0x1d59) };
    t.extend([(0x17, 0x55, 0), (0x18, 0, 0xff_ffff), (0x19, 0x55, 0), tlb].map(|(r, v, w)| (mc + r, v, Some(w))));
    t.extend([0, 1, 2, 0x15, 0x1a, 0x1b].map(|r| (mc + r, 0, None)));
    t
}

/// Ogni registro che il driver può toccare, tranne le regolazioni di fabbrica.
fn registers(m: &Model) -> Vec<Reg> {
    if m.first() {
        return first::registers(m);
    }
    let mut t: Vec<Reg> = m.hubs().iter().flat_map(|h| paging(*h)).collect();
    let ([engine, turns, q, keeper], old) = (m.moved(), m.old());
    // GRBM_CNTL, CP_MEC_CNTL, CP_PQ_WPTR_POLL_CNTL, GRBM_GFX_INDEX.
    t.extend([(0x2000, 0x18, 0xff), (engine, 0x5000_0000, 0), (0x3083, READY | 1, 1), (0xc200, EVERYONE, EVERYONE)].map(|(r, v, w)| (r, v, Some(w))));
    // Stato: GRBM, CP, CPC, il suo ultimo comando, RLC. CP_PQ_STATUS, RLC_CP_SCHEDULERS.
    t.extend([0x2004, 0x2084, 0x2085, 0x2086, 0x208e, 0x21a0, keeper, 0x30b8].map(|r| (r, 0, None)));
    t.extend((turns > 0).then_some((turns, 0x5850_4840, None)));
    if m.early() {
        t.extend(early::registers(m));
        return t;
    }
    if m.gen > Gen::One {
        // Le file di unità spente, in fabbrica o dal firmware del computer: di quelle che non ci sono dice a caso.
        t.extend([(0x2249, (m.dark & 0xaa | 0xfe << m.off.len()) << 8 | 0x55, None), (0x224a, (m.dark & 0x55) << 8 | 0xaa, None)]);
    }
    t.extend(m.skip().map(|w| (0x2958, 0x5555, Some(w))));
    // Campanelli, svuotamento HDP, i campanelli del calcolo, GRBM_GFX_CNTL, RLC_SPM_MC_CNTL.
    t.extend([(0xde0, 0, 1), (0xe4d, 0x385c, 0x7f000), (0xff3, 0, 1), (0x305c, if old { 0x48 } else { 0x110 }, 0), (0x305d, 0xfff_fffc, 0x450), (0x2022, 0, 4), (0xec71, 0, 0xf)].map(|(r, v, w)| (r, v, Some(w))));
    if old {
        // HDP_NONSURFACE_BASE e _HI, RLC_CNTL, RLC_CGCG_CGLS_CTRL.
        t.extend([(0xf60, 0x55, (m.base >> 8) as u32), (0xf62, 0x55, (m.base >> 40) as u32), (0xec00, 1, 1), (0xec49, 0x1_003c, 0)].map(|(r, v, w)| (r, v, Some(w))));
    } else {
        // RLC_SRM_CNTL.
        t.push((0xec80, 2, Some(3)));
    }
    if m.gen == Gen::Ryzen && !m.is(&["renoir"]) {
        // RCC_DEV0_EPF0_STRAP0: la revisione. Le caselle di chi governa la corrente: risposta, richiesta, argomento.
        t.push((0xd2f, if m.is(&["raven2"]) { 0x5800_15d8 } else { 0x5100_15dd }, None));
        t.extend([(0x1649a, 1), (0x16482, 0), (0x16492, 0)].map(|(r, v)| (r, v, None)));
    }
    // La coda: MQD_BASE.., ACTIVE, VMID, PERSISTENT_STATE, QUANTUM, PQ_.., DOORBELL, IB, DEQUEUE, MQD_CONTROL, EOP_...
    let how = if old { 0xc030_8909 } else { 0xd030_8909 };
    t.extend([(3, 7, 0), (4, 0xbe0_5301, 0xbe0_5301), (7, 0, 0x111), (0xa, 0x55, 0), (0xf, 0, 0x4000_0018), (0x11, 0x30_8509, how)].map(|(r, v, w)| (q + r, v, Some(w))));
    t.extend([(0x15, 0x30_0000, 0x30_0000), (0x18, 0, 0), (0x22, 0x100, 0x100), (0x27, 6, 8), (0x36, 0x55, 0), (0x37, 0x55, 0)].map(|(r, v, w)| (q + r, v, Some(w))));
    t.extend([0, 1, 2, 8, 9, 0xb, 0xc, 0xd, 0xe, 0x14, 0x25, 0x26, 0x33].map(|r| (q + r, 0, None)));
    // CONFIG_MEMSIZE, HDP_READ_CACHE_INVALIDATE. Processore di sicurezza: quello di un computer è già acceso, e la sua
    // accensione non riguarda il driver.
    t.extend([0xde3, 0xff1, 0x16083, 0x16085, 0x16086, 0x16087].map(|r| (r, 0, None)));
    match m.gen {
        Gen::Inside => t.push((0x16080, READY | 0x12_0005, None)),
        Gen::Ryzen => t.push((0x16080, 0x12_0005, None)),
        _ => t.extend([35, 36, 64, 81].map(|r| (0x16040 + r, 0, None))),
    }
    t
}

/// I registri del calcolo e della grafica: quando l'avvio dei suoi firmware finisce ricominciano da capo.
fn core(at: u32) -> bool {
    (0x1260..0x7000).contains(&at) || (0xa000..0x10400).contains(&at)
}

/// Gli archivi che vanno nel sistema.
const SHIPPED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../firmware/amdgpu/");

const ERAS: [&str; 6] = ["rdna1", "rdna2", "vega", "gcn3", "gcn2", "gcn1"];

/// Un firmware vero, dal suo archivio aperto come fa il kernel.
fn shipped(name: &str) -> Option<&'static [u8]> {
    static ALL: OnceLock<HashMap<String, &'static [u8]>> = OnceLock::new();
    let open = |era: &str| {
        let b = std::fs::read(format!("{SHIPPED}{era}.tar.lzma")).unwrap();
        let tar: &'static [u8] = lzma::apri(&[&b[..5], &b[13..]].concat(), 16 << 20).unwrap().leak();
        let text = |at: usize| std::str::from_utf8(tar[at..].split(|c| *c == 0).next().unwrap()).unwrap();
        let mut at = 0;
        std::iter::from_fn(move || {
            let (name, len) = (text(at), usize::from_str_radix(text(at + 124), 8).unwrap_or(0));
            at += 512 + len.next_multiple_of(512);
            (!name.is_empty()).then(|| (name.to_string(), &tar[at - len.next_multiple_of(512)..][..len]))
        })
    };
    ALL.get_or_init(|| ERAS.iter().flat_map(|e| open(e)).collect()).get(name).copied()
}

/// Un firmware inventato, nella forma di quelli veri (`amdgpu_ucode.h`).
fn invented(name: &str) -> Option<&'static [u8]> {
    static ALL: OnceLock<HashMap<String, Vec<u8>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let names = ["sos", "toc", "smc", "smc_sk", "smc_k", "smc_k2", "sdma", "sdma1", "rlc", "ce", "pfp", "me", "mec", "mec2", "ce_wks", "pfp_wks", "me_wks", "mec_wks", "rlc_am4", "rlc_kicker"];
        let files = MODELS[2..].iter().flat_map(|m| names.map(|n| (m, format!("{}_{n}.bin", m.stem))));
        files.enumerate().map(|(i, (m, name))| (name.clone(), invent(i as u64, m, &name))).collect()
    });
    all.get(name).map(|v| &v[..])
}

fn invent(seed: u64, m: &Model, name: &str) -> Vec<u8> {
    let (mut dice, power) = (Rng(seed), m.early() && name.contains("smc"));
    // Il programma di chi governa la corrente, nella più vecchia, arriva fin dove dice che è pronto.
    let words = if power && m.topaz() { 20_000 } else { 1600 };
    let mut w: Vec<u32> = (0..words + 2 * seed as usize + 1).map(|_| dice.next() as u32 | 1).collect();
    let len = 4 * w.len() as u32;
    // size_bytes, header_size, versione della forma, ip, versione, ucode_size, ucode_offset, crc.
    let (sos, rlc) = match m.gen {
        Gen::Dawn | Gen::Bare | Gen::Early => (0, 0),
        Gen::Vega | Gen::Ryzen | Gen::One => (1, 1),
        Gen::Two => (3, 4),
        Gen::Inside => (0, 1 + (m.name != "VanGogh") as u32),
    };
    let form = if name.contains("sos") { sos << 16 | 1 } else if name.contains("rlc") { rlc << 16 | 2 } else { 1 };
    w[..8].copy_from_slice(&[len, 44, form, 11, 0x5_1234 + seed as u32, len - 0x100, 0x100, 0xdead]);
    if name.contains("sos") {
        // Versione, inizio e misura di sos, toc, kdb e spl; prima di sos sta sys.
        w[8..20].copy_from_slice(&[1, 0x700, 0x300, 2, 0xa00, 0x204, 3, 0xc10, 0x9c, 4, 0xcb0, 0x58]);
    } else if name.contains("rlc") {
        w[5] = 0x700;
        // Le prime Vega non hanno le tre liste.
        let lists = [1, 1, 0x100, 0x800, 1, 1, 0x204, 0x900, 1, 1, 0x304, 0xb04];
        w[27..39].copy_from_slice(&if m.dirt() > 0 { [0; 12] } else { lists });
        if rlc > 1 {
            w[39..43].copy_from_slice(&[0x108, 0xe08, 0x20c, 0xf10]);
        }
        if rlc > 3 {
            // I ritardi: di tutta la scheda, e di ognuna delle sue parti, che possono essere quattro.
            for k in 0..5 {
                let there = k <= m.off.len() / 2;
                w[51 + 2 * k..][..2].copy_from_slice(&if there { [0x80 + 4 * k as u32, 0x1120 + 0x100 * k as u32] } else { [0; 2] });
            }
        }
    } else if power {
        // Dove va, e dove dice di avere le sue cose.
        w[8] = 0x2_0000;
        w[64 + 12] = if m.topaz() { 0x3_4000u32.swap_bytes() } else { 0x3_4000 };
        if m.topaz() {
            w[64 + m.flag()] = 0;
        }
    } else {
        // Le tabelle dei salti; prima delle Vega stanno sempre in fondo.
        (w[8], w[9], w[10]) = (1, if m.early() { w[5] / 4 - 0x23 } else { 0x40 }, 0x23);
        w[5] -= if name.contains("smc") { 0x44 } else { 0 };
    }
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// I pezzi di un firmware che il processore di sicurezza si aspetta, col numero che dà loro.
fn piece(m: &Model, name: &str, part: usize) -> &'static [u8] {
    let own = if m.tail == "_wks" { ["ce", "pfp", "me", "mec"].contains(&name) } else { name == if m.early() { "smc" } else { "rlc" } };
    let f = (m.files)(&format!("{}_{name}{}.bin", m.stem, if own { m.tail } else { "" })).unwrap();
    let w = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
    let (from, len) = (w(24), w(20));
    let (at, len) = match (name, part) {
        ("sos", 0) => (from, w(36)),
        ("sos", k) => (from + w(24 + 12 * k), w(28 + 12 * k)),
        ("rlc", k) if k > 0 => {
            let at = [116, 132, 148, 156, 164, 204, 212, 220, 228, 236][k - 1];
            (w(at + 4), w(at))
        }
        ("mec", 2) => (from, len),
        ("mec", 0) => (from, len - 4 * w(40)),
        ("mec", _) => (from + 4 * w(36), 4 * w(40)),
        _ => (from, len),
    };
    &f[at..at + len]
}

/// RAM presa dal driver.
struct Block {
    cpu: usize,
    len: usize,
}

/// Dove sta una parola per la scheda: in RAM, o nella sua memoria (contata a parole).
#[derive(Clone, Copy)]
enum Place {
    Ram(*mut u32),
    Own(usize),
}
use Place::{Own, Ram as Out};

/// Un lancio che aspetta il suo turno: quando è arrivato, coi suoi registri.
struct Launch {
    n: u32,
    regs: [u32; 128],
    groups: u32,
    how: u32,
    /// Non finirà mai.
    stuck: bool,
}

/// Lo svuotamento delle tabelle, in uno dei due blocchi: `old` finché ricorda quelle di prima.
#[derive(Clone, Copy, Default)]
struct Turn {
    mine: bool,
    ack: u32,
    asked: bool,
    old: bool,
}

type Page<T> = Box<[T; 1024]>;

struct Dev {
    m: &'static Model,
    hubs: &'static [Hub],
    now: u64,
    clock: u64,
    dice: Rng,
    /// Ciò che succederà, e quando.
    later: Vec<(u64, Box<dyn FnOnce(&mut Dev)>)>,
    blocks: BTreeMap<u64, Block>,
    next: u64,
    quota: Option<usize>,
    /// La memoria della scheda, che può essere più grande di quella che si guarda; ciò che la CPU ci ha scritto e non è ancora arrivato; ciò che si ricorda
    /// di averne letto.
    size: u64,
    vram: Vec<u32>,
    wet: Vec<(usize, u32)>,
    dry: HashMap<usize, [u32; 16]>,
    /// Svuotamenti di HDP chiesti e non ancora partiti: scritture, letture.
    posted: [bool; 2],
    regs: HashMap<u32, u32>,
    gold: BTreeMap<u32, u32>,
    /// SH_MEM_BASES, _APE1_BASE, _APE1_LIMIT e _CONFIG di ogni spazio; ciò che ogni fila di unità non aspetta.
    spaces: [[u32; 4]; 16],
    rows: Vec<[u32; 2]>,
    turns: [Turn; 2],
    /// Prima delle Vega, chi governa la corrente.
    keeper: Keeper,
    /// Voci delle tabelle e pagine già tradotte.
    lists: HashMap<u64, [u64; 8]>,
    tlb: HashMap<(u32, u64), u64>,

    /// Il processore di sicurezza: a che punto è, quando lo si può guardare, cosa sta leggendo.
    step: usize,
    quiet: u64,
    reading: Option<(u64, u64)>,
    /// Fin dove la CPU può arrivare, e la parte che il driver ha chiesto.
    window: u64,
    open: (u64, u64),
    frames: u32,
    got: Vec<u32>,
    keep: (u64, u64),
    /// Non risponde più da questo passo.
    deaf: Option<usize>,

    /// La coda: parole lette e scritte; lo slot in corso e quante parole ne restano.
    on: bool,
    unhalted: u64,
    head: u64,
    tail: u64,
    batch: Option<(u64, u64)>,
    sh: [u32; 128],
    delay: u32,
    waited: bool,
    running: Vec<Launch>,
    ends: VecDeque<(u32, Vec<u32>)>,
    count: u32,
    fuse: Option<u32>,
    /// Cache della scheda (parola, e 0 = non c'è, 1 = letta, 2 = scritta), dei fili, degli argomenti, dei
    /// programmi. Prima delle Vega la prima tiene anche la RAM.
    l2: HashMap<(bool, usize), Page<(u32, u8)>>,
    near: HashMap<u64, Page<Option<u32>>>,
    scalar: HashMap<u64, u32>,
    code: HashMap<u64, Rc<Vec<Option<Ins>>>>,
    lds: u32,
    cuts: u32,
    /// Volte che il driver ha scritto qualcosa nella scheda.
    writes: u32,
    notes: Vec<String>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Dev>>);

/// L'indirizzo dentro una voce delle tabelle.
const WHERE: u64 = 0xffff_ffff_f000;

fn pair(lo: u32, hi: u32) -> u64 {
    lo as u64 | (hi as u64) << 32
}

impl Dev {
    fn new(m: &'static Model) -> Dev {
        let mut regs: HashMap<u32, u32> = registers(m).into_iter().map(|(r, v, _)| (r, v)).collect();
        if m.early() {
            regs.insert(0x150a, early::megabytes(m));
        } else {
            regs.insert(0xde3, (SIZE / MB) as u32);
        }
        Dev {
            m,
            hubs: m.hubs(),
            now: 1000,
            clock: 0,
            dice: Rng(m.device as u64 * 256 + m.revision as u64),
            later: vec![],
            blocks: BTreeMap::new(),
            next: 0x12_3456_7000,
            quota: None,
            size: SIZE,
            // I resti di chi c'era prima: numeri a caso, o quelli che il driver aspetta come risposta.
            vram: (0..SIZE as u32 / 4).map(|i| if m.revision == 0 { 1 } else { i.wrapping_mul(0x5bd1_e995) | 1 }).collect(),
            wet: vec![],
            dry: HashMap::new(),
            posted: [false; 2],
            regs,
            gold: BTreeMap::new(),
            spaces: [[0x55; 4]; 16],
            rows: vec![[!0; 2]; m.off.len()],
            turns: [Turn { ack: 3, ..Turn::default() }; 2],
            keeper: Keeper::new(m),
            lists: HashMap::new(),
            tlb: HashMap::new(),
            // Le Vega cominciano dal terzo pezzo.
            step: if m.bare() { RUNS } else if !m.card() { ALIVE } else if m.old() { 2 } else { 0 },
            quiet: 0,
            reading: None,
            window: WINDOW,
            open: (0, 0),
            frames: 0,
            got: vec![],
            keep: (0, 0),
            deaf: None,
            on: false,
            unhalted: !0,
            head: 0,
            tail: 0,
            batch: None,
            sh: [0; 128],
            delay: 0,
            waited: false,
            running: vec![],
            ends: VecDeque::new(),
            count: 0,
            fuse: None,
            l2: HashMap::new(),
            near: HashMap::new(),
            scalar: HashMap::new(),
            code: HashMap::new(),
            lds: 0,
            cuts: 0,
            writes: 0,
            notes: vec![],
        }
        .wake()
    }

    fn after(&mut self, us: u64, f: impl FnOnce(&mut Dev) + 'static) {
        let us = us + self.dice.next() as u64 % (us + 1);
        self.later.push((self.now + us, Box::new(f)));
    }

    /// Appena accesa: il firmware del computer ha detto dove sta la memoria.
    fn wake(mut self) -> Dev {
        if self.m.early() {
            self.yawn();
        } else if self.step < ALIVE {
            // Prima risponde, poi dice anche che ha finito.
            if self.m.dirt() == 0 {
                self.after(50, |d| _ = d.regs.insert(0x16063, READY | 1));
            }
            self.after(20_000, |d| _ = d.regs.insert(0x16063, READY | 0x5a << 16 | d.m.dirt()));
        }
        self.places();
        self
    }

    fn places(&mut self) {
        for h in self.hubs {
            self.regs.extend([(h.mc, (self.m.real >> 24) as u32), (h.mc + 0x15, (self.m.base >> 24) as u32)]);
        }
    }

    // La memoria.

    /// Ciò che in memoria è solo del processore di sicurezza o del firmware.
    fn secret(&self, at: u64, len: u64) -> bool {
        at + len > self.size - 2 * MB || at < self.keep.1 && at + len > self.keep.0
    }

    /// La CPU tocca 8 byte della memoria della scheda.
    fn touch(&self, at: u64) -> usize {
        assert!(at % 8 == 0 && at >= self.open.0 && at + 8 <= self.open.1 && !self.secret(at, 8), "la CPU tocca {at:#x} nella memoria della scheda");
        at as usize / 4
    }

    fn put(&mut self, at: u64, v: u64) {
        let i = self.touch(at);
        self.writes += 1;
        assert!(self.reading.is_none_or(|(from, to)| at + 8 <= from || at >= to), "scritto {at:#x} mentre il processore di sicurezza lo legge");
        self.wet.extend([(i, v as u32), (i + 1, (v >> 32) as u32)]);
        self.dry.remove(&(i / 16));
    }

    fn look(&mut self, at: u64) -> u64 {
        let i = self.touch(at);
        let line = *self.dry.entry(i / 16).or_insert_with(|| self.vram[i / 16 * 16..][..16].try_into().unwrap());
        let last = |i: usize| self.wet.iter().rev().find(|w| w.0 == i).map_or(line[i % 16], |w| w.1);
        pair(last(i), last(i + 1))
    }

    /// Le prime `n` scritture della CPU arrivano.
    fn land(&mut self, n: usize) {
        for (i, v) in self.wet.drain(..n) {
            self.vram[i] = v;
        }
    }

    /// Un indirizzo di chi sta nella scheda.
    fn mine(&self, mc: u64, len: u64) -> usize {
        let at = mc.wrapping_sub(self.m.base);
        assert!(at < SIZE && mc % 4 == 0 && !self.secret(at, len), "{mc:#x} non è memoria del driver");
        at as usize / 4
    }

    /// Una voce delle tabelle, da una riga che può essere vecchia. Prima delle Vega chi segue le tabelle usa gli
    /// indirizzi di tutti gli altri.
    fn voice(&mut self, real: u64) -> u64 {
        let at = real.wrapping_sub(if self.m.early() { self.m.base } else { self.m.real });
        assert!(at < SIZE && !self.secret(at, 8), "tabella delle pagine a {real:#x}");
        let vram = &self.vram;
        self.lists.entry(at / 64).or_insert_with(|| core::array::from_fn(|k| { let i = (at / 64 * 16) as usize + 2 * k; pair(vram[i], vram[i + 1]) }))[(at / 8 % 8) as usize]
    }

    /// Dove porta una voce, se la voce è fatta bene: in RAM a pagine da 4 KB, nella scheda a pagine da 2 MB. Prima delle
    /// Vega sono tutte da 4 KB, l'indirizzo ha 40 bit, e non si dice niente delle cache.
    fn leaf(&self, e: u64, level: u32) {
        let (how, early) = (e & !WHERE, self.m.early());
        let ok = if e & 2 != 0 {
            level == 0 && how == 0x67 | if early { 0 } else { 3 << if self.m.old() { 57 } else { 48 } }
        } else {
            let at = (e & WHERE).wrapping_sub(self.m.real);
            let (big, mark, len) = if early { (0, 0, PAGE) } else { (1, 1 << 54, 2 * MB) };
            // Nelle prime due GCN non si dice cosa si può eseguire.
            let run = if self.m.bare() { 0 } else { 0x10 };
            level == big && how & !run == 0x61 | 9 << 7 | mark && at % len == 0 && !self.secret(at, len)
        };
        assert!(ok && (!early || e >> 40 == 0), "voce {e:#x} al livello {level}");
    }

    fn root(&self, vm: u32) -> u64 {
        let at = self.hubs[0].space[0] + self.hubs[0].step * vm;
        let root = pair(self.regs[&at], self.regs[&(at + 1)]);
        assert_eq!(root & !WHERE, 1);
        root
    }

    fn place(&mut self, vm: u32, va: u64, run: bool) -> Place {
        assert!(va % 4 == 0 && va < 1 << 48);
        let e = match self.tlb.get(&(vm, va / PAGE)) {
            Some(e) => *e,
            None if self.m.early() => {
                let e = self.climb(vm, va);
                self.tlb.insert((vm, va / PAGE), e);
                e
            }
            None => {
                let mut e = self.root(vm);
                for level in (0..4).rev() {
                    e = self.voice((e & WHERE) + (va >> (12 + 9 * level) & 511) * 8);
                    if e & 1 == 0 || level == 0 || e & 1 << 54 != 0 {
                        if e & 1 == 1 {
                            self.leaf(e, level);
                            e += va % (PAGE << (9 * level)) / PAGE * PAGE;
                        }
                        break;
                    }
                    assert_eq!(e & !WHERE, 1, "voce {e:#x} al livello {level}");
                }
                self.tlb.insert((vm, va / PAGE), e);
                e
            }
        };
        assert!(e & 1 == 1, "la scheda tocca {va:#x}, che non vede");
        assert!(!run || e & 1 << 4 != 0 || self.m.bare(), "programma a {va:#x}, che non si può eseguire");
        let at = (e & WHERE) + va % PAGE;
        if e & 2 == 0 {
            return Own((at - self.m.real) as usize / 4);
        }
        let (bus, b) = self.blocks.range(..=at).next_back().expect("fuori dalla RAM");
        assert!(at - bus < b.len as u64, "la scheda tocca {at:#x}, che non è più del driver");
        Out((b.cpu + (at - bus) as usize) as *mut u32)
    }

    /// Dove la scheda segna gli eventi: per ogni coda, o nella seconda GCN per tutte quelle dello stesso gruppo.
    fn events(&self) -> u64 {
        if self.m.bare() { pair(self.regs[&0x3241], self.regs[&0x3242]) } else { self.queue(0x25) }
    }

    /// Una parola com'è in memoria.
    fn bare(&self, p: Place) -> u32 {
        match p {
            // SAFETY: dentro un blocco vivo.
            Out(p) => unsafe { p.read_volatile() },
            Own(i) => self.vram[i],
        }
    }

    /// Il suo posto nella cache della scheda, se ci passa.
    fn line(&mut self, p: Place) -> Option<&mut (u32, u8)> {
        let (ram, i) = match p {
            Out(p) => (true, p as usize / 4),
            Own(i) => (false, i),
        };
        let page = (!ram || self.m.early()).then(|| self.l2.entry((ram, i / 1024)).or_insert_with(|| Box::new([(0, 0); 1024])))?;
        Some(&mut page[i % 1024])
    }

    fn load(&mut self, p: Place) -> u32 {
        let v = self.bare(p);
        match self.line(p) {
            Some(w) => {
                if w.1 == 0 {
                    *w = (v, 1);
                }
                w.0
            }
            None => v,
        }
    }

    /// `far`: senza passare dalla cache.
    fn store(&mut self, p: Place, v: u32, far: bool) {
        match (self.line(p).filter(|_| !far), p) {
            (Some(w), _) => *w = (v, 2),
            // SAFETY: dentro un blocco vivo; il driver non lo sta leggendo.
            (_, Out(p)) => unsafe { p.write_volatile(v) },
            (_, Own(i)) => self.vram[i] = v,
        }
    }

    /// Il processore dei comandi legge la memoria com'è.
    fn cp(&mut self, vm: u32, va: u64) -> u32 {
        let p = self.place(vm, va, false);
        self.bare(p)
    }

    /// Un programma passa dalla cache.
    fn sip(&mut self, va: u64) -> u32 {
        let p = self.place(1, va, false);
        self.load(p)
    }

    /// Ciò che è scritto solo nella cache va in memoria.
    fn settle(&mut self) {
        for ((ram, page), l) in &mut self.l2 {
            for (i, w) in l.iter_mut().enumerate().filter(|(_, w)| w.1 == 2) {
                let at = page * 1024 + i;
                w.1 = 1;
                if !*ram {
                    self.vram[at] = w.0;
                    continue;
                }
                assert!(self.blocks.values().any(|b| (b.cpu..b.cpu + b.len).contains(&(4 * at))), "scritto dopo che la RAM non è più del driver");
                // SAFETY: dentro un blocco vivo; il driver non lo sta guardando.
                unsafe { ((4 * at) as *mut u32).write_volatile(w.0) };
            }
        }
    }

    /// Tutto ciò che i programmi vedono: niente di ciò che è solo del driver, e in RAM solo roba sua.
    /// Quante pagine di RAM.
    fn seen(&mut self) -> usize {
        assert!(self.wet.is_empty());
        if self.m.early() {
            return self.glance();
        }
        let at = |r: u32| pair(self.regs[&r], self.regs[&(r + 1)]);
        let ring = at(0x16085) - self.m.base;
        let mut hidden: BTreeSet<u64> = (0..3).map(|k| ring + k * PAGE).chain([(at(self.hubs[0].mc + 1) << 12) - self.m.real]).collect();
        let (mut list, mut own, mut n) = (vec![(self.root(1), 3)], vec![], 0);
        while let Some((t, level)) = list.pop() {
            let t = (t & WHERE) - self.m.real;
            assert!(hidden.insert(t), "tabella {t:#x} due volte");
            for k in 0..512 {
                let i = (t / 4) as usize + 2 * k;
                let e = pair(self.vram[i], self.vram[i + 1]);
                if e & 1 == 0 {
                    assert_eq!(e, 0);
                } else if level > 0 && e & 1 << 54 == 0 {
                    list.push((e, level - 1));
                } else {
                    self.leaf(e, level);
                    let to = e & WHERE;
                    match e & 2 {
                        0 => own.push(to - self.m.real),
                        _ => assert!(self.blocks.range(..=to).next_back().is_some_and(|(bus, b)| to - bus < b.len as u64), "vede {to:#x}, che non è più del driver"),
                    }
                    n += (e & 2 != 0) as usize;
                }
            }
        }
        assert!(own.iter().all(|p| hidden.range(p..&(p + 2 * MB)).next().is_none()), "i programmi vedono ciò che è del driver");
        n
    }

    // I registri.

    fn get(&mut self, at: u32) -> u32 {
        // Una lettura fa partire ciò che è stato scritto prima.
        let [wet, dry] = std::mem::take(&mut self.posted);
        if wet {
            self.land(self.wet.len());
        }
        if dry {
            self.dry.clear();
        }
        if let Some(v) = self.m.early().then(|| self.peek(at)).flatten() {
            return v;
        }
        for (h, hub) in self.hubs.iter().enumerate() {
            let t = &mut self.turns[h];
            match hub.broom.iter().position(|r| *r == at) {
                Some(0) => {
                    assert!(h == 1);
                    // I Ryzen 3000 non danno il turno a nessuno.
                    t.mine |= self.dice.next() % 3 == 0 && !self.m.is(&["picasso"]);
                    return t.mine as u32;
                }
                Some(1) if t.asked => t.ack = 0,
                Some(2) => return t.ack,
                _ => {}
            }
        }
        assert!(at < 0x16063 || at > 0x16091 || self.now >= self.quiet, "guardato {at:#x} troppo presto");
        match self.cell(at) {
            Some(c) => *c,
            None => self.regs[&at],
        }
    }

    /// I registri che sono più d'uno, e le regolazioni di fabbrica.
    fn cell(&mut self, at: u32) -> Option<&mut u32> {
        let (early, first, select, q) = (self.m.early(), self.m.first(), self.m.select(), self.m.moved()[2]);
        let (which, steer) = (self.regs.get(&select).copied().unwrap_or(0), self.regs[&self.m.steer()]);
        match at {
            0x226f | 0x2270 | 0x27ea | 0x27eb => {
                let (engine, side) = (steer >> 16 & 0xff, steer >> 8 & 0xff);
                let sides = if self.m.old() && !first { 1 } else { 2 };
                let row = (sides * engine + side) as usize;
                assert!(steer & EVERYONE == 1 << 30 && side < sides && self.m.dark >> row & 1 == 0, "fila {row}");
                if at > 0x2270 {
                    assert!(self.m.gen == Gen::One);
                    return Some(&mut self.rows[row][(at - 0x27ea) as usize]);
                }
                // Le coppie spente in fabbrica o dal firmware del computer: di quelle che non ci sono dice a caso.
                let off = if at == 0x226f { self.m.off[row] & 0x5555 | 0xfe << self.m.pairs } else { self.m.off[row] & 0xaaaa };
                let c = self.gold.entry(at).or_insert(0);
                *c = off << 16;
                return Some(c);
            }
            0x230a..=0x230d if !first && (early || !matches!(at, 0x230b | 0x230c)) => {
                assert_eq!(which & !0xf0, 0);
                return Some(&mut self.spaces[(which >> 4) as usize][(at - 0x230a) as usize]);
            }
            _ if (q..=q + 0x37).contains(&at) || self.m.bare() && (0x3241..q).contains(&at) => assert_eq!(which, 1 << 2, "registro {at:#x} di quale coda?"),
            _ if at == select || at == self.m.steer() => {}
            // Finestre su altri registri: prima si dice quale.
            0x329d => assert_eq!(self.gold.get(&0x329c), Some(&1)),
            0x3281 => assert_eq!(self.gold.get(&0x3280), Some(&0x1a)),
            _ if core(at) => assert_eq!(steer, EVERYONE, "registro {at:#x} di una fila sola"),
            _ => {}
        }
        if self.regs.contains_key(&at) {
            return None;
        }
        // Di chi traduce gli indirizzi per gli altri, e di chi parla con la memoria.
        let far: &[u32] = if first {
            &first::FAR
        } else if self.m.bare() {
            &early::FAR
        } else if early {
            &[0x52c, 0x52d, 0x52e, 0x52f, 0x82a, 0x848, 0x875, 0x9e1, 0xc33, 0xcd4]
        } else if self.m.old() {
            &[0xcf2, 0xcf3, 0x1a0ae, 0x1a242]
        } else {
            &[]
        };
        let far = far.contains(&at);
        assert!((core(at) || far) && self.step == RUNS && !self.on, "registro {at:#x} che non c'è");
        Some(self.gold.entry(at).or_insert(at.wrapping_mul(0x9e37_79b1)))
    }

    fn set(&mut self, at: u32, v: u32) {
        self.writes += 1;
        let ([engine, _, q, keeper], early) = (self.m.moved(), self.m.early());
        if early && self.poke(at, v) {
            return;
        }
        if self.hubs.first().is_some_and(|gc| (gc.vm..gc.mc + 0x20).contains(&at)) && at != 0x2958 {
            assert!(self.m.skip().is_none_or(|w| self.regs[&0x2958] == w), "scritto {at:#x} prima di dire quali file sono spente");
        }
        for (h, hub) in self.hubs.iter().enumerate() {
            match hub.broom.iter().position(|r| *r == at) {
                Some(0) => {
                    assert!(h == 1 && v == 0 && self.turns[1].mine);
                    return self.turns[1].mine = false;
                }
                Some(1) => {
                    let turn = h == 0 || self.turns[1].mine || self.m.is(&["picasso"]);
                    assert!(v == 3 | 31 << if self.m.old() { 18 } else { 19 } && !self.turns[h].asked && turn, "svuotamento {v:#x}");
                    self.turns[h].asked = true;
                    return self.after(5, move |d| {
                        d.turns[h] = Turn { asked: false, ack: 3, old: false, ..d.turns[h] };
                        if h == 0 {
                            d.tlb.clear();
                            d.lists.clear();
                        }
                    });
                }
                Some(2) => panic!("si legge e basta"),
                _ => self.turns[h].old |= hub.space.contains(&at),
            }
        }
        match at {
            0x1fc00 if !early => {
                assert_eq!((v, self.regs[&0xe4d], self.regs[&0xff3]), (0, 0x7f000, 1));
                return self.posted[0] = true;
            }
            0xff1 if !early => return self.posted[1] = v == 1,
            0x16063 => return self.boot(v),
            0x16080 => return self.rings(v),
            0x16083 => return self.asks(v),
            // Chi governa la corrente dice che versione è: prima o dopo quella che cambia i firmware.
            0x16482 => {
                assert!(v == 2 && self.regs[&0x1649a] == 0);
                let version = 0x4_1e2b - (self.m.tail != "_kicker") as u32;
                self.after(50, move |d| d.regs.extend([(0x1649a, 1), (0x16492, version)]));
            }
            0xec49 if !early => assert_eq!(self.regs[&0xec00], 0),
            0x305c | 0x305d => assert_eq!(self.regs[&(q + 0xf)], 0, "campanelli cambiati mentre la coda li ascolta"),
            _ if at == engine => {
                assert!(self.regs[&self.m.select()] == 0 && [0, 0x5000_0000].contains(&v));
                self.unhalted = if v == 0 { self.now } else { !0 };
                self.on &= v == 0;
            }
            _ if at == q + 2 && v == 1 => self.start(),
            _ if at == q + 0x18 && v != 0 => return self.cut(v),
            0xd2f | 0xde3 | 0x2004 | 0x2084..=0x2086 | 0x208e | 0x21a0 | 0x2249 | 0x224a | 0x226f | 0x2270 | 0x16091 | 0x16492 => panic!("scritto {at:#x}"),
            _ if at == keeper => panic!("scritto {at:#x}"),
            _ => {}
        }
        match self.cell(at) {
            Some(c) => *c = v,
            None => _ = self.regs.insert(at, v),
        }
    }

    // Il processore di sicurezza.

    fn bytes(&self, mc: u64, len: usize) -> Vec<u8> {
        let i = self.mine(mc, len as u64);
        self.vram[i..][..len.div_ceil(4)].iter().flat_map(|w| w.to_le_bytes()).take(len).collect()
    }

    /// Un pezzo del suo sistema: 1 MB, zeri compresi.
    fn boot(&mut self, v: u32) {
        assert_eq!(self.regs[&0x16063] & 0x8000_ffff, READY | self.m.dirt(), "non è pronto");
        self.hub(1);
        let (n, part) = [(8 << 16, 3), (1 << 28, 4), (1 << 16, 0), (2 << 16, 1)][self.step];
        assert_eq!(v, n, "passo {}", self.step);
        let at = (self.regs[&0x16064] as u64) << 20;
        let (got, want) = (self.bytes(at, MB as usize), piece(self.m, "sos", part));
        assert!(got[..want.len()] == *want && got[want.len()..].iter().all(|b| *b == 0), "passo {}", self.step);
        self.regs.insert(0x16063, v);
        self.reading = Some((at - self.m.base, at - self.m.base + MB));
        if self.deaf == Some(self.step) {
            return;
        }
        if self.step == ALIVE - 1 || self.m.dirt() > 0 {
            self.quiet = self.now + 20_000;
        }
        self.after(300, |d| {
            // Il secondo pezzo c'è solo dalle RDNA 2.
            (d.reading, d.step) = (None, d.step + if d.step == 0 && d.m.gen == Gen::One { 2 } else { 1 });
            if d.step < ALIVE {
                _ = d.regs.insert(0x16063, READY | 0x77 << 16 | d.m.dirt());
            } else {
                d.regs.insert(0x16091, 0x21_3456);
                if d.m.dirt() == 0 {
                    d.after(30_000, |d| _ = d.regs.insert(0x16080, READY));
                }
            }
        });
    }

    /// La fila delle richieste.
    fn rings(&mut self, v: u32) {
        // Prima delle RDNA solo uno dice di essere pronto.
        let says = !self.m.old() || self.m.is(&["vega20"]);
        assert_eq!((v, self.step, self.regs[&0x16080] >> 31, self.regs[&0x16087]), (2 << 16, ALIVE, says as u32, 4096));
        assert_eq!(self.regs[&0x16085] % 4096, 0);
        self.hub(1);
        self.regs.insert(0x16080, v);
        self.quiet = self.now + 20_000;
        self.after(5_000, |d| {
            d.regs.insert(0x16080, READY | (d.deaf == Some(ALIVE)) as u32);
            d.step = LISTENS;
        });
    }

    fn asks(&mut self, v: u32) {
        assert!(self.step == LISTENS && v == (self.frames + 1) * 16 % 1024, "richiesta {v}");
        self.regs.insert(0x16083, v);
        if self.deaf != Some(LISTENS) {
            self.after(100, |d| d.answer());
        }
    }

    fn answer(&mut self) {
        let ring = pair(self.regs[&0x16085], self.regs[&0x16086]) + self.frames as u64 % 64 * 64;
        self.frames += 1;
        let f = self.vram[self.mine(ring, 64)..][..16].to_vec();
        let (command, fence) = (pair(f[0], f[1]), pair(f[3], f[4]));
        assert!(command % PAGE == 0 && f[2] == 0 && f[5] == self.frames && f[6..].iter().all(|w| *w == 0), "{f:x?}");
        let at = self.mine(command, PAGE);
        let c = self.vram[at..][..256].to_vec();
        let (d, len) = (&c[7..], c[9] as usize);
        let from = pair(c[7], c[8]);
        // Prima l'elenco e la corrente, che dentro un processore è affare d'altri; poi la memoria; poi il calcolo.
        let (old, card, order) = (self.m.old(), self.m.card(), self.m.order());
        let first: &[u32] = if old { &[] } else if card { &[24, 18] } else { &[24] };
        let used = match c[2] {
            0x20 => {
                assert!(!old && self.got.is_empty() && self.bytes(from, len) == if card { piece(self.m, "sos", 2) } else { piece(self.m, "toc", 0) });
                self.got.push(24);
                self.vram[at + 220] = self.m.own as u32;
                3
            }
            5 => {
                assert_eq!(self.got, first);
                let own = from - self.m.base;
                assert!(from % MB == 0 && len as u64 == self.m.own.next_multiple_of(PAGE) && !self.secret(own, len as u64) && d[3] == 2);
                assert_eq!(pair(d[4], d[5]) - self.m.real, own);
                self.keep = (own, own + len as u64);
                self.got.push(0);
                6
            }
            6 => {
                let (n, name, part) = match self.got.len() {
                    1 if !old => (18, "smc", 0),
                    k => order[k - first.len() - 1],
                };
                assert!(d[3] == n && self.bytes(from, len) == piece(self.m, name, part), "firmware {} al posto di {name} ({n})", d[3]);
                self.got.push(n);
                if old && self.got.len() == 1 + order.len() {
                    self.step = RUNS;
                }
                4
            }
            0x21 if !old => {
                assert_eq!(self.got.len(), first.len() + 1 + order.len());
                if self.deaf != Some(RUNS) {
                    self.after(3_000, |d| d.reborn());
                }
                0
            }
            n => panic!("comando {n:#x}"),
        };
        assert!(c.iter().enumerate().all(|(i, w)| *w == 0 || i == 2 || (7..7 + used).contains(&i)), "comando sporco {c:x?}");
        self.vram[at + 216] = 0;
        let i = self.mine(fence, 4);
        self.vram[i] = f[5];
    }

    /// I firmware del calcolo sono partiti, e i suoi registri ricominciano.
    fn reborn(&mut self) {
        self.regs.extend(registers(self.m).into_iter().filter(|r| core(r.0)).map(|r| (r.0, r.1)));
        self.regs.insert(0x21a0, 0x8000_0001);
        self.places();
        self.gold.clear();
        self.tlb.clear();
        self.lists.clear();
        self.after(2_000, |d| {
            d.regs.insert(0xee8d, READY | 1);
            d.after(200, |d| {
                d.regs.insert(0x21a0, 0);
                d.step = RUNS;
            });
        });
    }

    // Il calcolo.

    /// I registri di un blocco di traduzione, tutti come li vuole Linux.
    fn hub(&self, h: usize) {
        let hub = self.hubs[h];
        assert!(!self.turns[h].mine && !self.turns[h].old);
        for (r, _, want) in paging(hub) {
            assert!(want.is_none_or(|w| self.regs[&r] == w), "registro {r:#x}: {:#x} al posto di {want:x?}", self.regs[&r]);
        }
        let (a, b) = (self.regs[&(hub.mc + 0x1a)] as u64, self.regs[&(hub.mc + 0x1b)] as u64);
        // Questi processori si fermano se le due fini coincidono.
        let more = if self.m.is(&["raven2", "renoir"]) { 1 << 18 } else { 0 };
        assert_eq!((a << 18, b << 18 | 0x3_ffff), (self.m.base, self.m.base + self.size - 1 + more));
        let at = |r: u32| pair(self.regs[&r], self.regs[&(r + 1)]);
        assert_eq!(at(hub.space[0]), at(hub.space[0] + hub.step));
        let (blank, scratch) = (at(hub.fault + 6) << 12, at(hub.mc + 1) << 12);
        assert!(scratch - self.m.real < SIZE - PAGE);
        assert!(if self.m.old() { blank == scratch } else { self.blocks.iter().any(|(bus, b)| blank >= *bus && blank + PAGE <= bus + b.len as u64) }, "pagina a perdere");
    }

    /// I registri sono tutti come li vuole Linux, comprese le regolazioni di fabbrica.
    fn tuned(&self) {
        for (r, _, want) in registers(self.m) {
            assert!(want.is_none_or(|w| self.regs[&r] == w), "registro {r:#x}: {:#x} al posto di {want:x?}", self.regs[&r]);
        }
        let gold: Vec<_> = self.gold.iter().filter(|g| !matches!(g.0, 0x226f | 0x2270)).flat_map(|(a, v)| [*a, *v]).collect();
        let sum = gold.iter().fold(0x811c_9dc5u32, |h, w| (h ^ w).wrapping_mul(0x100_0193));
        assert_eq!((gold.len() / 2, sum), self.m.gold, "regolazioni di fabbrica");
    }

    /// La coda si accende: ogni registro al suo posto, e la descrizione in RAM uguale ai registri.
    fn start(&mut self) {
        assert!(self.step == RUNS && !self.on && self.unhalted != !0 && self.now >= self.unhalted + 50);
        self.tuned();
        let early = self.m.early();
        if early {
            self.lone();
        } else {
            self.hub(0);
            self.hub(1);
        }
        for (id, s) in self.spaces.iter().enumerate() {
            assert_eq!(*s, if early { [0x2000 * (id > 0) as u32, 1, 0, if self.m.bare() { 0x19c } else if id > 0 { 0x318 } else { 0x378 }] } else { [0x2000_1000, 0x55, 0x55, if self.m.old() { 1 << 12 } else { 3 << 14 }] });
        }
        let n = self.m.pairs;
        for (row, off) in self.rows.iter().zip(self.m.off).filter(|_| self.m.gen == Gen::One) {
            let bits = |of: &dyn Fn(u32) -> u32| (0..n).filter(|k| off >> k & 1 == 1).fold(0, |v, k| v | of(k));
            // Restano com'erano i bit di chi non sta nelle coppie.
            assert_eq!(row[0], !0 << (4 * n) | bits(&|k| 3 << (2 * k) | 3 << (2 * n + 2 * k)));
            assert_eq!(row[1], !0 << (3 * n) | bits(&|k| 3 << (2 * k) | 1 << (2 * n + k)));
        }
        // Coda, eventi e descrizione stanno in RAM, per lo spazio 0.
        let (copy, ring, events) = (self.queue(0), self.queue(8) << 8, self.events() << 8);
        for (at, len) in [(ring, 4096), (events, 2048), (copy, 2048), (self.queue(0xb), 4), (self.queue(0xd), 8)] {
            assert!(at % 256 == 0 || len < 9 && at % 8 == 0);
            for k in 0..len / 4 {
                assert!(matches!(self.place(0, at + 4 * k, false), Out(_)));
            }
        }
        let c: Vec<u32> = (0..512).map(|k| self.cp(0, copy + 4 * k)).collect();
        assert!(if self.m.gen == Gen::Early { self.whole() } else { c[126..128] == [0, 0] });
        let (first, len) = self.m.copied();
        for (i, w) in c.iter().enumerate() {
            let want = match i {
                126 | 127 => *w,
                0 => 0xc031_0800,
                0xb => 1,
                23 | 24 | 26 | 27 => !0,
                0x20 if !self.m.bare() => 3,
                _ if i == first + 2 => 1,
                _ if (first..first + len).contains(&i) => self.regs.get(&(self.m.moved()[2] + (i - first) as u32)).copied().unwrap_or(0),
                _ => 0,
            };
            assert_eq!(*w, want, "descrizione della coda, parola {i:#x}");
        }
        assert!((0..1024).all(|k| self.cp(0, ring + 4 * k) == 0));
        (self.on, self.head, self.tail, self.batch, self.count) = (true, 0, 0, None, 0);
    }

    /// Un indirizzo fra i registri della coda.
    fn queue(&self, at: u32) -> u64 {
        let at = self.m.moved()[2] + at;
        pair(self.regs[&at], self.regs[&(at + 1)])
    }

    /// Prima di fermarla il driver ha detto in che stato era.
    fn told(&self, what: &[(&str, u32)]) {
        for (name, at) in what {
            let line = format!("{name} {:#x}", self.regs[at]);
            assert!(self.notes.iter().any(|n| n.contains(&line)), "{line}");
        }
    }

    /// Dove sta la coda, e dove la scheda scrive fin dove l'ha letta.
    fn ring(&self) -> (u64, u64) {
        if self.m.first() {
            return ((self.regs[&0x3040] as u64) << 8, pair(self.regs[&0x3043], self.regs[&0x3044]));
        }
        (self.queue(8) << 8, self.queue(0xb))
    }

    /// La coda si spegne: i lanci in corso sono buttati via.
    fn cut(&mut self, v: u32) {
        let turns = self.regs.get(&self.m.moved()[1]).map_or(0, |v| v & 0xff00);
        assert_eq!((v, self.regs[&self.m.select()], turns, self.on), (2, 1 << 2, 0, true));
        if self.running.iter().any(|l| l.stuck) {
            let ([gc, mm], [_, _, q, keeper]) = (if let [gc, mm] = self.hubs { [gc.fault + 3, mm.fault + 3] } else { [0x537, 0x536] }, self.m.moved());
            self.told(&[("RLC", keeper), ("ACTIVE", q + 2), ("FAULT", gc), ("MM_FAULT", mm)]);
        }
        self.on = false;
        self.cuts += 1;
        self.running.clear();
        self.ends.clear();
        self.after(100, |d| {
            // La scheda scrive a che punto era.
            let copy = d.queue(0);
            for k in 0..512 {
                let p = d.place(0, copy + 4 * k, false);
                d.store(p, 0x5555_5555, d.m.early());
            }
            d.regs.insert(d.m.moved()[2] + 2, 0);
        });
    }

    /// Prima delle Vega è di quattro byte, e dice solo a che punto della coda si è arrivati.
    fn bell(&mut self, at: u32, v: u64, wide: bool) {
        assert_eq!((at, self.regs[&0x30b8] & 2, self.regs[&self.m.select()], self.regs[&0xc200], wide), (24, 2, 0, EVERYONE, !self.m.early()));
        self.more(v, wide);
        let at = self.queue(0xd);
        assert_eq!(pair(self.cp(0, at), self.cp(0, at + 4)), v);
        assert!(self.m.gen != Gen::Early || self.whole(), "le unità accese");
    }

    /// Nella coda ci sono altre parole.
    fn more(&mut self, v: u64, wide: bool) {
        assert!(!self.keeper.sweep, "le tabelle di prima valgono ancora");
        let tail = if wide { v } else { self.tail + (v + 1024 - self.tail % 1024) % 1024 };
        assert!(self.on && (wide || v < 1024) && tail > self.tail && tail - self.head <= 1024, "campanello {v}, la scheda è a {}", self.head);
        self.tail = tail;
    }

    /// Il tempo passa: ogni volta un piccolo passo.
    fn tick(&mut self) {
        let stuck = self.running.iter().any(|l| l.stuck);
        let busy = self.on && (self.head < self.tail || !self.running.is_empty() || !self.ends.is_empty());
        self.now += if stuck { 5000 } else if busy { 1 + self.dice.next() as u64 % 3 } else { 10 };
        while let Some(i) = (0..self.later.len()).filter(|i| self.later[*i].0 <= self.now).min_by_key(|i| self.later[*i].0) {
            let (_, f) = self.later.remove(i);
            f(self);
        }
        if self.dice.next() % 8 == 0 {
            self.land(self.wet.len() / 2 & !1);
        }
        for k in 0..if self.on { 4 } else { 0 } {
            self.clock = self.now * 100 + k;
            match self.dice.next() % 8 {
                0 => {}
                1 | 2 if self.running.iter().any(|l| !l.stuck) => {
                    let ready: Vec<usize> = (0..self.running.len()).filter(|i| !self.running[*i].stuck).collect();
                    let l = self.running.swap_remove(ready[self.dice.next() as usize % ready.len()]);
                    self.launch(l);
                }
                3 if self.ends.front().is_some_and(|e| self.running.iter().all(|l| l.n > e.0)) => {
                    let (_, w) = self.ends.pop_front().unwrap();
                    self.end(&w);
                }
                _ if self.batch.is_some() || self.head < self.tail => self.command(),
                _ => {}
            }
        }
    }

    /// Un comando, dalla coda o da uno slot.
    fn command(&mut self) {
        let (first, (ring, read)) = (self.m.first(), self.ring());
        let nop = if first { 0x8000_0000 } else { 0xffff_1000 };
        let word = |d: &mut Dev, i: u64| match d.batch {
            Some((at, left)) => {
                assert!(i < left, "comando a metà");
                d.cp(1, at + 4 * i)
            }
            None => {
                assert!(d.head + i < d.tail, "comando a metà");
                d.cp(0, ring + 4 * ((d.head + i) % 1024))
            }
        };
        let h = word(self, 0);
        assert!(h >> 30 == 3 || h == nop, "comando {h:#x}");
        let n = if h == nop { 1 } else { (h >> 16 & 0x3fff) as u64 + 2 };
        let w: Vec<u32> = (0..n).map(|i| word(self, i)).collect();
        let slot = self.batch.is_some();
        // Una barriera aspetta i lanci.
        if h == 0xc000_4600 && !self.running.is_empty() {
            return;
        }
        match &mut self.batch {
            Some((_, left)) if *left == n => self.batch = None,
            Some((at, left)) => (*at, *left) = (*at + 4 * n, *left - n),
            None => {
                self.head += n;
                let p = self.place(0, read, false);
                self.store(p, self.head as u32 % 1024, false);
            }
        }
        match h {
            _ if h == nop => {}
            0xc000_4600 => {
                assert_eq!(w[1], 4 << 8 | 7);
                self.waited = true;
            }
            _ if first && self.dawn(&w, slot) => {}
            0xc006_5800 | 0xc005_5800 if !first => {
                assert_eq!((w.len() == 7, w[2..7].to_vec()), (self.m.old(), vec![!0, if self.m.early() { 0xff } else { 0xff_ffff }, 0, 0, 10]));
                // Riportare in memoria, poi dimenticare: tutto, i fili, gli argomenti, i programmi.
                let (c, bits) = if self.m.old() { (w[1], [18, 23, 22, 27, 29]) } else { (w[7], [15, 14, 9, 7, 0]) };
                let extra = if self.m.old() { 0 } else { assert_eq!((w[1], c >> 8 & 1), (0, c >> 9 & 1)); 1 << 8 | 3 << 4 };
                assert_eq!(c & !bits.iter().fold(extra, |v, b| v | 1 << b), 0, "cache {c:#x}");
                self.wash(bits.map(|b| c >> b & 1 == 1));
            }
            0xc002_3f00 => {
                assert!(!slot && w[1] % 4 == 0 && w[3] & !0xf_ffff == 1 << 24 | (!first as u32) << 23);
                self.batch = Some((pair(w[1], w[2]), w[3] as u64 & 0xf_ffff));
                // Nei registri dei lanci c'è ciò che ha lasciato un altro.
                self.sh = core::array::from_fn(|_| self.dice.next() as u32 | 1);
                self.delay = 0;
            }
            0xc001_7900 => {
                assert!(slot && w[1] == 0x7b && !self.m.early());
                self.delay = w[2];
            }
            _ if h & 0xc000_ffff == 0xc000_7600 => {
                assert!(slot && w[1] >= 0x200 && w[1] as usize + w.len() - 2 <= 0x280);
                // Questi li hanno solo le RDNA, e i due gruppi di unità in più non li ha la prima GCN.
                let mut to = w[1]..w[1] + w.len() as u32 - 2;
                assert!(!to.any(|r| self.m.old() && ((0x224..0x229).contains(&r) || r == 0x27d) || first && (0x219..0x21b).contains(&r)), "{w:x?}");
                self.sh[w[1] as usize - 0x200..][..w.len() - 2].copy_from_slice(&w[2..]);
            }
            0xc003_1502 => {
                assert!(slot && w[1] > 0 && w[2..4] == [1, 1]);
                self.count += 1;
                self.waited = false;
                let stuck = self.fuse == Some(1);
                self.fuse = self.fuse.and_then(|f| f.checked_sub(1)).filter(|f| *f > 0);
                let big = |sh: &[u32; 128]| sh[7] & 0xffff > 256;
                let alone = big(&self.sh) || self.running.iter().any(|l| big(&l.regs));
                assert!(!self.m.lonely() || !alone || self.running.is_empty(), "un blocco grande non è da solo");
                self.running.push(Launch { n: self.count, regs: self.sh, groups: w[1], how: w[4], stuck });
            }
            // COPY_DATA, dall'orologio: subito in memoria, senza aspettare i lanci e senza passare dalla cache.
            0xc004_4000 if self.m.bare() => {
                assert!(slot && w[1..4] == [9 | 5 << 8 | 1 << 16 | 1 << 20, 0, 0]);
                self.jot(pair(w[4], w[5]), self.clock, true);
            }
            0xc006_4900 | 0xc005_4900 if !first => {
                assert!(slot && (w.len() == 7) == self.m.early());
                self.ends.push_back((self.count, w));
            }
            _ => panic!("comando {w:x?}"),
        }
    }

    /// Le cache dimenticano: riportare in memoria, poi tutto, i fili, gli argomenti, i programmi.
    fn wash(&mut self, [settle, all, near, scalar, code]: [bool; 5]) {
        assert!(self.waited && self.running.is_empty(), "cache svuotate senza aspettare");
        // Nelle prime due GCN chi dimentica tutto prima lo riporta da sé, e dirlo non si può.
        assert!(!self.m.bare() || !settle);
        if settle || all && self.m.bare() {
            self.settle();
        }
        if all {
            assert!(self.l2.values().all(|l| l.iter().all(|w| w.1 != 2)), "scritture perse");
            self.l2.clear();
        }
        if near {
            self.near.clear();
        }
        if scalar {
            self.scalar.clear();
        }
        if code {
            self.code.clear();
        }
    }

    /// Fine dei lanci: l'orologio, o il numero dell'invio quando tutto è in memoria.
    fn end(&mut self, w: &[u32]) {
        let at = pair(w[3], w[4]);
        let (v, far) = match (w[1], w[2]) {
            (0x528, 0x6001_0000) if !self.m.bare() => (self.clock, false),
            (how, 0x4000_0000) if how == if self.m.bare() { 0x3_0514 } else if self.m.early() { 0x3_8514 } else if self.m.old() { 0x23_8514 } else { 0x660_3514 } => {
                // Nella seconda GCN la cache non fa in tempo.
                if !self.m.bare() {
                    self.settle();
                }
                (pair(w[5], w[6]), true)
            }
            _ => panic!("fine {w:x?}"),
        };
        assert!(w[7..].iter().all(|w| *w == 0));
        self.jot(at, v, far);
    }

    /// Due parole da chi legge i comandi.
    fn jot(&mut self, at: u64, v: u64, far: bool) {
        assert_eq!(at % 8, 0);
        for (k, v) in [(0, v as u32), (4, (v >> 32) as u32)] {
            let p = self.place(1, at + k, false);
            self.store(p, v, far);
        }
    }

    /// Un programma, fino alle righe vuote dopo la fine.
    fn program(&mut self, at: u64) -> Rc<Vec<Option<Ins>>> {
        if let Some(c) = self.code.get(&at) {
            return c.clone();
        }
        let empty = if self.m.old() { 0xbf80_0000 } else { 0xbf9f_0000 };
        let mut w: Vec<u32> = vec![];
        while w.len() % 16 != 0 || w.len() < 64 || w[w.len() - 48..].iter().any(|w| *w != empty) {
            let p = self.place(1, at + 4 * w.len() as u64, true);
            w.push(self.load(p));
        }
        let c = Rc::new(wave::decode(self.m.isa(), &w));
        self.code.insert(at, c.clone());
        c
    }

    fn launch(&mut self, l: Launch) {
        let r = |at: u32| l.regs[at as usize - 0x2e00];
        let (old, first) = (self.m.old(), self.m.first());
        let zero = [0x2e04, 0x2e05, 0x2e06, 0x2e15, 0x2e18, 0x2e24, 0x2e25, 0x2e26, 0x2e27, 0x2e28, 0x2e7d];
        assert!(zero[..if old { 5 } else { 11 }].iter().all(|a| r(*a) == 0) && [0x2e16, 0x2e17, 0x2e19, 0x2e1a][..if first { 2 } else { 4 }].iter().all(|a| r(*a) == !0));
        assert_eq!(self.delay, if old { 0 } else { 0x20 });
        let (full, rest) = (r(0x2e07) & 0xffff, r(0x2e07) >> 16);
        assert!((1..=1024).contains(&full) && rest < full && r(0x2e08) == 0x1_0001 && r(0x2e09) == 0x1_0001);
        assert_eq!(l.how, if first { 5 } else if old { 0x45 } else { 0x8045 } | (rest > 0) as u32 * 2);
        let (one, two) = (r(0x2e12), r(0x2e13));
        // I registri chiesti li controlla il simulatore.
        assert_eq!((one & if old { !0x3ff } else { !0x3f }, two & 0x7fff), (0xf0 << 12 | 1 << 21 | (!old as u32) << 30, 0x84));
        self.lds = if first { 256 } else { 512 } * (two >> 15);
        let code = self.program(pair(r(0x2e0c), r(0x2e0d)) << 8);
        // Gli argomenti che il programma legge, e quali parole sono descrittori di buffer.
        let base = pair(r(0x2e40), r(0x2e41));
        let reads = code.iter().flatten().filter(|i| i.kind == Kind::Smem).flat_map(|i| (0..1 << i.op).map(|k| (i.d + k, i.imm / 4 + k)));
        let reads: Vec<(u32, u32)> = reads.collect();
        let mut args = vec![0; reads.iter().map(|r| r.1 as usize + 1).max().unwrap_or(0)];
        for (i, a) in args.iter_mut().enumerate() {
            let va = base + 4 * i as u64;
            *a = match self.scalar.get(&va) {
                Some(v) => *v,
                None => self.sip(va),
            };
            self.scalar.insert(va, *a);
        }
        let used: BTreeSet<u32> = code.iter().flatten().filter(|i| i.kind == Kind::Mubuf).map(|i| i.imm).collect();
        let mut spans: Vec<(u64, u64)> = reads.iter().filter(|r| used.contains(&r.0)).map(|r| &args[r.1 as usize..][..4]).map(|d| (pair(d[0], d[1]), d[2] as u64)).collect();
        spans.sort();
        // I buffer che si toccano diventano uno.
        let mut bufs: Vec<(u64, u64)> = vec![];
        for (at, len) in spans.into_iter().filter(|s| s.1 > 0) {
            match bufs.last_mut() {
                Some((a, n)) if at <= *a + *n => *n = (at + len - *a).max(*n),
                _ => bufs.push((at, len)),
            }
        }
        let (mut stores, mut stale) = (vec![], HashMap::new());
        let mut data: Vec<(u64, Vec<u32>)> = bufs.into_iter().map(|(at, len)| (at, (0..len / 4).map(|i| self.fetch(at + 4 * i, &mut stale)).collect())).collect();
        for group in 0..l.groups {
            let width = if group + 1 == l.groups && rest > 0 { rest } else { full };
            let gen = self.m.isa();
            let lanes = Wave::width(gen);
            let mut all: Vec<Wave> = (0..width.div_ceil(lanes))
                .map(|w| {
                    let on = !0 >> (64 - (width - lanes * w).min(lanes));
                    let mut t = Wave::new(gen, one, on, group * 77 + w);
                    (0..lanes).filter(|l| on >> l & 1 == 1).for_each(|l| t.v[0][l as usize] = w * lanes + l);
                    t.s[..3].copy_from_slice(&[r(0x2e40), r(0x2e41), group]);
                    t
                })
                .collect();
            let bufs = data.iter_mut().map(|(at, v)| (*at, &mut v[..])).collect();
            let mut m = Ram { args: (base, args.clone()), bufs, lds: vec![0xbad0_bad0; self.lds as usize / 4], ulp: 0, stores, stale };
            wave::group(&code, &mut all, &mut m);
            (stores, stale) = (m.stores, m.stale);
        }
        stores.sort();
        stores.dedup();
        for va in stores {
            let (at, v) = data.iter().rfind(|d| d.0 <= va).unwrap();
            let (v, p) = (v[(va - at) as usize / 4], self.place(1, va, false));
            self.store(p, v, false);
        }
    }

    /// Una parola di un buffer; se una cache vicina ai fili ne ricorda una vecchia, anche quella.
    fn fetch(&mut self, va: u64, stale: &mut HashMap<u64, u32>) -> u32 {
        let v = self.sip(va);
        let old = *self.near.entry(va / PAGE).or_insert_with(|| Box::new([None; 1024]))[(va % PAGE / 4) as usize].get_or_insert(v);
        if old != v {
            stale.insert(va, old);
        }
        v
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
    fn reach(&mut self, at: u64, len: u64) -> bool {
        let mut d = self.0.borrow_mut();
        d.open = (at, at + len);
        at + len <= d.window
    }
    fn r64(&self, at: u64) -> u64 {
        self.0.borrow_mut().look(at)
    }
    fn w64(&mut self, at: u64, v: u64) {
        self.0.borrow_mut().put(at, v)
    }
    fn ring(&mut self, at: u32, v: u64, wide: bool) {
        self.0.borrow_mut().bell(at, v, wide)
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().notes.push(line.to_string())
    }
}

impl Fake {
    fn card(&self) -> Card<'static> {
        let m = self.0.borrow().m;
        Card { name: m.name, device: m.device, revision: m.revision, screen: Some(FRAME), firmware: &m.files }
    }

    fn start(&self, card: Card<'static>, lines: &'static Lines) -> Result<Amd<'static, Fake, Fake>, Error> {
        Amd::new(self.clone(), self.clone(), lines, card)
    }
}

impl banco::Fake for Fake {
    type Gpu = Amd<'static, Fake, Fake>;
    const KINDS: usize = MODELS.len();

    fn new(kind: usize) -> Fake {
        Fake(Rc::new(RefCell::new(Dev::new(&MODELS[kind]))))
    }

    fn power(&self, lines: &'static Lines) -> Result<Self::Gpu, Error> {
        let from = FRAME.at as usize / 4;
        self.0.borrow_mut().vram[from - 64..from + PITCH as usize / 4 * HIGH as usize + 64].fill(7);
        let g = self.start(self.card(), lines)?;
        let mut d = self.0.borrow_mut();
        let on = (0..).zip(d.m.off).filter(|(row, _)| d.m.dark >> row & 1 == 0);
        let (each, isa) = if d.m.old() { (1, Isa::Gcn) } else { (2, Isa::Rdna) };
        let units = each * on.map(|(_, off)| d.m.pairs - off.count_ones()).sum::<u32>();
        let class = if d.m.card() { Class::Discrete } else { Class::Integrated };
        let i = g.info();
        assert_eq!((i.units as u32, i.class, i.isa), (units, class, isa));
        // Prima delle Vega si misura.
        assert!(i.tick_ps.abs_diff(d.m.tick) <= if d.m.early() { d.m.tick / 2000 } else { 0 }, "{} ps", i.tick_ps);
        d.seen();
        drop(d);
        Ok(g)
    }

    fn name(&self) -> &'static str {
        self.0.borrow().m.name
    }

    fn lend(&self, words: usize) -> &'static mut [u32] {
        let d = self.clone().dma(4 * words).unwrap();
        // SAFETY: appena presa, resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(d.at() as *mut u32, words) }
    }

    fn pixels(&self) -> Vec<u32> {
        self.0.borrow().vram[FRAME.at as usize / 4 - 64..][..PITCH as usize / 4 * HIGH as usize + 128].to_vec()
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
        let blind = if d.m.early() { d.blind() } else { d.vram[((d.root(1) & WHERE) - d.m.real) as usize / 4] & 1 == 0 };
        !d.on && d.tlb.is_empty() && blind
    }

    fn notes(&self) -> Vec<String> {
        self.0.borrow().notes.clone()
    }

    fn restarts(&self) -> u32 {
        self.0.borrow().cuts
    }

    fn busy(&self) {
        assert!(self.0.borrow().head > 1024)
    }

    fn group(&self, bytes: u32) {
        assert_eq!(self.0.borrow().lds, bytes.next_multiple_of(512))
    }
}

/// Ciò che non va si dice, e finché si può la scheda resta com'era.
#[test]
fn non_si_accende() {
    let start = |f: &Fake, card: Card<'static>| {
        let e = f.start(card, banco::lines()).err();
        let d = f.0.borrow();
        (e, d.writes > 0, d.notes.first().map(|n| n.split(['(', ':']).next().unwrap().trim().to_string()).unwrap_or_default())
    };
    let new = || <Fake as banco::Fake>::new(0);
    let no = |what: &str| (Some(Error::Unsupported), false, what.to_string());
    let lost = |what: &str| (Some(Error::Lost), true, what.to_string());
    let f = new();
    assert_eq!(start(&f, Card { name: "Navi 31", ..f.card() }), no(""));
    assert_eq!(start(&f, Card { firmware: &|n| invented(n).filter(|_| !n.contains("mec")), ..f.card() }), no("il firmware rdna1/navi14_mec.bin manca o è rovinato"));
    let f = new();
    assert_eq!(start(&f, Card { firmware: &|n| invented(n).map(|b| if n.contains("rlc") { &b[..0x900] } else { b }), ..f.card() }), no("il firmware rdna1/navi14_rlc.bin manca o è rovinato"));
    let f = new();
    f.0.borrow_mut().window = 16 * MB;
    assert_eq!(start(&f, f.card()), no("memoria in un posto inatteso"));
    // Spenta, o già accesa da un altro sistema.
    let f = new();
    f.0.borrow_mut().regs.insert(0xde3, !0);
    assert_eq!(start(&f, f.card()), no("il firmware del computer non l'ha accesa"));
    let f = new();
    f.0.borrow_mut().regs.insert(0x16091, 5);
    assert_eq!(start(&f, f.card()), no("il processore di sicurezza è già acceso"));
    // Quello di una Vega già accesa si usa com'è.
    let f = <Fake as banco::Fake>::new(MODELS.iter().position(|m| m.name == "Vega 10").unwrap());
    f.0.borrow_mut().regs.insert(0x16091, 5);
    f.0.borrow_mut().step = ALIVE;
    assert_eq!(start(&f, f.card()), (None, true, "".into()));
    // I due che traducono gli indirizzi non vedono la stessa memoria.
    let f = new();
    f.0.borrow_mut().regs.insert(MM_2_0.mc + 0x15, 1);
    assert_eq!(start(&f, f.card()), no("i suoi registri stanno in un posto inatteso"));
    // Si ferma a metà: un pezzo del suo sistema, una richiesta, i firmware del calcolo.
    for (deaf, what) in [(0, "il processore di sicurezza non risponde"), (ALIVE - 1, "il processore di sicurezza non risponde"), (ALIVE, "il processore di sicurezza non risponde"), (LISTENS, "il processore di sicurezza non risponde"), (RUNS, "il motore di calcolo non è partito")] {
        let f = new();
        f.0.borrow_mut().deaf = Some(deaf);
        assert_eq!(start(&f, f.card()), lost(what), "{deaf}");
    }
    // Un firmware vuoto, e uno che non sta dove il processore di sicurezza lo legge.
    for len in [0, MB as u32 + 4] {
        let mut b = vec![0; 0x100 + len as usize];
        b[20..24].copy_from_slice(&len.to_le_bytes());
        b[24..28].copy_from_slice(&0x100u32.to_le_bytes());
        let (f, b): (_, &[u8]) = (new(), b.leak());
        let find = Box::leak(Box::new(move |n: &str| if n.contains("pfp") { Some(b) } else { invented(n) }));
        assert_eq!(start(&f, Card { firmware: find, ..f.card() }), no("il firmware rdna1/navi14_pfp.bin manca o è rovinato"));
    }
    // Memoria troppo piccola, troppo grande, dove il driver mette le sue cose; o chiesta tutta per sé.
    for (mb, base) in [(36, 0x8000), (33 << 10, 0x8000), (64, 0x40)] {
        let f = new();
        f.0.borrow_mut().regs.extend([(0xde3, mb), (GC_10_1.mc + 0x15, base), (MM_2_0.mc + 0x15, base)]);
        assert_eq!(start(&f, f.card()), no("memoria in un posto inatteso"));
    }
    for own in [0, 40 * MB] {
        let f = Fake(Rc::new(RefCell::new(Dev::new(Box::leak(Box::new(Model { own, ..NAVI }))))));
        assert_eq!(start(&f, f.card()), lost("il processore di sicurezza non risponde"));
    }
    // Una da 32 GB si vede tutta.
    let f = new();
    f.0.borrow_mut().size = 32 << 30;
    f.0.borrow_mut().regs.insert(0xde3, 32 << 10);
    let g = f.start(f.card(), banco::lines()).unwrap();
    assert!(g.info().local > (32 << 30) - 32 * MB && f.0.borrow_mut().seen() > 0);
    // Dentro un processore: quello di sicurezza è già acceso, o non c'è niente da fare.
    let steam = MODELS.iter().position(|m| m.name == "VanGogh").unwrap();
    let f = <Fake as banco::Fake>::new(steam);
    f.0.borrow_mut().regs.insert(0x16080, 5);
    assert_eq!(start(&f, f.card()), lost("il processore di sicurezza non risponde"));
    // Prima delle Vega: chi governa la corrente non controlla la firma, non parte, non porta un firmware, non la trova
    // giusta; o manca il suo programma, proprio quello di questa revisione.
    let (old, plain) = (|p: Power, tail: &str| MODELS.iter().position(|m| m.power == p && m.tail == tail && m.early()).unwrap(), "chi governa la corrente non risponde");
    for (model, deaf) in [(Power::Guarded, 0), (Power::Guarded, 1), (Power::Free, 1), (Power::Guarded, 2), (Power::Awake, 2), (Power::Guarded, 3)] {
        let f = <Fake as banco::Fake>::new(old(model, ""));
        f.0.borrow_mut().deaf = Some(deaf);
        assert_eq!(start(&f, f.card()), lost(plain), "{deaf}");
        assert!(f.0.borrow().notes[0].contains(["firma", "avvio", "firmware", "firma"][deaf as usize]));
    }
    let f = <Fake as banco::Fake>::new(old(Power::Guarded, "_sk"));
    assert_eq!(start(&f, Card { firmware: &|n| invented(n).filter(|_| !n.contains("smc_sk")), ..f.card() }).0, Some(Error::Unsupported));
    assert_eq!(f.0.borrow().notes, ["il firmware gcn3/polaris10_smc_sk.bin manca o è rovinato"]);
    let f = <Fake as banco::Fake>::new(old(Power::Awake, ""));
    f.0.borrow_mut().regs.insert(0x150a, !0);
    assert_eq!(start(&f, f.card()), no("il firmware del computer non l'ha accesa"));
    // Una da 8 GB si vede tutta, anche se dice la misura con dei numeri a caso davanti.
    let f = <Fake as banco::Fake>::new(old(Power::Awake, ""));
    f.0.borrow_mut().size = 8 << 30;
    f.0.borrow_mut().regs.extend([(0x150a, 0xdead_2000), (0x809, 0xf5ff_f400)]);
    let mut g = f.start(f.card(), banco::lines()).unwrap();
    let all = g.info().local;
    for len in [1 << 30; 7].into_iter().chain([all - (7 << 30)]) {
        g.alloc(len, Heap::Local).unwrap();
    }
    assert!(all > (8 << 30) - 48 * MB && f.0.borrow_mut().seen() > 0);
    // Senza schermo.
    let f = new();
    let g = f.start(Card { screen: None, ..f.card() }, banco::lines()).unwrap();
    assert!(g.screens().is_empty());
}

/// I firmware veri, quelli che vanno nel sistema: il driver ci trova ogni pezzo, e il kernel ne aspetta
/// misura e impronta giuste. E il catalogo chiama ogni scheda col nome che il driver conosce: di queste
/// generazioni mancano solo quelle delle console, quelle dei centri di calcolo e due processori.
#[test]
fn firmware_veri() {
    let list = include_str!("../../x86/kernel/src/fwbox.rs");
    for era in ERAS {
        let b = std::fs::read(format!("{SHIPPED}{era}.tar.lzma")).unwrap();
        let line = format!("\"{era}.tar.lzma\", {}, \"{:x}\"", b.len(), Blake2s256::digest(&b));
        assert!(list.contains(&line), "{line}");
    }
    for d in 0..=!0 {
        if let Some(Found { chip: Some(name), family }) = catalog::pci(0x1002, d) {
            let others = ["Liverpool", "Liverpool+", "Gladius", "Carrizo", "Stoney", "Cyan Skillfish", "Arcturus", "Aldebaran"];
            let ours = matches!(family.fam, Fam::Gfx6 | Fam::Gfx7 | Fam::Gfx8 | Fam::Gfx9 | Fam::Gfx10 | Fam::Gfx103) && !others.contains(&name);
            assert_eq!(knows(name), ours, "{name}");
        }
    }
    // Lo stesso chip con un altro nome: la Steam Deck OLED, i Ryzen 9000.
    for (name, device, like) in [("Sephiroth", 0x1435, "VanGogh"), ("Granite Ridge", 0x13c0, "Raphael")] {
        let f = <Fake as banco::Fake>::new(MODELS.iter().position(|m| m.name == like).unwrap());
        assert_eq!(catalog::pci(0x1002, device).unwrap().chip, Some(name));
        assert!(f.start(Card { name, device, ..f.card() }, banco::lines()).is_ok());
    }
    for m in &MODELS {
        assert_eq!(catalog::pci(0x1002, m.device).unwrap().chip, Some(m.name));
        let m = Box::leak(Box::new(Model { files: shipped, ..*m }));
        let f = Fake(Rc::new(RefCell::new(Dev::new(m))));
        banco::Fake::power(&f, banco::lines()).unwrap_or_else(|e| panic!("{}: {e:?} {:?}", m.name, f.0.borrow().notes));
    }
}
