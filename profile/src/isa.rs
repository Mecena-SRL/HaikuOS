//! Vocabolario delle istruzioni: quali estensioni dichiara la CPU, a quale livello
//! di compatibilità appartiene, e chi è (famiglia e modello). Solo decodifica dei registri:
//! il kernel li legge (CPUID su x86-64, registri ID su ARM64) e li passa qui.
//!
//! Regola: una funzione si usa solo se il suo bit è acceso. Le istruzioni base di x86-64
//! (livello v1) girano su ogni CPU a 64 bit dal 2003; i livelli successivi si aggiungono.

/// Insieme di estensioni, un bit per voce.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Features(pub u64);

macro_rules! features {
    ($($name:ident = $bit:expr, $label:expr;)*) => {
        impl Features {
            $(pub const $name: Features = Features(1 << $bit);)*
            const NAMES: &'static [(u64, &'static str)] = &[$((1 << $bit, $label)),*];
        }
    };
}

features! {
    // x86-64
    SSE2 = 0, "sse2";
    SSE3 = 1, "sse3";
    SSSE3 = 2, "ssse3";
    SSE41 = 3, "sse4.1";
    SSE42 = 4, "sse4.2";
    POPCNT = 5, "popcnt";
    CX16 = 6, "cx16";
    LAHF = 7, "lahf";
    AVX = 8, "avx";
    AVX2 = 9, "avx2";
    BMI1 = 10, "bmi1";
    BMI2 = 11, "bmi2";
    F16C = 12, "f16c";
    FMA = 13, "fma";
    LZCNT = 14, "lzcnt";
    MOVBE = 15, "movbe";
    XSAVE = 16, "xsave";
    OSXSAVE = 17, "osxsave";
    AVX512F = 18, "avx512f";
    AVX512BW = 19, "avx512bw";
    AVX512CD = 20, "avx512cd";
    AVX512DQ = 21, "avx512dq";
    AVX512VL = 22, "avx512vl";
    ERMS = 23, "erms";
    FSRM = 24, "fsrm";
    AES = 25, "aes";
    SHA = 26, "sha";
    RDRAND = 27, "rdrand";
    // ARM64
    ASIMD = 40, "asimd";
    SVE = 41, "sve";
    LSE = 42, "lse";
    ARM_AES = 43, "aes";
    ARM_SHA2 = 44, "sha2";
    CRC32 = 45, "crc32";
    DOTPROD = 46, "dotprod";
    FP = 47, "fp";
}

impl Features {
    pub const fn has(self, f: Features) -> bool {
        self.0 & f.0 == f.0
    }

    pub const fn with(self, f: Features) -> Features {
        Features(self.0 | f.0)
    }

    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Features::NAMES.iter().filter(move |(b, _)| self.0 & b != 0).map(|(_, n)| *n)
    }
}

/// Registri CPUID che servono (x86-64). Zero dove la foglia non esiste.
#[derive(Clone, Copy, Debug, Default)]
pub struct X86Regs {
    pub l1_ecx: u32,
    pub l1_edx: u32,
    pub l7_ebx: u32,
    pub l7_edx: u32,
    pub ext1_ecx: u32,
}

/// Estensioni x86-64 dai registri CPUID.
pub fn x86(r: X86Regs) -> Features {
    let table: [(u32, u32, Features); 28] = [
        (r.l1_edx, 26, Features::SSE2),
        (r.l1_ecx, 0, Features::SSE3),
        (r.l1_ecx, 9, Features::SSSE3),
        (r.l1_ecx, 12, Features::FMA),
        (r.l1_ecx, 13, Features::CX16),
        (r.l1_ecx, 19, Features::SSE41),
        (r.l1_ecx, 20, Features::SSE42),
        (r.l1_ecx, 22, Features::MOVBE),
        (r.l1_ecx, 23, Features::POPCNT),
        (r.l1_ecx, 25, Features::AES),
        (r.l1_ecx, 26, Features::XSAVE),
        (r.l1_ecx, 27, Features::OSXSAVE),
        (r.l1_ecx, 28, Features::AVX),
        (r.l1_ecx, 29, Features::F16C),
        (r.l1_ecx, 30, Features::RDRAND),
        (r.l7_ebx, 3, Features::BMI1),
        (r.l7_ebx, 5, Features::AVX2),
        (r.l7_ebx, 8, Features::BMI2),
        (r.l7_ebx, 9, Features::ERMS),
        (r.l7_ebx, 16, Features::AVX512F),
        (r.l7_ebx, 17, Features::AVX512DQ),
        (r.l7_ebx, 28, Features::AVX512CD),
        (r.l7_ebx, 29, Features::SHA),
        (r.l7_ebx, 30, Features::AVX512BW),
        (r.l7_ebx, 31, Features::AVX512VL),
        (r.l7_edx, 4, Features::FSRM),
        (r.ext1_ecx, 0, Features::LAHF),
        (r.ext1_ecx, 5, Features::LZCNT),
    ];
    let mut f = Features(0);
    for (reg, bit, feat) in table {
        if reg & (1 << bit) != 0 {
            f = f.with(feat);
        }
    }
    f
}

