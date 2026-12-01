//! Microkernel swap nel simulatore: pagina cifrata e compressa (slot.rs) su un blocco dello storage.
//! Ordine: comprimere, poi cifrare (docs/memory-security.md). Nessun hardware reale.
//! Il blocco è a dimensione fissa: i primi 2 byte dicono la lunghezza del dato cifrato.
//!
//! Dentro il testo cifrato (quindi autenticato) ci sono numero di blocco e generazione:
//! - un blocco cifrato copiato in un altro posto non si apre (`Mismatch`);
//! - una versione vecchia dello stesso blocco rimessa al suo posto (replay) non si apre;
//! - liberare un blocco già libero o fuori intervallo è un errore (`BadBlock`), e leggere un
//!   blocco libero pure: niente dati vecchi restituiti come validi.

use crate::crypto::{CryptoError, Vault};
use crate::resource::{Arch, Kind, Manifest, Queue};
use crate::storage::{Device, StorageError};

pub const SWAP_MANIFEST: Manifest = Manifest {
    name: "swap-lzss-ascon",
    kind: Kind::Swap,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 2 * 1024,
    queue_depth: 4,
    deps: &[Kind::Storage, Kind::Crypto],
};

pub const PAGE_BYTES: usize = 256;
/// Blocco su disco dimensionato sul caso peggiore: una pagina incomprimibile (LZSS espande di
/// 1 bit ogni 8 byte più 4 byte di lunghezza) più nonce e tag. Così ogni pagina entra nello swap,
/// anche dati casuali o già compressi: lo swap può fare da RAM vera, non solo da archivio.
pub const BLOCK_BYTES: usize = 2 + crate::slot::NONCE_BYTES + crate::slot::TAG_BYTES + 4 + (HDR + PAGE_BYTES).div_ceil(8) * 9;

#[derive(Debug, PartialEq, Eq)]
pub enum SwapError {
    Crypto(CryptoError),
    Storage(StorageError),
    /// La pagina cifrata non entra nel blocco (dati casuali si espandono), o la pagina supera
    /// `PAGE_BYTES`.
    TooLarge,
    NoFreeBlock,
    /// Blocco fuori intervallo, oppure libero quando ci si aspetta che sia in uso (o viceversa).
    BadBlock,
    /// Il blocco si decifra ma appartiene a un altro posto o a un'altra generazione.
    Mismatch,
}

/// Intestazione cifrata: numero di blocco (u32) e generazione (u32).
const HDR: usize = 8;

pub struct Swap {
    dev: Device,
    vault: Vault,
    free: Queue<usize, SWAP_MAX>,
    /// Generazione corrente per blocco; 0 = mai scritto. Dispari/pari non conta: conta l'uguaglianza.
    generation: Vec<u32>,
    used: Vec<bool>,
}

/// Blocchi di swap massimi per istanza (capacità fissa della lista dei liberi).
pub const SWAP_MAX: usize = 1024;

impl Swap {
    /// `blocks` è limitato a `SWAP_MAX`.
    pub fn new(blocks: usize, vault: Vault) -> Self {
        let blocks = blocks.min(SWAP_MAX);
        let mut free = Queue::new(blocks);
        for b in 0..blocks {
            let _ = free.push(b);
        }
        Self {
            dev: Device::new(blocks, BLOCK_BYTES),
            vault,
            free,
            generation: vec![0; blocks],
            used: vec![false; blocks],
        }
    }

    /// Scrive una pagina nello swap. Ritorna il blocco usato.
    pub fn page_out(&mut self, page: &[u8]) -> Result<usize, SwapError> {
        if page.len() > PAGE_BYTES {
            return Err(SwapError::TooLarge);
        }
        let blk = *self.free.peek().ok_or(SwapError::NoFreeBlock)?;
        let gen = self.generation[blk].wrapping_add(1);
        let mut plain = [0u8; HDR + PAGE_BYTES];
        plain[..4].copy_from_slice(&(blk as u32).to_le_bytes());
        plain[4..8].copy_from_slice(&gen.to_le_bytes());
        plain[HDR..HDR + page.len()].copy_from_slice(page);
        let sealed = self.vault.seal(0, &plain[..HDR + page.len()]).map_err(SwapError::Crypto)?;
        if sealed.len() + 2 > BLOCK_BYTES {
            return Err(SwapError::TooLarge);
        }
        let mut data = [0u8; BLOCK_BYTES];
        data[..2].copy_from_slice(&(sealed.len() as u16).to_le_bytes());
        data[2..2 + sealed.len()].copy_from_slice(&sealed);
        self.dev.write(blk, &data).map_err(SwapError::Storage)?;
        // Solo a scrittura riuscita il blocco esce dalla lista dei liberi.
        self.free.pop();
        self.generation[blk] = gen;
        self.used[blk] = true;
        Ok(blk)
    }

