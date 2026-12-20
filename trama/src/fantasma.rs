//! Modo Fantasma: la busta viaggia in tre salti a cipolla. Ogni salto apre solo il suo strato e
//! vede soltanto da chi gli è arrivata e a chi la passa; l'ultimo consegna al destinatario.
//! Ogni strato è una busta sigillata (`seal_for`) con una chiave effimera nuova, quindi i salti
//! non si riconoscono tra loro. Limite dichiarato: la lunghezza cala a ogni salto (celle di
//! lunghezza fissa e ritardi casuali restano da fare).
use crate::{seal_for, Error, Identity};
use alloc::vec::Vec;

/// Un salto: la sua chiave di accordo e dove inviare ciò che esce da lui (IPv4 + porta).
#[derive(Clone, Copy)]
pub struct Hop {
    pub agree: [u8; 32],
    /// Dove va il risultato dopo aver aperto questo strato.
    pub next: ([u8; 4], u16),
}

pub enum Peeled {
    /// Passa `blob` a `next`.
    Forward { next: ([u8; 4], u16), blob: Vec<u8> },
    /// È arrivata: il contenuto è per me.
    Deliver(Vec<u8>),
}

/// Incarta `payload` per i salti (il primo è quello a cui si manda); `seeds` = una chiave
/// effimera fresca per salto. `next` di ogni salto (tranne l'ultimo) dice dove passare lo strato aperto.
pub fn wrap(hops: &[Hop], seeds: &[[u8; 32]], payload: &[u8]) -> Result<Vec<u8>, Error> {
    if hops.is_empty() || seeds.len() < hops.len() {
        return Err(Error::Message);
    }
    let n = hops.len();
    let mut blob = seal_for(&hops[n - 1].agree, &seeds[n - 1], &[&[1u8][..], payload].concat())?;
    for i in (0..n - 1).rev() {
        let pt = [&[0u8][..], &hops[i].next.0, &hops[i].next.1.to_le_bytes(), &blob].concat();
        blob = seal_for(&hops[i].agree, &seeds[i], &pt)?;
    }
    Ok(blob)
}

/// Apre il mio strato.
pub fn peel(me: &Identity, blob: &[u8]) -> Result<Peeled, Error> {
    let pt = me.open_sealed(blob)?;
    match pt.first() {
        Some(1) => Ok(Peeled::Deliver(pt[1..].to_vec())),
        Some(0) if pt.len() > 7 => {
            let ip = [pt[1], pt[2], pt[3], pt[4]];
            Ok(Peeled::Forward { next: (ip, u16::from_le_bytes([pt[5], pt[6]])), blob: pt[7..].to_vec() })
        }
        _ => Err(Error::Message),
    }
}
