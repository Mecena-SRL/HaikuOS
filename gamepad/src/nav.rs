//! Usare il computer col controller: croce e leva sinistra sono le frecce, `A` Invio, `B` Esc, `X`
//! Spazio, `Y` il tasto Menu, i dorsali Tab avanti e indietro, il pulsante centrale il tasto Super; la
//! leva destra e la superficie a tocco muovono il puntatore, i grilletti sono i suoi pulsanti.
//! Ne escono codici di tastiera (set 1) e rapporti di mouse, come da ogni altro ingresso.
use crate::{btn::*, Pad};

/// Cosa è successo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    /// Codice set 1 (bit 7: prefisso E0), e se è tornato su.
    Key(u8, bool),
    /// Pulsanti, dx, dy (in giù), rotella.
    Mouse([u8; 4]),
}

const SHIFT: u8 = 0x2A;
const TAB: u8 = 0x0F;
/// Pulsante, tasto. LB è Maiusc+Tab.
const KEYS: [(u32, u8); 13] = [
    (UP, 0xC8), (DOWN, 0xD0), (LEFT, 0xCB), (RIGHT, 0xCD), (A, 0x1C), (B, 0x01), (X, 0x39), (Y, 0xDD), (LB, TAB), (RB, TAB),
    (START, 0x1C), (BACK, 0x0E), (GUIDE, 0xDB),
];
/// Da qui la leva è una freccia, e sotto qui smette di esserlo.
const ON: i32 = 18_000;
const OFF: i32 = 12_000;
/// La leva destra ferma balla fino a qui.
const DEAD: i32 = 5_000;
/// Un movimento ogni tanto (µs).
const STEP: u64 = 10_000;

#[derive(Default)]
pub struct State {
    held: u32,
    stick: u32,
    mouse: u8,
    rest: (i32, i32, i32),
    last: Option<(i16, i16)>,
    wheel: Option<i16>,
    at: u64,
}

impl State {
    /// Il controller com'è adesso, al tempo `now`: va chiamata a ogni giro, non solo quando cambia.
    pub fn feed(&mut self, p: &Pad, now: u64, out: &mut dyn FnMut(Nav)) {
        // La leva sinistra come croce, con un margine perché non balli.
        let far = |v: i16, neg: u32, pos: u32| {
            let was = self.stick & (neg | pos) != 0;
            match v as i32 {
                v if v.abs() < if was { OFF } else { ON } => 0,
                v if v < 0 => neg,
                _ => pos,
            }
        };
        let stick = far(p.lx, LEFT, RIGHT) | far(p.ly, UP, DOWN);
        self.stick = stick;
        let held = p.buttons | stick;
        let was = core::mem::replace(&mut self.held, held);
        for (b, code) in KEYS {
            let up = held & b == 0;
            if (held ^ was) & b == 0 {
                continue;
            }
            if b == LB && !up {
                out(Nav::Key(SHIFT, false));
            }
            out(Nav::Key(code, up));
            if b == LB && up {
                out(Nav::Key(SHIFT, true));
            }
        }
        // Grilletto destro, leva destra o superficie schiacciata: clic. Grilletto sinistro: tasto destro.
        let left = p.rt > if self.mouse & 1 != 0 { 20_000 } else { 30_000 } || p.buttons & (RS | RPAD) != 0;
        let right = p.lt > if self.mouse & 2 != 0 { 20_000 } else { 30_000 } || p.buttons & LPAD != 0;
        let mouse = left as u8 | (right as u8) << 1;
        // Le superfici muovono di quanto si sposta il dito: 65536 è tutta la larghezza.
        let mut go = (0, 0);
        if let (Some(a), Some(b)) = (self.last, p.touch[1]) {
            go = ((b.0 as i32 - a.0 as i32) * 3, (b.1 as i32 - a.1 as i32) * 3);
        }
        self.last = p.touch[1];
        let mut roll = 0;
        if let (Some(a), Some(b)) = (self.wheel, p.touch[0]) {
            roll = a as i32 - b.1 as i32;
        }
        self.wheel = p.touch[0].map(|t| t.1);
        if now >= self.at {
            self.at = now + STEP;
            // La leva dà una velocità, che cresce col quadrato. Se c'è il dito, la leva non conta: su
            // qualche controller sono la stessa cosa.
            let speed = |v: i16| {
                let v = v as i32;
                let k = (v.abs() - DEAD).max(0) as i64;
                (k * k / 1_300) as i32 * v.signum()
            };
            if p.touch[1].is_none() {
                go.0 += speed(p.rx);
                go.1 += speed(p.ry);
            }
        }
        let take = |rest: &mut i32, add: i32, unit: i32, most: i32| {
            *rest += add;
            let n = (*rest / unit).clamp(-most, most);
            *rest -= n * unit;
            // Quel che avanza oltre un giro si perde: meglio di una coda che continua dopo.
            *rest = (*rest).clamp(-unit * most, unit * most);
            n
        };
        let dx = take(&mut self.rest.0, go.0, 65_536 / 2, 127);
        let dy = take(&mut self.rest.1, go.1, 65_536 / 2, 127);
        let w = take(&mut self.rest.2, roll, 6_000, 7);
        if (dx, dy, w) != (0, 0, 0) || mouse != self.mouse {
            self.mouse = mouse;
            out(Nav::Mouse([mouse, dx as i8 as u8, dy as i8 as u8, w as i8 as u8]));
        }
    }

    /// Niente resta premuto: il controller se n'è andato, o adesso è di un programma.
    pub fn release(&mut self, out: &mut dyn FnMut(Nav)) {
        self.feed(&Pad::default(), 0, out);
        *self = State::default();
    }
}
