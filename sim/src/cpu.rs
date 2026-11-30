//! Microkernel CPU nel simulatore: capacità dichiarate e ammissione dei programmi.
//! Lo scheduling a budget resta in `process.rs`; qui si decide solo chi può girare.
//! Nessun hardware reale. Regole: docs/resource-microkernels.md, docs/process-management.md.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};

/// Capacità dichiarate di una CPU. Il 128 bit non esiste come voce: nessuna CPU general purpose in uso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuCaps {
    pub arch: Arch,
    pub bits: u8,
    pub cores: u8,
    pub has_mmu: bool,
}

/// Capacità note per architettura. Valori da verificare sui target reali.
pub fn caps_of(arch: Arch) -> CpuCaps {
    match arch {
        Arch::Gba => CpuCaps { arch, bits: 32, cores: 1, has_mmu: false },
        Arch::Arm64 => CpuCaps { arch, bits: 64, cores: 1, has_mmu: true }, // SMP fuori scope
        Arch::X86_64 => CpuCaps { arch, bits: 64, cores: 1, has_mmu: true },
    }
}

/// Manifest del microkernel CPU: generico, su tutte le architetture.
pub const CPU_MANIFEST: Manifest = Manifest {
    name: "cpu-generic",
    kind: Kind::Cpu,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 4 * 1024,
    queue_depth: 8,
    deps: &[],
};

/// Richiesta di un programma: quanti bit usa, quanto spazio di isolamento chiede.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskReq {
    pub bits: u8,
    /// Richiede isolamento hardware (MMU). Sul GBA non è disponibile.
    pub needs_mmu: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmitError {
    WordSize,
    NoMmu,
    /// Il microkernel è fermo.
    Halted,
    /// Tabella dei programmi piena.
    Full,
}

/// Ammissione: un programma gira solo se la CPU ne supporta la dimensione e l'isolamento richiesto.
pub fn admit(caps: CpuCaps, task: TaskReq) -> Result<(), AdmitError> {
    if task.bits > caps.bits {
        return Err(AdmitError::WordSize);
    }
    if task.needs_mmu && !caps.has_mmu {
        return Err(AdmitError::NoMmu);
    }
    Ok(())
}

/// Programmi tracciabili insieme da un microkernel CPU (tabella fissa, nessun heap).
pub const MAX_TASKS: usize = 16;
/// Core gestiti al massimo (SMP). Oltre, i core in più restano spenti.
pub const MAX_CORES: usize = 8;

/// Identificativo di un programma ammesso: slot più generazione, così un id vecchio
/// (programma già uscito) non può liberare il programma che ha preso il suo posto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskId {
    slot: u8,
    generation: u16,
}

/// Dove gira un programma ammesso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub id: TaskId,
    pub core: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitError {
    /// Id sconosciuto o già uscito (uscita doppia).
    UnknownTask,
}

#[derive(Clone, Copy)]
struct Entry {
    live: bool,
    generation: u16,
    core: u8,
    /// Ordine di ammissione, per `release_task` (il più recente esce per primo).
    seq: u32,
}

const FREE: Entry = Entry { live: false, generation: 0, core: 0, seq: 0 };

/// Microkernel CPU con stato: tabella dei programmi, carico per core, fermo.
pub struct Cpu {
    caps: CpuCaps,
    max_tasks: usize,
    tasks: [Entry; MAX_TASKS],
    load: [u8; MAX_CORES],
    admitted: usize,
    seq: u32,
    running: bool,
}

impl Cpu {
    /// Capacità note per architettura (`caps_of`). `max_tasks` è limitato a `MAX_TASKS`.
    pub fn new(arch: Arch, max_tasks: usize) -> Self {
        Self::with_caps(caps_of(arch), max_tasks)
    }

    /// Capacità rilevate dal livello basso (es. numero di core letto da ACPI/MPIDR).
    /// Core oltre `MAX_CORES` non si usano; zero core si tratta come uno.
    pub fn with_caps(mut caps: CpuCaps, max_tasks: usize) -> Self {
        caps.cores = caps.cores.clamp(1, MAX_CORES as u8);
        Self {
            caps,
            max_tasks: max_tasks.min(MAX_TASKS),
            tasks: [FREE; MAX_TASKS],
            load: [0; MAX_CORES],
            admitted: 0,
            seq: 0,
            running: true,
        }
    }

    pub fn caps(&self) -> CpuCaps {
        self.caps
    }

