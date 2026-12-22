//! Catalogo delle GPU: dal numero PCI, dal registro d'identità della scheda o dal device tree al
//! chip e alla sua famiglia, con quello che serve sapere prima di scriverne il driver: firmware,
//! licenza dei driver aperti e traguardo realistico. Le tabelle (`catalog_gen.rs`) le genera
//! `tools/gpu-catalog.py` da Linux 7.4, dai kernel derivati e da Mesa: solo fatti, nessun codice.
use crate::catalog_gen::{CHIPS, FAMILIES, MALI, NVIDIA, OF, PCI, VENDORS};

pub use crate::catalog_gen::Fam;

/// Firmware che la scheda deve ricevere dal driver.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Firmware {
    None,
    /// Ne esiste uno libero (nouveau).
    Open,
    /// Binario del produttore, senza firma: sta nella sandbox firmware.
    Closed,
    /// Binario del produttore che la scheda verifica: si può solo usare l'originale.
    Signed,
    /// Lo carica la macchina prima del sistema operativo (Apple).
    BuiltIn,
}

/// Cosa si può riusare dei driver aperti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reuse {
    /// MIT o BSD: si può portare citando la fonte.
    Free,
    /// Misto: si controlla file per file.
    PerFile,
    /// GPL: si prendono i fatti (registri, numeri), il codice si riscrive da zero.
    Facts,
    /// Nessun driver aperto.
    Nothing,
}

/// Traguardo realistico di un driver nostro.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goal {
    /// Schermo, copie, calcolo e grafica.
    Full,
    /// Schermo, copie e riempimenti: la scheda non ha calcolo o le sue istruzioni sono segrete.
    Display,
    /// Solo il nome: senza documenti né driver aperti resta lo schermo del firmware d'avvio.
    Name,
}

#[derive(Debug)]
pub struct Family {
    pub fam: Fam,
    pub maker: &'static str,
    pub name: &'static str,
    pub years: &'static str,
    pub fw: Firmware,
    pub reuse: Reuse,
    pub goal: Goal,
}

pub struct Chip {
    pub name: &'static str,
    pub fam: Fam,
}

/// Una GPU riconosciuta: il nome del chip se lo si sa, e la famiglia.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub chip: Option<&'static str>,
    pub family: &'static Family,
}

/// «NVIDIA GP106 (Pascal, GTX 1000)», «QEMU virtio-gpu».
impl core::fmt::Display for Found {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.chip {
            Some(c) => write!(f, "{} {} ({})", self.family.maker, c, self.family.name),
            None => write!(f, "{} {}", self.family.maker, self.family.name),
        }
    }
}

impl Fam {
    pub fn info(self) -> &'static Family {
        &FAMILIES[self as usize]
    }

    fn found(self) -> Found {
        Found { chip: None, family: self.info() }
    }
}

fn chip(i: u16) -> Found {
    let c = &CHIPS[i as usize];
    let family = c.fam.info();
    Found { chip: (c.name != family.name).then_some(c.name), family }
}

fn find<K: Ord + Copy, V: Copy>(t: &[(K, V)], k: K) -> Option<V> {
    t.binary_search_by_key(&k, |e| e.0).ok().map(|i| t[i].1)
}

/// Scheda PCI con classe grafica. Modello sconosciuto di una marca nota: la famiglia più recente.
pub fn pci(vendor: u16, device: u16) -> Option<Found> {
    find(&PCI, vendor).and_then(|t| find(t, device)).map(chip).or_else(|| VENDORS.iter().find(|v| v.0 == vendor).map(|v| v.1.found()))
}

/// Scheda NVIDIA dal suo primo registro (PMC_BOOT_0), che dice il chip meglio del numero PCI.
pub fn nvidia(boot0: u32) -> Option<Found> {
    if boot0 == !0 {
        return None; // scheda spenta o staccata dal bus
    }
    let id = match boot0 >> 20 & 0x1ff {
        n if n >= 0x10 => n as u16,
        n if boot0 & 0xff00_fff0 == 0x2000_4000 => 4 + (n & 0xf != 0) as u16,
        _ => return None,
    };
    // Chip nuovo di una serie nota: vale la famiglia del più vicino sotto di lui.
    find(&NVIDIA, id).map(chip).or_else(|| Some(CHIPS[NVIDIA[NVIDIA.partition_point(|e| e.0 < id) - 1].1 as usize].fam.found()))
}

/// GPU di un SoC dalla stringa `compatible` del device tree (una sola, non tutta la lista).
pub fn of(compatible: &str) -> Option<Found> {
    // Qualcomm scrive il modello nella stringa: `qcom,adreno-320.2`; `qcom,adreno` da solo no.
    if let Some(n) = compatible.strip_prefix("qcom,adreno-") {
        return adreno(n.split('.').next()?.parse().ok()?);
    }
    find(&OF, compatible).map(Fam::found)
}

/// Adreno dal numero di modello (320, 640…): i nuovi di Snapdragon X sono X1-85 e X2-90.
pub fn adreno(model: u32) -> Option<Found> {
    Some(match model / 100 {
        2 => Fam::Adreno2,
        3 => Fam::Adreno3,
        4 => Fam::Adreno4,
        5 => Fam::Adreno5,
        6 => Fam::Adreno6,
        7 => Fam::Adreno7,
        8 => Fam::Adreno8,
        _ => return None,
    }
    .found())
}

/// Mali da Midgard in poi dal registro GPU_ID (prodotto nei 16 bit alti).
pub fn mali(gpu_id: u32) -> Option<Found> {
    let key = match gpu_id >> 16 {
        0x6956 => 0x600, // T600, prima della numerazione definitiva
        p @ 0..=0xfff => p,
        p => p & 0xff0f, // architettura e prodotto, senza la revisione
    };
    find(&MALI, key).map(chip)
}
