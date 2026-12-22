//! Descrizione dell'hardware e decodifica dei registri. Il kernel legge i registri (CPUID,
//! spazio di configurazione PCI); qui si interpretano soltanto, così tutto è testabile sull'host.

/// Architettura della CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// ARM7TDMI a 32 bit (Game Boy Advance).
    Arm32,
    Arm64,
    X86_64,
}

/// Tipo di core: veloce oppure a basso consumo (CPU ibride).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreClass {
    Performance,
    Efficiency,
}

/// Istruzioni vettoriali che la CPU dichiara. Dichiarate non vuol dire abilitate dal kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Simd(pub u16);

impl Simd {
    pub const SSE2: Simd = Simd(1 << 0);
    pub const SSE41: Simd = Simd(1 << 1);
    pub const AVX: Simd = Simd(1 << 2);
    pub const AVX2: Simd = Simd(1 << 3);
    pub const AVX512F: Simd = Simd(1 << 4);
    pub const NEON: Simd = Simd(1 << 5);

    pub const fn has(self, s: Simd) -> bool {
        self.0 & s.0 == s.0
    }

    pub const fn with(self, s: Simd) -> Simd {
        Simd(self.0 | s.0)
    }

    /// Nomi per il log, nell'ordine dei bit.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        const N: [&str; 6] = ["sse2", "sse4.1", "avx", "avx2", "avx512f", "neon"];
        (0..N.len()).filter(move |i| self.0 & (1 << i) != 0).map(|i| N[i])
    }
}

/// Una GPU trovata sul bus. Solo ciò che il bus dichiara, senza driver specifico.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Gpu {
    pub vendor: u16,
    pub device: u16,
    /// Somma delle finestre di memoria (BAR) esposte alla CPU. Non è la VRAM reale.
    pub bar_bytes: u64,
    /// Generazione PCIe (1..=6); 0 se il dispositivo non è PCIe.
    pub link_gen: u8,
    /// Numero di linee PCIe; 0 se non è PCIe.
    pub link_width: u8,
    /// Registro d'identità della scheda, se il kernel lo ha letto (NVIDIA PMC_BOOT_0); 0 altrimenti.
    pub chip: u32,
}

pub const MAX_GPU: usize = 8;

/// Ciò che il sistema sa della macchina dopo la scoperta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hw {
    pub arch: Arch,
    pub perf_cores: u16,
    pub eff_cores: u16,
    pub simd: Simd,
    /// Tutte le estensioni dichiarate (vedi `isa`).
    pub isa: crate::isa::Features,
    pub l1d_kb: u32,
    pub l2_kb: u32,
    pub l3_kb: u32,
    pub ram_mb: u32,
    gpus: [Option<Gpu>; MAX_GPU],
}

impl Hw {
    /// Macchina minima: un core veloce, niente cache note, niente GPU.
    pub const fn new(arch: Arch) -> Hw {
        Hw { arch, perf_cores: 1, eff_cores: 0, simd: Simd(0), isa: crate::isa::Features(0), l1d_kb: 0, l2_kb: 0, l3_kb: 0, ram_mb: 0, gpus: [None; MAX_GPU] }
    }

    /// Profilo precalcolato del Game Boy Advance: hardware unico, niente da scoprire.
    pub const fn gba() -> Hw {
        let mut h = Hw::new(Arch::Arm32);
        h.ram_mb = 0; // 288 KB: meno di 1 MB
        h
    }

    /// Aggiunge una GPU; `false` se la tabella è piena.
    pub fn add_gpu(&mut self, g: Gpu) -> bool {
        match self.gpus.iter_mut().find(|s| s.is_none()) {
            Some(s) => {
                *s = Some(g);
                true
            }
            None => false,
        }
    }

    pub fn gpus(&self) -> impl Iterator<Item = &Gpu> {
        self.gpus.iter().flatten()
    }

    /// Core totali (almeno 1).
    pub fn cores(&self) -> u16 {
        (self.perf_cores + self.eff_cores).max(1)
    }

    /// Impronta dell'hardware (FNV-1a a 32 bit). Se cambia, il profilo salvato non vale più.
    pub fn fingerprint(&self) -> u32 {
        let mut h = Fnv::new();
        h.u32(self.arch as u32);
        h.u32(self.perf_cores as u32);
        h.u32(self.eff_cores as u32);
        h.u32(self.simd.0 as u32);
        h.u32(self.isa.0 as u32);
        h.u32((self.isa.0 >> 32) as u32);
        h.u32(self.l1d_kb);
        h.u32(self.l2_kb);
        h.u32(self.l3_kb);
        h.u32(self.ram_mb);
        for g in self.gpus() {
            h.u32(g.vendor as u32);
            h.u32(g.device as u32);
            h.u32(g.bar_bytes as u32);
            h.u32((g.bar_bytes >> 32) as u32);
        }
        h.0
    }
}

