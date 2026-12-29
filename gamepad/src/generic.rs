//! Controller HID che si descrivono da sé (applicazione «Joystick» o «Game Pad»): quasi tutti quelli
//! senza marca. L'ordine dei pulsanti non è scritto da nessuna parte: si usa quello di Linux e Android
//! per i «Game Pad», e per i «Joystick» quello più comune.
use crate::{btn::*, hat, Pad};
use haiku_hid::Field;

const JOYSTICK: u32 = 0x0001_0004;
const GAMEPAD: u32 = 0x0001_0005;

#[derive(Clone, Copy, Debug)]
struct Bits {
    bit: u32,
    size: u32,
    min: i32,
    max: i32,
}

impl Bits {
    fn raw(&self, r: &[u8], skip: u32) -> Option<i32> {
        let at = self.bit + skip;
        if (at + self.size).div_ceil(8) as usize > r.len() {
            return None;
        }
        let mut v = (0..self.size).fold(0u32, |v, i| v | ((r[((at + i) / 8) as usize] >> ((at + i) % 8)) as u32 & 1) << i);
        if self.min < 0 && self.size < 32 && v >> (self.size - 1) & 1 != 0 {
            v |= !0 << self.size;
        }
        Some(v as i32)
    }
    /// Da 0 a 65535.
    fn full(&self, r: &[u8], skip: u32) -> Option<u16> {
        let v = self.raw(r, skip)?.clamp(self.min, self.max) as i64 - self.min as i64;
        Some((v * 65535 / (self.max as i64 - self.min as i64)) as u16)
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    id: u8,
    /// Pulsanti nell'ordine del loro numero: primo bit e quanti, dal numero.
    buttons: [Option<Bits>; 16],
    names: [u32; 16],
    /// Indietro, scritto fra i tasti multimediali: certi Xbox via Bluetooth.
    back: Option<Bits>,
    axes: [Option<Bits>; 4],
    triggers: [Option<Bits>; 2],
    hat: Option<Bits>,
    /// Croce fatta di quattro pulsanti: su, giù, destra, sinistra.
    dpad: [Option<Bits>; 4],
}

/// Pulsanti 1, 2... di un «Game Pad»: A B C X Y Z, dorsali, grilletti, Select Start centrale, leve.
const PAD: [u32; 16] = [A, B, 0, X, Y, 0, LB, RB, LT, RT, BACK, START, GUIDE, LS, RS, SHARE];
const STICK: [u32; 16] = [X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE, SHARE, 0, 0];
/// I grilletti a pulsante, che in [`Pad`] sono assi.
const LT: u32 = 1 << 30;
const RT: u32 = 1 << 31;

impl Layout {
    pub fn new(fields: &[Field]) -> Option<Layout> {
        let ours = |f: &&Field| f.input && !f.constant && f.variable && matches!(f.app, JOYSTICK | GAMEPAD);
        let first = fields.iter().filter(ours).find(|f| f.usage_page == 9)?;
        let id = first.report_id;
        let mut l = Layout { id, buttons: [None; 16], names: if first.app == GAMEPAD { PAD } else { STICK }, back: None, axes: [None; 4], triggers: [None; 2], hat: None, dpad: [None; 4] };
        // X Y Z Rx Ry Rz.
        let mut six = [None; 6];
        for f in fields.iter().filter(ours).filter(|f| f.report_id == id) {
            // Un pulsante per volta: i campi in fila ne portano tanti.
            for k in 0..f.count {
                let b = Bits { bit: f.bit + k * f.size, size: f.size.min(32), min: f.logical_min, max: f.logical_max };
                let usage = if f.usage_page == 9 { f.usage as u32 + k } else if k == 0 { f.usage as u32 } else { break };
                match (f.usage_page, usage) {
                    (9, n @ 1..=16) => l.buttons[n as usize - 1] = Some(b),
                    (1, n @ 0x90..=0x93) => l.dpad[n as usize - 0x90] = Some(b),
                    _ if b.max <= b.min || b.size == 0 => {}
                    (1, n @ 0x30..=0x35) => six[n as usize - 0x30] = Some(b),
                    (1, 0x39) => l.hat = Some(b),
                    (0x0C, 0x224) => l.back = Some(b),
                    // Simulazione: acceleratore e freno.
                    (2, 0xC4) => l.triggers[1] = Some(b),
                    (2, 0xC5) => l.triggers[0] = Some(b),
                    _ => {}
                }
            }
        }
        let [x, y, z, rx, ry, rz] = six;
        // Senza leve né croce non è un controller che si possa usare.
        if x.is_none() && l.hat.is_none() && l.dpad[0].is_none() {
            return None;
        }
        // La leva destra è Z e Rz, o Rx e Ry: allora Z e Rz sono i grilletti.
        if rx.is_some() && ry.is_some() {
            l.axes = [x, y, rx, ry];
            if l.triggers.iter().all(|t| t.is_none()) {
                l.triggers = [z, rz];
            }
        } else {
            l.axes = [x, y, z, rz];
        }
        Some(l)
    }

    /// Gli Xbox via Bluetooth col firmware vecchio hanno dieci pulsanti e li contano senza saltare.
    pub fn xbox(mut self) -> Layout {
        if self.buttons[10..].iter().all(|b| b.is_none()) {
            self.names[..10].copy_from_slice(&[A, B, X, Y, LB, RB, BACK, START, LS, RS]);
        }
        self
    }

    pub fn decode(&self, r: &[u8]) -> Option<Pad> {
        if self.id != 0 && r.first() != Some(&self.id) {
            return None;
        }
        let skip = if self.id != 0 { 8 } else { 0 };
        let on = |b: &Option<Bits>| b.and_then(|b| b.raw(r, skip)).is_some_and(|v| v != 0);
        let mut b = self.buttons.iter().zip(self.names).filter(|(b, _)| on(b)).fold(0, |a, (_, n)| a | n);
        b |= self.dpad.iter().zip([UP, DOWN, RIGHT, LEFT]).filter(|(b, _)| on(b)).fold(0, |a, (_, n)| a | n);
        if on(&self.back) {
            b |= BACK;
        }
        if let Some(v) = self.hat.and_then(|h| h.raw(r, skip).map(|v| v - h.min)) {
            b |= hat(u8::try_from(v).unwrap_or(255));
        }
        let axis = |k: usize| self.axes[k].map_or(Some(0), |a| a.full(r, skip).map(|v| (v as i32 - 32768).max(-32767) as i16));
        let trigger = |k: usize, t: u32| self.triggers[k].map_or(Some(if b & t != 0 { u16::MAX } else { 0 }), |a| a.full(r, skip));
        Some(Pad {
            buttons: b & !(LT | RT),
            lx: axis(0)?,
            ly: axis(1)?,
            rx: axis(2)?,
            ry: axis(3)?,
            lt: trigger(0, LT)?,
            rt: trigger(1, RT)?,
            touch: [None; 2],
        })
    }
}
