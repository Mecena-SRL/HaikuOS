//! Catalogo delle schede di rete e dei modem: per ogni ID PCI o USB che Linux conosce, la famiglia
//! di driver di Linux che lo serve, la licenza di quel driver, se serve un firmware chiuso e se
//! HaikuOS ha già un driver per quella famiglia. Serve a riconoscere ogni scheda all'avvio e a
//! dire all'utente cosa manca, invece di tacere. Oltre a Linux ufficiale, gli ID dei kernel
//! derivati (Android, SteamOS, OpenHarmony, Asahi per Apple Silicon). Le tabelle (`catalog_gen.rs`) le genera
//! `tools/linux-net-catalog.py` dai sorgenti di Linux: solo ID e nomi, nessun codice.

use crate::catalog_gen::{FAMILIES, PCI, USB, USB_CLASS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ethernet,
    Wifi,
    /// Adattatore Ethernet USB (anche tethering del telefono).
    UsbEthernet,
    /// Modem cellulare con dati a pacchetto (QMI, MBIM, MHI, NCM).
    Wwan,
    /// Modem a comandi AT su porta seriale (telefonico, 2G/3G/4G con PPP).
    Modem,
    /// Controller Bluetooth (HCI su USB, UART, SDIO o PCIe).
    Bluetooth,
}

/// Kernel in cui compare la famiglia (`Family::src`, bit).
pub const SRC_LINUX: u8 = 1;
pub const SRC_ANDROID: u8 = 2;
pub const SRC_STEAMOS: u8 = 4;
pub const SRC_OPENHARMONY: u8 = 8;
pub const SRC_ASAHI: u8 = 16;

/// Licenza del driver di Linux: dice come possiamo usarlo per il nostro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lic {
    /// ISC, BSD, MIT o doppia con una di queste: si può portare in Rust citando la fonte.
    Permissive,
    /// Solo GPL: il codice non entra in HaikuOS (MIT/Apache). Si riscrive dal datasheet; da Linux
    /// solo i fatti (registri, ID).
    Gpl,
    Unknown,
}

/// Firmware che la scheda deve ricevere dal driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fw {
    None,
    /// Firmware con sorgente aperto (si compila e si verifica).
    Open,
    /// Firmware binario del produttore: solo con impronta approvata, dentro la corazza.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// Cartella o file del driver in Linux (sotto drivers/net, o `modem/` per i modem USB).
    pub linux: &'static str,
    pub kind: Kind,
    pub lic: Lic,
    pub fw: Fw,
    /// Driver di HaikuOS per questa famiglia, se c'è (può servire solo una parte degli ID).
    pub ours: Option<&'static str>,
    /// Kernel che la contengono (bit `SRC_*`): Linux ufficiale e derivati.
    pub src: u8,
}

fn find(t: &[(u16, u16, u16)], a: u16, b: u16) -> Option<&'static Family> {
    let i = t.partition_point(|e| (e.0, e.1) < (a, b));
    t.get(i).filter(|e| (e.0, e.1) == (a, b)).map(|e| &FAMILIES[e.2 as usize])
}

/// Famiglia di una scheda PCI. Se più famiglie dichiarano l'ID, la prima in ordine alfabetico.
pub fn pci(vendor: u16, device: u16) -> Option<&'static Family> {
    find(&PCI, vendor, device)
}

/// Famiglia di un dispositivo USB per ID.
pub fn usb(vendor: u16, product: u16) -> Option<&'static Family> {
    find(&USB, vendor, product)
}

/// Tutte le famiglie che dichiarano un ID USB: certe solo per lasciarlo a un'altra (`cdc_ether`).
pub fn usb_all(vendor: u16, product: u16) -> impl Iterator<Item = &'static Family> {
    let i = USB.partition_point(|e| (e.0, e.1) < (vendor, product));
    USB[i..].iter().take_while(move |e| (e.0, e.1) == (vendor, product)).map(|e| &FAMILIES[e.2 as usize])
}

/// Famiglia per classe d'interfaccia USB (CDC-ECM, NCM, MBIM, RNDIS, ACM...).
pub fn usb_class(class: u8, sub: u8, proto: u8) -> Option<&'static Family> {
    USB_CLASS
        .iter()
        .find(|e| (e.0, e.1, e.2) == (class, sub, proto))
        .or_else(|| USB_CLASS.iter().find(|e| (e.0, e.1) == (class, sub) && e.2 == 0))
        .map(|e| &FAMILIES[e.3 as usize])
}

/// Tutte le famiglie conosciute.
pub fn families() -> &'static [Family] {
    &FAMILIES
}

/// Quanti ID (PCI, USB) conosce il catalogo.
pub fn counts() -> (usize, usize) {
    (PCI.len(), USB.len())
}

/// Classe PCI senza ID nel catalogo: 0x02 rete, 0x07/0x03 modem, 0x0D wireless.
pub fn pci_class(class: u8, sub: u8) -> Option<Kind> {
    match (class, sub) {
        (0x02, 0x80) | (0x0D, _) => Some(Kind::Wifi),
        (0x02, _) => Some(Kind::Ethernet),
        (0x07, 0x03) => Some(Kind::Modem),
        _ => None,
    }
}

/// Cosa manca per far funzionare una scheda di questa famiglia, in una frase per l'utente.
pub fn advice(f: &Family) -> &'static str {
    match (f.ours, f.fw, f.lic) {
        (Some(_), _, _) => "driver HaikuOS per la famiglia, non ancora per questo modello",
        (None, Fw::Closed, _) => "da fare: serve il firmware del produttore, si carica solo nella corazza",
        (None, _, Lic::Permissive) => "da fare: driver Linux con licenza aperta, si porta in Rust",
        (None, _, _) => "da fare: driver Linux solo GPL, si riscrive dal datasheet",
    }
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Ethernet => "Ethernet",
            Kind::Wifi => "Wi-Fi",
            Kind::UsbEthernet => "Ethernet USB",
            Kind::Wwan => "modem cellulare",
            Kind::Modem => "modem",
            Kind::Bluetooth => "Bluetooth",
        }
    }
}
