//! DualShock 4 e DualSense, col cavo e via Bluetooth. Senza fili i dati sono gli stessi, spostati di qualche
//! byte e seguiti da un CRC-32 che comprende anche il tipo di messaggio HID.
use crate::{axis8, btn::*, hat, map, Dev, Kind, Out, Pad};
use alloc::vec;
use alloc::vec::Vec;

/// Informazioni sul firmware del DualSense: rapporto feature 0x20, 64 byte.
const FIRMWARE: (u8, u16) = (0x20, 64);

/// Leggere la taratura (rapporto feature, byte) fa passare i controller senza fili dai rapporti corti a quelli
/// interi.
const WAKE: (u8, u16) = (0x05, 41);

const IN: u8 = 0xA1;
const OUT: u8 = 0xA2;

fn crc(kind: u8, b: &[u8]) -> u32 {
    !core::iter::once(&kind).chain(b).fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
}

/// Manda il rapporto `v` del cavo, o lo stesso come lo vuole la radio.
fn send(d: &mut Dev, v: Vec<u8>) {
    if !d.air {
        return d.out.push_back(Out::Send(v));
    }
    let head = if d.kind == Kind::DualSense { [0x31, (d.serial() & 15) << 4, 0x10] } else { [0x11, 0xC0, 0] };
    let mut a = Vec::from(head);
    a.extend_from_slice(&v[1..v.len().min(48)]);
    a.resize(74, 0);
    a.extend(crc(OUT, &a).to_le_bytes());
    d.out.push_back(Out::Send(a));
}

/// Colori della barra per i quattro giocatori: blu, rosso, verde, rosa.
const COLORS: [[u8; 3]; 4] = [[0, 0, 64], [64, 0, 0], [0, 64, 0], [32, 0, 32]];

pub fn start(d: &mut Dev) {
    if d.air {
        d.out.push_back(Out::Get([0xA1, 0x01], 0x300 | WAKE.0 as u16, 0, WAKE.1));
    }
    if d.kind == Kind::DualSense {
        // L'Edge vibra già nel modo nuovo.
        d.v2 = d.id.1 == 0x0DF2;
        d.out.push_back(Out::Get([0xA1, 0x01], 0x300 | FIRMWARE.0 as u16, d.iface as u16, FIRMWARE.1));
        let mut v = five();
        // Barra e luci del giocatore: 0x04 barra, 0x10 giocatore; poi si toglie l'animazione d'accensione.
        v[2] = 0x04 | 0x10;
        v[39] = 0x02;
        v[42] = 0x02;
        v[44] = [0b00100, 0b01010, 0b10101, 0b11011][d.player as usize];
        v[45..48].copy_from_slice(&COLORS[d.player as usize]);
        send(d, v);
    } else {
        rumble(d);
    }
}

fn five() -> Vec<u8> {
    let mut v = vec![0u8; 63];
    v[0] = 2;
    v
}

pub fn version(d: &mut Dev, r: &[u8]) {
    if r.len() >= 46 && r[0] == FIRMWARE.0 {
        d.v2 |= u16::from_le_bytes([r[44], r[45]]) >= 0x0215;
    }
}

const FIRST: [(u8, u32); 4] = [(4, X), (5, A), (6, B), (7, Y)];
const SECOND: [(u8, u32); 6] = [(0, LB), (1, RB), (4, BACK), (5, START), (6, LS), (7, RS)];

/// Un dito: contatto e numero, poi x e y di 12 bit.
fn finger(r: &[u8], height: i32) -> Option<(i16, i16)> {
    if r[0] & 0x80 != 0 {
        return None;
    }
    let (x, y) = (r[1] as i32 | (r[2] as i32 & 15) << 8, r[2] as i32 >> 4 | (r[3] as i32) << 4);
    let full = |v: i32, n: i32| (v.min(n - 1) * 65534 / (n - 1) - 32767) as i16;
    Some((full(x, 1920), full(y, height)))
}

pub fn report(d: &mut Dev, r: &[u8]) {
    let ds5 = d.kind == Kind::DualSense;
    // Quello corto, prima della sveglia (e per sempre su certe copie): leve, pulsanti e grilletti.
    let short = d.air && r.len() == 10 && r[0] == 1;
    let r = match (d.air, r.first()) {
        _ if short => r,
        (false, Some(1)) if r.len() >= 64 => r,
        (true, Some(&n)) if r.len() == 78 && n == if ds5 { 0x31 } else { 0x11 } && crc(IN, &r[..74]).to_le_bytes() == r[74..] => &r[if ds5 { 1 } else { 2 }..],
        _ => return,
    };
    // Il DualSense ha i grilletti prima dei pulsanti.
    let (b, t) = if ds5 && !short { (8, 5) } else { (5, 8) };
    let mut on = hat(r[b] & 15) | map(r[b] as u32, &FIRST) | map(r[b + 1] as u32, &SECOND) | map(r[b + 2] as u32, &[(0, GUIDE), (1, RPAD)]);
    if ds5 && !short {
        // Microfono, e sull'Edge i due tasti funzione e le palette.
        on |= map(r[b + 2] as u32, &[(2, SHARE), (4, L5), (5, R5), (6, L4), (7, R4)]);
    }
    let at = |k: usize| if ds5 { 33 + 4 * k } else { 35 + 4 * k };
    let h = if ds5 { 1080 } else { 942 };
    // Il DualShock 4 dice quanti rapporti di tocco ci sono: il primo comincia dopo il suo orologio.
    let some = !short && (ds5 || r[33] > 0);
    // La superficie è una: conta come quella destra, dove si muove il puntatore.
    let touch = [None, (0..2).filter(|_| some).find_map(|k| finger(&r[at(k)..], h))];
    d.pad = Pad {
        buttons: on,
        lx: axis8(r[1]),
        ly: axis8(r[2]),
        rx: axis8(r[3]),
        ry: axis8(r[4]),
        lt: r[t] as u16 * 257,
        rt: r[t + 1] as u16 * 257,
        touch,
    };
}

pub fn rumble(d: &mut Dev) {
    let (s, w) = ((d.sent.0 >> 8) as u8, (d.sent.1 >> 8) as u8);
    if d.kind == Kind::DualSense {
        let mut v = five();
        v[1] = if d.v2 { 2 } else { 3 };
        (v[3], v[4]) = (w, s);
        v[39] = if d.v2 { 4 } else { 0 };
        return send(d, v);
    }
    let mut v = vec![0u8; 32];
    // Motori e barra insieme.
    (v[0], v[1], v[4], v[5]) = (5, 3, w, s);
    v[6..9].copy_from_slice(&COLORS[d.player as usize]);
    send(d, v);
}
