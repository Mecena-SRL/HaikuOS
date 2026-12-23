//! Schermo a tocco: dai fotogrammi di dita a posizione, pulsanti e rotella per una scrivania.
//!
//! - tocco: clic sinistro dove si è toccato;
//! - dito che si muove: trascina, col pulsante premuto nel punto di partenza;
//! - dito fermo a lungo: clic destro;
//! - due dita: scorrono (il contenuto segue le dita).

use crate::pad::{LEFT, RIGHT};
use crate::{Contact, Frame, Layout};

/// Fermo per tanto così è un clic destro.
const HOLD: u64 = 600_000;
/// In 65535-esimi della larghezza: quanto può ballare un dito fermo, e uno scatto di rotella.
const SLOP: i32 = 600;
const NOTCH: i32 = 1_600;

/// Dove e cosa: coordinate 0..=65535 sullo schermo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    pub x: u16,
    pub y: u16,
    pub buttons: u8,
    /// Su positiva.
    pub wheel: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// Dito giù in un punto: non si sa ancora che gesto è.
    Down { id: u8, from: (u16, u16), since: u64 },
    Drag { id: u8 },
    /// Due dita: ultima altezza media e resto.
    Scroll { y: i32, rest: i32 },
    /// Gesto finito: si aspetta che tutte le dita si alzino.
    Done,
}

#[derive(Clone, Debug)]
pub struct Screen {
    state: State,
    at: (u16, u16),
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub const fn new() -> Screen {
        Screen { state: State::Idle, at: (0, 0) }
    }

    /// C'è almeno un dito.
    pub fn down(&self) -> bool {
        self.state != State::Idle
    }

    fn put(&self, buttons: u8, wheel: i8, out: &mut dyn FnMut(Touch)) {
        out(Touch { x: self.at.0, y: self.at.1, buttons, wheel });
    }

    fn click(&self, b: u8, out: &mut dyn FnMut(Touch)) {
        // Prima il puntatore arriva, poi preme: chi illumina ciò che ha sotto lo vede.
        [0, b, 0].into_iter().for_each(|b| self.put(b, 0, out));
    }

    /// Il tempo passa col dito fermo.
    pub fn tick(&mut self, now: u64, out: &mut dyn FnMut(Touch)) {
        if matches!(self.state, State::Down { since, .. } if now.saturating_sub(since) >= HOLD) {
            self.click(RIGHT, out);
            self.state = State::Done;
        }
    }

    /// Lascia tutto: il dispositivo è sparito o si riparte.
    pub fn release(&mut self, out: &mut dyn FnMut(Touch)) {
        if matches!(self.state, State::Drag { .. }) {
            self.put(0, 0, out);
        }
        self.state = State::Idle;
    }

