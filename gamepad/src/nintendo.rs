//! Switch Pro. Col cavo una stretta di mano, poi (e via Bluetooth subito) i comandi veri, uno alla volta, e la taratura delle
//! leve letta dalla sua memoria.
use crate::{btn::*, map, Dev, Out, Pad};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Quanto si aspetta una risposta (µs), e quante volte si riprova.
const WAIT: u64 = 300_000;
const TRIES: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    /// Rapporto 0x80: quale.
    Usb(u8),
    /// Comando al controller, coi suoi dati (quanti).
    Sub(u8, [u8; 5], u8),
}

/// Centro, minimo e massimo di un asse.
type Range = [i32; 3];
const DEFAULT: Range = [2000, 500, 3500];

pub struct Setup {
    todo: VecDeque<Cmd>,
    wait: Option<(Cmd, u64, u8)>,
    /// Leva sinistra x e y, destra x e y.
    cal: [Range; 4],
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { todo: VecDeque::new(), wait: None, cal: [DEFAULT; 4] }
    }
}

const HANDSHAKE: u8 = 2;
const FASTER: u8 = 3;
/// Resta sul cavo anche se nessuno parla. Non risponde.
const NO_TIMEOUT: u8 = 4;
const REPORT_MODE: u8 = 3;
const READ: u8 = 0x10;
const LIGHTS: u8 = 0x30;
const VIBRATION: u8 = 0x48;

// Tarature nella memoria: se c'è il segno, quella fatta da chi lo usa; altrimenti quella di fabbrica.
const USER: [(u16, u16); 2] = [(0x8010, 0x8012), (0x801B, 0x801D)];
const FACTORY: [u16; 2] = [0x603D, 0x6046];

fn read(at: u16, n: u8) -> Cmd {
    let [a, b] = at.to_le_bytes();
    Cmd::Sub(READ, [a, b, 0, 0, n], 5)
}

pub fn start(d: &mut Dev) {
    let one = |c, v| Cmd::Sub(c, [v, 0, 0, 0, 0], 1);
    if !d.air {
        d.switch.todo.extend([Cmd::Usb(HANDSHAKE), Cmd::Usb(FASTER), Cmd::Usb(HANDSHAKE), Cmd::Usb(NO_TIMEOUT)]);
    }
    d.switch.todo.extend(USER.map(|u| read(u.0, 2)));
    d.switch.todo.extend([one(REPORT_MODE, 0x30), one(VIBRATION, 1), one(LIGHTS, 1 << d.player)]);
}

/// Manda il prossimo comando, o ripete quello senza risposta.
pub fn tick(d: &mut Dev, now: u64) {
    let c = match d.switch.wait {
        Some((_, until, _)) if now < until => return,
        Some((c, _, n)) if n + 1 < TRIES && c != Cmd::Usb(NO_TIMEOUT) => {
            d.switch.wait = Some((c, now + WAIT, n + 1));
            c
        }
        // Senza quella risposta si va avanti lo stesso.
        _ => {
            let Some(c) = d.switch.todo.pop_front() else { return d.switch.wait = None };
            let wait = if c == Cmd::Usb(NO_TIMEOUT) { WAIT / 3 } else { WAIT };
            d.switch.wait = Some((c, now + wait, 0));
            c
        }
    };
    let v = match c {
        Cmd::Usb(c) => Vec::from([0x80, c]),
        Cmd::Sub(c, data, n) => {
            let mut v = packet(d, 1);
            v.push(c);
            v.extend_from_slice(&data[..n as usize]);
            v
        }
    };
    d.out.push_back(Out::Send(v));
}

/// Testa di ogni comando: tipo, numero, vibrazione delle due metà.
fn packet(d: &mut Dev, kind: u8) -> Vec<u8> {
    let n = d.serial() & 15;
    let mut v = Vec::from([kind, n]);
    v.extend(tremble(d.sent.0.max(d.sent.1)));
    v.extend_from_within(2..6);
    v
}

