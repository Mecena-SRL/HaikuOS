//! Wi-Fi sans-io: la parte di sicurezza, indipendente dalla scheda.
//! - `sae`: WPA3-Personal: SAE (P-256, H2E e hunting-and-pecking), da password a PMK.
//! - `wpa`: chiave dalla password (WPA2), 4-way handshake (WPA2 e WPA3), aggiornamento chiave di gruppo.
//! - `htc`: chiavette USB AR9271 (firmware aperto, HTC, WMI).
//! - `mac`: reti trovate, frame di gestione e collegamento completo (`Link`), uguale per ogni chip.
//! - `ccmp`: cifratura e verifica dei frame dati (AES-CCM, IEEE 802.11 §12.5.3).
//!
//! Crittografia di RustCrypto; nessun I/O. Il driver della scheda (AR9271 con firmware aperto per
//! primo) passerà i frame EAPOL e dati a queste funzioni.
#![no_std]

pub mod ar9271;
pub mod ccmp;
pub mod htc;
pub mod mac;
pub mod sae;
pub mod wpa;
