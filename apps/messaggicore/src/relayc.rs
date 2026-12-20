//! Client del relay: lascia le buste nelle cassette (`P`) e ritira le proprie (`G` firmato).
use alloc::vec::Vec;
use haiku_trama::frag::{split, Reasm};
pub use haiku_trama::relay::Relay;

#[derive(Default)]
pub struct Client {
    id: u16,
    rx: Reasm,
    last_get: Option<u64>,
}

impl Client {
    /// Datagrammi che lasciano `blob` nella cassetta `mb`.
    pub fn put(&mut self, mb: [u8; 32], blob: &[u8]) -> Vec<Vec<u8>> {
        self.id = self.id.wrapping_add(1);
        split(self.id, blob).into_iter().map(|p| [&[b'P'][..], &mb, &p].concat()).collect()
    }
    /// La richiesta di ritiro, se sono passati `every` secondi dall'ultima.
    pub fn poll(&mut self, v: &crate::cifra::Cassaforte, now_s: u64, every: u64) -> Option<Vec<u8>> {
        if self.last_get.is_some_and(|l| now_s < l + every) {
            return None;
        }
        self.last_get = Some(now_s);
        Some(v.get_request((now_s / 60) as u32))
    }
    /// Un datagramma del relay: la busta intera quando arrivano tutti i pezzi (`B`); `E` chiude.
    pub fn recv(&mut self, dg: &[u8]) -> Option<Vec<u8>> {
        match dg.first() {
            Some(b'B') => self.rx.push(&dg[1..]),
            _ => None,
        }
    }
}