/// Livelli di compatibilità x86-64 (psABI): ogni livello contiene il precedente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Nessun livello: manca anche la base (non dovrebbe accadere su x86-64).
    None,
    /// Base x86-64 (2003): SSE2.
    V1,
    /// Circa 2009 (Nehalem): SSE3, SSSE3, SSE4.1/4.2, POPCNT, CX16, LAHF.
    V2,
    /// Circa 2013 (Haswell): AVX, AVX2, BMI1/2, F16C, FMA, LZCNT, MOVBE, OSXSAVE.
    V3,
    /// AVX-512 (F, BW, CD, DQ, VL).
    V4,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::None => "nessuno",
            Level::V1 => "x86-64-v1",
            Level::V2 => "x86-64-v2",
            Level::V3 => "x86-64-v3",
            Level::V4 => "x86-64-v4",
        }
    }
}

const V1: u64 = Features::SSE2.0;
const V2: u64 = V1 | Features::SSE3.0 | Features::SSSE3.0 | Features::SSE41.0 | Features::SSE42.0 | Features::POPCNT.0 | Features::CX16.0 | Features::LAHF.0;
const V3: u64 = V2
    | Features::AVX.0
    | Features::AVX2.0
    | Features::BMI1.0
    | Features::BMI2.0
    | Features::F16C.0
    | Features::FMA.0
    | Features::LZCNT.0
    | Features::MOVBE.0
    | Features::OSXSAVE.0;
const V4: u64 = V3 | Features::AVX512F.0 | Features::AVX512BW.0 | Features::AVX512CD.0 | Features::AVX512DQ.0 | Features::AVX512VL.0;

/// Livello più alto interamente coperto. `OSXSAVE` è acceso solo se il sistema ha abilitato
/// XSAVE: prima di abilitarlo, una CPU v3 risulta v2.
pub fn x86_level(f: Features) -> Level {
    let all = |m: u64| f.0 & m == m;
    if all(V4) {
        Level::V4
    } else if all(V3) {
        Level::V3
    } else if all(V2) {
        Level::V2
    } else if all(V1) {
        Level::V1
    } else {
        Level::None
    }
}

/// Firma della CPU dalla foglia 1, eax: (famiglia, modello, revisione), con i campi estesi.
pub fn x86_signature(eax: u32) -> (u32, u32, u32) {
    let stepping = eax & 0xF;
    let base_model = (eax >> 4) & 0xF;
    let base_family = (eax >> 8) & 0xF;
    let family = if base_family == 0xF { base_family + ((eax >> 20) & 0xFF) } else { base_family };
    let model = if base_family == 0x6 || base_family == 0xF { ((eax >> 16) & 0xF) << 4 | base_model } else { base_model };
    (family, model, stepping)
}

/// Estensioni ARM64 dai registri ID_AA64ISAR0_EL1 e ID_AA64PFR0_EL1.
pub fn arm64(isar0: u64, pfr0: u64) -> Features {
    let field = |r: u64, lsb: u32| (r >> lsb) & 0xF;
    let mut f = Features(0);
    // PFR0: FP [19:16] e AdvSIMD [23:20]: 0xF = assente. SVE [35:32]: 0 = assente.
    if field(pfr0, 16) != 0xF {
        f = f.with(Features::FP);
    }
    if field(pfr0, 20) != 0xF {
        f = f.with(Features::ASIMD);
    }
    if field(pfr0, 32) != 0 {
        f = f.with(Features::SVE);
    }
    // ISAR0: AES [7:4], SHA2 [15:12], CRC32 [19:16], Atomic [23:20] (2 = LSE), DP [47:44].
    let pairs = [(4, 1, Features::ARM_AES), (12, 1, Features::ARM_SHA2), (16, 1, Features::CRC32), (20, 2, Features::LSE), (44, 1, Features::DOTPROD)];
    for (lsb, min, feat) in pairs {
        if field(isar0, lsb) >= min {
            f = f.with(feat);
        }
    }
    f
}

/// Identità di un core ARM64 da MIDR_EL1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmCore {
    pub implementer: u8,
    pub part: u16,
    pub variant: u8,
    pub revision: u8,
}

pub fn arm64_midr(midr: u64) -> ArmCore {
    ArmCore {
        implementer: (midr >> 24) as u8,
        variant: ((midr >> 20) & 0xF) as u8,
        part: ((midr >> 4) & 0xFFF) as u16,
        revision: (midr & 0xF) as u8,
    }
}

