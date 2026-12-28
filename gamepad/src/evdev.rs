//! Lo stesso controller come lo vede un programma Linux: `/dev/input/eventN`, coi codici di
//! `linux/input-event-codes.h` nella disposizione del controller Xbox 360, che tutti conoscono.
use crate::{btn::*, Pad};
use alloc::vec::Vec;

/// Produttore, prodotto e versione dell'Xbox 360: i programmi hanno già la sua disposizione.
pub const ID: [u16; 4] = [3, 0x045E, 0x028E, 0x0110];
pub const NAME: &str = "Microsoft X-Box 360 pad";

pub const SYN: u16 = 0;
pub const KEY: u16 = 1;
pub const ABS: u16 = 3;
pub const FF: u16 = 0x15;
/// `FF_RUMBLE`, e quanti effetti si tengono.
pub const RUMBLE: u16 = 0x50;
pub const EFFECTS: usize = 16;

/// Pulsante nostro, codice di Linux.
pub const KEYS: [(u32, u16); 11] = [
    (A, 0x130), (B, 0x131), (X, 0x133), (Y, 0x134), (LB, 0x136), (RB, 0x137), (BACK, 0x13A), (START, 0x13B), (GUIDE, 0x13C),
    (LS, 0x13D), (RS, 0x13E),
];
/// Asse, minimo, massimo, disturbo, zona ferma.
pub const AXES: [(u16, i32, i32, i32, i32); 8] = [
    (0, -32768, 32767, 16, 128),
    (1, -32768, 32767, 16, 128),
    (2, 0, 255, 0, 0),
    (3, -32768, 32767, 16, 128),
    (4, -32768, 32767, 16, 128),
    (5, 0, 255, 0, 0),
    (0x10, -1, 1, 0, 0),
    (0x11, -1, 1, 0, 0),
];

/// I valori degli assi nell'ordine di [`AXES`].
pub fn axes(p: &Pad) -> [i32; 8] {
    let d = |neg, pos| (p.buttons & pos != 0) as i32 - (p.buttons & neg != 0) as i32;
    [p.lx as i32, p.ly as i32, (p.lt >> 8) as i32, p.rx as i32, p.ry as i32, (p.rt >> 8) as i32, d(LEFT, RIGHT), d(UP, DOWN)]
}

/// Ciò che è cambiato, come (tipo, codice, valore), chiuso da un `SYN_REPORT`; vuoto se niente.
pub fn changes(old: &Pad, new: &Pad) -> Vec<(u16, u16, i32)> {
    let mut v = Vec::new();
    for (b, code) in KEYS {
        if (old.buttons ^ new.buttons) & b != 0 {
            v.push((KEY, code, (new.buttons & b != 0) as i32));
        }
    }
    for ((a, n), o) in AXES.iter().zip(axes(new)).zip(axes(old)) {
        if n != o {
            v.push((ABS, a.0, n));
        }
    }
    if !v.is_empty() {
        v.push((SYN, 0, 0));
    }
    v
}

/// La maschera di bit di `EVIOCGBIT(ev)`: `None` se quel tipo non c'è.
pub fn bits(ev: u16) -> Option<Vec<u8>> {
    let mut v = alloc::vec![0u8; 96];
    let mut on = |c: u16| v[c as usize / 8] |= 1 << (c % 8);
    match ev {
        0 => [SYN, KEY, ABS, FF].into_iter().for_each(&mut on),
        KEY => KEYS.iter().for_each(|k| on(k.1)),
        ABS => AXES.iter().for_each(|a| on(a.0)),
        FF => on(RUMBLE),
        _ => return None,
    }
    Some(v)
}

/// La maschera dei pulsanti premuti (`EVIOCGKEY`).
pub fn pressed(p: &Pad) -> Vec<u8> {
    let mut v = alloc::vec![0u8; 96];
    KEYS.iter().filter(|k| p.buttons & k.0 != 0).for_each(|k| v[k.1 as usize / 8] |= 1 << (k.1 % 8));
    v
}