struct Fnv(u32);

impl Fnv {
    const fn new() -> Fnv {
        Fnv(0x811C_9DC5)
    }
    fn u32(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.0 ^= b as u32;
            self.0 = self.0.wrapping_mul(0x0100_0193);
        }
    }
}

/// Decodifica dei registri CPUID (x86-64). Il kernel esegue l'istruzione e passa i valori.
pub mod cpuid {
    use super::{CoreClass, Simd};

    /// Istruzioni vettoriali da foglia 1 (ecx, edx) e foglia 7 (ebx).
    pub fn simd(l1_ecx: u32, l1_edx: u32, l7_ebx: u32) -> Simd {
        let mut s = Simd(0);
        let bits = [
            (l1_edx, 26, Simd::SSE2),
            (l1_ecx, 19, Simd::SSE41),
            (l1_ecx, 28, Simd::AVX),
            (l7_ebx, 5, Simd::AVX2),
            (l7_ebx, 16, Simd::AVX512F),
        ];
        for (reg, bit, f) in bits {
            if reg & (1 << bit) != 0 {
                s = s.with(f);
            }
        }
        s
    }

    /// CPU logiche dalla foglia 1: ebx[23:16], valido solo se edx[28] (HTT) è acceso.
    pub fn logical(l1_ebx: u32, l1_edx: u32) -> u16 {
        if l1_edx & (1 << 28) == 0 {
            return 1;
        }
        (((l1_ebx >> 16) & 0xFF) as u16).max(1)
    }

    /// CPU ibrida (core veloci e a basso consumo): foglia 7, edx[15].
    pub fn hybrid(l7_edx: u32) -> bool {
        l7_edx & (1 << 15) != 0
    }

    /// Tipo del core corrente dalla foglia 0x1A, eax[31:24]. Sconosciuto: core veloce.
    pub fn core_type(l1a_eax: u32) -> CoreClass {
        match l1a_eax >> 24 {
            0x20 => CoreClass::Efficiency,
            _ => CoreClass::Performance,
        }
    }

    /// Una cache dalla foglia 4 (una sottofoglia).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Cache {
        pub level: u8,
        /// Dati o unificata (non solo istruzioni).
        pub data: bool,
        pub kb: u32,
    }

    /// Decodifica una sottofoglia della foglia 4. `None` = fine dell'elenco.
    pub fn cache(eax: u32, ebx: u32, ecx: u32) -> Option<Cache> {
        let kind = eax & 0x1F;
        if kind == 0 {
            return None;
        }
        let ways = (ebx >> 22) as u64 + 1;
        let parts = ((ebx >> 12) & 0x3FF) as u64 + 1;
        let line = (ebx & 0xFFF) as u64 + 1;
        let sets = ecx as u64 + 1;
        Some(Cache { level: ((eax >> 5) & 7) as u8, data: kind != 2, kb: (ways * parts * line * sets / 1024) as u32 })
    }
}

/// Decodifica dello spazio di configurazione PCI.
pub mod pci {
    /// Classe PCI delle schede video.
    pub const CLASS_DISPLAY: u8 = 0x03;
    /// Id della capability PCI Express.
    pub const CAP_PCIE: u8 = 0x10;

    /// BAR di memoria a 64 bit (occupa anche il registro successivo).
    pub fn bar_is_64(orig_low: u32) -> bool {
        orig_low & 1 == 0 && (orig_low >> 1) & 3 == 2
    }

    /// Dimensione di una BAR dal valore letto dopo aver scritto tutti 1.
    /// BAR di I/O o non implementata: 0.
    pub fn bar_size(probe_low: u32, probe_high: Option<u32>) -> u64 {
        if probe_low & 1 != 0 {
            return 0;
        }
        let mask = probe_low & !0xF;
        let full = match probe_high {
            Some(h) => (h as u64) << 32 | mask as u64,
            None => {
                if mask == 0 {
                    return 0;
                }
                0xFFFF_FFFF_0000_0000 | mask as u64
            }
        };
        if full == 0 {
            return 0;
        }
        (!full).wrapping_add(1)
    }

    /// Generazione e numero di linee dal registro Link Status della capability PCIe.
    pub fn link(status: u16) -> (u8, u8) {
        ((status & 0xF) as u8, ((status >> 4) & 0x3F) as u8)
    }

