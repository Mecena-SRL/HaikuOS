//! Le console d'epoca. Ogni macchina riceve i tasti, fa un fotogramma e dà immagine, suono e salvataggio.
//! Nessun programma o BIOS di altri: quel che il BIOS faceva lo rifacciamo noi.
#![no_std]
extern crate alloc;

pub mod gb;
pub mod gba;
pub mod nes;
pub mod psg;
pub mod m68k;
pub mod md;
pub mod sms;
pub mod snes;
mod sn76489;
mod ym2612;
pub mod z80;

use alloc::boxed::Box;
use alloc::vec::Vec;

/// Frequenza del suono che esce (mono, 16 bit).
pub const HZ: u32 = 22_050;

/// I tasti, un bit ciascuno: l'ordine del registro del Game Boy Advance.
pub const A: u16 = 1;
pub const B: u16 = 2;
pub const SELECT: u16 = 4;
pub const START: u16 = 8;
pub const RIGHT: u16 = 16;
pub const LEFT: u16 = 32;
pub const UP: u16 = 64;
pub const DOWN: u16 = 128;
pub const R: u16 = 256;
pub const L: u16 = 512;
/// Solo SNES.
pub const X: u16 = 1024;
pub const Y: u16 = 2048;

pub trait Console: Send {
    fn name(&self) -> &'static str;
    /// Durata di un fotogramma in microsecondi.
    fn frame_us(&self) -> u32;
    /// Manda avanti di un fotogramma con `keys` premuti.
    fn frame(&mut self, keys: u16);
    /// Larghezza, altezza e pixel `0xFFrrggbb` dell'ultimo fotogramma.
    fn video(&self) -> (usize, usize, &[u32]);
    /// Il suono fatto finora: chi lo prende lo toglie.
    fn audio(&mut self) -> &mut Vec<i16>;
    /// Il salvataggio della cartuccia, se è cambiato dall'ultima volta.
    fn save(&mut self) -> Option<&[u8]>;
    fn restore(&mut self, data: &[u8]);
}

/// Le estensioni delle cartucce che conosciamo.
pub const ESTENSIONI: [&str; 11] = ["gba", "agb", "gb", "gbc", "nes", "sms", "gg", "gen", "bin", "sfc", "smc"];

/// La console giusta per la cartuccia.
pub fn open(name: &str, rom: Vec<u8>) -> Result<Box<dyn Console>, &'static str> {
    let e = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    match e.as_str() {
        "gba" | "agb" if (0xc0..=32 << 20).contains(&rom.len()) => Ok(Box::new(gba::Gba::new(rom))),
        "gb" | "gbc" if (0x8000..=8 << 20).contains(&rom.len()) => Ok(Box::new(gb::Gb::new(rom))),
        "gen" | "bin" if rom.len() <= 4 << 20 && rom.get(0x100..0x110).is_some_and(|h| h.windows(4).any(|w| w == b"SEGA")) => {
            Ok(Box::new(md::MegaDrive::new(rom)))
        }
        "sfc" | "smc" if (0x8000..=8 << 20).contains(&rom.len()) => Ok(Box::new(snes::Snes::new(rom)?)),
        "nes" if rom.len() <= 4 << 20 => Ok(Box::new(nes::Nes::new(rom)?)),
        "sms" | "gg" if (0x2000..=4 << 20).contains(&rom.len()) => Ok(Box::new(sms::Sms::new(rom, e == "gg"))),
        _ if ESTENSIONI.contains(&e.as_str()) => Err("Il file non è una cartuccia intera."),
        _ => Err("Questa console non c'è ancora."),
    }
}
