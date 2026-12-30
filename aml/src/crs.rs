//! Risorse di un `_CRS` (ACPI 6.5, 6.4): i descrittori che servono ai dispositivi su I2C e ai loro
//! controller. Gli altri si saltano.

use alloc::{string::String, vec::Vec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// Finestra di registri in memoria (`Memory32Fixed`, `Memory32`, `QWordMemory`).
    Memory { base: u64, len: u64 },
    /// Porte del processore (`IO`, `FixedIO`).
    Io { base: u16, len: u8 },
    /// `I2cSerialBusV2`: indirizzo, velocità in Hz e percorso del controller.
    I2c { addr: u16, ten: bool, hz: u32, bus: String },
    /// `GpioInt`: piedini, attivo basso, percorso del controller.
    GpioInt { pins: Vec<u16>, low: bool, chip: String },
}

/// Legge i descrittori fino alla fine o al primo rovinato.
pub fn parse(b: &[u8]) -> Vec<Res> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&tag) = b.get(i) {
        let (head, len) = if tag & 0x80 == 0 {
            if tag >> 3 == 0x0F {
                break; // EndTag
            }
            (1, (tag & 7) as usize)
        } else {
            let Some(l) = b.get(i + 1..i + 3) else { break };
            (3, u16::from_le_bytes([l[0], l[1]]) as usize)
        };
        let Some(d) = b.get(i..i + head + len) else { break };
        out.extend(one(tag, d));
        i += head + len;
    }
    out
}

fn le(d: &[u8], at: usize, n: usize) -> Option<u64> {
    Some(d.get(at..at + n)?.iter().rev().fold(0, |v, &b| v << 8 | b as u64))
}

fn text(d: &[u8], at: usize) -> Option<String> {
    let s = d.get(at..)?;
    let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
    core::str::from_utf8(s).ok().map(String::from)
}

fn one(tag: u8, d: &[u8]) -> Option<Res> {
    Some(match tag {
        // Memory32Fixed: informazioni, base, lunghezza. Memory32: minimo, massimo, allineamento, lunghezza.
        0x86 => Res::Memory { base: le(d, 4, 4)?, len: le(d, 8, 4)? },
        0x85 => Res::Memory { base: le(d, 4, 4)?, len: le(d, 16, 4)? },
        // IO: informazioni, minimo, massimo, allineamento, lunghezza. FixedIO: base, lunghezza.
        0x47 => Res::Io { base: le(d, 2, 2)? as u16, len: *d.get(7)? },
        0x4B => Res::Io { base: le(d, 1, 2)? as u16 & 0x3ff, len: *d.get(3)? },
        // QWord: tipo 0 = memoria; granularità, minimo, massimo, traslazione, lunghezza.
        0x8A if *d.get(3)? == 0 => Res::Memory { base: le(d, 14, 8)?.wrapping_add(le(d, 30, 8)?), len: le(d, 38, 8)? },
        // Bus seriale di tipo 1 = I2C.
        0x8E if *d.get(5)? == 1 => {
            let own = le(d, 10, 2)? as usize;
            Res::I2c { addr: le(d, 16, 2)? as u16, ten: d.get(7)? & 1 != 0, hz: le(d, 12, 4)? as u32, bus: text(d, 12 + own)? }
        }
        // GPIO di tipo 0 = interrupt: polarità nei bit 1-2 (1 = basso).
        0x8C if *d.get(4)? == 0 => {
            let (pins, name) = (le(d, 14, 2)? as usize, le(d, 17, 2)? as usize);
            let end = (pins..name).step_by(2);
            Res::GpioInt { pins: end.filter_map(|p| le(d, p, 2)).map(|p| p as u16).collect(), low: d.get(7)? >> 1 & 3 == 1, chip: text(d, name)? }
        }
        _ => return None,
    })
}
