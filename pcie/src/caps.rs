//! Liste delle capability: quella classica (puntatore a 0x34, nei primi 256 byte) e quella estesa
//! (da 0x100, solo con ECAM). Ogni passo è limitato: una lista ciclica o rotta non blocca il kernel.
use crate::{reg, Bdf, Config};

/// Capability classiche.
pub const PM: u8 = 0x01;
pub const MSI: u8 = 0x05;
pub const VENDOR: u8 = 0x09;
pub const BRIDGE_SUBSYS: u8 = 0x0D;
pub const EXPRESS: u8 = 0x10;
pub const MSIX: u8 = 0x11;
/// Capability estese.
pub const EXT_AER: u16 = 0x0001;
pub const EXT_VC: u16 = 0x0002;
pub const EXT_SERIAL: u16 = 0x0003;
pub const EXT_VENDOR: u16 = 0x000B;
pub const EXT_ACS: u16 = 0x000D;
pub const EXT_ARI: u16 = 0x000E;
pub const EXT_ATS: u16 = 0x000F;
pub const EXT_SRIOV: u16 = 0x0010;
pub const EXT_PASID: u16 = 0x001B;
pub const EXT_DPC: u16 = 0x001D;
pub const EXT_L1SS: u16 = 0x001E;
pub const EXT_PTM: u16 = 0x001F;
pub const EXT_DLF: u16 = 0x0025;
pub const EXT_PL16: u16 = 0x0026;
pub const EXT_PL32: u16 = 0x002A;
pub const EXT_DOE: u16 = 0x002E;
pub const EXT_PL64: u16 = 0x0031;
pub const EXT_IDE: u16 = 0x0030;

/// Passi massimi: (256 - 64) / 4 voci classiche, (4096 - 256) / 4 voci estese.
const MAX_LEGACY: usize = 48;
const MAX_EXT: usize = 960;

/// Chiama `f(id, scostamento)` per ogni capability classica.
pub fn each(c: &mut impl Config, d: Bdf, mut f: impl FnMut(u8, u16)) {
    if c.read16(d, reg::STATUS) & reg::STATUS_CAPS == 0 {
        return;
    }
    let mut p = c.read8(d, reg::CAP_PTR) as u16 & 0xFC;
    for _ in 0..MAX_LEGACY {
        if p < 0x40 {
            return;
        }
        let h = c.read16(d, p);
        f(h as u8, p);
        p = (h >> 8) & 0xFC;
    }
}

/// Chiama `f(id, versione, scostamento)` per ogni capability estesa.
pub fn each_ext(c: &mut impl Config, d: Bdf, mut f: impl FnMut(u16, u8, u16)) {
    if !c.extended() {
        return;
    }
    let mut p = 0x100u16;
    for _ in 0..MAX_EXT {
        let h = c.read32(d, p);
        if h == 0 || h == u32::MAX {
            return;
        }
        f(h as u16, (h >> 16) as u8 & 0xF, p);
        let next = (h >> 20) as u16 & 0xFFC;
        if next < 0x100 {
            return;
        }
        p = next;
    }
}

pub fn find(c: &mut impl Config, d: Bdf, id: u8) -> Option<u16> {
    let mut r = None;
    each(c, d, |i, p| {
        if i == id && r.is_none() {
            r = Some(p)
        }
    });
    r
}

pub fn find_ext(c: &mut impl Config, d: Bdf, id: u16) -> Option<u16> {
    let mut r = None;
    each_ext(c, d, |i, _, p| {
        if i == id && r.is_none() {
            r = Some(p)
        }
    });
    r
}

/// Le capability che il sistema usa, con il loro scostamento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub pm: Option<u16>,
    pub msi: Option<u16>,
    pub msix: Option<u16>,
    pub express: Option<u16>,
    pub aer: Option<u16>,
    pub acs: Option<u16>,
    pub ats: Option<u16>,
    pub pasid: Option<u16>,
    pub dpc: Option<u16>,
    /// Physical Layer 16/32/64 GT/s presenti: il collegamento supporta Gen 4/5/6.
    pub pl16: bool,
    pub pl32: bool,
    pub pl64: bool,
    pub ide: bool,
    /// Ponte di un controller Thunderbolt (capability del produttore 0x1234, solo Intel).
    pub thunderbolt: bool,
}

impl Caps {
    pub fn read(c: &mut impl Config, d: Bdf) -> Self {
        let mut k = Caps::default();
        each(c, d, |id, p| {
            let slot = match id {
                PM => &mut k.pm,
                MSI => &mut k.msi,
                MSIX => &mut k.msix,
                EXPRESS => &mut k.express,
                _ => return,
            };
            slot.get_or_insert(p);
        });
        let mut own = None;
        each_ext(c, d, |id, _, p| match id {
            EXT_VENDOR => drop(own.get_or_insert(p)),
            EXT_AER => drop(k.aer.get_or_insert(p)),
            EXT_ACS => drop(k.acs.get_or_insert(p)),
            EXT_ATS => drop(k.ats.get_or_insert(p)),
            EXT_PASID => drop(k.pasid.get_or_insert(p)),
            EXT_DPC => drop(k.dpc.get_or_insert(p)),
            EXT_PL16 => k.pl16 = true,
            EXT_PL32 => k.pl32 = true,
            EXT_PL64 => k.pl64 = true,
            EXT_IDE => k.ide = true,
            _ => {}
        });
        k.thunderbolt = c.read16(d, reg::VENDOR) == 0x8086 && own.is_some_and(|p| c.read16(d, p + 4) == 0x1234);
        k
    }

