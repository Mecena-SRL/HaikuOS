//! Il file del Dizionario (docs/dizionario.md) è un file grande del sistema: si legge a pezzi da 4 MB
//! verificati, e quelli letti restano in memoria (al più la misura del file, 13 MB).
use alloc::{vec, vec::Vec};
use haiku_sistema::grandi::PEZZO;

struct Aperto {
    file: crate::grandi::File,
    pezzi: Vec<Vec<u8>>,
}

static mut STATO: Option<Option<Aperto>> = None;

pub fn leggi(off: u32, out: &mut [u8]) -> usize {
    // SAFETY: solo il core 0 (ciclo della scrivania), come dischi e chiavette.
    let stato = unsafe { &mut *core::ptr::addr_of_mut!(STATO) };
    let Some(a) = stato.get_or_insert_with(|| crate::grandi::apri("dizionario.hdz").map(|file| Aperto { pezzi: vec![Vec::new(); file.pezzi()], file })) else {
        return 0;
    };
    let (n, da) = (off as usize / PEZZO, off as usize % PEZZO);
    let Some(p) = a.pezzi.get_mut(n) else { return 0 };
    if p.is_empty() {
        let mut b = vec![0; PEZZO];
        let Some(len) = a.file.leggi(n, &mut b) else { return 0 };
        b.truncate(len);
        b.shrink_to_fit();
        *p = b;
    }
    let k = out.len().min(p.len().saturating_sub(da));
    out[..k].copy_from_slice(&p[da..da + k]);
    k
}
