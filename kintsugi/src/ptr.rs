//! Puntatore di blocco: indirizzi delle copie (DVA), dimensioni, nascita (txg), trasformazioni e
//! impronte. Il genitore contiene l'impronta del figlio: l'intero file system è un albero di
//! Merkle la cui radice sta nel superblocco (idea di ZFS), quindi corruzioni silenziose,
//! scritture perse o finite all'indirizzo sbagliato sono tutte rilevate.

use crate::enc::{R, W};
use crate::Error;

pub const MAX_COPIES: usize = 3;
/// Byte occupati da un puntatore codificato.
pub const PTR_SIZE: usize = 3 * 9 + 1 + 4 * 4 + 8 + 4 + 32 + 24;

pub const KIND_NODE: u8 = 1;
pub const KIND_DATA: u8 = 2;

pub const COMP_NONE: u8 = 0;
pub const COMP_LZ: u8 = 1;

/// Indirizzo di una copia: dispositivo e primo blocco.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub struct Dva {
    pub dev: u8,
    pub addr: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockPtr {
    pub dvas: [Dva; MAX_COPIES],
    pub copies: u8,
    /// Blocchi fisici occupati da ogni copia.
    pub psize: u32,
    /// Byte logici (dopo decompressione e decifratura).
    pub lsize: u32,
    /// Byte memorizzati (prima del riempimento al blocco).
    pub csize: u32,
    /// Prefisso in chiaro (autenticato ma non cifrato): i puntatori dei figli.
    pub clear: u32,
    /// Transazione di nascita (txg): base di snapshot, invio incrementale e liberazione.
    pub birth: u64,
    pub kind: u8,
    pub comp: u8,
    pub enc: u8,
    pub level: u8,
    /// BLAKE3 dei byte memorizzati (verificabile senza chiavi: scrub e riparazione).
    pub sum: [u8; 32],
    /// Vettore sintetico SIV (nonce e tag di autenticità) per i blocchi cifrati.
    pub siv: [u8; 24],
}

impl BlockPtr {
    pub fn encode(&self, w: &mut W) {
        for d in &self.dvas {
            w.u8(d.dev).u64(d.addr);
        }
        w.u8(self.copies).u32(self.psize).u32(self.lsize).u32(self.csize).u32(self.clear).u64(self.birth);
        w.u8(self.kind).u8(self.comp).u8(self.enc).u8(self.level);
        w.bytes(&self.sum).bytes(&self.siv);
    }
    pub fn decode(r: &mut R) -> Result<Self, Error> {
        let mut p = BlockPtr::default();
        for d in p.dvas.iter_mut() {
            d.dev = r.u8()?;
            d.addr = r.u64()?;
        }
        p.copies = r.u8()?;
        p.psize = r.u32()?;
        p.lsize = r.u32()?;
        p.csize = r.u32()?;
        p.clear = r.u32()?;
        p.birth = r.u64()?;
        p.kind = r.u8()?;
        p.comp = r.u8()?;
        p.enc = r.u8()?;
        p.level = r.u8()?;
        p.sum = r.arr()?;
        p.siv = r.arr()?;
        if p.copies == 0 || p.copies as usize > MAX_COPIES || p.psize == 0 || p.csize > p.psize * crate::dev::BS as u32 {
            return Err(Error::Corrupt);
        }
        Ok(p)
    }
    pub fn dvas(&self) -> &[Dva] {
        &self.dvas[..self.copies as usize]
    }
    /// Identità fisica del blocco (prima copia).
    pub fn id(&self) -> u64 {
        ((self.dvas[0].dev as u64) << 56) | self.dvas[0].addr
    }
}
