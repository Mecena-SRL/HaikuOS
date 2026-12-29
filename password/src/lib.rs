//! Cuore dell'app Password (docs/password.md). Senza I/O: la casualità e la chiave le passa il
//! sistema (la chiave nasce dalla casa Kintsugi dell'utente, Argon2id, docs/users.md).
#![no_std]
extern crate alloc;

pub mod check;
pub mod gen;
pub mod kdbx;
pub mod passkey;
pub mod totp;
pub mod vault;

/// Casualità fornita dal chiamante (RNG del kernel).
pub type Rand<'a> = &'a mut dyn FnMut(&mut [u8]);
pub mod csv;

/// Casualità da un seme del kernel (SHA-256 in modo contatore): per chi non ha un RNG a portata.
pub struct Drbg {
    key: [u8; 32],
    n: u64,
}

impl Drbg {
    pub fn new(seed: &[u8; 32]) -> Self {
        Drbg { key: *seed, n: 0 }
    }
    /// Mescola altro (ora, tasti): non toglie mai casualità.
    pub fn mix(&mut self, more: &[u8]) {
        use sha2::Digest;
        self.key = sha2::Sha256::new().chain_update(self.key).chain_update(more).finalize().into();
    }
    pub fn fill(&mut self, out: &mut [u8]) {
        use sha2::Digest;
        for c in out.chunks_mut(32) {
            self.n += 1;
            let b: [u8; 32] = sha2::Sha256::new().chain_update(self.key).chain_update(self.n.to_le_bytes()).finalize().into();
            c.copy_from_slice(&b[..c.len()]);
        }
    }
}
