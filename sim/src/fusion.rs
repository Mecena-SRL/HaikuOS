//! Memoria unificata ("fusion"): VRAM, RAM, RAM compressa e SSD come un solo spazio di pagine.
//! Nessun hardware reale: il prototipo decide dove stanno le pagine e conta i costi.
//! Regole e motivazioni: docs/fusion-memory.md.
//!
//! Livelli, dal più veloce: `Vram`, `Ram`, `Zram` (RAM compressa con LZSS), `Ssd` (swap cifrato e
//! compresso di `swap.rs`). Ogni pagina di un programma vive in uno di questi posti; accedere a una
//! pagina su `Zram` o `Ssd` la riporta in un livello veloce (fault), quindi anche lo swap su SSD è
//! RAM vera, solo più lenta.
//!
//! Modi:
//! - `Separate`: la CPU tocca solo la RAM, la GPU solo la VRAM (come su un PC classico).
//! - `Unified`: CPU e GPU usano entrambi i livelli veloci, con il costo dichiarato in `Costs`.
//!   VRAM libera fa da RAM in più e viceversa. Con `Costs::UMA` si comporta come una memoria
//!   unificata (Apple Silicon) anche su macchine che non ce l'hanno.
//!
//! Apprendimento: per ogni programma (per nome) e per ogni regione (per etichetta, es. "pesi",
//! "texture", "heap") il sistema ricorda quanto CPU e GPU hanno usato ogni ottavo della regione.
//! Alla volta successiva le pagine vanno subito nel livello giusto. I profili si esportano e si
//! reimportano (con CRC-32C), così sopravvivono al riavvio.

use std::collections::HashMap;

use crate::crypto::Vault;
use crate::lzss;
use crate::resource::{Arch, Kind, Manifest, Microkernel, Stats, Status};
use crate::storage::checksum;
use crate::swap::{Swap, SwapError, PAGE_BYTES};

pub const PAGE: usize = PAGE_BYTES;
/// Parti in cui si divide una regione per l'apprendimento ("quali parti del programma").
pub const CHUNKS: usize = 8;
/// Accessi per epoca oltre cui una pagina è "calda" e merita il livello preferito.
pub const HOT: u16 = 4;
/// Epoche senza accessi dopo cui una pagina è fredda.
pub const COLD_EPOCHS: u32 = 2;

