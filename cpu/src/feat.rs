//! Istruzioni ed estensioni che la CPU dichiara. x86: le stesse parole e bit di Linux (CPUID),
//! con le dipendenze di `cpuid-deps.c`; ARM64: le hwcap di Linux dai registri ID.
//!
//! Regola: un'istruzione si usa solo se il bit è acceso **e** il sistema l'ha abilitata (es. AVX
//! richiede XCR0 con lo stato YMM: `X86::with_xcr0`). Lo stesso vale per migrare un lavoro: va
//! solo su core che hanno tutte le estensioni che usa (`fed`).

use crate::catalog_gen as g;

const W: usize = g::X86_NCAPINTS;

/// Funzioni x86 nelle parole di Linux (`X86_FEATURE_*` = parola*32 + bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct X86(pub [u32; W]);

/// Massimi delle foglie di CPUID per gamma (base, estesa, Centaur 0xC000_0000, Transmeta 0x8086_0000).
fn in_range(leaf: u32, max: &[u32; 4]) -> bool {
    match leaf >> 16 {
        0x0000 => leaf <= max[0],
        0x8000 => leaf <= max[1] && max[1] >= 0x8000_0000,
        0xC000 => leaf <= max[2] && max[2] >= 0xC000_0000 && max[2] < 0xC000_0100,
        0x8086 => leaf <= max[3] && max[3] >= 0x8086_0000 && max[3] < 0x8086_0100,
        _ => false,
    }
}

impl X86 {
    /// Legge le parole di Linux con `cpuid(foglia, sotto-foglia) -> [eax, ebx, ecx, edx]`.
    /// Il kernel passa la vera istruzione; i test passano tabelle registrate da CPU vere.
    pub fn from_cpuid(cpuid: &mut dyn FnMut(u32, u32) -> [u32; 4]) -> X86 {
        let max = [cpuid(0, 0)[0], cpuid(0x8000_0000, 0)[0], cpuid(0xC000_0000, 0)[0], cpuid(0x8086_0000, 0)[0]];
        let mut f = X86::default();
        for &(w, leaf, sub, reg) in g::X86_WORDS {
            if in_range(leaf, &max) {
                f.0[w as usize] = cpuid(leaf, sub as u32)[reg as usize];
            }
        }
        // Le foglie 7.0 e 0xD.1 contano solo se esiste la foglia 7 (sotto-foglie): già nel massimo.
        for &(leaf, sub, reg, bit, w, b) in g::X86_SCATTERED {
            if in_range(leaf, &max) && cpuid(leaf, sub as u32)[reg as usize] & (1 << bit) != 0 {
                f.0[w as usize] |= 1 << b;
            }
        }
        f.fix_deps();
        f
    }