/// 320 e 160 Hz con la forza `force`. La scala è quella logaritmica del controller, in 101 passi.
fn tremble(force: u16) -> [u8; 4] {
    // Millesimi, fino a 1003: prima raddoppiano ogni 4 passi, poi ogni 16, poi ogni 32.
    let want = force as u32 * 1003 / 65535;
    let mut k = 0u32;
    if want > 0 {
        let mut x = 10u32 << 16;
        k = 1;
        while x >> 16 < want && k < 100 {
            // 2^(1/4), 2^(1/16), 2^(1/32) in 65536-esimi.
            let f = if k < 15 { 77936 } else if k < 31 { 68438 } else { 66971 };
            x = ((x as u64 * f as u64) >> 16) as u32;
            k += 1;
        }
    }
    [0, 1 + 2 * k as u8, 0x40 + if k & 1 != 0 { 0x80 } else { 0 }, 0x40 + (k / 2) as u8]
}

/// Due numeri di 12 bit in tre byte.
fn pair(b: &[u8]) -> (i32, i32) {
    (b[0] as i32 | (b[1] as i32 & 15) << 8, b[1] as i32 >> 4 | (b[2] as i32) << 4)
}

pub fn report(d: &mut Dev, r: &[u8]) {
    let waiting = d.switch.wait.map(|w| w.0);
    match r.first() {
        Some(0x81) if r.len() > 1 && waiting == Some(Cmd::Usb(r[1])) => d.switch.wait = None,
        Some(0x21 | 0x30 | 0x31) if r.len() >= 12 => {
            state(d, r);
            if r[0] != 0x21 || r.len() < 15 {
                return;
            }
            let Some(Cmd::Sub(c, data, _)) = waiting.filter(|c| matches!(c, Cmd::Sub(c, ..) if *c == r[14])) else { return };
            if c != READ {
                d.switch.wait = None;
            } else if r.len() >= 20 + data[4] as usize && r[15..20] == data {
                d.switch.wait = None;
                stored(d, u16::from_le_bytes([data[0], data[1]]), &r[20..20 + data[4] as usize]);
            }
        }
        _ => {}
    }
}

/// Byte arrivati dalla memoria del controller.
fn stored(d: &mut Dev, at: u16, b: &[u8]) {
    if let Some(k) = USER.iter().position(|u| u.0 == at) {
        let own = b == [0xB2, 0xA1];
        return d.switch.todo.push_front(read(if own { USER[k].1 } else { FACTORY[k] }, 9));
    }
    let Some(k) = (0..2).find(|&k| at == USER[k].1 || at == FACTORY[k]) else { return };
    let (p, q, s) = (pair(b), pair(&b[3..]), pair(&b[6..]));
    // Sinistra: quanto sopra, centro, quanto sotto. Destra: centro, sotto, sopra.
    let (above, center, below) = if k == 0 { (p, q, s) } else { (s, p, q) };
    let range = |c: i32, lo: i32, hi: i32| if lo > 0 && hi > 0 { [c, c - lo, c + hi] } else { DEFAULT };
    d.switch.cal[2 * k] = range(center.0, below.0, above.0);
    d.switch.cal[2 * k + 1] = range(center.1, below.1, above.1);
}

/// Per posizione, non per lettera: il B di Nintendo è quello in basso.
const BITS: [(u8, u32); 18] = [
    (0, X), (1, Y), (2, A), (3, B), (6, RB), (8, BACK), (9, START), (10, RS), (11, LS), (12, GUIDE), (13, SHARE),
    (16, DOWN), (17, UP), (18, RIGHT), (19, LEFT), (22, LB), (7, 0), (23, 0),
];

fn state(d: &mut Dev, r: &[u8]) {
    let b = u32::from_le_bytes([r[3], r[4], r[5], 0]);
    let cal = &d.switch.cal;
    let axis = |k: usize, v: i32| {
        let [c, lo, hi] = cal[k];
        ((v - c) * 32767 / if v > c { hi - c } else { c - lo }).clamp(-32767, 32767) as i16
    };
    let (l, q) = (pair(&r[6..]), pair(&r[9..]));
    let full = |k: u8| if b >> k & 1 != 0 { u16::MAX } else { 0 };
    d.pad = Pad {
        buttons: map(b, &BITS),
        lx: axis(0, l.0),
        ly: -axis(1, l.1),
        rx: axis(2, q.0),
        ry: -axis(3, q.1),
        lt: full(23),
        rt: full(7),
        touch: [None; 2],
    };
}

pub fn rumble(d: &mut Dev) {
    let v = packet(d, 0x10);
    d.out.push_back(Out::Send(v));
}
