//! Topologia: pacchetti (socket), die, cluster, core, thread e nodi NUMA. Solo decodifica.
//!
//! - x86: ID x2APIC e livelli della foglia 0x1F (Intel, con die e moduli) o 0xB; senza, le foglie
//!   1 e 4 (Intel) o 0x80000008 (AMD, Hygon). Classe P/E dalla foglia 0x1A di ogni core.
//! - ARM: MPIDR (affinità Aff0..Aff3, bit MT). Su molte macchine il pacchetto non è nell'MPIDR:
//!   lo dice il device tree (`cpu-map`: socket, cluster, core, thread) o la tabella ACPI PPTT, e il
//!   kernel lo scrive in `Loc` (`Topology::set_loc`).
//! - NUMA: nodo di ogni CPU e distanze da ACPI SRAT/SLIT (`numa.rs`) o dal device tree.

use crate::ident::Class;

/// Maschera di CPU logiche (fino a 128 per federazione).
pub type Mask = u128;
pub const MAX_CPUS: usize = 128;

/// Posizione di una CPU logica.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Loc {
    pub package: u16,
    pub die: u8,
    /// Cluster (ARM) o modulo/complesso di core con la stessa L2/L3 (x86 CCX, moduli Atom).
    pub cluster: u16,
    pub core: u16,
    pub thread: u8,
}

/// Larghezze dei campi dell'ID APIC. Ogni valore è il numero di bit bassi da scartare per avere
/// l'ID del livello *sopra*: `smt` per il core, `core` per il modulo/cluster, `module` per il die,
/// `pkg` per il pacchetto. Un livello che la CPU non dichiara ha lo stesso valore di quello sopra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct X86Shifts {
    pub smt: u8,
    pub core: u8,
    pub module: u8,
    pub pkg: u8,
}

/// Livelli da CPUID (foglia 0x1F, poi 0xB, poi foglie classiche). `cpuid(foglia, sotto)`.
/// `amd_like` = AMD o Hygon (core per pacchetto dalla foglia 0x80000008).
pub fn x86_shifts(cpuid: &mut dyn FnMut(u32, u32) -> [u32; 4], amd_like: bool) -> X86Shifts {
    let max = cpuid(0, 0)[0];
    for leaf in [0x1F, 0xB] {
        if max < leaf {
            continue;
        }
        // Tipi di livello: 1 SMT, 2 core, 3 modulo, 4 tile, 5 die (6 gruppo di die).
        let (mut smt, mut core, mut module, mut pkg) = (None, None, None, 0u8);
        for sub in 0..8 {
            let r = cpuid(leaf, sub);
            let kind = (r[2] >> 8) & 0xFF;
            if kind == 0 {
                break;
            }
            let shift = (r[0] & 0x1F) as u8;
            match kind {
                1 => smt = Some(shift),
                2 => core = Some(shift),
                3 | 4 => module = Some(shift),
                _ => {}
            }
            pkg = shift;
        }
        if let Some(c) = core {
            let smt = smt.unwrap_or(0);
            let module = module.unwrap_or(c).max(c);
            return X86Shifts { smt, core: c, module, pkg: pkg.max(module) };
        }
    }
    // Senza foglie di topologia: thread logici per pacchetto (foglia 1 ebx[23:16]) e core.
    let l1 = cpuid(1, 0);
    let logical = if l1[3] & (1 << 28) != 0 { (l1[1] >> 16) & 0xFF } else { 1 }.max(1);
    let cores = if amd_like && cpuid(0x8000_0000, 0)[0] >= 0x8000_0008 {
        let c = cpuid(0x8000_0008, 0)[2];
        let size = (c >> 12) & 0xF;
        if size != 0 { 1 << size } else { (c & 0xFF) + 1 }
    } else if !amd_like && max >= 4 {
        (cpuid(4, 0)[0] >> 26) + 1
    } else {
        1
    }
    .max(1);
    let bits = |n: u32| (32 - n.saturating_sub(1).leading_zeros()) as u8;
    let pkg = bits(logical.max(cores));
    X86Shifts { smt: pkg.saturating_sub(bits(cores)), core: pkg, module: pkg, pkg }
}

/// Posizione dall'ID x2APIC (o APIC a 8 bit) e dalle larghezze. `core` e `cluster` sono unici in
/// tutta la macchina (contengono il pacchetto), `die` e `thread` sono relativi.
pub fn x86_loc(apic: u32, s: &X86Shifts) -> Loc {
    let sh = |v: u32, n: u8| if n >= 32 { 0 } else { v >> n };
    let low = |n: u8| if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
    Loc {
        package: sh(apic, s.pkg) as u16,
        die: (sh(apic, s.module) & low(s.pkg.saturating_sub(s.module))) as u8,
        cluster: sh(apic, s.core) as u16,
        core: sh(apic, s.smt) as u16,
        thread: (apic & low(s.smt)) as u8,
    }
}

