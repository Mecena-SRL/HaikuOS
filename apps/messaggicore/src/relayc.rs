//! Client del relay: lascia le buste nelle cassette (`P`) e ritira le proprie (`G` firmato).
use alloc::vec::Vec;
use haiku_trama::frag::{split, Reasm};
pub use haiku_trama::relay::Relay;

#[derive(Default)]
pub struct Client {
    id: u16,
    rx: Reasm,
    grx: Reasm,
    last_gget: Option<u64>,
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
    /// Datagrammi che aggiungono `blob` al registro del gruppo `mb`.
    pub fn put_group(&mut self, mb: [u8; 32], blob: &[u8]) -> Vec<Vec<u8>> {
        self.id = self.id.wrapping_add(1);
        split(self.id, blob).into_iter().map(|p| [&[b'Q'][..], &mb, &p].concat()).collect()
    }
    /// Le richieste di lettura dei gruppi (segreto, da quale numero), se sono passati `every` secondi.
    pub fn poll_groups(&mut self, boxes: &[([u8; 32], [u8; 32], u32)], now_s: u64, every: u64) -> Vec<Vec<u8>> {
        if self.last_gget.is_some_and(|l| now_s < l + every) {
            return Vec::new();
        }
        self.last_gget = Some(now_s);
        boxes.iter().map(|b| haiku_trama::Identity::new(b.1).group_get_request((now_s / 60) as u32, b.2)).collect()
    }
    /// Un datagramma di gruppo del relay: una busta intera (`b`) o dove si è arrivati (`e`: cassetta e numero).
    pub fn recv_group(&mut self, dg: &[u8]) -> Option<GroupEvent> {
        match dg.first() {
            Some(b'b') => self.grx.push(&dg[1..]).map(GroupEvent::Blob),
            Some(b'e') if dg.len() == 37 => Some(GroupEvent::End(dg[1..33].try_into().ok()?, u32::from_le_bytes(dg[33..37].try_into().ok()?))),
            _ => None,
        }
    }
    /// Un datagramma del relay: la busta intera quando arrivano tutti i pezzi (`B`); `E` chiude.
    pub fn recv(&mut self, dg: &[u8]) -> Option<Vec<u8>> {
        match dg.first() {
            Some(b'B') => self.rx.push(&dg[1..]),
            _ => None,
        }
    }
}

pub enum GroupEvent {
    Blob(Vec<u8>),
    End([u8; 32], u32),
}
