//! Chiavi e cifratura dei blocchi. Schema SIV deterministico (resistente al riuso del nonce):
//! siv = BLAKE3-keyed(chiave_siv, contesto || testo in chiaro); il testo cifrato è
//! XChaCha20(chiave_enc, siv). In lettura si ricalcola il SIV sul testo decifrato: se non
//! coincide il blocco è falso o alterato. Stesso contenuto, stessa chiave → stesso blocco
//! cifrato: è ciò che rende possibile la deduplica anche sui dati cifrati.

use crate::blake3;
use crate::chacha::xchacha20_xor;
use crate::Error;

#[derive(Clone)]
pub struct Keys {
    pub enc: [u8; 32],
    pub siv: [u8; 32],
}

impl Keys {
    pub fn from_master(master: &[u8; 32]) -> Self {
        Keys {
            enc: blake3::derive_key("kintsugi 2026 block encryption", master),
            siv: blake3::derive_key("kintsugi 2026 block siv", master),
        }
    }

    pub fn siv(&self, ctx: &[u8], plain: &[u8]) -> [u8; 24] {
        let mut h = blake3::Hasher::new_keyed(&self.siv);
        h.update(&(ctx.len() as u32).to_le_bytes()).update(ctx).update(plain);
        let full = h.finalize();
        let mut s = [0u8; 24];
        s.copy_from_slice(&full[..24]);
        s
    }

    pub fn xor(&self, siv: &[u8; 24], data: &mut [u8]) {
        xchacha20_xor(&self.enc, siv, data);
    }
}

/// Generatore deterministico (ChaCha20) inizializzato dall'entropia fornita dalla piattaforma.
pub struct Rng {
    key: [u8; 32],
    ctr: u64,
}

impl Rng {
    pub fn new(seed: &[u8]) -> Self {
        Rng { key: blake3::derive_key("kintsugi 2026 rng", seed), ctr: 0 }
    }
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.ctr.to_le_bytes());
        self.ctr += 1;
        for b in out.iter_mut() {
            *b = 0;
        }
        xchacha20_xor(&self.key, &nonce, out);
    }
    pub fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0u8; N];
        self.fill(&mut a);
        a
    }
}

/// Chiave di avvolgimento da passphrase: BLAKE3 iterato su un buffer di memoria con accessi
/// dipendenti dai dati (memory-hard semplificato). Da sostituire con Argon2id: vedi docs.
pub fn passphrase_key(pass: &[u8], salt: &[u8; 16], cost_log2: u8) -> [u8; 32] {
    const LANE: usize = 1024;
    let mut mem = alloc::vec![[0u8; 32]; LANE];
    let mut h = blake3::Hasher::new_derive_key("kintsugi 2026 passphrase");
    h.update(salt).update(&(pass.len() as u32).to_le_bytes()).update(pass);
    let mut x = h.finalize();
    for m in mem.iter_mut() {
        x = blake3::hash(&x);
        *m = x;
    }
    let rounds = 1u64 << cost_log2.min(24);
    for i in 0..rounds {
        let j = u64::from_le_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]) as usize % LANE;
        let mut hh = blake3::Hasher::new();
        hh.update(&x).update(&mem[j]).update(&i.to_le_bytes());
        x = hh.finalize();
        mem[j] = x;
    }
    blake3::derive_key("kintsugi 2026 wrapping key", &x)
}

/// Chiave del dataset avvolta: (cifrata, tag). Cambiare passphrase non riscrive i dati.
pub fn wrap(wk: &[u8; 32], master: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let keys = Keys::from_master(wk);
    let siv = keys.siv(b"wrap", master);
    let mut c = *master;
    keys.xor(&siv, &mut c);
    let mut tag = [0u8; 32];
    tag[..24].copy_from_slice(&siv);
    (c, tag)
}

pub fn unwrap(wk: &[u8; 32], wrapped: &[u8; 32], tag: &[u8; 32]) -> Result<[u8; 32], Error> {
    let keys = Keys::from_master(wk);
    let mut siv = [0u8; 24];
    siv.copy_from_slice(&tag[..24]);
    let mut m = *wrapped;
    keys.xor(&siv, &mut m);
    if keys.siv(b"wrap", &m) != siv {
        return Err(Error::BadKey);
    }
    Ok(m)
}
