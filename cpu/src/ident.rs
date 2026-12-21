//! Chi è la CPU: produttore, famiglia, modello, nome, classe del core. Solo decodifica di registri.
//!
//! Il kernel legge i registri (x86: CPUID foglie 0, 1, 0x1A e 0x80000002..4; ARM: MIDR;
//! PowerPC: PVR; LoongArch: PRID da CPUCFG 0; RISC-V: mvendorid/marchid via SBI; MIPS: PRID).

use crate::catalog;
use crate::Isa;

/// Classe del core nelle CPU ibride (Intel Core+Atom, Arm big.LITTLE/DynamIQ, Apple P/E).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Performance,
    Efficiency,
    /// CPU non ibrida o classe non dichiarata.
    Uniform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub isa: Isa,
    pub vendor: &'static str,
    /// x86: famiglia, modello, revisione (con i campi estesi). ARM: produttore, parte, variante<<4|revisione.
    /// PowerPC: PVR alto, PVR basso. LoongArch/MIPS: PRID. RISC-V: mvendorid, marchid.
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    /// Nome del modello o del core dal catalogo ("" se sconosciuto: si mostra la firma).
    pub name: &'static str,
    /// Note dal catalogo (nomi in codice, piattaforme, chip Apple).
    pub note: &'static str,
    /// Generazione Zen per AMD e Hygon (0 = non Zen o sconosciuta).
    pub zen: u8,
    pub class: Class,
    /// Capacità relativa del core (1024 = il più veloce della macchina), come `capacity-dmips-mhz`.
    /// È una stima finché il device tree o la misura non la danno. **da verificare** per ogni CPU.
    pub capacity: u16,
}

const UNKNOWN: &str = "sconosciuto";

/// Firma x86 dalla foglia 1 (eax): (famiglia, modello, revisione), con i campi estesi.
pub fn x86_signature(eax: u32) -> (u32, u32, u32) {
    let step = eax & 0xF;
    let (bm, bf) = ((eax >> 4) & 0xF, (eax >> 8) & 0xF);
    let family = if bf == 0xF { bf + ((eax >> 20) & 0xFF) } else { bf };
    let model = if bf == 0x6 || bf == 0xF { ((eax >> 16) & 0xF) << 4 | bm } else { bm };
    (family, model, step)
}

/// x86. `vendor` = foglia 0 (ebx, edx, ecx); `eax1` = foglia 1 eax; `hybrid` = foglia 0x1A eax
/// (0 se la foglia manca o la CPU non è ibrida). `long` = la CPU ha il modo a 64 bit.
pub fn x86(vendor: [u32; 3], eax1: u32, hybrid: u32, long: bool) -> Identity {
    let mut s = [0u8; 12];
    for (i, r) in vendor.iter().enumerate() {
        s[i * 4..i * 4 + 4].copy_from_slice(&r.to_le_bytes());
    }
    let v = catalog::x86_vendor(&s).unwrap_or(UNKNOWN);
    let (family, model, stepping) = x86_signature(eax1);
    let (mut name, mut note) = ("", "");
    let mut zen = 0;
    match v {
        "Intel" => {
            if let Some((n, d)) = catalog::intel_model(family, model) {
                (name, note) = (n, d);
            }
        }
        "AMD" | "Hygon" => zen = catalog::amd_zen(family, model).unwrap_or(0),
        _ => {}
    }
    // Foglia 0x1A, eax[31:24]: 0x20 = core Atom (efficienza), 0x40 = core Core (prestazioni).
    let class = match hybrid >> 24 {
        0x20 => Class::Efficiency,
        0x40 => Class::Performance,
        _ => Class::Uniform,
    };
    Identity { isa: if long { Isa::X86_64 } else { Isa::X86 }, vendor: v, family, model, stepping, name, note, zen, class, capacity: cap(class) }
}

fn cap(c: Class) -> u16 {
    match c {
        // Rapporto tipico core piccolo / grande a pari clock (Cortex-A55 su A78, Gracemont su Golden
        // Cove): circa 0,4-0,6. **da verificare**: il device tree o la calibrazione lo correggono.
        Class::Efficiency => 512,
        _ => 1024,
    }
}

/// Core Arm piccoli (in ordine, per l'efficienza): Cortex-A5/A7/A32/A34/A35/A53/A55/A510/A520.
const ARM_LITTLE: [u16; 10] = [0xC05, 0xC07, 0xD01, 0xD02, 0xD04, 0xD03, 0xD05, 0xD46, 0xD80, 0xD88];

