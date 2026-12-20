//! Relay a cassette: tiene le buste sigillate finché il destinatario non le ritira. Non conosce
//! né il mittente né il testo; vede solo l'indirizzo della cassetta, la dimensione e l'ora.
//! Niente rete qui: chi ospita il relay passa byte, ora (minuti) e indirizzi.
use crate::frag::{split, Reasm};
use alloc::vec::Vec;

pub struct Relay {
    /// Buste in arrivo a pezzi, per chi le manda (indirizzo e porta, chiave scelta da chi ospita).
    rx: Vec<(u64, Reasm)>,
    next_id: u16,
    boxes: Vec<([u8; 32], Vec<(u32, Vec<u8>)>)>,
    /// Limiti: buste per cassetta, byte per busta, cassette, vita di una busta in minuti.
    pub max_box: usize,
    pub max_msg: usize,
    pub max_boxes: usize,
    pub ttl: u32,
}

impl Default for Relay {
    fn default() -> Self {
        Relay { rx: Vec::new(), next_id: 0, boxes: Vec::new(), max_box: 256, max_msg: 16 * 1024, max_boxes: 4096, ttl: 14 * 1440 }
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

impl Relay {
    /// Un datagramma arrivato da `src` (qualunque numero che distingua chi manda, per esempio
    /// l'indirizzo e la porta) all'ora `now_min`; torna i datagrammi di risposta.
    /// «P» + cassetta(32) + pezzo: lascia una busta. «G» + richiesta firmata: ritira (risposte
    /// «B» + pezzi per ogni busta, poi «E»). Fino a 8 buste per ritiro; il resto al prossimo.
    pub fn serve(&mut self, src: u64, now_min: u32, dg: &[u8]) -> Vec<Vec<u8>> {
        match dg.first() {
            Some(b'P') if dg.len() > 37 => {
                let mb: [u8; 32] = dg[1..33].try_into().expect("32");
                let i = match self.rx.iter().position(|r| r.0 == src) {
                    Some(i) => i,
                    None => {
                        if self.rx.len() >= 64 {
                            self.rx.remove(0);
                        }
                        self.rx.push((src, Reasm::default()));
                        self.rx.len() - 1
                    }
                };
                if let Some(blob) = self.rx[i].1.push(&dg[33..]) {
                    self.put(mb, now_min, &blob);
                }
                Vec::new()
            }
            Some(b'G') => {
                let Some((mb, t)) = crate::check_get(dg) else { return Vec::new() };
                if t.abs_diff(now_min) > 5 {
                    return Vec::new();
                }
                let mut out = Vec::new();
                let mut all = self.take(&mb, now_min);
                let rest = all.split_off(all.len().min(8));
                for b in rest {
                    self.put(mb, now_min, &b);
                }
                for b in all {
                    self.next_id = self.next_id.wrapping_add(1);
                    out.extend(split(self.next_id, &b).into_iter().map(|p| [&[b'B'][..], &p].concat()));
                }
                out.push(Vec::from(&b"E"[..]));
                out
            }
            _ => Vec::new(),
        }
    }
}
