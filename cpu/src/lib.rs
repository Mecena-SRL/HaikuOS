//! Microkernel CPU di HaikuOS (docs/cpu-microkernel.md).
//!
//! - `ident`: chi è la CPU (produttore, famiglia, modello, generazione) per x86 (Intel, AMD, Hygon,
//!   Zhaoxin, Centaur...), ARM (Arm, Qualcomm, Apple, HiSilicon, Phytium, MediaTek con core Arm...),
//!   PowerPC, LoongArch, RISC-V e MIPS. Nomi e ID dal catalogo estratto da Linux e XNU.
//! - `feat`: tutte le istruzioni che la CPU dichiara (CPUID e registri ID di ARM64).
//! - `topo`: pacchetti (socket), die, cluster, core, thread, classe P/E, nodi NUMA (ACPI SRAT/SLIT).
//! - `pkg`: un microkernel per pacchetto: tiene i suoi core e parla col monolite dal canale `mk`.
//! - `fed`: la federazione nel monolite: unisce i pacchetti e decide dove va il lavoro.
//! - `riposo`: quanto e quanto a fondo dormire quando non c'è niente da fare.
//!
//! Nessun I/O qui: il kernel legge CPUID, MIDR, MPIDR, tabelle ACPI e passa i valori. Tutto è
//! testabile sull'host. Ciò che non è provato su hardware vero è **da verificare**.
#![cfg_attr(not(test), no_std)]

pub mod apps;
pub mod boot;
pub mod catalog;
#[rustfmt::skip]
#[allow(clippy::all)]
pub mod catalog_gen;
pub mod dt;
pub mod fed;
pub mod feat;
pub mod ident;
pub mod numa;
pub mod pkg;
pub mod riposo;
pub mod run;
pub mod topo;
pub mod ucode;
pub mod vuln;

/// Architettura dell'insieme di istruzioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isa {
    X86_64,
    /// x86 a 32 bit (i686): HaikuOS lo vuole con PAE e NX (docs/x86-boot.md).
    X86,
    Arm64,
    Arm32,
    Ppc64,
    Ppc32,
    LoongArch64,
    RiscV64,
    RiscV32,
    Mips64,
}

impl Isa {
    pub fn name(self) -> &'static str {
        match self {
            Isa::X86_64 => "x86-64",
            Isa::X86 => "i686",
            Isa::Arm64 => "ARM64",
            Isa::Arm32 => "ARMv7",
            Isa::Ppc64 => "PowerPC 64",
            Isa::Ppc32 => "PowerPC 32",
            Isa::LoongArch64 => "LoongArch64",
            Isa::RiscV64 => "RISC-V 64",
            Isa::RiscV32 => "RISC-V 32",
            Isa::Mips64 => "MIPS64",
        }
    }

    pub fn bits(self) -> u8 {
        match self {
            Isa::X86 | Isa::Arm32 | Isa::Ppc32 | Isa::RiscV32 => 32,
            _ => 64,
        }
    }
}
