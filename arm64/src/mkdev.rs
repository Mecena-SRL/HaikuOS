//! Driver ARM64 dietro il canale mk: schermo (ramfb), suono (virtio-sound), tocco (virtio-input).
//! Un canale per risorsa; chi li usa manda solo messaggi. Regole: docs/microkernel-layers.md.

use haiku_mk::chan::Device;

use crate::multitouch::Contact;
use crate::{fb, vinput, vsound};

pub const FILL: u8 = 1;
pub const DOT: u8 = 2;
pub const TONE: u8 = 1;
pub const POLL: u8 = 1;
/// Byte di un contatto codificato: [tipo, id, x i32, y i32].
pub const C_BYTES: usize = 10;

pub struct Screen;

impl Device for Screen {
    fn call(&mut self, code: u8, a: u64, _: &mut [u8], _: usize) -> Result<usize, u32> {
        match code {
            FILL => fb::fill(a as u32),
            DOT => fb::dot(a as i16 as i32, (a >> 16) as i16 as i32, (a >> 32) as u32),
            _ => return Err(1),
        }
        Ok(0)
    }
}

/// Argomento di `DOT`: x, y (i16) e colore.
pub fn dot_arg(x: i32, y: i32, color: u32) -> u64 {
    (x as i16 as u16 as u64) | (y as i16 as u16 as u64) << 16 | (color as u64) << 32
}

pub struct Sound;

impl Device for Sound {
    fn call(&mut self, code: u8, _: u64, _: &mut [u8], _: usize) -> Result<usize, u32> {
        (code == TONE && vsound::play_tone()).then_some(0).ok_or(1)
    }
}

pub struct Touch(pub vinput::VInput);

impl Device for Touch {
    /// Contatti nuovi nel buffer concesso, finché ci stanno.
    fn call(&mut self, code: u8, _: u64, buf: &mut [u8], _: usize) -> Result<usize, u32> {
        if code != POLL {
            return Err(1);
        }
        let mut k = 0;
        self.0.poll(&mut |c| {
            if let Some(b) = buf.get_mut(k..k + C_BYTES) {
                let (t, id, x, y) = match *c {
                    Contact::Down { id, x, y, .. } => (1, id, x, y),
                    Contact::Move { id, x, y, .. } => (2, id, x, y),
                    Contact::Up { id, .. } => (3, id, 0, 0),
                };
                b[0] = t;
                b[1] = id;
                b[2..6].copy_from_slice(&x.to_le_bytes());
                b[6..10].copy_from_slice(&y.to_le_bytes());
                k += C_BYTES;
            }
        });
        Ok(k)
    }
}

/// Contatto dal formato del canale (il tempo lo mette chi riceve).
pub fn contact(b: &[u8], at: u64) -> Option<Contact> {
    let (id, x, y) = (b[1], i32::from_le_bytes(b[2..6].try_into().ok()?), i32::from_le_bytes(b[6..10].try_into().ok()?));
    match b[0] {
        1 => Some(Contact::Down { id, x, y, at }),
        2 => Some(Contact::Move { id, x, y, at }),
        3 => Some(Contact::Up { id, at }),
        _ => None,
    }
}
