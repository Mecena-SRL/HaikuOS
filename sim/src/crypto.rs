//! Microkernel crittografia nel simulatore: chiave per slot, nonce a contatore mai riusato.
//! Usa `slot.rs` (LZSS + Ascon-AEAD128). Nessun hardware reale.
//!
//! Igiene della chiave: azzerata in memoria alla distruzione (`Drop`) e con `wipe`, con
//! scritture volatili che il compilatore non può eliminare. Il nonce lega epoca della chiave,
//! slot e contatore: dopo `rekey` i contatori ripartono senza riusare una coppia chiave-nonce.
//! Regole: docs/memory-security.md, docs/resource-microkernels.md.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Stats, Status};
use crate::slot::{self, SlotError};

/// Manifest generico: Ascon ovunque, come da decisione in docs/memory-security.md.
pub const CRYPTO_MANIFEST: Manifest = Manifest {
    name: "crypto-ascon",
    kind: Kind::Crypto,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 2 * 1024,
    queue_depth: 4,
    deps: &[],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    Slot(SlotError),
    UnknownSlot,
    /// Microkernel fermo: niente cifratura. L'apertura resta.
    Halted,
    /// Raggiunto il limite di messaggi per questa chiave: serve `rekey`.
    NonceExhausted,
    /// Chiave cancellata con `wipe`: né cifratura né apertura.
    Wiped,
}

/// Messaggi massimi per chiave e per slot, se non indicato. Il contatore è a 64 bit, ma una
/// chiave non deve proteggere quantità illimitate di dati: oltre si cambia chiave.
pub const DEFAULT_LIMIT: u64 = 1 << 32;

pub struct Vault {
    running: bool,
    wiped: bool,
    key: [u8; 16],
    /// Numero di rotazioni della chiave: entra nel nonce.
    epoch: u32,
    /// Un contatore per slot: il nonce non si riusa mai con la stessa chiave.
    counters: Vec<u64>,
    limit: u64,
    slot_bytes: usize,
    stats: Stats,
}

impl Vault {
    pub fn new(key: [u8; 16], slots: usize, slot_bytes: usize) -> Self {
        Self::with_limit(key, slots, slot_bytes, DEFAULT_LIMIT)
    }

    /// Come `new`, con un limite di messaggi per slot (utile nei test e per chiavi a vita breve).
    pub fn with_limit(key: [u8; 16], slots: usize, slot_bytes: usize, limit: u64) -> Self {
        Self {
            running: true,
            wiped: false,
            key,
            epoch: 0,
            counters: vec![0; slots],
            limit,
            slot_bytes,
            stats: Stats::default(),
        }
    }

    fn nonce(epoch: u32, slot: u8, counter: u64) -> [u8; 16] {
        let mut n = [0u8; 16];
        n[..8].copy_from_slice(&counter.to_le_bytes());
        n[8] = slot;
        n[12..16].copy_from_slice(&epoch.to_le_bytes());
        n
    }

    /// Ferma la cifratura. L'apertura resta per leggere i dati già scritti.
    pub fn halt(&mut self) {
        self.running = false;
    }

    /// Cancella la chiave dalla memoria e ferma tutto (blocco d'emergenza).
    pub fn wipe(&mut self) {
        zeroize(&mut self.key);
        self.wiped = true;
        self.running = false;
    }

    /// Nuova chiave: i contatori ripartono e l'epoca sale. I dati sigillati con la chiave
    /// vecchia non si aprono più: chi chiama li ricifra prima della rotazione.
    pub fn rekey(&mut self, key: [u8; 16]) -> Result<(), CryptoError> {
        if self.wiped {
            return Err(CryptoError::Wiped);
        }
        zeroize(&mut self.key);
        self.key = key;
        self.epoch = self.epoch.wrapping_add(1);
        self.counters.iter_mut().for_each(|c| *c = 0);
        Ok(())
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// Cifra per uno slot e incrementa il contatore. Il nonce dipende da epoca, slot e contatore.
    pub fn seal(&mut self, slot_id: u8, plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let r = self.seal_inner(slot_id, plain);
        match r {
            Ok(_) => {
                self.stats.accepted += 1;
                self.stats.completed += 1;
            }
            Err(_) => self.stats.rejected += 1,
        }
        r
    }

    fn seal_inner(&mut self, slot_id: u8, plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if self.wiped {
            return Err(CryptoError::Wiped);
        }
        if !self.running {
            return Err(CryptoError::Halted);
        }
        let c = self.counters.get_mut(slot_id as usize).ok_or(CryptoError::UnknownSlot)?;
        if *c >= self.limit {
            return Err(CryptoError::NonceExhausted);
        }
        let nonce = Self::nonce(self.epoch, slot_id, *c);
        *c += 1;
        slot::seal(plain, &self.key, &nonce, slot_id, self.slot_bytes).map_err(CryptoError::Slot)
    }

    /// Apre un blocco: se è di un altro slot o alterato, fallisce.
    pub fn open(&self, slot_id: u8, sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if self.wiped {
            return Err(CryptoError::Wiped);
        }
        if slot_id as usize >= self.counters.len() {
            return Err(CryptoError::UnknownSlot);
        }
        slot::open(sealed, &self.key, slot_id, self.slot_bytes).map_err(CryptoError::Slot)
    }
}

/// Azzera con scritture volatili: l'ottimizzatore non può toglierle.
fn zeroize(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` è un riferimento valido e allineato a un byte.
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

impl Drop for Vault {
    fn drop(&mut self) {
        zeroize(&mut self.key);
    }
}

impl Microkernel for Vault {
    fn manifest(&self) -> Manifest {
        CRYPTO_MANIFEST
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
    fn limite_di_nonce_poi_rekey() {
        let mut v = Vault::with_limit([1; 16], 1, 512, 2);
        v.seal(0, b"a").unwrap();
        let old = v.seal(0, b"b").unwrap();
        assert_eq!(v.seal(0, b"c"), Err(CryptoError::NonceExhausted));
        v.rekey([2; 16]).unwrap();
        assert_eq!(v.epoch(), 1);
        let new = v.seal(0, b"c").unwrap();
        // stesso contatore (0/1) ma epoca diversa: nonce diverso
        assert_ne!(old[..16], new[..16]);
        assert_eq!(v.open(0, &new).unwrap(), b"c");
        assert!(v.open(0, &old).is_err()); // chiave vecchia: non si apre
    }

    #[test]
    fn wipe_azzera_la_chiave_e_blocca_tutto() {
        let mut v = Vault::new([9; 16], 1, 512);
        let s = v.seal(0, b"x").unwrap();
        v.wipe();
        assert_eq!(v.key, [0; 16]);
        assert_eq!(v.open(0, &s), Err(CryptoError::Wiped));
        assert_eq!(v.seal(0, b"x"), Err(CryptoError::Wiped));
        assert_eq!(v.rekey([1; 16]), Err(CryptoError::Wiped));
        assert_eq!(v.status(), Status::Stopped);
    }

    #[test]
    fn slot_sconosciuto_contato_come_rifiuto() {
        let mut v = Vault::new([9; 16], 1, 512);
        assert_eq!(v.seal(3, b"x"), Err(CryptoError::UnknownSlot));
        assert_eq!(v.stats().rejected, 1);
    }
}