/// ARM a 32 o 64 bit da MIDR (MIDR_EL1 su ARM64, CP15 c0 su ARMv7).
pub fn arm(midr: u32, bits64: bool) -> Identity {
    let imp = (midr >> 24) as u8;
    let part = ((midr >> 4) & 0xFFF) as u16;
    let vendor = catalog::arm_implementer(imp).unwrap_or(UNKNOWN);
    let name = catalog::arm_part(imp, part).unwrap_or("");
    let mut note = "";
    let class = match imp {
        0x41 if ARM_LITTLE.contains(&part) => Class::Efficiency,
        0x41 => Class::Performance,
        0x61 => match catalog::apple_part(part) {
            Some((_, chip, k)) => {
                note = chip;
                match k {
                    'E' => Class::Efficiency,
                    'P' => Class::Performance,
                    _ => Class::Uniform,
                }
            }
            None => Class::Uniform,
        },
        // Qualcomm Kryo: "SILVER" = core piccolo, "GOLD" = grande (nomi di Linux).
        0x51 if name.contains("SILVER") => Class::Efficiency,
        0x51 if name.contains("GOLD") => Class::Performance,
        _ => Class::Uniform,
    };
    Identity {
        isa: if bits64 { Isa::Arm64 } else { Isa::Arm32 },
        vendor,
        family: imp as u32,
        model: part as u32,
        stepping: (midr >> 16 & 0xF0) | (midr & 0xF),
        name,
        note,
        zen: 0,
        class,
        capacity: cap(class),
    }
}

pub fn ppc(pvr: u32, bits64: bool) -> Identity {
    let name = catalog::ppc(pvr).unwrap_or("");
    let vendor = if name.starts_with("POWER") || name.starts_with("PPC970") || name.starts_with("Cell") { "IBM" } else if name.starts_with('e') || name.contains("MPC") { "NXP/Freescale" } else { "PowerPC" };
    Identity { isa: if bits64 { Isa::Ppc64 } else { Isa::Ppc32 }, vendor, family: pvr >> 16, model: pvr & 0xFFFF, stepping: 0, name, note: "", zen: 0, class: Class::Uniform, capacity: 1024 }
}

/// LoongArch (Loongson 3A5000/3A6000/3C5000...): PRID da CPUCFG word 0.
pub fn loongarch(prid: u32) -> Identity {
    let (comp, series) = catalog::loongarch(prid);
    let (name, note) = series.unwrap_or(("", ""));
    Identity { isa: Isa::LoongArch64, vendor: comp.map(|_| "Loongson").unwrap_or(UNKNOWN), family: prid >> 16, model: prid & 0xFFFF, stepping: prid & 0xFF, name, note, zen: 0, class: Class::Uniform, capacity: 1024 }
}

pub fn mips(prid: u32) -> Identity {
    let (comp, imp) = catalog::mips(prid);
    Identity { isa: Isa::Mips64, vendor: comp.unwrap_or(UNKNOWN), family: prid >> 16, model: (prid >> 8) & 0xFF, stepping: prid & 0xFF, name: imp.unwrap_or(""), note: "", zen: 0, class: Class::Uniform, capacity: 1024 }
}

/// RISC-V (SiFive, T-Head/Alibaba, Andes, Microchip, MIPS...): mvendorid e marchid dall'SBI.
pub fn riscv(mvendorid: u32, marchid: u64, bits64: bool) -> Identity {
    let vendor = catalog::riscv_vendor(mvendorid).unwrap_or(UNKNOWN);
    Identity { isa: if bits64 { Isa::RiscV64 } else { Isa::RiscV32 }, vendor, family: mvendorid, model: marchid as u32, stepping: 0, name: "", note: "", zen: 0, class: Class::Uniform, capacity: 1024 }
}

/// Nome del processore che x86 dichiara (foglie 0x80000002..4), senza spazi ai bordi.
pub fn x86_brand(regs: &[[u32; 4]; 3], out: &mut [u8; 48]) -> usize {
    for (i, r) in regs.iter().enumerate() {
        for (j, v) in r.iter().enumerate() {
            out[i * 16 + j * 4..i * 16 + j * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let end = out.iter().position(|&b| b == 0).unwrap_or(48);
    let start = out[..end].iter().position(|&b| b != b' ').unwrap_or(end);
    out.copy_within(start..end, 0);
    let mut n = end - start;
    while n > 0 && out[n - 1] == b' ' {
        n -= 1;
    }
    n
}
