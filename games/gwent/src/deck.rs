//! Costruzione del mazzo: 22 carte, al massimo due copie per carta, almeno 10 unità.
//! Logica pura, `no_std`. Il mazzo si salva come 22 byte (un id per byte).

use crate::cards::{Kind, DEFS};

pub const SIZE: usize = 22;
pub const MAX_COPIE: usize = 2;
pub const MIN_UNITA: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Errore {
    Lunghezza,
    CartaInesistente,
    TroppeCopie,
    PocheUnita,
}

/// Controlla che il mazzo rispetti le regole di composizione.
pub fn valida(mazzo: &[u8]) -> Result<(), Errore> {
    if mazzo.len() != SIZE {
        return Err(Errore::Lunghezza);
    }
    let mut copie = [0usize; 32];
    let mut unita = 0;
    for &id in mazzo {
        let Some(d) = DEFS.get(id as usize) else { return Err(Errore::CartaInesistente) };
        copie[id as usize] += 1;
        if copie[id as usize] > MAX_COPIE {
            return Err(Errore::TroppeCopie);
        }
        if d.kind == Kind::Unit {
            unita += 1;
        }
    }
    if unita < MIN_UNITA {
        return Err(Errore::PocheUnita);
    }
    Ok(())
}

/// Legge un mazzo da testo con id separati da virgola; `None` se non è valido.
pub fn da_testo(s: &str) -> Option<[u8; SIZE]> {
    let mut out = [0u8; SIZE];
    let mut n = 0;
    for t in s.split(',') {
        if n >= SIZE {
            return None;
        }
        out[n] = t.trim().parse().ok()?;
        n += 1;
    }
    if n != SIZE || valida(&out).is_err() {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{DECK_A, DECK_B};

    #[test]
    fn i_mazzi_di_base_sono_validi() {
        assert_eq!(valida(&DECK_A), Ok(()));
        assert_eq!(valida(&DECK_B), Ok(()));
    }

    #[test]
    fn regole_di_composizione() {
        let mut m = DECK_A;
        m[0] = m[1];
        m[2] = m[1];
        assert_eq!(valida(&m), Err(Errore::TroppeCopie));
        assert_eq!(valida(&[0u8; 5]), Err(Errore::Lunghezza));
        assert_eq!(valida(&[99u8; SIZE]), Err(Errore::CartaInesistente));
    }

    #[test]
    fn da_testo_accetta_solo_mazzi_validi() {
        let t = "0,23,1,1,2,3,4,5,5,6,7,8,9,10,11,24,12,8,14,15,20,22";
        assert_eq!(da_testo(t), Some(DECK_A));
        assert_eq!(da_testo("0,1"), None);
    }
}
