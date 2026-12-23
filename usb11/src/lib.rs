//! Controller USB 1.1 (UHCI e OHCI) senza I/O: la logica lavora su trait `Hw` e su una regione di
//! memoria condivisa; il kernel dà i registri veri, i test un controller e dispositivi software.
//! Servono ai dispositivi **low e full speed** (tastiere, mouse, chiavette vecchie), che i
//! controller EHCI lasciano ai companion (crate `haiku-ehci`).
//!
//! Registri e descrittori riscritti dai fatti di Linux v6.8 (`uhci-hcd.h`, `uhci-hub.c`,
//! `pci-quirks.c`: GPL-2.0; `ohci.h`, `ohci-hcd.c`: GPL-1.0+): nessuna riga copiata. Un pacchetto
//! alla volta (nessuna catena di TD: la fine di un trasferimento corto si vede subito e non serve
//! rimettere a posto la coda a mano), polling, niente interrupt, niente isocrono.
//! Enumerazione, hub e trait `Bus` sono in `haiku-usbhost`: dietro un hub full speed il pacchetto è
//! lo stesso, e il preambolo per i dispositivi low speed lo mette il controller.
//! Gli endpoint interrupt (tastiere) si servono dalla lista di controllo/bulk invece che da
//! quella periodica: il dispositivo risponde con dati o NAK a ogni richiesta, come per un bulk.
//! Provato con modelli software e in QEMU (`x86/scripts/test-usb11.sh`): su macchina vera **da verificare**.
#![cfg_attr(not(test), no_std)]

pub mod ohci;
pub mod uhci;

pub use haiku_usbhost::{enumerate, set_configuration, Bus, Device, Ep, Error, Link, Mem, Speed, SLOTS, SLOT_BUF};

/// Byte al massimo per un trasferimento (bulk o controllo).
pub const MAX_XFER: usize = 1024;

#[cfg(test)]
mod tests;
