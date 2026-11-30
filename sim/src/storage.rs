//! Microkernel storage nel simulatore: blocchi a dimensione fissa con checksum per blocco.
//! Un blocco alterato si rileva alla lettura. Nessun hardware reale.
//!
//! Checksum: CRC-32C (Castagnoli, come ext4, Btrfs, iSCSI) calcolato sul numero di blocco più i
//! dati. Rileva ogni errore di 1-3 bit e ogni burst fino a 32 bit; e, perché il numero di blocco
//! entra nel calcolo, rileva anche una scrittura finita nel blocco sbagliato (misdirected write).
//! Regole: docs/resource-microkernels.md; metadati: docs/filesystem-roadmap.md.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Stats, Status};

/// Manifest del driver storage generico: funziona su tutte le architetture con blocchi.
pub const STORAGE_MANIFEST: Manifest = Manifest {
    name: "storage-generic",
    kind: Kind::Storage,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 2 * 1024,
    queue_depth: 4,
    deps: &[],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageError {
    OutOfRange,
    BadSize,
    /// Checksum non corrispondente: il blocco è alterato.
    Corrupt,
    /// Microkernel fermo: niente scritture. Le letture restano.
    Halted,
}

/// Tabella CRC-32C (polinomio riflesso 0x82F63B78), calcolata a compilazione.
const CRC32C_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0x82F6_3B78 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

fn crc32c_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc = CRC32C_TABLE[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
}

/// CRC-32C. Solo per rilevare alterazioni accidentali, non come firma (per quella: crypto).
pub fn checksum(data: &[u8]) -> u32 {
    !crc32c_update(!0, data)
}

/// Checksum di un blocco: lega i dati al loro indirizzo.
pub fn block_checksum(idx: usize, data: &[u8]) -> u32 {
    !crc32c_update(crc32c_update(!0, &(idx as u64).to_le_bytes()), data)
}

/// Esito di una verifica completa del disco.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrub {
    pub checked: usize,
    pub corrupt: usize,
    /// Primo blocco alterato, se c'è.
    pub first_bad: Option<usize>,
}

pub struct Device {
    running: bool,
    block_bytes: usize,
    blocks: Vec<Vec<u8>>,
    sums: Vec<u32>,
    stats: Stats,
    /// Letture fallite per checksum dall'avvio.
    corrupt_reads: u32,
}

impl Device {
    pub fn new(block_count: usize, block_bytes: usize) -> Self {
        let zero = vec![0u8; block_bytes];
        Self {
            running: true,
            block_bytes,
            blocks: vec![zero.clone(); block_count],
            sums: (0..block_count).map(|i| block_checksum(i, &zero)).collect(),
            stats: Stats::default(),
            corrupt_reads: 0,
        }
    }

    pub fn block_bytes(&self) -> usize {
        self.block_bytes
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Ferma le scritture. Le letture restano per svuotare il disco.
    pub fn halt(&mut self) {
        self.running = false;
    }

    pub fn write(&mut self, idx: usize, data: &[u8]) -> Result<(), StorageError> {
        let r = self.write_inner(idx, data);
        match r {
            Ok(()) => {
                self.stats.accepted += 1;
                self.stats.completed += 1;
            }
            Err(_) => self.stats.rejected += 1,
        }
        r
    }

    fn write_inner(&mut self, idx: usize, data: &[u8]) -> Result<(), StorageError> {
        if !self.running {
            return Err(StorageError::Halted);
        }
        if idx >= self.blocks.len() {
            return Err(StorageError::OutOfRange);
        }
        if data.len() != self.block_bytes {
            return Err(StorageError::BadSize);
        }
        self.blocks[idx].copy_from_slice(data);
        self.sums[idx] = block_checksum(idx, data);
        Ok(())
    }

    fn verify(&self, idx: usize) -> Result<&[u8], StorageError> {
        let b = self.blocks.get(idx).ok_or(StorageError::OutOfRange)?;
        if block_checksum(idx, b) != self.sums[idx] {
            return Err(StorageError::Corrupt);
        }
        Ok(b)
    }

    pub fn read(&self, idx: usize) -> Result<&[u8], StorageError> {
        self.verify(idx)
    }

    /// Come `read`, ma conta le letture alterate (per il monitor dei dischi).
    pub fn read_counted(&mut self, idx: usize) -> Result<&[u8], StorageError> {
        if self.verify(idx) == Err(StorageError::Corrupt) {
            self.corrupt_reads += 1;
        }
        self.verify(idx)
    }

    pub fn corrupt_reads(&self) -> u32 {
        self.corrupt_reads
    }

    /// Verifica tutti i blocchi (scrub). Non cambia nulla: il ripristino spetta a chi ha una copia.
    pub fn scrub(&self) -> Scrub {
        let mut r = Scrub::default();
        for i in 0..self.blocks.len() {
            r.checked += 1;
            if self.verify(i).is_err() {
                r.corrupt += 1;
                r.first_bad.get_or_insert(i);
            }
        }
        r
    }

    /// Solo per i test: copia i dati e il checksum di `from` dentro `to`, come un controller
    /// che scrive nel posto sbagliato.
    pub fn inject_misdirect(&mut self, from: usize, to: usize) {
        self.blocks[to] = self.blocks[from].clone();
        self.sums[to] = self.sums[from];
    }

    /// Solo per i test: altera un byte senza aggiornare il checksum, come un guasto reale.
    pub fn inject_fault(&mut self, idx: usize, at: usize) {
        self.blocks[idx][at] ^= 0xff;
    }
}

impl Microkernel for Device {
    fn manifest(&self) -> Manifest {
        STORAGE_MANIFEST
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
    fn crc32c_vettore_standard() {
        // RFC 3720 (iSCSI), appendice B.4: "123456789" -> 0xE3069283.
        assert_eq!(checksum(b"123456789"), 0xE306_9283);
        assert_eq!(checksum(&[0u8; 32]), 0x8A91_36AA);
    }

    #[test]
    fn scrittura_nel_blocco_sbagliato_rilevata() {
        let mut d = Device::new(3, 4);
        d.write(0, &[1, 2, 3, 4]).unwrap();
        d.inject_misdirect(0, 2);
        assert_eq!(d.read(2), Err(StorageError::Corrupt));
        assert!(d.read(0).is_ok());
    }

    #[test]
    fn scrub_trova_i_blocchi_alterati() {
        let mut d = Device::new(4, 8);
        d.write(1, &[7; 8]).unwrap();
        d.inject_fault(1, 0);
        d.inject_fault(3, 5);
        assert_eq!(d.scrub(), Scrub { checked: 4, corrupt: 2, first_bad: Some(1) });
        assert!(d.read_counted(3).is_err());
        assert_eq!(d.corrupt_reads(), 1);
    }

    #[test]
    fn ogni_bit_singolo_alterato_rilevato() {
        let mut d = Device::new(1, 16);
        d.write(0, &[0x5a; 16]).unwrap();
        for byte in 0..16 {
            for bit in 0..8 {
                d.blocks[0][byte] ^= 1 << bit;
                assert_eq!(d.read(0), Err(StorageError::Corrupt));
                d.blocks[0][byte] ^= 1 << bit;
            }
        }
        assert!(d.read(0).is_ok());
    }
}
