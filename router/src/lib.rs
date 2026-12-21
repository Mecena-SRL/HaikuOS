//! Router sans-io per hotspot e condivisione della connessione.
//! Niente I/O, niente tempo di sistema: il chiamante passa frame, ore e casualità.
//! - `nat`: NAT44 con firewall a stato (in ingresso passa solo ciò che risponde a un flusso uscito).
//! - `dhcpd`: server DHCP per la rete creata, con avviso sui dispositivi nuovi.
//! - `eth`: Ethernet, ARP, costruzione di frame IPv4/UDP.
//! - `privacy`: MAC diverso per ogni rete, stabile sulla stessa rete.
//! - `fuse`: più schede viste come una rete sola (scelta della scheda per flusso).
#![no_std]
extern crate alloc;

pub mod csum;
pub mod dhcpd;
pub mod eth;
pub mod hostfw;
pub mod nat;
pub mod fuse;
pub mod privacy;
