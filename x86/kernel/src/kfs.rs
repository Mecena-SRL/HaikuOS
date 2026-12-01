//! Kintsugi nel kernel: il file system copy-on-write di HaikuOS sul disco ATA primario slave.
//! All'avvio monta il pool (o lo crea se il disco è vuoto), verifica l'integrità con uno
//! scrub e aggiorna in modo atomico un contatore di avvii. Logica e test: `kintsugi/`.

use crate::{ata, kprintln, rtc, timer};
use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, Error, Pool, BS};

const SPB: u64 = (BS / 512) as u64;

/// Disco ATA slave visto a blocchi da 4 KB.
pub struct AtaSlave {
    blocks: u64,
}

impl AtaSlave {
    pub fn probe() -> Option<AtaSlave> {
        let s = ata::sectors(true)? as u64;
        Some(AtaSlave { blocks: s / SPB })
    }
}

impl BlockDevice for AtaSlave {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks_mut(512).enumerate() {
            let s: &mut [u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::read_sector_on(true, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks(512).enumerate() {
            let s: &[u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::write_sector_on(true, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        // Ogni scrittura PIO termina già con FLUSH CACHE.
        Ok(())
    }
}

fn seed() -> Vec<u8> {
    let (h, m) = rtc::time();
    let mut s = Vec::from(timer::now_us().to_le_bytes());
    s.push(h);
    s.push(m);
    s
}

fn run(dev: AtaSlave) -> Result<(u64, u32, u64), Error> {
    let fresh;
    let mut p = match Pool::mount(alloc::vec![Some(Box::new(AtaSlave { blocks: dev.blocks }) as Box<dyn BlockDevice>)], &seed()) {
        Ok(p) => {
            fresh = false;
            p
        }
        Err(_) => {
            fresh = true;
            Pool::format(alloc::vec![Box::new(dev) as Box<dyn BlockDevice>], &seed())?
        }
    };
    let fs = p.find("root").ok_or(Error::NotFound)?;
    let boots = match p.read_file(fs, "/sistema/avvii") {
        Ok(b) if b.len() == 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => 0,
    } + 1;
    p.mkdir_all(fs, "/sistema")?;
    p.write_file(fs, "/sistema/avvii", &boots.to_le_bytes())?;
    p.write_file(fs, "/sistema/ultimo.txt", format!("avvio {} - kintsugi\n", boots).as_bytes())?;
    p.sync()?;
    let rep = p.scrub()?;
    if rep.lost > 0 {
        return Err(Error::Corrupt);
    }
    let _ = fresh;
    Ok((p.txg(), boots, rep.blocks))
}

/// Chiamata all'avvio. Nessun disco slave: il file system resta spento.
pub fn boot() {
    let Some(dev) = AtaSlave::probe() else {
        kprintln!("[avviso] Kintsugi: nessun disco dati (ATA slave)");
        return;
    };
    let mb = dev.blocks * BS as u64 >> 20;
    let t0 = timer::now_us();
    match run(dev) {
        Ok((txg, boots, blocks)) => {
            let ms = (timer::now_us() - t0) / 1000;
            kprintln!(&format!("[ok] Kintsugi: pool da {} MB montato, avvio n. {} salvato (txg {}, {} blocchi verificati, {} ms)", mb, boots, txg, blocks, ms));
        }
        Err(e) => kprintln!(&format!("[errore] Kintsugi: {:?}", e)),
    }
}
