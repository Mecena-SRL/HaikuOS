//! Ricerche nel catalogo generato (`catalog_gen.rs`, da Linux e XNU). Solo letture di tabelle.

use crate::catalog_gen as g;

/// Nome del produttore x86 dalla stringa CPUID (foglia 0: ebx, edx, ecx).
pub fn x86_vendor(ident: &[u8; 12]) -> Option<&'static str> {
    let s = core::str::from_utf8(ident).ok()?;
    g::X86_VENDORS.iter().find(|(i, _)| *i == s).map(|(_, n)| match *n {
        "zhaoxin" => "Zhaoxin",
        n => n,
    })
}

/// Modello Intel (nome Linux e note) da famiglia e modello.
pub fn intel_model(family: u32, model: u32) -> Option<(&'static str, &'static str)> {
    g::INTEL_MODELS.iter().find(|m| m.0 as u32 == family && m.1 as u32 == model).map(|m| (m.2, m.3))
}

/// Generazione Zen (1..) di una CPU AMD da famiglia e modello. Hygon Dhyana (famiglia 0x18) è Zen 1.
pub fn amd_zen(family: u32, model: u32) -> Option<u8> {
    if family == 0x18 {
        return Some(1);
    }
    g::AMD_ZEN.iter().find(|z| z.0 as u32 == family && (z.1 as u32..=z.2 as u32).contains(&model)).map(|z| z.3)
}

pub fn arm_implementer(imp: u8) -> Option<&'static str> {
    g::ARM_IMPLEMENTERS.iter().find(|i| i.0 == imp).map(|i| i.1)
}

/// Nome del core ARM (MIDR). Per Apple c'è anche la tabella di XNU, che ha più parti di Linux.
pub fn arm_part(imp: u8, part: u16) -> Option<&'static str> {
    g::ARM_PARTS.iter().find(|p| p.0 == imp && p.1 == part).map(|p| p.2).or_else(|| (imp == 0x61).then(|| apple_part(part).map(|a| a.0)).flatten())
}

/// Core Apple da XNU: (nome, chip, classe 'P', 'E' o '?').
pub fn apple_part(part: u16) -> Option<(&'static str, &'static str, char)> {
    g::APPLE_PARTS.iter().find(|p| p.0 == part).map(|p| (p.1, p.2, p.3))
}

pub fn apple_family(v: u32) -> Option<&'static str> {
    g::APPLE_FAMILIES.iter().find(|f| f.0 == v).map(|f| f.1)
}

/// PowerPC: nome dal PVR.
pub fn ppc(pvr: u32) -> Option<&'static str> {
    // Vince la maschera più specifica; quelle a zero (voci generiche) solo se non c'è altro.
    g::PPC_PVR.iter().filter(|p| pvr & p.0 == p.1).max_by_key(|p| p.0.count_ones()).map(|p| p.2)
}

/// LoongArch: produttore e serie dal PRID (CPUCFG 0).
pub fn loongarch(prid: u32) -> (Option<&'static str>, Option<(&'static str, &'static str)>) {
    let comp = g::LOONGARCH_PRID.iter().find(|p| p.0 == "COMP" && prid & 0xFF_0000 == p.1).map(|p| p.2);
    let series = g::LOONGARCH_PRID.iter().find(|p| p.0 == "SERIES" && prid & 0xF000 == p.1).map(|p| (p.2, p.3));
    (comp, series)
}

pub fn mips(prid: u32) -> (Option<&'static str>, Option<&'static str>) {
    let comp = g::MIPS_PRID.iter().find(|p| p.0 == "COMP" && prid & 0xFF_0000 == p.1).map(|p| p.2);
    let imp = g::MIPS_PRID.iter().find(|p| p.0 == "IMP" && prid & 0xFF00 == p.1).map(|p| p.2);
    (comp, imp)
}

pub fn riscv_vendor(mvendorid: u32) -> Option<&'static str> {
    g::RISCV_VENDORS.iter().find(|v| v.0 == mvendorid).map(|v| v.1)
}

/// Revisione del microcode più recente nota per la firma (foglia 1, eax), se la distribuzione ne ha uno.
pub fn microcode(vendor: &str, sig: u32) -> Option<u32> {
    let t = match vendor {
        "Intel" => g::INTEL_UCODE,
        "AMD" => g::AMD_UCODE,
        _ => return None,
    };
    t.iter().filter(|u| u.0 == sig).map(|u| u.1).max()
}

/// Driver Linux di frequenza o riposo per un `compatible` del device tree (SoC ARM, RISC-V).
pub fn dt_cpu_driver(compatible: &str) -> Option<&'static str> {
    g::DT_CPU_DRIVERS.iter().find(|d| d.0 == compatible).map(|d| d.1)
}