    /// Come Linux: una funzione senza quella da cui dipende è spenta (es. AVX2 senza AVX).
    pub fn fix_deps(&mut self) {
        loop {
            let mut changed = false;
            for &((aw, ab), (bw, bb)) in g::X86_DEPS {
                if self.bit(aw, ab) && !self.bit(bw, bb) {
                    self.0[aw as usize] &= !(1 << ab);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Spegne ciò che il sistema non ha abilitato in XCR0: SSE (bit 1), AVX (2), AVX-512 (5-7), AMX (17-18).
    pub fn with_xcr0(mut self, xcr0: u64) -> X86 {
        let off = |s: &mut X86, pre: &[&str]| {
            for &(w, b, n, _) in g::X86_FEATURES {
                if pre.iter().any(|p| n.starts_with(p)) {
                    s.0[w as usize] &= !(1 << b);
                }
            }
        };
        if xcr0 & 0b110 != 0b110 {
            off(&mut self, &["avx", "fma", "f16c", "vaes", "vpclmulqdq", "xop", "amx"]);
        }
        if xcr0 & 0xE0 != 0xE0 {
            off(&mut self, &["avx512", "avx10", "amx"]);
        }
        if xcr0 & (3 << 17) != 3 << 17 {
            off(&mut self, &["amx"]);
        }
        self.fix_deps();
        self
    }

    pub fn bit(&self, w: u8, b: u8) -> bool {
        self.0.get(w as usize).is_some_and(|x| x & (1 << b) != 0)
    }

    /// Per nome di Linux ("avx2", "sse4_2", "pni" = SSE3, "lahf_lm", "abm" = LZCNT...).
    pub fn has(&self, name: &str) -> bool {
        g::X86_FEATURES.iter().any(|&(w, b, n, _)| n == name && self.bit(w, b))
    }

    /// Nomi accesi, come in /proc/cpuinfo (solo le voci visibili).
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        g::X86_FEATURES.iter().filter(move |&&(w, b, _, vis)| vis && self.bit(w, b)).map(|f| f.2)
    }

    pub fn count(&self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }

    /// Livello psABI x86-64 (1..=4); 0 se manca anche la base (CPU a 32 bit).
    pub fn level(&self) -> u8 {
        let all = |n: &[&str]| n.iter().all(|x| self.has(x));
        if !all(&["lm", "cmov", "cx8", "fpu", "fxsr", "mmx", "sse", "sse2"]) {
            return 0;
        }
        if !all(&["cx16", "lahf_lm", "popcnt", "pni", "sse4_1", "sse4_2", "ssse3"]) {
            return 1;
        }
        if !all(&["avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe", "xsave"]) {
            return 2;
        }
        if !all(&["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"]) {
            return 3;
        }
        4
    }

    /// Insieme comune a due CPU (per un lavoro che deve poter girare su entrambe).
    pub fn and(&self, o: &X86) -> X86 {
        let mut r = *self;
        for (a, b) in r.0.iter_mut().zip(o.0.iter()) {
            *a &= b;
        }
        r
    }

    /// Tutte le funzioni di `need` sono qui.
    pub fn covers(&self, need: &X86) -> bool {
        self.0.iter().zip(need.0.iter()).all(|(a, b)| a & b == *b)
    }
}

/// Hwcap di ARM64 (indice in `ARM64_HWCAPS`), un bit per voce.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Arm64(pub u128);

/// Valori dei registri ID nell'ordine di `ARM64_IDREGS`.
pub type Arm64Regs = [u64; g::ARM64_IDREGS.len()];

impl Arm64 {
    pub fn from_regs(r: &Arm64Regs) -> Arm64 {
        let mut f = 0u128;
        for (i, &(reg, lsb, width, signed, min, _, compat)) in g::ARM64_HWCAPS.iter().enumerate() {
            if compat || i >= 128 {
                continue;
            }
            let raw = (r[reg as usize] >> lsb) & ((1u64 << width) - 1);
            let ok = if signed {
                // Campo con segno a 4 bit: 0xF = -1 = assente.
                let v = ((raw as i64) << (64 - width)) >> (64 - width);
                v >= min as i64
            } else {
                raw >= min as u64
            };
            if ok {
                f |= 1 << i;
            }
        }
        let mut a = Arm64(f);
        // Le estensioni SVE e SME contano solo se SVE o SME ci sono (come has_sve_feature in Linux).
        for (i, h) in g::ARM64_HWCAPS.iter().enumerate() {
            let n = h.5;
            if (n.starts_with("sve") && n != "sve" && !a.has("sve")) || (n.starts_with("sme") && n != "sme" && !a.has("sme")) {
                a.0 &= !(1 << i);
            }
        }
        a
    }

    pub fn has(&self, name: &str) -> bool {
        g::ARM64_HWCAPS.iter().enumerate().any(|(i, h)| h.5 == name && self.0 & (1 << i) != 0)
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        g::ARM64_HWCAPS.iter().enumerate().filter(move |(i, _)| self.0 & (1 << i) != 0).map(|(_, h)| h.5)
    }

    pub fn count(&self) -> u32 {
        self.0.count_ones()
    }

    /// Livello ARMv8/ARMv9 approssimato dalle estensioni obbligatorie: 80 = v8.0, 81, 82..., 90 = v9.0.
    pub fn level(&self) -> u8 {
        let all = |n: &[&str]| n.iter().all(|x| self.has(x));
        if !all(&["fp", "asimd"]) {
            return 0;
        }
        let mut l = 80;
        if all(&["atomics", "asimdrdm", "crc32"]) {
            l = 81;
        }
        if l == 81 && all(&["dcpop"]) {
            l = 82;
        }
        if l == 82 && all(&["jscvt", "fcma", "lrcpc"]) {
            l = 83;
        }
        if l == 83 && all(&["dit", "flagm", "ilrcpc"]) {
            l = 84;
        }
        if l == 84 && all(&["sb", "frint", "dcpodp"]) {
            l = 85;
        }
        if l >= 85 && all(&["sve2"]) {
            l = 90;
        }
        l
    }
}

/// Impronta di un insieme di funzioni (FNV-1a a 32 bit): due pacchetti con la stessa impronta hanno
/// le stesse istruzioni e un lavoro può passare dall'uno all'altro senza controllare altro.
pub fn fingerprint(words: &[u32]) -> u32 {
    let mut h = 0x811C_9DC5u32;
    for w in words {
        for b in w.to_le_bytes() {
            h = (h ^ b as u32).wrapping_mul(0x0100_0193);
        }
    }
    h
}