    /// Nome del produttore, solo per il log. Nessuna decisione dipende da questo nome.
    pub fn vendor_name(id: u16) -> &'static str {
        match id {
            0x10DE => "NVIDIA",
            0x1002 => "AMD",
            0x8086 => "Intel",
            0x106B => "Apple",
            0x1234 => "QEMU/Bochs",
            0x1AF4 => "virtio",
            0x15AD => "VMware",
            0x80EE => "VirtualBox",
            _ => "sconosciuto",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_da_cpuid() {
        let s = cpuid::simd(1 << 19 | 1 << 28, 1 << 26, 1 << 5);
        assert!(s.has(Simd::SSE2) && s.has(Simd::SSE41) && s.has(Simd::AVX) && s.has(Simd::AVX2));
        assert!(!s.has(Simd::AVX512F));
        assert_eq!(s.names().collect::<Vec<_>>(), ["sse2", "sse4.1", "avx", "avx2"]);
        assert_eq!(cpuid::simd(0, 0, 0), Simd(0));
    }

    #[test]
    fn cpu_logiche_e_ibride() {
        assert_eq!(cpuid::logical(8 << 16, 1 << 28), 8);
        assert_eq!(cpuid::logical(8 << 16, 0), 1); // senza HTT il campo non vale
        assert_eq!(cpuid::logical(0, 1 << 28), 1);
        assert!(cpuid::hybrid(1 << 15) && !cpuid::hybrid(0));
        assert_eq!(cpuid::core_type(0x20 << 24), CoreClass::Efficiency);
        assert_eq!(cpuid::core_type(0x40 << 24), CoreClass::Performance);
        assert_eq!(cpuid::core_type(0), CoreClass::Performance);
    }

    #[test]
    fn cache_da_foglia_4() {
        // L1 dati: 8 vie, 1 partizione, linea 64, 64 set = 32 KB.
        let c = cpuid::cache(0x21, 7 << 22 | 63, 63).unwrap();
        assert_eq!(c, cpuid::Cache { level: 1, data: true, kb: 32 });
        // L1 istruzioni (tipo 2): non è dati.
        assert!(!cpuid::cache(0x22, 7 << 22 | 63, 63).unwrap().data);
        // L3 unificata 16 vie, 16384 set = 16 MB.
        assert_eq!(cpuid::cache(0x63, 15 << 22 | 63, 16383).unwrap().kb, 16 * 1024);
        assert_eq!(cpuid::cache(0, 0, 0), None);
    }

    #[test]
    fn dimensione_bar() {
        // VGA standard di QEMU: 16 MB, 32 bit, prefetch.
        assert_eq!(pci::bar_size(0xFF00_0008, None), 16 << 20);
        // 64 bit da 256 MB e da 8 GB (Resizable BAR).
        assert_eq!(pci::bar_size(0xF000_000C, Some(0xFFFF_FFFF)), 256 << 20);
        assert_eq!(pci::bar_size(0x0000_000C, Some(0xFFFF_FFFE)), 8 << 30);
        // I/O e non implementata.
        assert_eq!(pci::bar_size(0xFFFF_FF01, None), 0);
        assert_eq!(pci::bar_size(0, None), 0);
        assert_eq!(pci::bar_size(0, Some(0)), 0);
        assert!(pci::bar_is_64(0x0000_000C) && !pci::bar_is_64(0x0000_0008) && !pci::bar_is_64(0x0000_0005));
    }

    #[test]
    fn collegamento_pcie() {
        // Gen 4, x16.
        assert_eq!(pci::link(16 << 4 | 4), (4, 16));
        assert_eq!(pci::vendor_name(0x10DE), "NVIDIA");
        assert_eq!(pci::vendor_name(0xABCD), "sconosciuto");
    }

    #[test]
    fn impronta_cambia_con_l_hardware() {
        let mut a = Hw::new(Arch::X86_64);
        a.ram_mb = 128;
        let fa = a.fingerprint();
        assert_eq!(fa, a.fingerprint());
        let mut b = a;
        b.ram_mb = 256;
        assert_ne!(fa, b.fingerprint());
        let mut c = a;
        assert!(c.add_gpu(Gpu { vendor: 0x10DE, device: 0x2684, ..Gpu::default() }));
        assert_ne!(fa, c.fingerprint());
        assert_ne!(Hw::gba().fingerprint(), fa);
    }

    #[test]
    fn tabella_gpu_piena() {
        let mut h = Hw::new(Arch::Arm64);
        for _ in 0..MAX_GPU {
            assert!(h.add_gpu(Gpu::default()));
        }
        assert!(!h.add_gpu(Gpu::default()));
        assert_eq!(h.gpus().count(), MAX_GPU);
        assert_eq!(h.cores(), 1);
    }
}
