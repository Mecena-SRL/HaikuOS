//! Relay a cassette: tiene le buste sigillate finché il destinatario non le ritira. Non conosce
//! né il mittente né il testo; vede solo l'indirizzo della cassetta, la dimensione e l'ora.
//! Niente rete qui: chi ospita il relay passa byte, ora (minuti) e indirizzi.
use alloc::vec::Vec;

pub struct Relay {
    boxes: Vec<([u8; 32], Vec<(u32, Vec<u8>)>)>,
    /// Limiti: buste per cassetta, byte per busta, cassette, vita di una busta in minuti.
    pub max_box: usize,
    pub max_msg: usize,
    pub max_boxes: usize,
    pub ttl: u32,
}

impl Default for Relay {
    fn default() -> Self {
        Relay { boxes: Vec::new(), max_box: 256, max_msg: 16 * 1024, max_boxes: 4096, ttl: 14 * 1440 }
    }
}

impl Relay {
    /// Lascia una busta nella cassetta di `to`. Falso se supera i limiti (il mittente riprova).
    pub fn put(&mut self, to: [u8; 32], now: u32, blob: &[u8]) -> bool {
        if blob.len() > self.max_msg || blob.is_empty() {
            return false;
        }
        let i = match self.boxes.iter().position(|b| b.0 == to) {
            Some(i) => i,
            None if self.boxes.len() < self.max_boxes => {
                self.boxes.push((to, Vec::new()));
                self.boxes.len() - 1
            }
            None => return false,
        };
        let b = &mut self.boxes[i].1;
        b.retain(|m| now.saturating_sub(m.0) < self.ttl);
        if b.len() >= self.max_box {
            return false;
        }
        b.push((now, blob.to_vec()));
        true
    }

    /// Il destinatario ritira tutto quello che ha (le buste scadute non ci sono più).
    pub fn take(&mut self, who: &[u8; 32], now: u32) -> Vec<Vec<u8>> {
        let Some(i) = self.boxes.iter().position(|b| b.0 == *who) else { return Vec::new() };
        let (_, b) = self.boxes.swap_remove(i);
        b.into_iter().filter(|m| now.saturating_sub(m.0) < self.ttl).map(|m| m.1).collect()
    }

    /// Buste in attesa (per l'elenco del gestore).
    pub fn waiting(&self) -> usize {
        self.boxes.iter().map(|b| b.1.len()).sum()
    }

    /// Toglie le buste scadute e le cassette vuote.
    pub fn purge(&mut self, now: u32) {
        let ttl = self.ttl;
        self.boxes.iter_mut().for_each(|b| b.1.retain(|m| now.saturating_sub(m.0) < ttl));
        self.boxes.retain(|b| !b.1.is_empty());
    }
}
