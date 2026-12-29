//! Il disco ATA come dispositivo di Kintsugi, e quando un disco si può formattare. Lo usano i kernel a 64 e 32 bit.
use crate::ata;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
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

/// Un disco del registro `blkdev`, condiviso tra chi lo legge a blocchi e chi ne chiede la salute.
pub type Raw = Rc<RefCell<Box<dyn haiku_blk::Block>>>;

/// Un disco del registro `blkdev` (NVMe, AHCI) come dispositivo di Kintsugi: blocchi da 4 KiB
/// tradotti in settori logici (512 o 4096 byte), TRIM se il disco lo dichiara.
pub struct BlkDisk {
    pub dev: Raw,
    per_block: u64,
    blocks: u64,
    /// Byte al massimo in un gruppo di richieste: il gruppo passa da un buffer.
    pub max: usize,
}

impl BlkDisk {
    /// Quante richieste di queste lunghezze stanno in un gruppo: uno se il disco non ha una coda.
    fn group(&self, len: impl Iterator<Item = usize>) -> usize {
        if self.dev.borrow().tuning().depth < 2 {
            return 1;
        }
        let mut sum = 0usize;
        len.take_while(|l| {
            sum += l;
            sum <= self.max
        })
        .count()
        .max(1)
    }

    /// La tabella dei tratti in coda ai dati (`haiku_blk::batch`).
    fn entries(&self, b: &mut Vec<u8>, r: impl Iterator<Item = (u64, usize)>) {
        for (lba, len) in r {
            b.extend_from_slice(&haiku_blk::batch::entry(lba * self.per_block, (len / BS) as u64 * self.per_block));
        }
    }

    pub fn new(dev: Box<dyn haiku_blk::Block>) -> Option<BlkDisk> {
        let ss = dev.info().sector_size as u64;
        if ss == 0 || BS as u64 % ss != 0 {
            return None;
        }
        let per_block = BS as u64 / ss;
        let blocks = dev.info().sectors / per_block;
        Some(BlkDisk { dev: Rc::new(RefCell::new(dev)), per_block, blocks, max: 128 << 10 })
    }
}

impl BlockDevice for BlkDisk {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.dev.borrow_mut().read(lba * self.per_block, buf).map_err(|_| DevError)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.dev.borrow_mut().write(lba * self.per_block, buf).map_err(|_| DevError)
    }
    fn read_many(&mut self, r: &mut [(u64, Vec<u8>)]) -> Vec<bool> {
        let mut ok = Vec::with_capacity(r.len());
        while ok.len() < r.len() {
            let (from, n) = (ok.len(), self.group(r[ok.len()..].iter().map(|r| r.1.len())));
            let part = &mut r[from..from + n];
            if n > 1 {
                let mut b = alloc::vec![0u8; part.iter().map(|r| r.1.len()).sum()];
                self.entries(&mut b, part.iter().map(|r| (r.0, r.1.len())));
                if self.dev.borrow_mut().read_many(n, &mut b).is_ok() {
                    let mut b = &b[..];
                    for (_, d) in part {
                        let (x, y) = b.split_at(d.len());
                        d.copy_from_slice(x);
                        b = y;
                    }
                    ok.resize(from + n, true);
                    continue;
                }
            }
            // Da soli: si vede quali non riescono.
            for (lba, d) in part {
                ok.push(self.read(*lba, d).is_ok());
            }
        }
        ok
    }
    fn write_many(&mut self, w: &[(u64, &[u8])]) -> Vec<bool> {
        let mut ok = Vec::with_capacity(w.len());
        while ok.len() < w.len() {
            let from = ok.len();
            let part = &w[from..from + self.group(w[from..].iter().map(|w| w.1.len()))];
            if part.len() > 1 {
                let mut b = Vec::with_capacity(part.iter().map(|w| w.1.len() + haiku_blk::batch::ENTRY).sum());
                part.iter().for_each(|w| b.extend_from_slice(w.1));
                self.entries(&mut b, part.iter().map(|w| (w.0, w.1.len())));
                if self.dev.borrow_mut().write_many(part.len(), &b).is_ok() {
                    ok.resize(from + part.len(), true);
                    continue;
                }
            }
            for (lba, d) in part {
                ok.push(self.write(*lba, d).is_ok());
            }
        }
        ok
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.dev.borrow_mut().flush().map_err(|_| DevError)
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        if !self.dev.borrow().info().trim {
            return Ok(());
        }
        self.dev.borrow_mut().discard(lba * self.per_block, n * self.per_block).map_err(|_| DevError)
    }
    fn rotational(&self) -> bool {
        self.dev.borrow().info().rotational == Some(true)
    }
}
