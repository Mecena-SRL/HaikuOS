//! Orologio di sistema: RTC CMOS (porte 0x70/0x71) in UTC, convertito nell'ora del fuso scelto
//! (le regole dell'ora legale sono quelle dell'Orologio, `apps/orologiocore`).
use crate::io::{inb, outb};
use haiku_desk::orologio::{days, qui, ymd};

fn read(reg: u8) -> u8 {
    unsafe {
        outb(0x70, reg);
        inb(0x71)
    }
}

/// Data e ora universali: (anno, mese 1..12, giorno, ore, minuti, secondi). Il CMOS è in 24 ore (da verificare con la
/// modalità 12 ore).
fn utc() -> (u32, u32, u32, u32, u32, u32) {
    let bin = read(0x0B) & 0x04 != 0;
    let get = |reg: u8| {
        let v = read(reg) as u32;
        if bin { v } else { (v >> 4) * 10 + (v & 0x0F) }
    };
    let (s, mi, h, d, mo, y) = (get(0x00), get(0x02), get(0x04), get(0x07), get(0x08), get(0x09));
    (2000 + y, mo.clamp(1, 12), d, h, mi, s)
}

/// Secondi dal 1° gennaio 2000, ora universale.
fn secs() -> i64 {
    let (y, mo, d, h, mi, s) = utc();
    days(y as i32, mo, d) as i64 * 86_400 + (h * 3600 + mi * 60 + s) as i64
}

fn civil(t: i64) -> (u32, u32, u32, u32, u32, u32) {
    let (y, mo, d) = ymd(t.div_euclid(86_400) as i32);
    let s = t.rem_euclid(86_400) as u32;
    (y as u32, mo, d, s / 3600, s / 60 % 60, s % 60)
}

/// Minuti da aggiungere all'ora universale, adesso, nel fuso scelto.
pub fn zone() -> i32 {
    (qui().offset(secs()) / 60) as i32
}

/// Ore e minuti locali.
pub fn time() -> (u8, u8) {
    let (.., h, mi, _) = datetime();
    (h as u8, mi as u8)
}

/// Data e ora locali: (anno, mese 1..12, giorno, ore, minuti, secondi).
pub fn datetime() -> (u32, u32, u32, u32, u32, u32) {
    civil(secs() + zone() as i64 * 60)
}

/// `datetime` per chi la chiede a ogni fotogramma: ogni lettura sono 28 porte lente, e qui se ne fa una ogni 50 ms.
/// `ms` è un orologio qualunque che cresce. Solo dal core 0.
#[allow(dead_code)]
pub fn datetime_a(ms: u64) -> (u32, u32, u32, u32, u32, u32) {
    static mut LETTA: (u64, (u32, u32, u32, u32, u32, u32)) = (0, (0, 0, 0, 0, 0, 0));
    // SAFETY: solo il core 0, fuori dagli interrupt.
    let l = unsafe { &mut *core::ptr::addr_of_mut!(LETTA) };
    if l.1 .0 == 0 || ms / 50 != l.0 {
        *l = (ms / 50, datetime());
    }
    l.1
}

/// Sposta l'orologio della macchina di `delta` secondi (Impostazioni › Sistema).
pub fn shift(delta: i32) {
    let (y, mo, d, h, mi, s) = civil(secs() + delta as i64);
    let b = read(0x0B);
    let write = |reg: u8, v: u8| unsafe {
        outb(0x70, reg);
        outb(0x71, v);
    };
    write(0x0B, b | 0x80); // fermo mentre si scrive
    for (reg, v) in [(0x00, s), (0x02, mi), (0x04, h), (0x07, d), (0x08, mo), (0x09, y % 100)] {
        write(reg, if b & 0x04 != 0 { v } else { v / 10 * 16 + v % 10 } as u8);
    }
    write(0x0B, b & 0x7F);
}

/// Secondi Unix (UTC) dall'RTC. Serve al timestamp dell'handshake WireGuard.
pub fn unix() -> u64 {
    (secs() + 946_684_800) as u64
}