/// Nome del produttore e del core, solo per il log (tabella parziale: il resto è "sconosciuto").
pub fn arm64_name(c: ArmCore) -> (&'static str, &'static str) {
    let vendor = match c.implementer {
        0x41 => "Arm",
        0x42 => "Broadcom",
        0x48 => "HiSilicon",
        0x4E => "NVIDIA",
        0x51 => "Qualcomm",
        0x61 => "Apple",
        0xC0 => "Ampere",
        _ => "sconosciuto",
    };
    let part = match (c.implementer, c.part) {
        (0x41, 0xD03) => "Cortex-A53",
        (0x41, 0xD07) => "Cortex-A57",
        (0x41, 0xD08) => "Cortex-A72",
        (0x41, 0xD0B) => "Cortex-A76",
        (0x41, 0xD0C) => "Neoverse-N1",
        (0x41, 0xD40) => "Neoverse-V1",
        (0x41, 0xD49) => "Neoverse-N2",
        _ => "sconosciuto",
    };
    (vendor, part)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Registri come quelli di un core Haswell/Skylake (v3) dopo l'abilitazione di XSAVE.
    fn v3_regs() -> X86Regs {
        let l1_ecx = 1 | 1 << 9 | 1 << 12 | 1 << 13 | 1 << 19 | 1 << 20 | 1 << 22 | 1 << 23 | 1 << 26 | 1 << 27 | 1 << 28 | 1 << 29;
        X86Regs { l1_ecx, l1_edx: 1 << 26, l7_ebx: 1 << 3 | 1 << 5 | 1 << 8 | 1 << 9, l7_edx: 0, ext1_ecx: 1 | 1 << 5 }
    }

    #[test]
    fn livelli() {
        let f = x86(v3_regs());
        assert_eq!(x86_level(f), Level::V3);
        assert!(f.has(Features::AVX2) && f.has(Features::ERMS) && !f.has(Features::AVX512F));
        // Senza OSXSAVE (sistema che non ha abilitato XSAVE) la stessa CPU è v2.
        let mut r = v3_regs();
        r.l1_ecx &= !(1 << 27);
        assert_eq!(x86_level(x86(r)), Level::V2);
        // AVX-512 completo: v4.
        let mut r = v3_regs();
        r.l7_ebx |= 1 << 16 | 1 << 17 | 1 << 28 | 1 << 30 | 1 << 31;
        assert_eq!(x86_level(x86(r)), Level::V4);
        // Solo SSE2: base.
        assert_eq!(x86_level(x86(X86Regs { l1_edx: 1 << 26, ..X86Regs::default() })), Level::V1);
        assert_eq!(x86_level(Features(0)), Level::None);
        assert!(Level::V3 > Level::V2);
    }

    #[test]
    fn nomi() {
        let f = Features::SSE2.with(Features::AVX2).with(Features::ASIMD);
        assert_eq!(f.names().collect::<Vec<_>>(), ["sse2", "avx2", "asimd"]);
    }

    #[test]
    fn firma() {
        // Skylake client: 0x506E3 → famiglia 6, modello 0x5E, revisione 3.
        assert_eq!(x86_signature(0x0005_06E3), (6, 0x5E, 3));
        // Zen 4: 0xA60F12 → famiglia 0x19, modello 0x61, revisione 2.
        assert_eq!(x86_signature(0x00A6_0F12), (0x19, 0x61, 2));
        // Famiglia 5 (Pentium): niente campi estesi.
        assert_eq!(x86_signature(0x0005_0543), (5, 4, 3));
    }

    #[test]
    fn midr() {
        // Cortex-A72 r0p3: 0x410FD083.
        let c = arm64_midr(0x410F_D083);
        assert_eq!(c, ArmCore { implementer: 0x41, part: 0xD08, variant: 0, revision: 3 });
        assert_eq!(arm64_name(c), ("Arm", "Cortex-A72"));
        assert_eq!(arm64_name(arm64_midr(0x6100_0000)).0, "Apple");
    }

    #[test]
    fn arm64_id() {
        // FP e AdvSIMD presenti (0), niente SVE; AES 2 (con PMULL), SHA2 1, CRC32 1, LSE 2, DP 1.
        let isar0 = 2 << 4 | 1 << 12 | 1 << 16 | 2 << 20 | 1u64 << 44;
        let f = arm64(isar0, 0);
        for x in [Features::FP, Features::ASIMD, Features::ARM_AES, Features::ARM_SHA2, Features::CRC32, Features::LSE, Features::DOTPROD] {
            assert!(f.has(x));
        }
        assert!(!f.has(Features::SVE));
        // AdvSIMD e FP assenti (0xF), SVE presente; atomiche solo v1 (1): niente LSE.
        let f = arm64(1 << 20, 0xF << 16 | 0xF << 20 | 1 << 32);
        assert!(!f.has(Features::ASIMD) && !f.has(Features::FP) && f.has(Features::SVE) && !f.has(Features::LSE));
    }
}