/// ARM: posizione dall'MPIDR. Con MT: thread = Aff0, core = Aff1, cluster = Aff2, pacchetto = Aff3.
/// Senza MT: core = Aff0, cluster = Aff1, pacchetto = Aff2 << 8 | Aff3 (convenzione dei server ARM;
/// su un SoC con più cluster nello stesso chip il device tree corregge il pacchetto).
pub fn arm_loc(mpidr: u64) -> Loc {
    let aff = |n: u32| ((mpidr >> if n == 3 { 32 } else { n * 8 }) & 0xFF) as u16;
    if mpidr & (1 << 24) != 0 {
        Loc { package: aff(3), die: 0, cluster: aff(3) << 8 | aff(2), core: aff(2) << 8 | aff(1), thread: aff(0) as u8 }
    } else {
        Loc { package: aff(3) << 8 | aff(2), die: 0, cluster: aff(2) << 8 | aff(1), core: aff(1) << 8 | aff(0), thread: 0 }
    }
}

/// Una CPU logica come la vede il microkernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cpu {
    /// Indice logico del kernel (0 = core di avvio).
    pub id: u16,
    /// ID hardware: x2APIC su x86, MPIDR su ARM, hart su RISC-V.
    pub hwid: u64,
    pub loc: Loc,
    pub class: Class,
    pub capacity: u16,
    pub node: u8,
    /// Impronta delle istruzioni del core (`feat::fingerprint`): nelle CPU ibride può cambiare.
    pub isa_fp: u32,
}

pub struct Topology {
    cpus: [Option<Cpu>; MAX_CPUS],
    n: usize,
}

impl Default for Topology {
    fn default() -> Self {
        Self::new()
    }
}

impl Topology {
    pub const fn new() -> Self {
        Topology { cpus: [None; MAX_CPUS], n: 0 }
    }

    /// Aggiunge una CPU; falso se la tabella è piena o l'indice è già usato.
    pub fn add(&mut self, c: Cpu) -> bool {
        if self.n >= MAX_CPUS || self.get(c.id).is_some() {
            return false;
        }
        self.cpus[self.n] = Some(c);
        self.n += 1;
        true
    }

    pub fn get(&self, id: u16) -> Option<&Cpu> {
        self.iter().find(|c| c.id == id)
    }

    /// Il kernel corregge la posizione (cpu-map del device tree, PPTT) o il nodo (SRAT).
    pub fn set_loc(&mut self, id: u16, loc: Loc) {
        if let Some(c) = self.cpus[..self.n].iter_mut().flatten().find(|c| c.id == id) {
            c.loc = loc;
        }
    }

    pub fn set_node(&mut self, id: u16, node: u8) {
        if let Some(c) = self.cpus[..self.n].iter_mut().flatten().find(|c| c.id == id) {
            c.node = node;
        }
    }

    pub fn set_capacity(&mut self, id: u16, cap: u16) {
        if let Some(c) = self.cpus[..self.n].iter_mut().flatten().find(|c| c.id == id) {
            c.capacity = cap;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Cpu> {
        self.cpus[..self.n].iter().flatten()
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Pacchetti distinti, in ordine crescente (al massimo 16).
    pub fn packages(&self) -> ([u16; 16], usize) {
        let mut p = [0u16; 16];
        let mut k = 0;
        for c in self.iter() {
            if !p[..k].contains(&c.loc.package) && k < 16 {
                p[k] = c.loc.package;
                k += 1;
            }
        }
        p[..k].sort_unstable();
        (p, k)
    }

    /// CPU logiche del pacchetto.
    pub fn mask_of(&self, package: u16) -> Mask {
        self.iter().filter(|c| c.loc.package == package).fold(0, |m, c| m | 1 << c.id)
    }

    /// Core fisici distinti del pacchetto (i thread SMT dello stesso core contano una volta).
    pub fn cores_of(&self, package: u16) -> usize {
        let mut seen = [0u16; MAX_CPUS];
        let mut k = 0;
        for c in self.iter().filter(|c| c.loc.package == package) {
            if !seen[..k].contains(&c.loc.core) {
                seen[k] = c.loc.core;
                k += 1;
            }
        }
        k
    }

    /// Fratelli SMT della CPU (stesso core fisico), lei esclusa.
    pub fn siblings(&self, id: u16) -> Mask {
        let Some(me) = self.get(id) else { return 0 };
        self.iter().filter(|c| c.id != id && c.loc.package == me.loc.package && c.loc.core == me.loc.core).fold(0, |m, c| m | 1 << c.id)
    }

    /// Nodo NUMA del pacchetto: quello della maggioranza delle sue CPU (di solito tutte).
    pub fn node_of(&self, package: u16) -> u8 {
        let mut count = [0u8; 16];
        for c in self.iter().filter(|c| c.loc.package == package) {
            count[(c.node & 15) as usize] += 1;
        }
        (0..16).max_by_key(|&i| (count[i], core::cmp::Reverse(i))).unwrap_or(0) as u8
    }

    /// Tutte le CPU dello stesso pacchetto hanno le stesse istruzioni.
    pub fn uniform_isa(&self, package: u16) -> bool {
        let mut it = self.iter().filter(|c| c.loc.package == package).map(|c| c.isa_fp);
        let first = it.next();
        it.all(|f| Some(f) == first)
    }
}
