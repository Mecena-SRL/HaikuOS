//! Pezzi per i datagrammi: una busta grande si spezza in pezzi da `CHUNK` byte, ognuno con una
//! testa di 4 byte (numero della busta, pezzo, pezzi), e si ricompone dall'altra parte.
use alloc::vec;
use alloc::vec::Vec;

pub const CHUNK: usize = 1000;
/// Al massimo 32 pezzi per busta (32 KB) e 8 buste in ricomposizione.
const MAX_PARTS: usize = 32;

/// Spezza `blob` in datagrammi (`id`: numero della busta, diverso per ogni busta).
pub fn split(id: u16, blob: &[u8]) -> Vec<Vec<u8>> {
    let total = blob.len().div_ceil(CHUNK).clamp(1, MAX_PARTS);
    blob.chunks(CHUNK).take(MAX_PARTS).enumerate().map(|(k, p)| [&id.to_le_bytes()[..], &[k as u8, total as u8], p].concat()).collect::<Vec<_>>().into_iter().chain(if blob.is_empty() { Some([&id.to_le_bytes()[..], &[0, 1]].concat()) } else { None }).collect()
}

#[derive(Default)]
pub struct Reasm {
    parts: Vec<(u16, Vec<Option<Vec<u8>>>)>,
}

impl Reasm {
    /// Un datagramma arrivato: la busta intera quando ci sono tutti i pezzi.
    pub fn push(&mut self, d: &[u8]) -> Option<Vec<u8>> {
        let (id, k, total) = (u16::from_le_bytes([*d.first()?, *d.get(1)?]), *d.get(2)? as usize, *d.get(3)? as usize);
        if total == 0 || k >= total || total > MAX_PARTS {
            return None;
        }
        let at = match self.parts.iter().position(|p| p.0 == id) {
            Some(a) => a,
            None => {
                if self.parts.len() >= 8 {
                    self.parts.remove(0);
                }
                self.parts.push((id, vec![None; total]));
                self.parts.len() - 1
            }
        };
        *self.parts[at].1.get_mut(k)? = Some(d[4..].to_vec());
        if self.parts[at].1.iter().all(|p| p.is_some()) {
            return Some(self.parts.remove(at).1.into_iter().flatten().flatten().collect());
        }
        None
    }
}
