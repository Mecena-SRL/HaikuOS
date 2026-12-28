//! Steam Deck e Steam Controller: rapporti di 64 byte su un'interfaccia HID loro, comandi nel rapporto
//! feature senza numero.
use crate::{btn::*, le, map, put_feature, Dev, Kind, Pad};
use alloc::vec::Vec;

const CLEAR_MAPPINGS: u8 = 0x81;
const SETTINGS: u8 = 0x87;
const RUMBLE: u8 = 0xEB;
const WIRELESS_STATE: u8 = 0xB4;
// Impostazioni.
const LEFT_PAD_MODE: u8 = 7;
const RIGHT_PAD_MODE: u8 = 8;
const LIZARD: u8 = 9;
const WATCHDOG: u8 = 71;
const PAD_NONE: u16 = 7;

fn send(d: &mut Dev, cmd: &[u8]) {
    let mut v = Vec::from(cmd);
    v.resize(64, 0);
    let o = put_feature(d.iface, 0, v);
    d.out.push_back(o);
}

/// Da solo fa tastiera e mouse, per chi non lo conosce: quelli li facciamo noi, così un gioco non li
/// riceve due volte.
pub fn start(d: &mut Dev) {
    send(d, &[CLEAR_MAPPINGS]);
    let set = if d.kind == Kind::SteamDeck { [(LIZARD, 0), (WATCHDOG, 0)] } else { [(LEFT_PAD_MODE, PAD_NONE), (RIGHT_PAD_MODE, PAD_NONE)] };
    let mut v = Vec::from([SETTINGS, 6]);
    set.iter().for_each(|&(k, x)| v.extend([k, x as u8, (x >> 8) as u8]));
    send(d, &v);
}

/// Al ricevitore: c'è un controller a questo posto? Risponde col messaggio di collegamento.
pub fn ask(d: &mut Dev) {
    send(d, &[WIRELESS_STATE]);
}

const FIRST: [(u8, u32); 6] = [(2, RB), (3, LB), (4, Y), (5, B), (6, X), (7, A)];
const SECOND: [(u8, u32); 7] = [(0, UP), (1, RIGHT), (2, LEFT), (3, DOWN), (4, BACK), (5, GUIDE), (6, START)];

pub fn report(d: &mut Dev, r: &[u8]) {
    if r.len() < 64 || r[..2] != [1, 0] {
        return;
    }
    let deck = d.kind == Kind::SteamDeck;
    match r[2] {
        1 if !deck => {
            // Dati senza che nessuno l'abbia annunciato: era già collegato.
            if !d.here {
                (d.here, _) = (true, start(d));
            }
            let mut p = Pad { buttons: map(r[8] as u32, &FIRST) | map(r[9] as u32, &SECOND), ..Pad::default() };
            p.buttons |= map(r[9] as u32, &[(7, L4)]) | map(r[10] as u32, &[(0, R4), (1, LPAD), (2, RPAD), (6, LS)]);
            (p.lt, p.rt) = (r[11] as u16 * 257, r[12] as u16 * 257);
            // Leva e superficie sinistra stanno negli stessi byte, a turno se si usano insieme.
            let (left, both) = (r[10] & 8 != 0, r[10] & 0x80 != 0);
            let v = (le(r, 16), !le(r, 18));
            match (left, both) {
                (true, true) => (p.lx, p.ly, p.touch[0]) = (d.pad.lx, d.pad.ly, Some(v)),
                (true, false) => p.touch[0] = Some(v),
                (false, _) => (p.lx, p.ly, p.touch[0]) = (v.0, v.1, d.pad.touch[0].filter(|_| both)),
            }
            // La superficie destra fa anche da leva destra: non ne ha un'altra.
            if r[10] & 0x10 != 0 {
                let v = (le(r, 20), !le(r, 22));
                (p.rx, p.ry, p.touch[1]) = (v.0, v.1, Some(v));
            }
            d.pad = p;
        }
        9 if deck => {
            let on = |byte: usize, bit: u8| r[byte] >> bit & 1 != 0;
            let mut b = map(r[8] as u32, &FIRST) | map(r[9] as u32, &SECOND);
            b |= map(r[9] as u32, &[(7, L5)]) | map(r[10] as u32, &[(0, R5), (1, LPAD), (2, RPAD), (6, LS)]);
            b |= map(r[11] as u32, &[(2, RS)]) | map(r[13] as u32, &[(1, L4), (2, R4)]) | map(r[14] as u32, &[(2, SHARE)]);
            // I grilletti si fermano a metà di un numero con segno.
            let t = |at: usize| (le(r, at).max(0) as u32 * 2 + 1).min(65535) as u16 & if le(r, at) > 0 { !0 } else { 0 };
            d.pad = Pad {
                buttons: b,
                lx: le(r, 48),
                ly: !le(r, 50),
                rx: le(r, 52),
                ry: !le(r, 54),
                lt: t(44),
                rt: t(46),
                touch: [on(10, 3).then(|| (le(r, 16), !le(r, 18))), on(10, 4).then(|| (le(r, 20), !le(r, 22)))],
            };
        }
        3 if d.kind == Kind::SteamRadio => match r[4] {
            1 => d.here = false,
            2 if !d.here => (d.here, _) = (true, start(d)),
            _ => {}
        },
        _ => {}
    }
}

pub fn rumble(d: &mut Dev) {
    let ([s0, s1], [w0, w1]) = (d.sent.0.to_le_bytes(), d.sent.1.to_le_bytes());
    // Intensità 0, velocità dei due motori, guadagni 2 e 0.
    send(d, &[RUMBLE, 9, 0, 0, 0, s0, s1, w0, w1, 2, 0]);
}

