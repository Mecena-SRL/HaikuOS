//! Wi-Fi sans-io: la parte di sicurezza, indipendente dalla scheda.
//! - `wpa`: WPA2-Personal: chiave dalla password, 4-way handshake, aggiornamento chiave di gruppo.
//! - `ccmp`: cifratura e verifica dei frame dati (AES-CCM, IEEE 802.11 §12.5.3).
//! Crittografia di RustCrypto; nessun I/O. Il driver della scheda (AR9271 con firmware aperto per
//! primo) passerà i frame EAPOL e dati a queste funzioni. WPA3 (SAE): da fare.
#![no_std]

pub mod ccmp;
pub mod wpa;
