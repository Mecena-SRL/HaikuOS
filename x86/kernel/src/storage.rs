//! Salvataggi persistenti sul disco ATA, in un'area riservata a `SAVE_LBA`
//! (mkimage.py tiene libero quel settore e i successivi). Formato: `haiku_memcore::save`.
//! Il trait `Storage` è identico a quello dei giochi (games/platformer/src/storage.rs).
use crate::ata::{read_sector, write_sector};
use haiku_memcore::save::{checksum, header, parse};

pub const SAVE_LBA: u32 = 222512;
const DATA_SECTORS: usize = 63;
/// Profilo macchina (docs/machine-profile.md): subito dopo l'area dei salvataggi, un settore di dati.
pub const PROFILE: Area = Area { lba: SAVE_LBA + 1 + DATA_SECTORS as u32, sectors: 1 };

pub trait Storage {
    /// Legge l'ultimo salvataggio in `out`; restituisce i byte letti (0 = nessun salvataggio valido).
    fn load(&self, out: &mut [u8]) -> usize;
    /// Scrive il salvataggio; `false` se non riuscito.
    fn save(&mut self, data: &[u8]) -> bool;
}

/// Salvataggio su disco ATA primario.
pub struct Disk;

impl Storage for Disk {
    fn load(&self, out: &mut [u8]) -> usize {
        Area { lba: SAVE_LBA, sectors: DATA_SECTORS }.load(out)
    }

    fn save(&mut self, data: &[u8]) -> bool {
        Area { lba: SAVE_LBA, sectors: DATA_SECTORS }.save(data)
    }
}

/// Un'area del disco: un settore di intestazione a `lba`, poi `sectors` settori di dati.
#[derive(Clone, Copy)]
pub struct Area {
    pub lba: u32,
    pub sectors: usize,
}

impl Storage for Area {
    fn load(&self, out: &mut [u8]) -> usize {
        let (base, max) = (self.lba, self.sectors * 512);
        let mut h = [0u8; 512];
        if !read_sector(base, &mut h) {
            return 0;
        }
        let Some((len, sum)) = parse(&h) else { return 0 };
        if len == 0 || len > max || len > out.len() {
            return 0;
        }
        let mut buf = [0u8; 512];
        for (s, chunk) in out[..len].chunks_mut(512).enumerate() {
            if !read_sector(base + 1 + s as u32, &mut buf) {
                return 0;
            }
            chunk.copy_from_slice(&buf[..chunk.len()]);
        }
        if checksum(&out[..len]) != sum {
            return 0;
        }
        len
    }

    fn save(&mut self, data: &[u8]) -> bool {
        let base = self.lba;
        // Su un disco che non è il nostro questi settori sono dati di qualcun altro.
        if data.is_empty() || data.len() > self.sectors * 512 || !crate::fs::superblock(&mut [0; 512]) {
            return false;
        }
        // Invalida prima l'intestazione: un salvataggio interrotto non viene letto.
        if !write_sector(base, &[0u8; 512]) {
            return false;
        }
        let mut buf = [0u8; 512];
        for (s, chunk) in data.chunks(512).enumerate() {
            buf.fill(0);
            buf[..chunk.len()].copy_from_slice(chunk);
            if !write_sector(base + 1 + s as u32, &buf) {
                return false;
            }
        }
        // Intestazione per ultima: è il punto di commit.
        write_sector(base, &header(data.len(), checksum(data)))
    }
}
