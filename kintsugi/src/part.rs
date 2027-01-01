//! Partizioni GPT in sola lettura, per trovare i pool Kintsugi dentro le partizioni (create per
//! esempio dall'app Dischi). Verifica la CRC di intestazione e voci; se la copia primaria è
//! rotta usa quella di riserva. `Slice`: una partizione vista come dispositivo a blocchi.

use crate::dev::{BlockDevice, DevError, BS};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

const SECTOR: u64 = 512;
const SPB: u64 = BS as u64 / SECTOR;

/// Tipo GPT delle partizioni Kintsugi: 4B494E54-5355-4749-A0B0-4861696B754F (byte su disco).
pub const KINTSUGI_TYPE: [u8; 16] = [0x54, 0x4E, 0x49, 0x4B, 0x55, 0x53, 0x49, 0x47, 0xA0, 0xB0, 0x48, 0x61, 0x69, 0x6B, 0x75, 0x4F];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition {
    pub type_guid: [u8; 16],
    /// GUID univoco della partizione.
    pub guid: [u8; 16],
    pub first: u64,
    /// Settori da 512 byte.
    pub sectors: u64,
}

impl Partition {
    pub fn is_kintsugi(&self) -> bool {
        self.type_guid == KINTSUGI_TYPE
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn read_sectors(d: &mut dyn BlockDevice, lba: u64, n: u64) -> Option<Vec<u8>> {
    let b0 = lba / SPB;
    let b1 = (lba + n + SPB - 1) / SPB;
    if b1 > d.blocks() {
        return None;
    }
    let mut buf = vec![0u8; ((b1 - b0) * BS as u64) as usize];
    d.read(b0, &mut buf).ok()?;
    let o = ((lba - b0 * SPB) * SECTOR) as usize;
    Some(buf[o..o + (n * SECTOR) as usize].to_vec())
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn le64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

fn copy(d: &mut dyn BlockDevice, lba: u64) -> Option<Vec<Partition>> {
    let total = d.blocks() * SPB;
    let h = read_sectors(d, lba, 1)?;
    if &h[0..8] != b"EFI PART" {
        return None;
    }
    let hs = le32(&h, 12) as usize;
    if !(92..=512).contains(&hs) || le64(&h, 24) != lba {
        return None;
    }
    let mut hh = h[..hs].to_vec();
    hh[16..20].fill(0);
    if crc32(&hh) != le32(&h, 16) {
        return None;
    }
    let (elba, n, es) = (le64(&h, 72), le32(&h, 80) as usize, le32(&h, 84) as usize);
    if es < 128 || es % 8 != 0 || n == 0 || n > 4096 {
        return None;
    }
    let bytes = n * es;
    let arr = read_sectors(d, elba, (bytes as u64 + SECTOR - 1) / SECTOR)?;
    if crc32(&arr[..bytes]) != le32(&h, 88) {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..n {
        let e = &arr[i * es..i * es + es];
        if e[..16].iter().all(|b| *b == 0) {
            continue;
        }
        let (first, last) = (le64(e, 32), le64(e, 40));
        if last < first || last >= total {
            return None;
        }
        let mut t = [0u8; 16];
        t.copy_from_slice(&e[..16]);
        let mut g = [0u8; 16];
        g.copy_from_slice(&e[16..32]);
        out.push(Partition { type_guid: t, guid: g, first, sectors: last + 1 - first });
    }
    Some(out)
}

/// Partizioni del disco, o `None` se non c'è una GPT valida (né primaria né di riserva).
pub fn read_gpt(d: &mut dyn BlockDevice) -> Option<Vec<Partition>> {
    let n = d.blocks() * SPB;
    if n < 64 {
        return None;
    }
    copy(d, 1).or_else(|| copy(d, n - 1))
}

/// Disco condiviso tra più partizioni.
pub type Shared = Rc<RefCell<Box<dyn BlockDevice>>>;

/// Una partizione come dispositivo a blocchi da 4 KiB (deve essere allineata a 4 KiB).
pub struct Slice {
    pub dev: Shared,
    pub start: u64,
    pub blocks: u64,
}

impl Slice {
    /// `None` se la partizione non è allineata ai blocchi da 4 KiB.
    pub fn new(dev: Shared, p: &Partition) -> Option<Slice> {
        if p.first % SPB != 0 || p.sectors < SPB {
            return None;
        }
        Some(Slice { dev, start: p.first / SPB, blocks: p.sectors / SPB })
    }
}

impl BlockDevice for Slice {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        if lba + (buf.len() / BS) as u64 > self.blocks {
            return Err(DevError);
        }
        self.dev.borrow_mut().read(self.start + lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        if lba + (buf.len() / BS) as u64 > self.blocks {
            return Err(DevError);
        }
        self.dev.borrow_mut().write(self.start + lba, buf)
    }
    fn read_many(&mut self, r: &mut [(u64, Vec<u8>)]) -> Vec<bool> {
        if r.iter().any(|(lba, b)| lba + (b.len() / BS) as u64 > self.blocks) {
            return r.iter_mut().map(|(lba, b)| self.read(*lba, b).is_ok()).collect();
        }
        r.iter_mut().for_each(|r| r.0 += self.start);
        let ok = self.dev.borrow_mut().read_many(r);
        r.iter_mut().for_each(|r| r.0 -= self.start);
        ok
    }
    fn write_many(&mut self, w: &[(u64, &[u8])]) -> Vec<bool> {
        if w.iter().any(|(lba, b)| lba + (b.len() / BS) as u64 > self.blocks) {
            return w.iter().map(|(lba, b)| self.write(*lba, b).is_ok()).collect();
        }
        let w: Vec<(u64, &[u8])> = w.iter().map(|&(lba, b)| (lba + self.start, b)).collect();
        self.dev.borrow_mut().write_many(&w)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.dev.borrow_mut().flush()
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        if lba + n > self.blocks {
            return Err(DevError);
        }
        self.dev.borrow_mut().discard(self.start + lba, n)
    }
    fn rotational(&self) -> bool {
        self.dev.borrow().rotational()
    }
}

/// Il dispositivo contiene superblocchi Kintsugi (un pool, su disco intero o partizione), anche cifrati.
pub fn has_pool(d: &mut dyn BlockDevice) -> bool {
    crate::velo::veiled(d) || !crate::io::Io::scan_sbs(d).is_empty()
}

/// Posto del dispositivo nel suo pool (indice in `Pool::devices`), dal suo superblocco più recente.
/// `Pool::mount` mette ogni disco a questo posto, qualunque sia l'ordine in cui lo riceve, ma solo se
/// il GUID (il secondo valore) è ancora quello di `Pool::device_guid`: se no è un disco sostituito
/// o tolto, che conserva la vecchia etichetta.
pub fn slot(d: &mut dyn BlockDevice) -> Option<(usize, [u8; 16])> {
    let (sb, me) = crate::io::Io::scan_sbs(d).into_iter().max_by_key(|(sb, _)| sb.txg)?;
    Some((me, sb.devs.get(me)?.guid))
}
