//! Link cable del Game Boy attraverso un adattatore USB. Nessun I/O, nessuna allocazione.
//!
//! Il cavo non è USB: è una seriale sincrona a 8 bit con un clock fornito da uno dei due lati
//! (master, 8192 Hz sul DMG). Un PC non può rispondere in tempo reale a un master di 8192 Hz
//! (un byte ogni ~976 µs, mentre USB full speed ha un turno ogni 1 ms): la parte in tempo
//! reale sta nel firmware dell'adattatore, che tiene una coda di byte già pronti.
//! Qui ci sono tre pezzi, tutti **da verificare** con hardware vero:
//! - [`serial`]: modello dei registri SB/SC e dei tempi, per ragionare e per i test;
//! - [`adapter`]: protocollo "HLINK v1" tra host e adattatore (nostra proposta, firmware aperto);
//! - [`game`]: il gioco di prova "scambio di byte", identico per master e slave.
#![cfg_attr(not(test), no_std)]

pub mod adapter;
pub mod game;
pub mod serial;
