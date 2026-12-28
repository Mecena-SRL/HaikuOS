//! Quello che sta fra un socket TCP e una pagina: trovare l'indirizzo di un nome ([`names`]), provare IPv6 e IPv4 insieme
//! ([`race`]), cifrare ([`tls`]). Niente qui dentro aspetta: chi ha bisogno di un collegamento chiede «è pronto?» a ogni giro,
//! e intanto la scrivania disegna. I socket, l'ora e il caso li dà il sistema ([`names::System`]).
#![no_std]
extern crate alloc;

pub mod names;
pub mod race;
pub mod tls;