    /// Nomi brevi delle capability presenti, per il log.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        let all = [
            (self.express.is_some(), "pcie"),
            (self.pm.is_some(), "pm"),
            (self.msi.is_some(), "msi"),
            (self.msix.is_some(), "msi-x"),
            (self.aer.is_some(), "aer"),
            (self.acs.is_some(), "acs"),
            (self.ats.is_some(), "ats"),
            (self.pasid.is_some(), "pasid"),
            (self.dpc.is_some(), "dpc"),
            (self.ide, "ide"),
        ];
        all.into_iter().filter(|x| x.0).map(|x| x.1)
    }
}


/// ACS (Access Control Services): una porta con ACS e i bit giusti accesi non lascia che due
/// dispositivi sotto di lei si parlino direttamente (peer-to-peer) senza passare dall'IOMMU.
pub mod acs {
    pub const SOURCE_VALIDATION: u16 = 1 << 0;
    pub const TRANSLATION_BLOCKING: u16 = 1 << 1;
    pub const P2P_REQUEST_REDIRECT: u16 = 1 << 2;
    pub const P2P_COMPLETION_REDIRECT: u16 = 1 << 3;
    pub const UPSTREAM_FORWARDING: u16 = 1 << 4;
    /// Bit che isolano i dispositivi: accesi solo se la porta li dichiara (registro capability a +4).
    pub fn isolation(cap: u16) -> u16 {
        cap & (SOURCE_VALIDATION | TRANSLATION_BLOCKING | P2P_REQUEST_REDIRECT | P2P_COMPLETION_REDIRECT | UPSTREAM_FORWARDING)
    }
}

/// AER: registri di stato degli errori (non correggibili a +4, correggibili a +0x10).
pub mod aer {
    pub const UNCOR_STATUS: u16 = 0x04;
    pub const UNCOR_MASK: u16 = 0x08;
    pub const COR_STATUS: u16 = 0x10;
    /// Nomi dei bit non correggibili più comuni, per il log.
    pub fn uncorrectable(bits: u32) -> impl Iterator<Item = &'static str> {
        const N: [(u32, &str); 8] = [
            (1 << 4, "protocollo del collegamento"),
            (1 << 5, "discesa a sorpresa"),
            (1 << 12, "TLP avvelenato"),
            (1 << 14, "completamento scaduto"),
            (1 << 15, "completamento abortito"),
            (1 << 16, "completamento inatteso"),
            (1 << 18, "TLP malformato"),
            (1 << 20, "richiesta non supportata"),
        ];
        N.into_iter().filter(move |x| bits & x.0 != 0).map(|x| x.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;

    fn dev() -> (Fake, Bdf) {
        let mut f = Fake::new();
        let d = Bdf::new(1, 0, 0);
        f.add(d, 0x1234, 0x11E8, 0x00_FF_00, 0);
        f.set16(d, reg::STATUS, reg::STATUS_CAPS);
        f.fns.get_mut(&d).unwrap()[0x34] = 0x40;
        // PM a 0x40 -> PCIe a 0x50 -> MSI-X a 0x90 -> fine.
        f.set16(d, 0x40, 0x5000 | PM as u16);
        f.set16(d, 0x50, 0x9000 | EXPRESS as u16);
        f.set16(d, 0x90, MSIX as u16);
        // Estese: AER a 0x100 -> ACS a 0x140 -> PL 32 GT/s a 0x200 -> fine.
        f.set32(d, 0x100, 0x140 << 20 | 1 << 16 | EXT_AER as u32);
        f.set32(d, 0x140, 0x200 << 20 | 1 << 16 | EXT_ACS as u32);
        f.set32(d, 0x200, 1 << 16 | EXT_PL32 as u32);
        (f, d)
    }

    #[test]
    fn liste_classica_ed_estesa() {
        let (mut f, d) = dev();
        let k = Caps::read(&mut f, d);
        assert_eq!((k.pm, k.express, k.msix, k.msi), (Some(0x40), Some(0x50), Some(0x90), None));
        assert_eq!((k.aer, k.acs), (Some(0x100), Some(0x140)));
        assert!(k.pl32 && !k.pl64);
        assert_eq!(k.names().collect::<Vec<_>>(), ["pcie", "pm", "msi-x", "aer", "acs"]);
    }

    #[test]
    fn senza_ecam_niente_estese() {
        let (mut f, d) = dev();
        f.ext = false;
        let k = Caps::read(&mut f, d);
        assert!(k.express.is_some() && k.aer.is_none() && k.acs.is_none());
    }

    #[test]
    fn liste_cicliche_finiscono() {
        let (mut f, d) = dev();
        f.set16(d, 0x90, 0x4000 | MSIX as u16); // torna a PM
        f.set32(d, 0x200, 0x100 << 20 | EXT_PL32 as u32); // torna ad AER
        let (mut a, mut b) = (0, 0);
        each(&mut f, d, |_, _| a += 1);
        each_ext(&mut f, d, |_, _, _| b += 1);
        assert_eq!((a, b), (MAX_LEGACY, MAX_EXT));
        // Puntatore sotto 0x40 o funzione senza lista: nulla.
        f.set16(d, reg::STATUS, 0);
        assert_eq!(find(&mut f, d, PM), None);
    }

    #[test]
    fn acs_e_aer() {
        assert_eq!(acs::isolation(0xFF), 0x1F);
        let v: Vec<_> = aer::uncorrectable(1 << 5 | 1 << 20).collect();
        assert_eq!(v, ["discesa a sorpresa", "richiesta non supportata"]);
    }
}
