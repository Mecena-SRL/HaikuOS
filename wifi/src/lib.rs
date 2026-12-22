//! Wi-Fi sans-io: la parte di sicurezza, indipendente dalla scheda.
//! - `sae`: WPA3-Personal: SAE (P-256, H2E e hunting-and-pecking), da password a PMK.
//! - `wpa`: chiave dalla password (WPA2), 4-way handshake (WPA2 e WPA3), aggiornamento chiave di gruppo.
//! - `htc`: chiavette USB AR9271 (firmware aperto, HTC, WMI).
//! - `mac`: reti trovate, frame di gestione e collegamento completo (`Link`), uguale per ogni chip.
//! - `traffic`: dati dopo il collegamento: Ethernet da e verso trame 802.11, rinnovo delle chiavi.
//! - `ccmp`: cifratura e verifica dei frame dati e di gestione (AES-CCM, IEEE 802.11 §12.5.3).
//!
//! Crittografia di RustCrypto; nessun I/O: le trame le porta il driver della scheda.
#![no_std]

pub mod ar9271;
pub mod ccmp;
pub mod htc;
pub mod mac;
pub mod sae;
pub mod traffic;
pub mod wpa;
