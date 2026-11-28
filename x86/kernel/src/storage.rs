//! Salvataggi persistenti sul disco ATA, in un'area riservata a `SAVE_LBA`
//! (mkimage.py tiene libero quel settore e i successivi). Formato: `haiku_memcore::save`.
//! Il trait `Storage` è identico a quello dei giochi (games/platformer/src/storage.rs).
use crate::ata::{read_sector, write_sector};
use haiku_memcore::save::{checksum, header, parse};

pub const SAVE_LBA: u32 = 4000;
const DATA_SECTORS: usize = 63;
pub const MAX_LEN: usize = DATA_SECTORS * 512;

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
        let mut h = [0u8; 512];
        if !read_sector(SAVE_LBA, &mut h) {
            return 0;
        }
        let Some((len, sum)) = parse(&h) else { return 0 };
        if len == 0 || len > MAX_LEN || len > out.len() {
            return 0;
        }
        let mut buf = [0u8; 512];
        for (s, chunk) in out[..len].chunks_mut(512).enumerate() {
            if !read_sector(SAVE_LBA + 1 + s as u32, &mut buf) {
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
        if data.is_empty() || data.len() > MAX_LEN {
            return false;
        }
        // Invalida prima l'intestazione: un salvataggio interrotto non viene letto.
        if !write_sector(SAVE_LBA, &[0u8; 512]) {
            return false;
        }
        let mut buf = [0u8; 512];
        for (s, chunk) in data.chunks(512).enumerate() {
            buf.fill(0);
            buf[..chunk.len()].copy_from_slice(chunk);
            if !write_sector(SAVE_LBA + 1 + s as u32, &buf) {
                return false;
            }
        }
        // Intestazione per ultima: è il punto di commit.
        write_sector(SAVE_LBA, &header(data.len(), checksum(data)))
    }
}
