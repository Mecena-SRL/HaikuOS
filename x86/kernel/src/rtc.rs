//! Orologio di sistema: RTC CMOS (porte 0x70/0x71) in UTC, convertito in ora locale Europa/Roma
//! (CET +1, CEST +2 con ora legale UE: ultima domenica di marzo 01:00 UTC → ultima domenica di ottobre 01:00 UTC).
use crate::io::{inb, outb};

fn read(reg: u8) -> u8 {
    unsafe {
        outb(0x70, reg);
        inb(0x71)
    }
}

/// Ore e minuti locali. Il CMOS è in 24 ore (da verificare con la modalità 12 ore).
pub fn time() -> (u8, u8) {
    let bin = read(0x0B) & 0x04 != 0;
    let dec = |v: u8| if bin { v } else { (v >> 4) * 10 + (v & 0x0F) };
    let (h, m) = (dec(read(0x04)), dec(read(0x02)));
    let (d, mo, y) = (dec(read(0x07)) as u32, dec(read(0x08)) as u32, 2000 + dec(read(0x09)) as u32);
    let off = if dst(y, mo, d, h as u32) { 2 } else { 1 };
    ((h + off) % 24, m)
}

/// Giorno della settimana, 0 = domenica (algoritmo di Sakamoto).
fn dow(y: u32, m: u32, d: u32) -> u32 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7
}

/// Giorno del mese dell'ultima domenica di marzo (m = 3) o ottobre (m = 10).
fn last_sunday(y: u32, m: u32) -> u32 {
    31 - dow(y, m, 31)
}

/// Ora legale in Europa, data e ora UTC.
fn dst(y: u32, mo: u32, d: u32, h: u32) -> bool {
    match mo {
        4..=9 => true,
        3 => d > last_sunday(y, 3) || (d == last_sunday(y, 3) && h >= 1),
        10 => d < last_sunday(y, 10) || (d == last_sunday(y, 10) && h < 1),
        _ => false,
    }
}

/// Data e ora locali: (anno, mese 1..12, giorno, ore, minuti, secondi).
pub fn datetime() -> (u32, u32, u32, u32, u32, u32) {
    let bin = read(0x0B) & 0x04 != 0;
    let dec = |v: u8| if bin { v } else { (v >> 4) * 10 + (v & 0x0F) };
    let (s, mi, h) = (dec(read(0x00)) as u32, dec(read(0x02)) as u32, dec(read(0x04)) as u32);
    let (mut d, mut mo, mut y) = (dec(read(0x07)) as u32, dec(read(0x08)) as u32, 2000 + dec(read(0x09)) as u32);
    let off = if dst(y, mo, d, h) { 2 } else { 1 };
    let mut h = h + off;
    if h >= 24 {
        h -= 24;
        d += 1;
        let dim = match mo {
            2 => if y % 4 == 0 { 29 } else { 28 },
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if d > dim {
            d = 1;
            mo += 1;
            if mo > 12 {
                mo = 1;
                y += 1;
            }
        }
    }
    (y, mo.clamp(1, 12), d.max(1), h, mi, s)
}

/// Secondi Unix (UTC) dall'RTC. Serve al timestamp dell'handshake WireGuard.
pub fn unix() -> u64 {
    let bin = read(0x0B) & 0x04 != 0;
    let dec = |v: u8| if bin { v } else { (v >> 4) * 10 + (v & 0x0F) };
    let (s, mi, h) = (dec(read(0x00)) as u64, dec(read(0x02)) as u64, dec(read(0x04)) as u64);
    let (d, mo, y) = (dec(read(0x07)) as u64, dec(read(0x08)).clamp(1, 12) as u64, 2000 + dec(read(0x09)) as u64);
    // Giorni dal 1970-01-01 (algoritmo di Howard Hinnant).
    let (y, mo) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y / 400;
    let yoe = y - era * 400;
    let doy = (153 * mo + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + h * 3600 + mi * 60 + s
}