pub const FUSION_MANIFEST: Manifest = Manifest {
    name: "memory-fusion",
    kind: Kind::Memory,
    archs: &[Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 16 * 1024,
    queue_depth: 8,
    // Si appoggia allo storage (SSD) e alla crittografia dello swap, e alla GPU per la VRAM.
    deps: &[Kind::Storage, Kind::Crypto, Kind::Gpu],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tier {
    Vram,
    Ram,
    Zram,
    Ssd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Separate,
    Unified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accessor {
    Cpu,
    Gpu,
}

/// Costi in unità astratte (modello, da misurare sull'hardware reale).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Costs {
    pub cpu_ram: u64,
    pub cpu_vram: u64,
    pub gpu_vram: u64,
    pub gpu_ram: u64,
    /// Spostare una pagina tra RAM e VRAM.
    pub move_fast: u64,
    /// Comprimere o decomprimere una pagina.
    pub zram: u64,
    /// Scrivere o leggere una pagina su SSD.
    pub ssd: u64,
}

impl Costs {
    /// GPU discreta su PCIe: l'accesso incrociato costa molto.
    pub const DISCRETE: Costs =
        Costs { cpu_ram: 1, cpu_vram: 8, gpu_vram: 1, gpu_ram: 8, move_fast: 32, zram: 20, ssd: 200 };
    /// Memoria unificata fisica (Apple Silicon, APU): RAM e VRAM costano uguale.
    pub const UMA: Costs =
        Costs { cpu_ram: 1, cpu_vram: 1, gpu_vram: 1, gpu_ram: 1, move_fast: 4, zram: 20, ssd: 200 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub vram_pages: usize,
    pub ram_pages: usize,
    /// Byte di RAM dedicati alle pagine compresse.
    pub zram_bytes: usize,
    pub ssd_pages: usize,
    pub mode: Mode,
    pub costs: Costs,
    /// Pagine libere da tenere in RAM e VRAM: sotto, il ribilanciamento sposta giù le fredde.
    pub reserve_pages: usize,
    pub key: [u8; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pid(u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegionId(u32);

#[derive(Debug, PartialEq, Eq)]
pub enum FusionError {
    UnknownProgram,
    UnknownRegion,
    OutOfRange,
    /// Lo spazio garantito (VRAM + RAM + SSD) non basta per la regione.
    NoSpace,
    Ssd(SwapError),
    Corrupt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loc {
    /// Mai scritta o tutta a zero: nessuna memoria occupata.
    Zero,
    Vram(u32),
    Ram(u32),
    Zram(u32),
    Ssd(u32),
}

impl Loc {
    fn tier(self) -> Option<Tier> {
        match self {
            Loc::Zero => None,
            Loc::Vram(_) => Some(Tier::Vram),
            Loc::Ram(_) => Some(Tier::Ram),
            Loc::Zram(_) => Some(Tier::Zram),
            Loc::Ssd(_) => Some(Tier::Ssd),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PageInfo {
    loc: Loc,
    /// Accessi nell'epoca (decadono a metà a ogni ribilanciamento).
    cpu: u16,
    gpu: u16,
    /// Epoca dell'ultimo accesso.
    last: u32,
}

/// Uso di una parte di regione: quanti accessi da CPU e da GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkStat {
    pub cpu: u32,
    pub gpu: u32,
}

impl ChunkStat {
    /// Livello veloce preferito: VRAM se la GPU fa almeno il 60% degli accessi.
    fn preferred(self) -> Option<Tier> {
        let total = self.cpu as u64 + self.gpu as u64;
        if total == 0 {
            None
        } else if self.gpu as u64 * 10 >= total * 6 {
            Some(Tier::Vram)
        } else {
            Some(Tier::Ram)
        }
    }
}

/// Ciò che il sistema ha imparato su una regione di un programma.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub runs: u32,
    pub chunks: [ChunkStat; CHUNKS],
}

struct Region {
    pid: Pid,
    tag: u32,
    pages: Vec<PageInfo>,
    /// Preferenza imparata per parte (da `Profile`), se c'è.
    pref: [Option<Tier>; CHUNKS],
    /// Accessi di questa esecuzione, per aggiornare il profilo all'uscita.
    seen: [ChunkStat; CHUNKS],
}

impl Region {
    fn chunk(&self, idx: usize) -> usize {
        idx * CHUNKS / self.pages.len().max(1)
    }
}

struct Program {
    name_hash: u64,
    live: bool,
}

/// Contatori del microkernel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FusionStats {
    /// Costo totale nel modello `Costs`.
    pub cost: u64,
    /// Accessi a una pagina non raggiungibile direttamente (Zram, SSD, o livello vietato dal modo).
    pub faults: u32,
    /// Pagine spostate tra livelli.
    pub migrations: u32,
    /// Accessi serviti in posto, per livello [Vram, Ram].
    pub served_vram: u32,
    pub served_ram: u32,
    /// Byte compressi attualmente in Zram e pagine raw che rappresentano.
    pub zram_bytes: usize,
    pub zram_pages: usize,
}

pub struct Fusion {
    cfg: Config,
    vram: Vec<[u8; PAGE]>,
    vram_owner: Vec<Option<(u32, u32)>>,
    ram: Vec<[u8; PAGE]>,
    ram_owner: Vec<Option<(u32, u32)>>,
    zram: Vec<Option<(Vec<u8>, (u32, u32))>>,
    ssd: Swap,
    ssd_owner: HashMap<u32, (u32, u32)>,
    regions: Vec<Option<Region>>,
    programs: Vec<Program>,
    profiles: HashMap<(u64, u32), Profile>,
    committed: usize,
    epoch: u32,
    stats: FusionStats,
    contract: Stats,
}

/// FNV-1a a 64 bit: identifica un programma per nome tra un avvio e l'altro.
pub fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Etichetta di regione da testo (es. "pesi", "texture").
pub fn tag(name: &str) -> u32 {
    name_hash(name) as u32
}

impl Fusion {
    pub fn new(cfg: Config) -> Self {
        Self {
            vram: vec![[0; PAGE]; cfg.vram_pages],
            vram_owner: vec![None; cfg.vram_pages],
            ram: vec![[0; PAGE]; cfg.ram_pages],
            ram_owner: vec![None; cfg.ram_pages],
            zram: Vec::new(),
            ssd: Swap::new(cfg.ssd_pages, Vault::new(cfg.key, 1, 512)),
            ssd_owner: HashMap::new(),
            regions: Vec::new(),
            programs: Vec::new(),
            profiles: HashMap::new(),
            committed: 0,
            epoch: 0,
            stats: FusionStats::default(),
            contract: Stats::default(),
            cfg,
        }
    }

    pub fn mode(&self) -> Mode {
        self.cfg.mode
    }

    /// Il monolite può passare da separato a unificato (o viceversa) a caldo.
    pub fn set_mode(&mut self, mode: Mode) {
        self.cfg.mode = mode;
    }

    pub fn stats(&self) -> FusionStats {
        self.stats
    }

    /// Pagine garantite: VRAM + RAM + SSD. Zram non conta (la compressione non è garantita).
    pub fn capacity(&self) -> usize {
        self.cfg.vram_pages + self.cfg.ram_pages + self.cfg.ssd_pages
    }

    pub fn committed(&self) -> usize {
        self.committed
    }

    // ---- programmi e regioni ----

    pub fn spawn(&mut self, name: &str) -> Pid {
        self.programs.push(Program { name_hash: name_hash(name), live: true });
        Pid((self.programs.len() - 1) as u16)
    }

    fn program(&self, pid: Pid) -> Result<&Program, FusionError> {
        self.programs.get(pid.0 as usize).filter(|p| p.live).ok_or(FusionError::UnknownProgram)
    }

    /// Nuova regione di `pages` pagine. Ammessa solo se lo spazio garantito basta per tutti
    /// (nessuna promessa oltre ciò che c'è). Le pagine partono a zero, senza occupare memoria.
    pub fn alloc(&mut self, pid: Pid, region_tag: u32, pages: usize) -> Result<RegionId, FusionError> {
        let name = self.program(pid)?.name_hash;
        if pages == 0 || self.committed + pages > self.capacity() {
            self.contract.rejected += 1;
            return Err(FusionError::NoSpace);
        }
        let mut pref = [None; CHUNKS];
        if let Some(p) = self.profiles.get(&(name, region_tag)) {
            for (c, s) in pref.iter_mut().zip(p.chunks.iter()) {
                *c = s.preferred();
            }
        }
        let info = PageInfo { loc: Loc::Zero, cpu: 0, gpu: 0, last: self.epoch };
        self.regions.push(Some(Region {
            pid,
            tag: region_tag,
            pages: vec![info; pages],
            pref,
            seen: [ChunkStat::default(); CHUNKS],
        }));
        self.committed += pages;
        self.contract.accepted += 1;
        Ok(RegionId((self.regions.len() - 1) as u32))
    }

    fn region(&self, rid: RegionId) -> Result<&Region, FusionError> {
        self.regions.get(rid.0 as usize).and_then(|r| r.as_ref()).ok_or(FusionError::UnknownRegion)
    }

    fn region_mut(&mut self, rid: RegionId) -> Result<&mut Region, FusionError> {
        self.regions.get_mut(rid.0 as usize).and_then(|r| r.as_mut()).ok_or(FusionError::UnknownRegion)
    }

    /// Dove sta ora una pagina (`None` = pagina a zero, nessuna memoria).
    pub fn tier_of(&self, rid: RegionId, page: usize) -> Result<Option<Tier>, FusionError> {
        let r = self.region(rid)?;
        Ok(r.pages.get(page).ok_or(FusionError::OutOfRange)?.loc.tier())
    }

    /// Pagine della regione per livello: [Vram, Ram, Zram, Ssd, zero].
    pub fn residency(&self, rid: RegionId) -> Result<[usize; 5], FusionError> {
        let mut out = [0; 5];
        for p in &self.region(rid)?.pages {
            let i = match p.loc.tier() {
                Some(t) => t as usize,
                None => 4,
            };
            out[i] += 1;
        }
        Ok(out)
    }

    /// Libera una regione: azzera i frame, aggiorna il profilo imparato.
    pub fn free(&mut self, rid: RegionId) -> Result<(), FusionError> {
        let r = self.region(rid)?;
        let n = r.pages.len();
        for i in 0..n {
            self.take(rid, i)?;
        }
        let r = self.regions[rid.0 as usize].take().ok_or(FusionError::UnknownRegion)?;
        self.learn(&r);
        self.committed -= n;
        self.contract.completed += 1;
        Ok(())
    }

    /// Uscita del programma: libera tutte le sue regioni e impara.
    pub fn exit(&mut self, pid: Pid) -> Result<(), FusionError> {
        self.program(pid)?;
        let mine: Vec<u32> = (0..self.regions.len() as u32)
            .filter(|&i| matches!(&self.regions[i as usize], Some(r) if r.pid == pid))
            .collect();
        for i in mine {
            self.free(RegionId(i))?;
        }
        self.programs[pid.0 as usize].live = false;
        Ok(())
    }

    fn learn(&mut self, r: &Region) {
        let name = self.programs[r.pid.0 as usize].name_hash;
        let p = self.profiles.entry((name, r.tag)).or_default();
        for (old, new) in p.chunks.iter_mut().zip(r.seen.iter()) {
            // Media mobile: la prima esecuzione vale per intero, poi metà vecchio e metà nuovo.
            if p.runs == 0 {
                *old = *new;
            } else {
                old.cpu = (old.cpu + new.cpu) / 2;
                old.gpu = (old.gpu + new.gpu) / 2;
            }
        }
        p.runs += 1;
    }

    pub fn profile(&self, program: &str, region_tag: u32) -> Option<Profile> {
        self.profiles.get(&(name_hash(program), region_tag)).copied()
    }

    // ---- accesso ----

    /// Legge una pagina. Ritorna il livello da cui è stata servita.
    pub fn read(&mut self, rid: RegionId, page: usize, acc: Accessor, out: &mut [u8; PAGE]) -> Result<Tier, FusionError> {
        let t = self.touch(rid, page, acc)?;
        *out = match self.region(rid)?.pages[page].loc {
            Loc::Vram(f) => self.vram[f as usize],
            Loc::Ram(f) => self.ram[f as usize],
            _ => [0; PAGE], // pagina a zero letta senza occupare memoria
        };
        Ok(t.unwrap_or(Tier::Ram))
    }

    /// Scrive `data` da `at` nella pagina. Una pagina a zero viene materializzata.
    pub fn write(&mut self, rid: RegionId, page: usize, acc: Accessor, at: usize, data: &[u8]) -> Result<Tier, FusionError> {
        let end = at.checked_add(data.len()).filter(|&e| e <= PAGE).ok_or(FusionError::OutOfRange)?;
        let mut t = self.touch(rid, page, acc)?;
        if t.is_none() {
            let target = self.target(rid, page, acc)?;
            let spill = self.cfg.mode == Mode::Unified;
            t = Some(self.place(rid, page, [0; PAGE], target, spill)?);
        }
        let frame = match self.region(rid)?.pages[page].loc {
            Loc::Vram(f) => &mut self.vram[f as usize],
            Loc::Ram(f) => &mut self.ram[f as usize],
            _ => return Err(FusionError::Corrupt),
        };
        frame[at..end].copy_from_slice(data);
        Ok(t.unwrap_or(Tier::Ram))
    }

    /// Conta l'accesso, porta la pagina in un livello raggiungibile e paga il costo.
    /// Ritorna `None` se la pagina è a zero (nessun frame).
    fn touch(&mut self, rid: RegionId, page: usize, acc: Accessor) -> Result<Option<Tier>, FusionError> {
        let epoch = self.epoch;
        let r = self.region_mut(rid)?;
        let c = r.chunk(page);
        let p = r.pages.get_mut(page).ok_or(FusionError::OutOfRange)?;
        match acc {
            Accessor::Cpu => {
                p.cpu = p.cpu.saturating_add(1);
                r.seen[c].cpu += 1;
            }
            Accessor::Gpu => {
                p.gpu = p.gpu.saturating_add(1);
                r.seen[c].gpu += 1;
            }
        }
        p.last = epoch;
        let loc = p.loc;
        let costs = self.cfg.costs;
        let reachable = match (loc, acc, self.cfg.mode) {
            (Loc::Zero, ..) => return Ok(None),
            (Loc::Ram(_), Accessor::Cpu, _) | (Loc::Vram(_), Accessor::Gpu, _) => true,
            (Loc::Ram(_) | Loc::Vram(_), _, Mode::Unified) => true,
            _ => false,
        };
        if reachable {
            let tier = loc.tier().unwrap();
            self.stats.cost += match (tier, acc) {
                (Tier::Ram, Accessor::Cpu) => costs.cpu_ram,
                (Tier::Vram, Accessor::Cpu) => costs.cpu_vram,
                (Tier::Vram, Accessor::Gpu) => costs.gpu_vram,
                _ => costs.gpu_ram,
            };
            match tier {
                Tier::Vram => self.stats.served_vram += 1,
                _ => self.stats.served_ram += 1,
            }
            return Ok(Some(tier));
        }
        // Fault: la pagina va in un livello veloce che l'accessore può toccare.
        self.stats.faults += 1;
        let target = self.target(rid, page, acc)?;
        let spill = self.cfg.mode == Mode::Unified;
        let t = self.move_to(rid, page, target, spill)?;
        self.stats.cost += match acc {
            Accessor::Cpu => costs.cpu_ram,
            Accessor::Gpu => costs.gpu_vram,
        };
        Ok(Some(t))
    }

    /// Livello veloce dove portare una pagina per un accessore.
    fn target(&self, rid: RegionId, page: usize, acc: Accessor) -> Result<Tier, FusionError> {
        let own = match acc {
            Accessor::Cpu => Tier::Ram,
            Accessor::Gpu => Tier::Vram,
        };
        if self.cfg.mode == Mode::Separate {
            return Ok(own);
        }
        let r = self.region(rid)?;
        let learned = r.pref[r.chunk(page)];
        let tier = learned.unwrap_or(own);
        // Un livello che non esiste su questa macchina (es. niente VRAM): si usa l'altro.
        Ok(match tier {
            Tier::Vram if self.cfg.vram_pages == 0 => Tier::Ram,
            Tier::Ram if self.cfg.ram_pages == 0 => Tier::Vram,
            t => t,
        })
    }

    // ---- spostamento delle pagine ----

    /// Toglie la pagina dal suo posto (liberandolo) e ne restituisce i dati.
    fn take(&mut self, rid: RegionId, page: usize) -> Result<[u8; PAGE], FusionError> {
        let loc = self.region(rid)?.pages.get(page).ok_or(FusionError::OutOfRange)?.loc;
        let costs = self.cfg.costs;
        let data = match loc {
            Loc::Zero => [0; PAGE],
            Loc::Vram(f) => {
                self.vram_owner[f as usize] = None;
                core::mem::replace(&mut self.vram[f as usize], [0; PAGE])
            }
            Loc::Ram(f) => {
                self.ram_owner[f as usize] = None;
                core::mem::replace(&mut self.ram[f as usize], [0; PAGE])
            }
            Loc::Zram(s) => {
                let (packed, _) = self.zram[s as usize].take().ok_or(FusionError::Corrupt)?;
                self.stats.zram_bytes -= packed.len();
                self.stats.zram_pages -= 1;
                self.stats.cost += costs.zram;
                let raw = lzss::decompress(&packed, PAGE).map_err(|_| FusionError::Corrupt)?;
                raw.try_into().map_err(|_| FusionError::Corrupt)?
            }
            Loc::Ssd(b) => {
                let raw = self.ssd.page_in(b as usize).map_err(FusionError::Ssd)?;
                self.ssd.free_page(b as usize).map_err(FusionError::Ssd)?;
                self.ssd_owner.remove(&b);
                self.stats.cost += costs.ssd;
                raw.try_into().map_err(|_| FusionError::Corrupt)?
            }
        };
        self.region_mut(rid)?.pages[page].loc = Loc::Zero;
        Ok(data)
    }

    fn free_frame(&self, tier: Tier) -> Option<usize> {
        match tier {
            Tier::Vram => self.vram_owner.iter().position(|o| o.is_none()),
            Tier::Ram => self.ram_owner.iter().position(|o| o.is_none()),
            _ => None,
        }
    }

    fn heat(&self, owner: (u32, u32)) -> (u32, u32) {
        let p = &self.regions[owner.0 as usize].as_ref().unwrap().pages[owner.1 as usize];
        (p.cpu as u32 + p.gpu as u32, p.last)
    }

    /// Pagina più fredda in un livello veloce (meno accessi, poi la più vecchia).
    fn coldest(&self, tier: Tier, protect: (u32, u32)) -> Option<(u32, u32)> {
        let owners = match tier {
            Tier::Vram => &self.vram_owner,
            _ => &self.ram_owner,
        };
        owners.iter().flatten().copied().filter(|&o| o != protect).min_by_key(|&o| self.heat(o))
    }

    /// Sposta una pagina (ovunque sia) in un livello veloce. Paga il trasferimento RAM↔VRAM;
    /// decompressione e lettura da SSD le paga `take`.
    fn move_to(&mut self, rid: RegionId, page: usize, want: Tier, spill: bool) -> Result<Tier, FusionError> {
        let from = self.region(rid)?.pages[page].loc.tier();
        let data = self.take(rid, page)?;
        let t = self.place(rid, page, data, want, spill)?;
        if matches!(from, Some(Tier::Ram | Tier::Vram)) && from != Some(t) {
            self.stats.cost += self.cfg.costs.move_fast;
        }
        Ok(t)
    }

    /// Mette i dati di una pagina in un livello veloce, facendo posto se serve.
    /// Con `spill` (modo unificato), se il livello voluto è pieno ma l'altro ha posto si usa
    /// l'altro: la VRAM libera fa da RAM e viceversa, invece di mandare giù una pagina.
    fn place(&mut self, rid: RegionId, page: usize, data: [u8; PAGE], want: Tier, spill: bool) -> Result<Tier, FusionError> {
        let me = (rid.0, page as u32);
        let other = if want == Tier::Vram { Tier::Ram } else { Tier::Vram };
        let tier = if self.free_frame(want).is_some() {
            want
        } else if spill && self.free_frame(other).is_some() {
            other
        } else if self.tier_pages(want) > 0 {
            want
        } else {
            other
        };
        if self.free_frame(tier).is_none() {
            let victim = self.coldest(tier, me).ok_or(FusionError::NoSpace)?;
            self.evict(victim, tier)?;
        }
        let f = self.free_frame(tier).ok_or(FusionError::NoSpace)?;
        self.store_fast(me, data, tier, f)?;
        self.stats.migrations += 1;
        Ok(tier)
    }

    fn store_fast(&mut self, owner: (u32, u32), data: [u8; PAGE], tier: Tier, f: usize) -> Result<(), FusionError> {
        let loc = match tier {
            Tier::Vram => {
                self.vram[f] = data;
                self.vram_owner[f] = Some(owner);
                Loc::Vram(f as u32)
            }
            _ => {
                self.ram[f] = data;
                self.ram_owner[f] = Some(owner);
                Loc::Ram(f as u32)
            }
        };
        self.region_mut(RegionId(owner.0))?.pages[owner.1 as usize].loc = loc;
        Ok(())
    }

    /// Libera il frame di una vittima in un livello veloce. In modo unificato, se l'altro livello
    /// veloce ha posto, la vittima ci va (resta in memoria veloce); altrimenti scende.
    fn evict(&mut self, victim: (u32, u32), from: Tier) -> Result<(), FusionError> {
        let other = if from == Tier::Vram { Tier::Ram } else { Tier::Vram };
        if self.cfg.mode == Mode::Unified {
            if let Some(f) = self.free_frame(other) {
                let data = self.take(RegionId(victim.0), victim.1 as usize)?;
                self.store_fast(victim, data, other, f)?;
                self.stats.migrations += 1;
                self.stats.cost += self.cfg.costs.move_fast;
                return Ok(());
            }
        }
        self.demote(victim)
    }

    fn tier_pages(&self, t: Tier) -> usize {
        match t {
            Tier::Vram => self.cfg.vram_pages,
            Tier::Ram => self.cfg.ram_pages,
            _ => 0,
        }
    }

    /// Manda una pagina in un livello lento: a zero non occupa nulla; se si comprime bene va in
    /// Zram (se c'è budget), altrimenti su SSD.
    fn demote(&mut self, owner: (u32, u32)) -> Result<(), FusionError> {
        let (rid, page) = (RegionId(owner.0), owner.1 as usize);
        let data = self.take(rid, page)?;
        self.stats.migrations += 1;
        if data.iter().all(|&b| b == 0) {
            return Ok(()); // resta Loc::Zero
        }
        let costs = self.cfg.costs;
        let packed = lzss::compress(&data);
        if packed.len() <= PAGE * 3 / 4 && self.stats.zram_bytes + packed.len() <= self.cfg.zram_bytes {
            self.stats.cost += costs.zram;
            self.stats.zram_bytes += packed.len();
            self.stats.zram_pages += 1;
            let slot = match self.zram.iter().position(|z| z.is_none()) {
                Some(s) => s,
                None => {
                    self.zram.push(None);
                    self.zram.len() - 1
                }
            };
            self.zram[slot] = Some((packed, owner));
            self.region_mut(rid)?.pages[page].loc = Loc::Zram(slot as u32);
            return Ok(());
        }
        self.stats.cost += costs.ssd;
        let b = self.ssd.page_out(&data).map_err(FusionError::Ssd)? as u32;
        self.ssd_owner.insert(b, owner);
        self.region_mut(rid)?.pages[page].loc = Loc::Ssd(b);
        Ok(())
    }

    // ---- ribilanciamento ----

    /// Un passo di ribilanciamento, al massimo `budget` spostamenti:
    /// 1. le pagine calde nei livelli lenti salgono, e quelle calde nel livello veloce "sbagliato"
    ///    (es. usate dalla GPU ma in RAM) vanno nel livello che il loro uso preferisce;
    /// 2. se RAM o VRAM hanno meno pagine libere della riserva, le più fredde scendono;
    /// 3. i contatori decadono a metà e l'epoca avanza.
    /// Ritorna gli spostamenti fatti.
    pub fn rebalance(&mut self, budget: usize) -> Result<usize, FusionError> {
        let mut moves = 0;
        // 1. promozioni, dalla pagina più calda.
        let mut hot: Vec<(u32, RegionId, usize, Tier)> = Vec::new();
        for (ri, r) in self.regions.iter().enumerate() {
            let Some(r) = r else { continue };
            for (pi, p) in r.pages.iter().enumerate() {
                let heat = p.cpu + p.gpu;
                if heat < HOT || p.loc == Loc::Zero {
                    continue;
                }
                let want = ChunkStat { cpu: p.cpu as u32, gpu: p.gpu as u32 }.preferred().unwrap();
                let want = match want {
                    Tier::Vram if self.cfg.vram_pages == 0 => Tier::Ram,
                    Tier::Ram if self.cfg.ram_pages == 0 => Tier::Vram,
                    t => t,
                };
                if p.loc.tier() != Some(want) {
                    hot.push((heat as u32, RegionId(ri as u32), pi, want));
                }
            }
        }
        hot.sort_by(|a, b| b.0.cmp(&a.0));
        for (heat, rid, page, want) in hot {
            if moves >= budget {
                break;
            }
            // Si sposta solo se c'è posto o se la vittima è più fredda: niente ping-pong.
            let me = (rid.0, page as u32);
            let ok = self.free_frame(want).is_some()
                || self.coldest(want, me).is_some_and(|v| self.heat(v).0 < heat);
            if !ok {
                continue;
            }
            // Il livello è scelto qui: niente ripiego sull'altro livello veloce.
            self.move_to(rid, page, want, false)?;
            moves += 1;
        }
        // 2. riserva: le pagine fredde scendono.
        for tier in [Tier::Ram, Tier::Vram] {
            loop {
                if moves >= budget {
                    break;
                }
                let owners = if tier == Tier::Vram { &self.vram_owner } else { &self.ram_owner };
                let free = owners.iter().filter(|o| o.is_none()).count();
                if free >= self.cfg.reserve_pages.min(self.tier_pages(tier)) {
                    break;
                }
                let Some(v) = self.coldest(tier, (u32::MAX, u32::MAX)) else { break };
                let p = self.regions[v.0 as usize].as_ref().unwrap().pages[v.1 as usize];
                if self.epoch.saturating_sub(p.last) < COLD_EPOCHS {
                    break; // nessuna pagina davvero fredda: meglio non toccare
                }
                self.demote(v)?;
                moves += 1;
            }
        }
        // 3. decadimento.
        for r in self.regions.iter_mut().flatten() {
            for p in r.pages.iter_mut() {
                p.cpu /= 2;
                p.gpu /= 2;
            }
        }
        self.epoch += 1;
        Ok(moves)
    }

    // ---- profili persistenti ----

    /// Profili imparati in un formato binario con CRC-32C, da salvare su disco.
    pub fn export_profiles(&self) -> Vec<u8> {
        let mut keys: Vec<_> = self.profiles.keys().copied().collect();
        keys.sort();
        let mut out = b"HFP1".to_vec();
        out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        for k in keys {
            let p = &self.profiles[&k];
            out.extend_from_slice(&k.0.to_le_bytes());
            out.extend_from_slice(&k.1.to_le_bytes());
            out.extend_from_slice(&p.runs.to_le_bytes());
            for c in &p.chunks {
                out.extend_from_slice(&c.cpu.to_le_bytes());
                out.extend_from_slice(&c.gpu.to_le_bytes());
            }
        }
        let crc = checksum(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// Reimporta i profili (es. dopo un riavvio). Dati alterati: nulla cambia.
    pub fn import_profiles(&mut self, data: &[u8]) -> Result<usize, FusionError> {
        const ENTRY: usize = 8 + 4 + 4 + CHUNKS * 8;
        if data.len() < 12 || &data[..4] != b"HFP1" {
            return Err(FusionError::Corrupt);
        }
        let (body, crc) = data.split_at(data.len() - 4);
        if checksum(body).to_le_bytes() != crc {
            return Err(FusionError::Corrupt);
        }
        let n = u32::from_le_bytes(body[4..8].try_into().unwrap()) as usize;
        if body.len() != 8 + n * ENTRY {
            return Err(FusionError::Corrupt);
        }
        let u32_at = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        for e in body[8..].chunks(ENTRY) {
            let name = u64::from_le_bytes(e[..8].try_into().unwrap());
            let mut p = Profile { runs: u32_at(e, 12), chunks: [ChunkStat::default(); CHUNKS] };
            for (i, c) in p.chunks.iter_mut().enumerate() {
                c.cpu = u32_at(e, 16 + i * 8);
                c.gpu = u32_at(e, 20 + i * 8);
            }
            self.profiles.insert((name, u32_at(e, 8)), p);
        }
        Ok(n)
    }
}

impl Microkernel for Fusion {
    fn manifest(&self) -> Manifest {
        FUSION_MANIFEST
    }
    fn status(&self) -> Status {
        Status::Ready
    }
    fn stats(&self) -> Stats {
        self.contract
    }
}
