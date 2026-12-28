//! Il disco ATA come dispositivo di Kintsugi, e quando un disco si può formattare. Lo usano i kernel a 64 e 32 bit.
use crate::ata;
use alloc::string::String;
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, BS};

const SPB: u64 = (BS / 512) as u64;

pub struct AtaDisk {
    slave: bool,
    blocks: u64,
    rotational: bool,
    pub model: String,
}

impl AtaDisk {
    pub fn probe(slave: bool) -> Option<AtaDisk> {
        let sectors = ata::sectors(slave)?;
        // Classe SSD/HDD dalla parola 217 di IDENTIFY (non dichiarata: come SSD).
        let id = ata::identify(slave).map(|id| haiku_blk::ata::identify(&id));
        let rotational = id.as_ref().map(|i| i.rotational == Some(true)).unwrap_or(false);
        let model = id.map(|i| String::from(i.model.as_str().trim())).unwrap_or_else(|| String::from("Disco IDE"));
        Some(AtaDisk { slave, blocks: sectors as u64 / SPB, rotational, model })
    }
}

impl BlockDevice for AtaDisk {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks_mut(512).enumerate() {
            let s: &mut [u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::read_sector_on(self.slave, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks(512).enumerate() {
            let s: &[u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::write_sector_on(self.slave, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        // Ogni scrittura PIO termina già con FLUSH CACHE.
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.rotational
    }
}

/// Un disco è vuoto se le aree delle etichette (inizio e fine) sono tutte a zero.
pub fn blank(d: &mut dyn BlockDevice) -> bool {
    let n = d.blocks();
    if n < 128 {
        return false;
    }
    let mut b = alloc::vec![0u8; BS];
    for lba in (0..16).chain(n - 16..n) {
        if d.read(lba, &mut b).is_err() || b.iter().any(|x| *x != 0) {
            return false;
        }
    }
    true
}

