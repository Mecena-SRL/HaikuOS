//! Mappa hardware → microkernel, con le fonti da cui ogni driver è riscritto.
//!
//! Una tabella di dati, senza I/O: dice quale microkernel serve un dispositivo (PCI, USB, device
//! tree, ACPI, CPU), da quali sorgenti di altri sistemi (Linux, Android, Valve, XNU, T2, Asahi,
//! Mesa) si sono letti registri e sequenze, con quale licenza e a che punto siamo. Le regole di
//! riuso stanno nei test: una fonte con licenza non compatibile con MIT/Apache 2.0 non può essere
//! copiata, solo letta per i fatti (registri, sequenze, tabelle) e riscritta. Vedi
//! docs/driver-sources.md.
#![cfg_attr(not(test), no_std)]

use haiku_mk::{Arch, Kind};

mod table;
pub use table::ENTRIES;

/// Sistema o progetto da cui si leggono le informazioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Linux mainline (kernel.org / torvalds/linux), tag letto indicato nella fonte.
    Linux,
    /// Android Common Kernel e alberi dei SoC (Qualcomm, ecc.).
    Android,
    /// Kernel di Valve per Steam Deck (SteamOS, `evlaV/linux-integration`).
    Valve,
    /// XNU e IOKit (Apple, `apple-oss-distributions`).
    Xnu,
    /// Patch t2linux per i Mac con chip T2.
    T2,
    /// Asahi Linux e m1n1 (Apple Silicon).
    Asahi,
    /// Nouveau, Nova e NVK (driver NVIDIA aperti).
    Nouveau,
    /// NVIDIA `open-gpu-kernel-modules` (Turing e successive, con firmware GSP).
    NvidiaOpen,
    /// Mesa (compilatori e driver 3D: NAK, radeonsi, iris, anv).
    Mesa,
    /// Specifica pubblica (PCI, USB, ACPI, NVMe, HDA, virtio, manuali dei produttori).
    Spec,
}

/// Licenza di una fonte, per decidere cosa se ne può riusare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Licence {
    Mit,
    Isc,
    Bsd,
    /// Doppia licenza dove una delle due è permissiva (es. `GPL-2.0 OR BSD-3-Clause`).
    DualPermissive,
    /// GPL (2.0, solo o più recente; o 1.0+ come l'OHCI di Linux): niente copia nel nostro codice.
    Gpl2,
    /// Apple Public Source License 2.0: niente copia.
    Apsl2,
    /// Specifica o documentazione: fatti, non codice.
    Spec,
    /// Codice o firmware proprietario: nessuna lettura né copia del codice.
    Proprietary,
}

impl Licence {
    /// Si può copiare il testo del file nel codice di HaikuOS (MIT o Apache 2.0)?
    pub fn copy_ok(self) -> bool {
        matches!(self, Licence::Mit | Licence::Isc | Licence::Bsd | Licence::DualPermissive)
    }
}

/// Come una fonte è usata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reuse {
    /// Si leggono registri, sequenze, tabelle e ordine delle operazioni; il codice è scritto da zero
    /// in Rust e la fonte è citata. Sempre ammesso.
    Facts,
    /// Testo copiato (con la nota di copyright). Solo se la licenza lo permette.
    Verbatim,
}

/// Un file letto, con tag o ramo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub origin: Origin,
    pub licence: Licence,
    pub reuse: Reuse,
    /// Percorso nel progetto d'origine (vuoto se è una specifica).
    pub path: &'static str,
    /// Tag o versione letta; vuoto se il file non è stato letto in questa sessione.
    pub read: &'static str,
}

