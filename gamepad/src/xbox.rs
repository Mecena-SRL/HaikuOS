//! Xbox 360, il suo ricevitore senza fili, e Xbox One e Series (protocollo GIP).
use crate::{btn::*, le, map, Dev, Kind, Out, Pad};
use alloc::vec::Vec;

const LOW: [(u8, u32); 8] = [(0, UP), (1, DOWN), (2, LEFT), (3, RIGHT), (4, START), (5, BACK), (6, LS), (7, RS)];
const HIGH: [(u8, u32); 7] = [(0, LB), (1, RB), (2, GUIDE), (4, A), (5, B), (6, X), (7, Y)];

pub fn start_360(d: &mut Dev) {
    if d.kind == Kind::Xbox360Radio {
        // C'è qualcuno?
        d.out.push_back(Out::Send(Vec::from([8, 0, 0x0F, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0])));
        return;
    }
    // Certi compatibili non parlano finché non gliela si chiede; la risposta non serve.
    d.out.push_back(Out::Get([0xC1, 1], 0x100, 0, 20));
    light(d);
}

/// La luce del giocatore: da 6 a 9 un quarto dell'anello fisso.
fn light(d: &mut Dev) {
    let n = 6 + d.player;
    d.out.push_back(Out::Send(match d.kind {
        Kind::Xbox360 => Vec::from([1, 3, n]),
        _ => Vec::from([0, 0, 8, 0x40 + n, 0, 0, 0, 0, 0, 0, 0, 0]),
    }));
}

/// I dati, uguali con e senza filo: tipo 0, lunghezza, poi pulsanti, grilletti e leve.
fn state(d: &mut Dev, r: &[u8]) {
    if r.len() < 14 || r[0] != 0 {
        return;
    }
    let t = |v: u8| v as u16 * 257;
    // Le y crescono in su: il complemento le gira senza uscire dai 16 bit.
    d.pad = Pad {
        buttons: map(r[2] as u32, &LOW) | map(r[3] as u32, &HIGH),
        lx: le(r, 6),
        ly: !le(r, 8),
        rx: le(r, 10),
        ry: !le(r, 12),
        lt: t(r[4]),
        rt: t(r[5]),
        touch: [None; 2],
    };
}

pub fn report_360(d: &mut Dev, r: &[u8]) {
    state(d, r);
}

pub fn report_radio(d: &mut Dev, r: &[u8]) {
    if r.len() < 2 {
        return;
    }
    if r[0] & 8 != 0 {
        let here = r[1] & 0x80 != 0;
        if here && !d.here {
            light(d);
        }
        d.here = here;
    }
    if r[1] == 1 && d.here && r.len() > 4 {
        state(d, &r[4..]);
    }
}

const ACK: u8 = 1;
const ANNOUNCE: u8 = 2;
const POWER: u8 = 5;
const AUTH: u8 = 6;
const KEY: u8 = 7;
const MOTORS: u8 = 9;
const LED: u8 = 0x0A;
const INPUT: u8 = 0x20;
const INTERNAL: u8 = 0x20;

fn gip(d: &mut Dev, cmd: u8, opt: u8, data: &[u8]) {
    let mut v = Vec::from([cmd, opt, d.serial(), data.len() as u8]);
    v.extend_from_slice(data);
    d.out.push_back(Out::Send(v));
}

pub fn start_one(d: &mut Dev, id: (u16, u16)) {
    // L'interfaccia audio spenta: su qualche modello col suo traffico il pulsante centrale non arriva.
    d.out.push_back(Out::Put([0x01, 11], 0, 1, Vec::new()));
    power(d, id);
}

/// La sequenza d'accensione: chi vuole un passo in più lo dice col suo numero.
fn power(d: &mut Dev, id: (u16, u16)) {
    if matches!(id, (0x0E6F, 0x0165) | (0x0F0D, 0x0067)) {
        gip(d, ACK, INTERNAL, &[0, 4, INTERNAL, 0x3A, 0, 0, 0, 0x80, 0]);
    }
    gip(d, POWER, INTERNAL, &[0]);
    if matches!(id, (0x045E, 0x02EA | 0x0B00)) {
        // Erano stati usati col Bluetooth. La lunghezza dichiarata è proprio questa.
        let s = d.serial();
        d.out.push_back(Out::Send(Vec::from([POWER, INTERNAL, s, 0x0F, 6])));
    }
    if id == ELITE_2 {
        // Dice anche le palette dietro.
        let s = d.serial();
        d.out.push_back(Out::Send(Vec::from([0x4D, 0x10, s, 2, 7, 0])));
    }
    gip(d, LED, INTERNAL, &[0, 1, 0x14]);
    gip(d, AUTH, INTERNAL, &[1, 0]);
    if matches!(id, (0x24C6, 0x541A | 0x542A | 0x543A)) {
        // Finché non vibrano non parlano.
        gip(d, MOTORS, 0, &[0, 0x0F, 0, 0, 0x1D, 0x1D, 0xFF, 0, 0]);
        gip(d, MOTORS, 0, &[0, 0x0F, 0, 0, 0, 0, 0, 0, 0]);
    }
}

