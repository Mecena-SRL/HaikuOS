//! Puntatore di blocco: indirizzi (DVA) delle copie o delle colonne di una stripe, dimensioni,
//! nascita (txg), trasformazioni e impronte. Il genitore contiene l'impronta del figlio:
//! l'intero file system è un albero di Merkle la cui radice sta nel superblocco (idea di ZFS),
//! quindi corruzioni silenziose, scritture perse o finite all'indirizzo sbagliato sono rilevate.
//!
//! Due disposizioni:
//! - **mirror** (`parity == 0`): `copies` copie intere del blocco, su dispositivi diversi;
//! - **stripe** (`parity > 0`): `copies - parity` colonne di dati e `parity` colonne di
//!   Reed-Solomon, ognuna su un dispositivo diverso. La stripe è sempre nuova (copy-on-write),
//!   mai aggiornata in posto: nessun "write hole" come nel RAID5/6 classico.

use crate::dev::BS;
use crate::enc::{R, W};
use crate::Error;

/// Colonne massime di una stripe (o copie di un mirror).
pub const MAX_DVAS: usize = 8;
/// Copie massime in modo mirror.
pub const MAX_COPIES: usize = 3;
/// Parità massima (colonne Reed-Solomon): fino a tre dischi guasti insieme.
pub const MAX_PARITY: usize = 3;
/// Byte massimi di un puntatore codificato.
pub const PTR_MAX: usize = 1 + MAX_DVAS * 9 + FIXED;
const FIXED: usize = 1 + 4 * 4 + 8 + 4 + 32 + 24;

/// Byte massimi di un blocco. I nostri arrivano a 68 KB: oltre questo limite il puntatore è falso, e
/// crederci vorrebbe dire chiedere tutta la memoria che dichiara.
pub const BLOCK_MAX: u32 = 1 << 20;
/// Indirizzi e transazioni più grandi di così non esistono; sotto, le somme non traboccano.
const ADDR_MAX: u64 = 1 << 52;

pub const KIND_NODE: u8 = 1;
pub const KIND_DATA: u8 = 2;

pub const COMP_NONE: u8 = 0;
pub const COMP_LZ: u8 = 1;
pub const COMP_ZSTD: u8 = 2;

/// Indirizzo di una copia o colonna: dispositivo e primo blocco.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub struct Dva {
    pub dev: u8,
    pub addr: u64,
}

impl Dva {
    pub fn id(&self) -> u64 {
        ((self.dev as u64) << 56) | self.addr
    }
    pub fn from_id(id: u64) -> Dva {
        Dva { dev: (id >> 56) as u8, addr: id & ((1 << 56) - 1) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockPtr {
    pub dvas: [Dva; MAX_DVAS],
    /// Numero di DVA: copie (mirror) o colonne totali (stripe).
    pub copies: u8,
    /// Colonne di parità; 0 = mirror.
    pub parity: u8,
    /// Blocchi dei byte memorizzati (prima della suddivisione in colonne).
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
        w.u8(self.copies);
        for d in self.dvas() {
            w.u8(d.dev).u64(d.addr);
        }
        w.u8(self.parity).u32(self.psize).u32(self.lsize).u32(self.csize).u32(self.clear).u64(self.birth);
        w.u8(self.kind).u8(self.comp).u8(self.enc).u8(self.level);
        w.bytes(&self.sum).bytes(&self.siv);
    }
    pub fn decode(r: &mut R) -> Result<Self, Error> {
        let mut p = BlockPtr { copies: r.u8()?, ..Default::default() };
        if p.copies == 0 || p.copies as usize > MAX_DVAS {
            return Err(Error::Corrupt);
        }
        for i in 0..p.copies as usize {
            p.dvas[i] = Dva { dev: r.u8()?, addr: r.u64()? };
        }
        p.parity = r.u8()?;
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
        let ok_layout = if p.parity == 0 { p.copies as usize <= MAX_COPIES } else { p.parity as usize <= MAX_PARITY && p.copies > p.parity };
        let ok_size = p.lsize <= BLOCK_MAX && p.psize <= BLOCK_MAX / BS as u32 && p.clear <= p.csize.min(p.lsize);
        let ok_place = p.birth < ADDR_MAX && p.dvas().iter().all(|d| d.addr < ADDR_MAX);
        if !ok_layout || !ok_size || !ok_place || p.psize == 0 || p.csize as u64 > p.psize as u64 * BS as u64 {
            return Err(Error::Corrupt);
        }
        Ok(p)
    }
    pub fn encoded_len(&self) -> usize {
        1 + self.copies as usize * 9 + FIXED
    }
    pub fn dvas(&self) -> &[Dva] {
        &self.dvas[..self.copies as usize]
    }
    /// Identità fisica del blocco (primo DVA come scritto nel puntatore).
    pub fn id(&self) -> u64 {
        self.dvas[0].id()
    }
    /// Identità del blocco: indirizzo e nascita. L'indirizzo da solo non basta: quando un blocco
    /// viene spostato il suo si riusa, e due blocchi vivi possono avere lo stesso `id`.
    pub fn key(&self) -> (u64, u64) {
        (self.id(), self.birth)
    }
    /// Colonne di dati di una stripe (1 per un mirror).
    pub fn data_cols(&self) -> usize {
        if self.parity == 0 { 1 } else { (self.copies - self.parity) as usize }
    }
    /// Blocchi occupati da ogni DVA.
    pub fn dva_blocks(&self) -> u64 {
        if self.parity == 0 {
            self.psize as u64
        } else {
            (self.psize as u64 + self.data_cols() as u64 - 1) / self.data_cols() as u64
        }
    }
    /// Dischi che possono guastarsi senza perdere il blocco.
    pub fn tolerance(&self) -> usize {
        if self.parity == 0 { self.copies as usize - 1 } else { self.parity as usize }
    }
}
