//! Il disco ATA come dispositivo di Kintsugi, e quando un disco si può formattare. Lo usano i kernel a 64 e 32 bit.
use crate::ata;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use kintsugi::dev::DevError;
use kintsugi::part::{self, Slice};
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
fn blank(d: &mut dyn BlockDevice) -> bool {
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

/// Ruolo di un dispositivo (disco intero o partizione) per il pool di sistema.
pub enum Role {
    /// Contiene già un pool Kintsugi.
    Member(Box<dyn BlockDevice>),
    /// Vuoto: si può formattare.
    Blank(Box<dyn BlockDevice>),
    /// Dati sconosciuti: non si tocca.
    Foreign,
}

/// Dove sta un dispositivo candidato: disco (indice in `disks`) e partizione (GUID) o disco intero.
pub type Place = (usize, Option<[u8; 16]>);

/// Esamina un disco: partizioni Kintsugi della GPT, oppure disco intero.
pub fn classify(idx: usize, name: &str, dev: &part::Shared, out: &mut Vec<(String, Place, Role)>) {
    let gpt = part::read_gpt(&mut **dev.borrow_mut());
    if let Some(parts) = gpt {
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.is_kintsugi()) {
            let Some(mut s) = Slice::new(dev.clone(), p) else { continue };
            let label = format!("{}p{}", name, i + 1);
            let place = (idx, Some(p.guid));
            if part::has_pool(&mut s) {
                out.push((label, place, Role::Member(Box::new(s))));
            } else if blank(&mut s) {
                out.push((label, place, Role::Blank(Box::new(s))));
            } else {
                out.push((label, place, Role::Foreign));
            }
        }
        return;
    }
    let blocks = dev.borrow().blocks();
    let mut s = Slice { dev: dev.clone(), start: 0, blocks };
    let place = (idx, None);
    if part::has_pool(&mut s) {
        out.push((String::from(name), place, Role::Member(Box::new(s))));
    } else if blank(&mut s) {
        out.push((String::from(name), place, Role::Blank(Box::new(s))));
    } else {
        out.push((String::from(name), place, Role::Foreign));
    }
}
