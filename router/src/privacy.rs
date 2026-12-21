//! Privacy sulla rete: un MAC diverso per ogni rete, stabile sulla stessa rete (come iOS e Android).
//! Le reti non possono collegare i passaggi del dispositivo fra loro; la stessa rete lo riconosce
//! (niente nuovo indirizzo e nuovo accesso a ogni connessione).
//! Profilo minimo: il client DHCP non manda nome né versione del sistema (smoltcp non li manda).
use blake2::digest::{FixedOutput, KeyInit, Update};
use blake2::Blake2sMac256;

/// MAC per la rete `net_id` (es. nome della rete Wi-Fi, o nome della porta per il cavo),
/// derivato dal segreto del dispositivo. Indirizzo locale (bit 1) e unicast (bit 0 a zero).
pub fn mac_for(secret: &[u8; 32], net_id: &[u8]) -> [u8; 6] {
    let mut m = <Blake2sMac256 as KeyInit>::new_from_slice(secret).expect("chiave da 32 byte");
    Update::update(&mut m, b"haiku-mac-v1");
    Update::update(&mut m, net_id);
    let h = m.finalize_fixed();
    let mut mac: [u8; 6] = h[..6].try_into().unwrap();
    mac[0] = (mac[0] & 0xfc) | 0x02;
    mac
}

/// Reti già viste (impronta della rete: es. MAC del gateway). Una rete nuova fa scattare un avviso.
#[derive(Default)]
pub struct Known {
    nets: alloc::vec::Vec<[u8; 6]>,
}

impl Known {
    /// `true` se la rete non era mai stata vista (e da ora lo è).
    pub fn check(&mut self, gateway_mac: [u8; 6]) -> bool {
        if self.nets.contains(&gateway_mac) {
            return false;
        }
        self.nets.push(gateway_mac);
        true
    }
}