    /// Rilegge una pagina. Un blocco alterato, spostato o vecchio fallisce.
    pub fn page_in(&mut self, blk: usize) -> Result<Vec<u8>, SwapError> {
        if !self.used.get(blk).copied().unwrap_or(false) {
            return Err(SwapError::BadBlock);
        }
        let raw = self.dev.read(blk).map_err(SwapError::Storage)?;
        let len = u16::from_le_bytes([raw[0], raw[1]]) as usize;
        let sealed = raw.get(2..2 + len).ok_or(SwapError::TooLarge)?.to_vec();
        let mut plain = self.vault.open(0, &sealed).map_err(SwapError::Crypto)?;
        if plain.len() < HDR {
            return Err(SwapError::Mismatch);
        }
        let at = u32::from_le_bytes(plain[..4].try_into().unwrap()) as usize;
        let gen = u32::from_le_bytes(plain[4..8].try_into().unwrap());
        if at != blk || gen != self.generation[blk] {
            return Err(SwapError::Mismatch);
        }
        plain.drain(..HDR);
        Ok(plain)
    }

    /// Libera un blocco in uso. Fuori intervallo o già libero: `BadBlock`.
    pub fn free_page(&mut self, blk: usize) -> Result<(), SwapError> {
        match self.used.get_mut(blk) {
            Some(u) if *u => *u = false,
            _ => return Err(SwapError::BadBlock),
        }
        self.free.push(blk).map_err(|_| SwapError::NoFreeBlock)
    }

    pub fn free_blocks(&self) -> usize {
        self.free.len()
    }

    /// Solo per i test: altera un byte del blocco, come un guasto reale.
    pub fn inject_fault(&mut self, blk: usize, at: usize) {
        self.dev.inject_fault(blk, at);
    }

    /// Solo per i test: legge il blocco grezzo (per simulare copie e replay).
    pub fn raw_block(&self, blk: usize) -> Vec<u8> {
        self.dev.read(blk).map(<[u8]>::to_vec).unwrap_or_default()
    }

    /// Solo per i test: scrive un blocco grezzo, come un attaccante con accesso al disco.
    pub fn put_raw_block(&mut self, blk: usize, raw: &[u8]) {
        let _ = self.dev.write(blk, raw);
    }
}

impl crate::resource::Microkernel for Swap {
    fn manifest(&self) -> Manifest {
        SWAP_MANIFEST
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sw(blocks: usize) -> Swap {
        Swap::new(blocks, Vault::new([4; 16], 1, 512))
    }

    #[test]
    fn blocco_copiato_altrove_rifiutato() {
        let mut s = sw(2);
        let a = s.page_out(&[1u8; PAGE_BYTES]).unwrap();
        let b = s.page_out(&[2u8; PAGE_BYTES]).unwrap();
        let raw_a = s.raw_block(a);
        s.put_raw_block(b, &raw_a);
        assert_eq!(s.page_in(b), Err(SwapError::Mismatch));
        assert_eq!(s.page_in(a).unwrap(), vec![1u8; PAGE_BYTES]);
    }

    #[test]
    fn replay_di_una_versione_vecchia_rifiutato() {
        let mut s = sw(1);
        let a = s.page_out(&[1u8; PAGE_BYTES]).unwrap();
        let old = s.raw_block(a);
        s.free_page(a).unwrap();
        let a2 = s.page_out(&[2u8; PAGE_BYTES]).unwrap();
        assert_eq!(a, a2);
        s.put_raw_block(a2, &old);
        assert_eq!(s.page_in(a2), Err(SwapError::Mismatch));
    }

    #[test]
    fn blocco_libero_o_fuori_intervallo() {
        let mut s = sw(2);
        assert_eq!(s.page_in(0), Err(SwapError::BadBlock));
        assert_eq!(s.free_page(0), Err(SwapError::BadBlock));
        assert_eq!(s.free_page(99), Err(SwapError::BadBlock));
        let a = s.page_out(&[3u8; 10]).unwrap();
        s.free_page(a).unwrap();
        assert_eq!(s.page_in(a), Err(SwapError::BadBlock)); // niente dati vecchi
        assert_eq!(s.free_blocks(), 2);
    }

    #[test]
    fn pagina_troppo_grande_rifiutata_senza_consumare_blocchi() {
        let mut s = sw(1);
        assert_eq!(s.page_out(&[0u8; PAGE_BYTES + 1]), Err(SwapError::TooLarge));
        assert_eq!(s.free_blocks(), 1);
    }
}