    pub fn frame(&mut self, l: &Layout, f: &Frame, now: u64, out: &mut dyn FnMut(Touch)) {
        self.tick(now, out);
        let mut live = f.contacts().iter().filter(|c| c.tip && c.confident);
        let n = live.clone().count();
        let pos = |c: &Contact| (l.norm_x(c.x), l.norm_y(c.y));
        let Some(first) = live.next() else {
            if matches!(self.state, State::Down { .. }) {
                self.click(LEFT, out);
            }
            return self.release(out);
        };
        let mean = |f: &Frame| f.contacts().iter().filter(|c| c.tip && c.confident).map(|c| pos(c).1 as i32).sum::<i32>() / n as i32;
        match self.state {
            State::Idle | State::Down { .. } if n > 1 => {
                if self.state == State::Idle {
                    self.at = pos(first);
                }
                // La rotella va a ciò che sta sotto le dita.
                self.put(0, 0, out);
                self.state = State::Scroll { y: mean(f), rest: 0 };
            }
            State::Idle => {
                self.at = pos(first);
                self.state = State::Down { id: first.id, from: self.at, since: now };
            }
            State::Down { id, from, .. } => {
                let Some(c) = f.contacts().iter().find(|c| c.id == id && c.tip) else { return self.state = State::Done };
                let p = pos(c);
                if (p.0 as i32 - from.0 as i32).abs().max((p.1 as i32 - from.1 as i32).abs()) > SLOP {
                    self.put(0, 0, out);
                    self.put(LEFT, 0, out);
                    self.at = p;
                    self.put(LEFT, 0, out);
                    self.state = State::Drag { id };
                }
            }
            State::Drag { id } => match f.contacts().iter().find(|c| c.id == id && c.tip) {
                Some(c) if pos(c) != self.at => {
                    self.at = pos(c);
                    self.put(LEFT, 0, out);
                }
                Some(_) => {}
                None => {
                    self.put(0, 0, out);
                    self.state = State::Done;
                }
            },
            State::Scroll { y, rest } if n > 1 => {
                let new = mean(f);
                let sum = rest + new - y;
                let k = (sum / NOTCH).clamp(-7, 7);
                if k != 0 {
                    self.put(0, k as i8, out);
                }
                self.state = State::Scroll { y: new, rest: sum - k * NOTCH };
            }
            State::Scroll { .. } => self.state = State::Done,
            State::Done => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_hid::Field;

    fn run(steps: &[(u64, &[(u8, i32, i32)])]) -> Vec<Touch> {
        // Coordinate da 0 a 65535: posizione = valore.
        let f = |usage, bit| Field { bit, size: 32, count: 1, usage_page: 1, usage, logical_max: 65535, app: 0x000D_0004, input: true, variable: true, ..Field::default() };
        let l = Layout::from_fields(&[f(0x30, 0), f(0x31, 32)]).unwrap();
        let (mut s, mut now, mut out) = (Screen::new(), 0, vec![]);
        for (ms, fingers) in steps {
            now += ms * 1000;
            let mut fr = Frame { n: fingers.len(), ..Frame::default() };
            for (c, &(id, x, y)) in fr.contacts.iter_mut().zip(*fingers) {
                *c = Contact { id, tip: true, confident: true, x, y, ..Contact::default() };
            }
            s.frame(&l, &fr, now, &mut |t| out.push(t));
        }
        out
    }
    fn t(x: u16, y: u16, buttons: u8, wheel: i8) -> Touch {
        Touch { x, y, buttons, wheel }
    }

    #[test]
    fn tocco_e_tocco_lungo() {
        assert_eq!(run(&[(0, &[(1, 100, 200)]), (50, &[(1, 150, 250)]), (50, &[])]), [t(100, 200, 0, 0), t(100, 200, 1, 0), t(100, 200, 0, 0)]);
        let long = run(&[(0, &[(1, 100, 200)]), (700, &[(1, 100, 200)]), (50, &[])]);
        assert_eq!(long, [t(100, 200, 0, 0), t(100, 200, 2, 0), t(100, 200, 0, 0)]);
    }

    #[test]
    fn trascina_dal_punto_di_partenza() {
        let r = run(&[(0, &[(1, 1000, 1000)]), (10, &[(1, 3000, 1000)]), (10, &[(1, 5000, 2000)]), (10, &[(1, 5000, 2000)]), (10, &[])]);
        assert_eq!(r, [t(1000, 1000, 0, 0), t(1000, 1000, 1, 0), t(3000, 1000, 1, 0), t(5000, 2000, 1, 0), t(5000, 2000, 0, 0)]);
    }

    #[test]
    fn due_dita_scorrono_senza_clic() {
        let r = run(&[
            (0, &[(1, 1000, 1000)]),
            (10, &[(1, 1000, 1000), (2, 9000, 1000)]),
            (10, &[(1, 1000, 5000), (2, 9000, 5000)]),
            (10, &[(2, 9000, 5000)]),
            (10, &[]),
        ]);
        assert_eq!(r, [t(1000, 1000, 0, 0), t(1000, 1000, 0, 2)]);
    }
}
