//! Salvataggio astratto: l'OS fornisce l'implementazione (API `storage`), il gioco non sa dove scrive.
//! Formato: 3 byte, `O`, livelli sbloccati, ultimo livello scelto.

use crate::Game;

/// Interfaccia di salvataggio: il gioco chiede solo caricare e scrivere un blocco di byte.
pub trait Storage {
    /// Legge l'ultimo salvataggio in `out`; restituisce i byte letti (0 = nessun salvataggio).
    fn load(&self, out: &mut [u8]) -> usize;
    /// Scrive il salvataggio; `false` se non riuscito.
    fn save(&mut self, data: &[u8]) -> bool;
}

/// Nessuna persistenza: utile per i test e per piattaforme senza storage.
pub struct NoStorage;

impl Storage for NoStorage {
    fn load(&self, _out: &mut [u8]) -> usize {
        0
    }
    fn save(&mut self, _data: &[u8]) -> bool {
        false
    }
}

pub const SAVE_LEN: usize = 3;
const MAGIC: u8 = b'O';

/// Codifica il progresso del gioco (livelli sbloccati e cursore della mappa).
pub fn encode(g: &Game) -> [u8; SAVE_LEN] {
    [MAGIC, g.unlocked.min(255) as u8, g.cursor.min(255) as u8]
}

/// Applica un salvataggio a `g`; ignora dati non validi e lascia il gioco com'è.
pub fn decode(g: &mut Game, data: &[u8]) -> bool {
    if data.len() < SAVE_LEN || data[0] != MAGIC {
        return false;
    }
    let max = crate::levels::LEVELS.len();
    g.unlocked = (data[1] as usize).clamp(1, max);
    g.cursor = (data[2] as usize).min(g.unlocked - 1);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Option<[u8; SAVE_LEN]>);
    impl Storage for Mem {
        fn load(&self, out: &mut [u8]) -> usize {
            match self.0 {
                Some(b) => {
                    out[..SAVE_LEN].copy_from_slice(&b);
                    SAVE_LEN
                }
                None => 0,
            }
        }
        fn save(&mut self, data: &[u8]) -> bool {
            self.0 = Some([data[0], data[1], data[2]]);
            true
        }
    }

    #[test]
    fn salvataggio_torna_uguale() {
        let mut g = Game::new();
        g.unlocked = 7;
        g.cursor = 4;
        let mut m = Mem(None);
        assert!(m.save(&encode(&g)));
        let mut buf = [0u8; 8];
        let n = m.load(&mut buf);
        let mut h = Game::new();
        assert!(decode(&mut h, &buf[..n]));
        assert_eq!((h.unlocked, h.cursor), (7, 4));
    }

    #[test]
    fn dati_non_validi_ignorati() {
        let mut g = Game::new();
        assert!(!decode(&mut g, &[1, 2, 3]));
        assert_eq!(g.unlocked, 1);
        assert!(!NoStorage.save(&[1, 2, 3]));
    }
}