/// Come si abbina un dispositivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Vendor e device PCI esatti.
    Pci(u16, u16),
    /// Qualunque dispositivo del vendor, con classe e sottoclasse PCI.
    PciVendorClass(u16, u8, u8),
    /// Classe, sottoclasse e interfaccia di programmazione PCI (`0xFF` = qualunque, tranne la classe).
    PciClass(u8, u8, u8),
    /// Vendor e prodotto USB.
    Usb(u16, u16),
    /// Classe, sottoclasse e protocollo USB (`0xFF` = qualunque).
    UsbClass(u8, u8, u8),
    /// Stringa `compatible` del device tree.
    Dt(&'static str),
    /// Identificatore ACPI (HID/CID).
    Acpi(&'static str),
    /// Produttore CPU come da CPUID (`GenuineIntel`, `AuthenticAMD`).
    Cpu(&'static str),
}

/// Firmware che il dispositivo richiede.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    None,
    /// Blob firmato o chiuso, ammesso solo dentro la sandbox firmware (`docs/firmware-sandbox.md`),
    /// non modificato e con la sua licenza accanto, e solo se ridistribuibile.
    Sandbox,
}

/// A che punto è il driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nel repo e provato (host o QEMU).
    Done,
    /// Nel repo ma mai provato sul hardware vero o in QEMU: da verificare.
    Written,
    /// Non scritto.
    Planned,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Nome del microkernel (come nel manifest `haiku-mk`).
    pub driver: &'static str,
    pub kind: Kind,
    pub archs: &'static [Arch],
    pub matches: &'static [Match],
    pub sources: &'static [Source],
    pub firmware: Firmware,
    pub state: State,
    /// File del repo (dalla radice) che contiene il driver; vuoto se `Planned`.
    pub repo: &'static str,
    /// Nota breve: cosa manca o cosa va verificato.
    pub note: &'static str,
}

/// Dati che un bus o il firmware ci danno su un dispositivo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Id<'a> {
    pub pci: Option<Pci>,
    pub usb: Option<Usb>,
    pub dt: &'a [&'a str],
    pub acpi: &'a [&'a str],
    pub cpu: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pci {
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub sub: u8,
    pub prog: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usb {
    pub vid: u16,
    pub pid: u16,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
}

impl Match {
    /// Quanto è specifica la regola: 3 id esatto, 2 vendor+classe o `compatible`, 1 solo classe.
    fn weight(self) -> u8 {
        match self {
            Match::Pci(..) | Match::Usb(..) | Match::Acpi(_) => 3,
            Match::PciVendorClass(..) | Match::Dt(_) | Match::Cpu(_) => 2,
            Match::PciClass(..) | Match::UsbClass(..) => 1,
        }
    }

    fn hits(self, id: &Id) -> bool {
        let any = |v: u8, w: u8| w == 0xFF || v == w;
        match self {
            Match::Pci(v, d) => id.pci.is_some_and(|p| p.vendor == v && p.device == d),
            Match::PciVendorClass(v, c, s) => {
                id.pci.is_some_and(|p| p.vendor == v && p.class == c && p.sub == s)
            }
            Match::PciClass(c, s, pg) => {
                id.pci.is_some_and(|p| p.class == c && any(p.sub, s) && any(p.prog, pg))
            }
            Match::Usb(v, p) => id.usb.is_some_and(|u| u.vid == v && u.pid == p),
            Match::UsbClass(c, s, pr) => {
                id.usb.is_some_and(|u| u.class == c && any(u.sub, s) && any(u.proto, pr))
            }
            Match::Dt(c) => id.dt.contains(&c),
            Match::Acpi(h) => id.acpi.contains(&h),
            Match::Cpu(v) => id.cpu == Some(v),
        }
    }
}

/// Le voci che servono il dispositivo, dalla più specifica alla più generica, a parità di
/// specificità nell'ordine della tabella. Il primo elemento è il driver da provare per primo;
/// gli altri sono ripieghi (es. driver generico di classe dopo quello del produttore).
/// `out` riceve al massimo `out.len()` voci; ritorna quante.
pub fn lookup(id: &Id, out: &mut [&'static Entry]) -> usize {
    let mut n = 0;
    for w in [3u8, 2, 1] {
        for e in ENTRIES.iter() {
            if n == out.len() {
                return n;
            }
            let best = e.matches.iter().filter(|m| m.hits(id)).map(|m| m.weight()).max();
            if best == Some(w) {
                out[n] = e;
                n += 1;
            }
        }
    }
    n
}

/// La voce con un certo nome di microkernel.
pub fn by_driver(name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.driver == name)
}

/// Quante voci per stato: (fatte, scritte, da fare).
pub fn counts() -> (usize, usize, usize) {
    let c = |s| ENTRIES.iter().filter(|e| e.state == s).count();
    (c(State::Done), c(State::Written), c(State::Planned))
}
