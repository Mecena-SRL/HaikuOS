//! Microkernel memoria nel simulatore: pool RAM e VRAM separati, quote per proprietario e per
//! pool, revoca che azzera prima del riuso. Nessun hardware reale.
//! Regole: docs/resource-microkernels.md, docs/process-management.md (sezione 3.5).
//!
//! Garanzie:
//! - Tutta la memoria dei blocchi si alloca in `new`: dopo, nessuna allocazione.
//! - Ogni handle porta una generazione: dopo la revoca, l'handle vecchio non vale più anche se
//!   lo slot viene riusato (niente use-after-free tra proprietari).
//! - Un proprietario sconosciuto è un errore, non un panic del kernel.
//! - Ridurre una quota sotto l'uso non lascia blocchi "fuori quota": `revoke_owner` li azzera.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Stats, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pool {
    Ram,
    Vram,
}

impl Pool {
    fn idx(self) -> usize {
        match self {
            Pool::Ram => 0,
            Pool::Vram => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pool: Pool,
    slot: usize,
    owner: u8,
    generation: u32,
}

impl Handle {
    pub fn pool(&self) -> Pool {
        self.pool
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemError {
    OverQuota,
    NoSpace,
    /// Handle non valido: fuori limiti, blocco libero o handle di una generazione precedente.
    BadHandle,
    /// Il proprietario non possiede il blocco.
    NotOwner,
    /// Microkernel fermo: niente nuove allocazioni né scritture.
    Halted,
    /// Proprietario fuori dalla tabella dichiarata in `new`.
    UnknownOwner,
}

/// Manifest del microkernel memoria. VRAM è un pool separato, non un'altra RAM.
pub const MEMORY_MANIFEST: Manifest = Manifest {
    name: "memory-generic",
    kind: Kind::Memory,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 2 * 1024,
    queue_depth: 4,
    deps: &[Kind::Cpu],
};

#[derive(Clone, Copy)]
struct Meta {
    owner: Option<u8>,
    generation: u32,
}

struct Area {
    /// Byte di tutti i blocchi, contigui: allocati una volta sola.
    bytes: Vec<u8>,
    meta: Vec<Meta>,
    free: usize,
}

impl Area {
    fn new(blocks: usize, block_bytes: usize) -> Self {
        Self {
            bytes: vec![0; blocks * block_bytes],
            meta: vec![Meta { owner: None, generation: 0 }; blocks],
            free: blocks,
        }
    }
}

pub struct MemoryKernel {
    running: bool,
    areas: [Area; 2],
    block_bytes: usize,
    /// Quota in blocchi per [pool][proprietario].
    quota: [Vec<usize>; 2],
    used: [Vec<usize>; 2],
    stats: Stats,
}

impl MemoryKernel {
    /// `ram_blocks` e `vram_blocks`: numero di blocchi fissi per pool. Nessuna allocazione dopo `new`.
    pub fn new(ram_blocks: usize, vram_blocks: usize, block_bytes: usize, owners: usize) -> Self {
        Self {
            running: true,
            areas: [Area::new(ram_blocks, block_bytes), Area::new(vram_blocks, block_bytes)],
            block_bytes,
            quota: [vec![0; owners], vec![0; owners]],
            used: [vec![0; owners], vec![0; owners]],
            stats: Stats::default(),
        }
    }

    fn owner_idx(&self, owner: u8) -> Result<usize, MemError> {
        let o = owner as usize;
        if o < self.quota[0].len() { Ok(o) } else { Err(MemError::UnknownOwner) }
    }

    /// Il monolite concede la stessa quota (in blocchi) su RAM e VRAM. Revoca con 0.
    pub fn set_quota(&mut self, owner: u8, blocks: usize) -> Result<(), MemError> {
        self.set_pool_quota(owner, Pool::Ram, blocks)?;
        self.set_pool_quota(owner, Pool::Vram, blocks)
    }

    /// Quota separata per un solo pool (es. VRAM più piccola della RAM).
    pub fn set_pool_quota(&mut self, owner: u8, pool: Pool, blocks: usize) -> Result<(), MemError> {
        let o = self.owner_idx(owner)?;
        self.quota[pool.idx()][o] = blocks;
        Ok(())
    }

    /// Blocchi in uso dal proprietario nel pool.
    pub fn used(&self, owner: u8, pool: Pool) -> Result<usize, MemError> {
        Ok(self.used[pool.idx()][self.owner_idx(owner)?])
    }

    /// Blocchi liberi nel pool.
    pub fn free_blocks(&self, pool: Pool) -> usize {
        self.areas[pool.idx()].free
    }

    /// Ferma il microkernel: niente nuove allocazioni né scritture. Letture e revoche restano.
    pub fn halt(&mut self) {
        self.running = false;
    }

    pub fn alloc(&mut self, owner: u8, pool: Pool) -> Result<Handle, MemError> {
        let r = self.alloc_inner(owner, pool);
        match r {
            Ok(_) => self.stats.accepted += 1,
            Err(_) => self.stats.rejected += 1,
        }
        r
    }

    fn alloc_inner(&mut self, owner: u8, pool: Pool) -> Result<Handle, MemError> {
        if !self.running {
            return Err(MemError::Halted);
        }
        let o = self.owner_idx(owner)?;
        let p = pool.idx();
        if self.used[p][o] >= self.quota[p][o] {
            return Err(MemError::OverQuota);
        }
        let area = &mut self.areas[p];
        let slot = area.meta.iter().position(|m| m.owner.is_none()).ok_or(MemError::NoSpace)?;
        let m = &mut area.meta[slot];
        m.owner = Some(owner);
        m.generation = m.generation.wrapping_add(1);
        area.free -= 1;
        self.used[p][o] += 1;
        Ok(Handle { pool, slot, owner, generation: m.generation })
    }

    /// Verifica l'handle e ritorna l'intervallo di byte del blocco.
    fn check(&self, h: Handle, caller: u8) -> Result<core::ops::Range<usize>, MemError> {
        if h.owner != caller {
            return Err(MemError::NotOwner);
        }
        let m = self.areas[h.pool.idx()].meta.get(h.slot).ok_or(MemError::BadHandle)?;
        if m.owner != Some(h.owner) || m.generation != h.generation {
            return Err(MemError::BadHandle);
        }
        let start = h.slot * self.block_bytes;
        Ok(start..start + self.block_bytes)
    }

    pub fn write(&mut self, h: Handle, caller: u8, at: usize, bytes: &[u8]) -> Result<(), MemError> {
        if !self.running {
            return Err(MemError::Halted);
        }
        let r = self.check(h, caller)?;
        let end = at.checked_add(bytes.len()).filter(|&e| e <= self.block_bytes);
        let end = end.ok_or(MemError::BadHandle)?;
        self.areas[h.pool.idx()].bytes[r.start + at..r.start + end].copy_from_slice(bytes);
        Ok(())
    }

    /// Vista in sola lettura del blocco, senza copia.
    pub fn view(&self, h: Handle, caller: u8) -> Result<&[u8], MemError> {
        let r = self.check(h, caller)?;
        Ok(&self.areas[h.pool.idx()].bytes[r])
    }

    /// Copia del blocco (comoda nei test). Il kernel usa `view`.
    pub fn read(&self, h: Handle, caller: u8) -> Result<Vec<u8>, MemError> {
        self.view(h, caller).map(<[u8]>::to_vec)
    }

    fn release(&mut self, pool: Pool, slot: usize) {
        let bb = self.block_bytes;
        let area = &mut self.areas[pool.idx()];
        // Azzerare prima di liberare: il prossimo proprietario non vede dati altrui.
        area.bytes[slot * bb..(slot + 1) * bb].iter_mut().for_each(|x| *x = 0);
        if let Some(o) = area.meta[slot].owner.take() {
            area.free += 1;
            self.used[pool.idx()][o as usize] -= 1;
            self.stats.completed += 1;
        }
    }

    /// Revoca: azzera il blocco prima di liberarlo, così il riuso non espone dati altrui.
    pub fn revoke(&mut self, h: Handle, caller: u8) -> Result<(), MemError> {
        self.check(h, caller)?;
        self.release(h.pool, h.slot);
        Ok(())
    }

    /// Il monolite toglie tutto a un proprietario (programma fermato o compromesso):
    /// azzera e libera ogni suo blocco in entrambi i pool e porta le quote a zero.
    /// Ritorna i blocchi liberati.
    pub fn revoke_owner(&mut self, owner: u8) -> Result<usize, MemError> {
        let o = self.owner_idx(owner)?;
        let mut n = 0;
        for pool in [Pool::Ram, Pool::Vram] {
            for slot in 0..self.areas[pool.idx()].meta.len() {
                if self.areas[pool.idx()].meta[slot].owner == Some(owner) {
                    self.release(pool, slot);
                    n += 1;
                }
            }
            self.quota[pool.idx()][o] = 0;
        }
        Ok(n)
    }
}

impl Microkernel for MemoryKernel {
    fn manifest(&self) -> Manifest {
        MEMORY_MANIFEST
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
    fn stats(&self) -> Stats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_vecchio_non_vale_dopo_il_riuso() {
        let mut m = MemoryKernel::new(1, 0, 4, 1);
        m.set_quota(0, 1).unwrap();
        let old = m.alloc(0, Pool::Ram).unwrap();
        m.revoke(old, 0).unwrap();
        let new = m.alloc(0, Pool::Ram).unwrap(); // stesso slot
        m.write(new, 0, 0, &[9, 9, 9, 9]).unwrap();
        assert_eq!(m.view(old, 0), Err(MemError::BadHandle));
        assert_eq!(m.write(old, 0, 0, &[1]), Err(MemError::BadHandle));
        assert_eq!(m.revoke(old, 0), Err(MemError::BadHandle));
        assert_eq!(m.view(new, 0).unwrap(), &[9, 9, 9, 9]);
    }

    #[test]
    fn proprietario_sconosciuto_e_errore_non_panic() {
        let mut m = MemoryKernel::new(1, 0, 4, 1);
        assert_eq!(m.set_quota(7, 1), Err(MemError::UnknownOwner));
        assert_eq!(m.alloc(7, Pool::Ram), Err(MemError::UnknownOwner));
        assert_eq!(m.revoke_owner(7), Err(MemError::UnknownOwner));
    }

    #[test]
    fn quota_vram_separata_dalla_ram() {
        let mut m = MemoryKernel::new(4, 4, 4, 1);
        m.set_pool_quota(0, Pool::Ram, 3).unwrap();
        m.set_pool_quota(0, Pool::Vram, 1).unwrap();
        m.alloc(0, Pool::Vram).unwrap();
        assert_eq!(m.alloc(0, Pool::Vram), Err(MemError::OverQuota));
        for _ in 0..3 {
            m.alloc(0, Pool::Ram).unwrap();
        }
        assert_eq!(m.used(0, Pool::Ram), Ok(3));
    }

    #[test]
    fn revoca_del_proprietario_azzera_tutto() {
        let mut m = MemoryKernel::new(2, 1, 4, 2);
        m.set_quota(0, 2).unwrap();
        m.set_quota(1, 1).unwrap();
        let a = m.alloc(0, Pool::Ram).unwrap();
        let v = m.alloc(0, Pool::Vram).unwrap();
        m.write(a, 0, 0, &[1, 1, 1, 1]).unwrap();
        m.write(v, 0, 0, &[2, 2, 2, 2]).unwrap();
        let other = m.alloc(1, Pool::Ram).unwrap();
        assert_eq!(m.revoke_owner(0), Ok(2));
        assert_eq!(m.view(a, 0), Err(MemError::BadHandle));
        assert_eq!(m.alloc(0, Pool::Ram), Err(MemError::OverQuota)); // quota tolta
        assert!(m.view(other, 1).is_ok()); // l'altro proprietario non è toccato
        assert_eq!(m.free_blocks(Pool::Vram), 1);
        assert!(m.areas[0].bytes[..4].iter().all(|&b| b == 0));
    }

    #[test]
    fn statistiche_contano_rifiuti() {
        let mut m = MemoryKernel::new(1, 0, 4, 1);
        m.set_quota(0, 1).unwrap();
        m.alloc(0, Pool::Ram).unwrap();
        let _ = m.alloc(0, Pool::Ram);
        assert_eq!((m.stats().accepted, m.stats().rejected), (1, 1));
    }
}