    /// Ammette un programma e lo assegna al core meno carico (a parità, il più basso).
    pub fn spawn(&mut self, task: TaskReq) -> Result<Placement, AdmitError> {
        if !self.running {
            return Err(AdmitError::Halted);
        }
        admit(self.caps, task)?;
        if self.admitted >= self.max_tasks {
            return Err(AdmitError::Full);
        }
        let slot = self.tasks.iter().position(|e| !e.live).ok_or(AdmitError::Full)?;
        let cores = self.caps.cores as usize;
        let core = (0..cores).min_by_key(|&c| self.load[c]).unwrap_or(0);
        self.seq = self.seq.wrapping_add(1);
        let e = &mut self.tasks[slot];
        e.live = true;
        e.generation = e.generation.wrapping_add(1);
        e.core = core as u8;
        e.seq = self.seq;
        self.load[core] += 1;
        self.admitted += 1;
        Ok(Placement { id: TaskId { slot: slot as u8, generation: e.generation }, core: core as u8 })
    }

    /// Libera un programma. Un id vecchio o già liberato è un errore, non un decremento cieco.
    pub fn exit(&mut self, id: TaskId) -> Result<(), ExitError> {
        let e = self.tasks.get_mut(id.slot as usize).ok_or(ExitError::UnknownTask)?;
        if !e.live || e.generation != id.generation {
            return Err(ExitError::UnknownTask);
        }
        e.live = false;
        self.load[e.core as usize] -= 1;
        self.admitted -= 1;
        Ok(())
    }

    /// Core su cui gira un programma vivo.
    pub fn core_of(&self, id: TaskId) -> Option<u8> {
        let e = self.tasks.get(id.slot as usize)?;
        (e.live && e.generation == id.generation).then_some(e.core)
    }

    /// Programmi per core (solo i core presenti).
    pub fn load(&self) -> &[u8] {
        &self.load[..self.caps.cores as usize]
    }

    pub fn admitted(&self) -> usize {
        self.admitted
    }

    /// Compatibilità: come `spawn`, ritorna il numero di programmi ammessi.
    pub fn admit_task(&mut self, task: TaskReq) -> Result<usize, AdmitError> {
        self.spawn(task).map(|_| self.admitted)
    }

    /// Compatibilità: libera il programma ammesso più di recente. Senza programmi non fa nulla.
    pub fn release_task(&mut self) {
        let last = (0..MAX_TASKS).filter(|&i| self.tasks[i].live).max_by_key(|&i| self.tasks[i].seq);
        if let Some(i) = last {
            let id = TaskId { slot: i as u8, generation: self.tasks[i].generation };
            let _ = self.exit(id);
        }
    }

    /// Ferma la CPU: nessun nuovo programma. I programmi già ammessi restano e possono uscire.
    pub fn halt(&mut self) {
        self.running = false;
    }
}

impl Microkernel for Cpu {
    fn manifest(&self) -> Manifest {
        CPU_MANIFEST
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: TaskReq = TaskReq { bits: 64, needs_mmu: true };

    fn smp(cores: u8) -> Cpu {
        Cpu::with_caps(CpuCaps { arch: Arch::X86_64, bits: 64, cores, has_mmu: true }, MAX_TASKS)
    }

    #[test]
    fn smp_distribuisce_sul_core_meno_carico() {
        let mut c = smp(2);
        let a = c.spawn(T).unwrap();
        let b = c.spawn(T).unwrap();
        assert_eq!((a.core, b.core), (0, 1));
        c.exit(a.id).unwrap();
        // core 0 ora è libero: il prossimo va lì
        assert_eq!(c.spawn(T).unwrap().core, 0);
        assert_eq!(c.load(), &[1, 1]);
    }

    #[test]
    fn uscita_doppia_e_id_vecchio_rifiutati() {
        let mut c = smp(1);
        let a = c.spawn(T).unwrap();
        c.exit(a.id).unwrap();
        assert_eq!(c.exit(a.id), Err(ExitError::UnknownTask));
        // stesso slot, nuova generazione: l'id vecchio non lo libera
        let b = c.spawn(T).unwrap();
        assert_eq!(c.exit(a.id), Err(ExitError::UnknownTask));
        assert_eq!(c.core_of(b.id), Some(0));
        assert_eq!(c.admitted(), 1);
    }

    #[test]
    fn core_oltre_il_limite_e_zero_core_normalizzati() {
        assert_eq!(smp(200).caps().cores as usize, MAX_CORES);
        assert_eq!(smp(0).caps().cores, 1);
    }

    #[test]
    fn release_senza_programmi_non_va_sotto_zero() {
        let mut c = smp(1);
        c.release_task();
        assert_eq!(c.admitted(), 0);
        assert_eq!(c.load(), &[0]);
    }

    #[test]
    fn fermo_lascia_uscire_i_programmi() {
        let mut c = smp(1);
        let a = c.spawn(T).unwrap();
        c.halt();
        assert_eq!(c.spawn(T), Err(AdmitError::Halted));
        assert_eq!(c.exit(a.id), Ok(()));
    }
}
