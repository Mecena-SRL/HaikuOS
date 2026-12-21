//! Il pool di sistema visto da Dischi. L'app non apre mai il pool da sé (un secondo montaggio
//! di un pool in uso lo corromperebbe): chiede tutto a chi lo ha montato, il kernel (`kfs`),
//! attraverso [`PoolHost`].

use crate::prelude::*;
use crate::gpt::{Guid, Part};
use crate::sector::Dev;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolDev {
    /// Nome leggibile (disco e partizione, es. "ahci0p2").
    pub name: String,
    pub total: u64,
    pub free: u64,
    /// Tolto dal pool (l'indice resta, i blocchi spostati passano dalla rilocazione).
    pub removed: bool,
    /// SSD o NVMe (livello veloce del tiering).
    pub fast: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolStatus {
    pub devices: Vec<PoolDev>,
    pub total: u64,
    pub free: u64,
    pub datasets: Vec<String>,
    pub txg: u64,
}

impl PoolStatus {
    /// Dischi attivi (non rimossi).
    pub fn active(&self) -> usize {
        self.devices.iter().filter(|d| !d.removed).count()
    }
}

/// Operazioni sul pool di sistema montato.
pub trait PoolHost {
    fn status(&mut self) -> Option<PoolStatus>;
    /// Aggiunge al pool la partizione `part` (vuota, di tipo Kintsugi) del disco `dev`.
    fn add(&mut self, dev: Dev, part: &Part, name: String) -> Result<(), String>;
    /// Toglie un disco: i suoi blocchi vengono spostati sugli altri prima.
    fn remove(&mut self, idx: usize) -> Result<(), String>;
    /// Verifica e ripara (scrub); ritorna il rapporto.
    fn scrub(&mut self) -> Result<String, String>;
    /// TRIM dello spazio libero; ritorna i byte segnalati.
    fn trim(&mut self) -> Result<u64, String>;
    /// GUID delle partizioni usate dal pool (da proteggere).
    fn members(&self) -> Vec<Guid>;
}
