//! HaikuNet: protocollo tra NAS HaikuOS.
//!
//! Sicurezza, detta senza giri di parole: ogni NAS ha una chiave fissa; due NAS si parlano solo
//! dopo un abbinamento (si confronta un codice di 6 cifre sui due schermi) e da quel momento
//! accettano solo la chiave dell'altro. Il traffico è cifrato e autenticato (Noise XX con
//! ChaCha20-Poly1305), con riservatezza in avanti: registrarlo oggi non serve a leggerlo domani
//! se le chiavi fisse trapelano. Nessuna cifratura rende il traffico «impossibile da
//! intercettare»: chi sta sulla rete lo vede passare (chi parla con chi, quanto), non il contenuto.
//! Non c'è ancora una parte post-quantistica.
#![no_std]
extern crate alloc;

pub mod msg;
pub mod noise;
pub mod peers;

pub use noise::{public_of, Error, Handshake, Transport};

/// Versione del protocollo: entra nel prologo della stretta di mano, quindi due NAS con
/// versioni diverse non riescono nemmeno a cominciare.
pub const VERSION: u8 = 1;
pub const PROLOGUE: &[u8] = b"HaikuNet/1";

/// Codice da confrontare sui due schermi durante l'abbinamento: 6 cifre dal riassunto della
/// stretta di mano. Chi si mette in mezzo ottiene riassunti diversi sui due lati.
pub fn pairing_code(handshake_hash: &[u8; 32]) -> u32 {
    let n = u32::from_be_bytes([handshake_hash[0], handshake_hash[1], handshake_hash[2], handshake_hash[3]]);
    n % 1_000_000
}
