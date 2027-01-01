//! # Dischi
//!
//! L'app di HaikuOS per dischi, partizioni e volumi: il meglio di Utility Disco di Apple
//! (barra dei dispositivi, primo soccorso, inizializza) e di GParted (mappa delle partizioni,
//! operazioni in coda con anteprima e applicazione finale). Progetto: `docs/disks-app.md`.
//!
//! - `gpt`: tabelle GUID, scrittura sicura (prima la copia di riserva), riparazione;
//! - `probe`: riconoscimento dei file system (Kintsugi, FAT32, exFAT, NTFS, ext, APFS, HFS+);
//! - `fat32`: formattazione FAT32 conforme per chiavette e schede SD, copia di file;
//! - `install`, `wizard`: «Installa HaikuOS» (disco intero: EFI + Kintsugi) e le sue schermate;
//! - `smart`: salute del disco in una frase;
//! - `ops`: coda di operazioni, validazione e applicazione;
//! - `app`, `layout`, `draw`: interfaccia vettoriale da 480×272 in su.

#![no_std]

extern crate alloc;

/// Tipi di `alloc` usati ovunque (l'app gira anche nel kernel, senza `std`).
pub(crate) mod prelude {
    pub use alloc::boxed::Box;
    pub use alloc::format;
    pub use alloc::string::{String, ToString};
    pub use alloc::vec;
    pub use alloc::vec::Vec;
}

pub mod app;
pub mod demo;
pub mod draw;
pub mod fat32;
pub mod gpt;
pub mod install;
pub mod wizard;
pub mod layout;
pub mod ext4;
pub mod ntfs;
pub mod ops;
pub mod pool;
pub mod probe;
pub mod relitto;
mod vols;
pub mod sector;
pub mod smart;
pub mod slots;
pub mod system;