/// Dove sta il pulsante Condividi: byte contati dalla fine. Chi non è in elenco non ce l'ha.
fn share(id: (u16, u16)) -> Option<usize> {
    match id {
        (0x045E, 0x0B12) => Some(26),
        (0x03F0, 0x08B6)
        | (0x0B05, 0x1A38 | 0x1C96 | 0x1D04)
        | (0x0F0D, 0x01B2)
        | (0x10F5, 0x7008 | 0x7073)
        | (0x20D6, 0x2064 | 0x400B | 0x890B)
        | (0x2DC8, 0x200A | 0x200F | 0x201B | 0x201E)
        | (0x2E24, 0x0423 | 0x072E)
        | (0x2E95, 0x0504)
        | (0x3537, 0x109C)
        | (0x366C, 0x0005) => Some(18),
        _ => None,
    }
}

const ELITE: (u16, u16) = (0x045E, 0x02E3);
const ELITE_2: (u16, u16) = (0x045E, 0x0B00);
const BACK_2: [(u8, u32); 4] = [(0, R4), (1, R5), (2, L4), (3, L5)];

pub fn report_one(d: &mut Dev, r: &[u8]) {
    match r.first() {
        Some(&KEY) if r.len() >= 5 => {
            if r[1] == 0x10 | INTERNAL {
                // Senza conferma lo ripete per sempre.
                let mut v = Vec::from([ACK, INTERNAL, r[2], 9]);
                v.extend([0, KEY, INTERNAL, 2, 0, 0, 0, 0, 0]);
                d.out.push_front(Out::Send(v));
            }
            d.pad.buttons = d.pad.buttons & !GUIDE | if r[4] & 3 != 0 { GUIDE } else { 0 };
        }
        // Si ripresenta dopo l'accensione senza aver mai mandato niente: si riaccende.
        Some(&ANNOUNCE) if d.tries < 3 && !d.v2 && d.out.is_empty() => {
            d.tries += 1;
            power(d, (0, 0));
        }
        Some(&INPUT) if r.len() >= 18 => {
            const FIRST: [(u8, u32); 6] = [(2, START), (3, BACK), (4, A), (5, B), (6, X), (7, Y)];
            const SECOND: [(u8, u32); 8] = [(0, UP), (1, DOWN), (2, LEFT), (3, RIGHT), (4, LB), (5, RB), (6, LS), (7, RS)];
            d.v2 = true;
            // Il pulsante centrale e le palette dell'Elite 2 arrivano per conto loro.
            let mut b = d.pad.buttons & (GUIDE | if d.id == ELITE_2 { L4 | R4 | L5 | R5 } else { 0 }) | map(r[4] as u32, &FIRST) | map(r[5] as u32, &SECOND);
            if share(d.id).is_some_and(|o| r.len() >= o + 4 && r[r.len() - o] & 1 != 0) {
                b |= SHARE;
            }
            // Elite: palette in fondo; se il profilo le ha già tradotte in altri pulsanti si lasciano stare.
            if d.id == ELITE && r.len() > 32 && r[4..6] == r[18..20] {
                b |= map(r[32] as u32, &[(1, R4), (3, R5), (0, L4), (2, L5)]);
            }
            let t = |at: usize| (u16::from_le_bytes([r[at], r[at + 1]]).min(1023) as u32 * 65535 / 1023) as u16;
            d.pad = Pad { buttons: b, lx: le(r, 10), ly: !le(r, 12), rx: le(r, 14), ry: !le(r, 16), lt: t(6), rt: t(8), touch: [None; 2] };
        }
        // Palette dell'Elite 2, dal firmware 5.11 in poi; con un profilo scelto valgono i pulsanti tradotti.
        Some(&0x0C) if d.id == ELITE_2 && r.len() > 19 => {
            let on = if r[19] == 0 { map(r[18] as u32, &BACK_2) } else { 0 };
            d.pad.buttons = d.pad.buttons & !(L4 | R4 | L5 | R5) | on;
        }
        _ => {}
    }
}

pub fn rumble(d: &mut Dev) {
    let (s, w) = d.sent;
    let (hs, hw) = ((s >> 8) as u8, (w >> 8) as u8);
    match d.kind {
        Kind::Xbox360 => d.out.push_back(Out::Send(Vec::from([0, 8, 0, hs, hw, 0, 0, 0]))),
        Kind::Xbox360Radio => d.out.push_back(Out::Send(Vec::from([0, 1, 0x0F, 0xC0, 0, hs, hw, 0, 0, 0, 0, 0]))),
        // Motori da 0 a 127 circa; acceso, spento e ripetizioni al massimo.
        _ => gip(d, MOTORS, 0, &[0, 0x0F, 0, 0, hs / 2, hw / 2, 0xFF, 0, 0xFF]),
    }
}

/// Via Bluetooth: grilletti, motore grande e piccolo in centesimi, per 2,55 s, da ripetere finché si può.
pub fn rumble_air(d: &mut Dev) {
    let part = |v: u16| (v as u32 * 100 / 65535) as u8;
    d.out.push_back(Out::Send(Vec::from([3, 3, 0, 0, part(d.sent.0), part(d.sent.1), 255, 0, 255])));
}
