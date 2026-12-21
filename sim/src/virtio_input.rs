//! Input virtio su QEMU ARM64 virt: decodifica gli eventi virtio-input (formato Linux: tipo,
//! codice, valore; 8 byte little endian) in eventi di tocco. Due protocolli: multi-tocco B
//! (ABS_MT_*) e tocco singolo (ABS_X/Y + BTN_TOUCH). Le coordinate del dispositivo si scalano
//! sullo schermo. Il trasporto virtio sta in `virtio/`. Nessun hardware in questo modulo.
//! Regole: docs/phone.md. Test host in `sim/tests/virtio_input.rs`.

use crate::multitouch::{Contact, MAX_FINGERS};

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const SYN_REPORT: u16 = 0x00;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const BTN_TOUCH: u16 = 0x14a;
/// QEMU virtio-tablet emula il tocco con il pulsante sinistro.
pub const BTN_LEFT: u16 = 0x110;
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;

/// Massimo di contatti che un frame può produrre: un Up e un Down per dito.
pub const FRAME_OUT: usize = 2 * MAX_FINGERS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawEvent {
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

/// Un evento virtio-input: 8 byte little endian.
pub fn decode(b: &[u8; 8]) -> RawEvent {
    RawEvent {
        ty: u16::from_le_bytes([b[0], b[1]]),
        code: u16::from_le_bytes([b[2], b[3]]),
        value: i32::from_le_bytes([b[4], b[5], b[6], b[7]]),
    }
}

/// Dimensioni dello schermo e massimo grezzo del dispositivo (es. 0x7fff su QEMU tablet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenMap {
    pub width: u32,
    pub height: u32,
    pub max_x: u32,
    pub max_y: u32,
}

impl ScreenMap {
    fn sx(&self, v: i32) -> i32 {
        (v.max(0) as i64 * self.width as i64 / self.max_x.max(1) as i64) as i32
    }
    fn sy(&self, v: i32) -> i32 {
        (v.max(0) as i64 * self.height as i64 / self.max_y.max(1) as i64) as i32
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Pending {
    #[default]
    None,
    Down(u8),
    Lift,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    /// Id del dito attivo.
    active: Option<u8>,
    pending: Pending,
    x: i32,
    y: i32,
    moved: bool,
}

pub struct Decoder {
    map: ScreenMap,
    cur: usize,
    slots: [Slot; MAX_FINGERS],
}

impl Decoder {
    pub fn new(map: ScreenMap) -> Self {
        Decoder { map, cur: 0, slots: [Slot::default(); MAX_FINGERS] }
    }

    /// Un evento grezzo. Le posizioni si applicano al `SYN_REPORT`.
    pub fn push(&mut self, e: RawEvent) {
        match (e.ty, e.code) {
            (EV_ABS, ABS_MT_SLOT) => {
                if (0..MAX_FINGERS as i32).contains(&e.value) {
                    self.cur = e.value as usize;
                }
            }
            (EV_ABS, ABS_MT_TRACKING_ID) => {
                self.slots[self.cur].pending =
                    if e.value < 0 { Pending::Lift } else { Pending::Down(e.value as u8) };
            }
            (EV_ABS, ABS_MT_POSITION_X) => self.pos_x(self.cur, e.value),
            (EV_ABS, ABS_MT_POSITION_Y) => self.pos_y(self.cur, e.value),
            // Protocollo a tocco singolo: uno slot solo, lo slot 0.
            (EV_ABS, ABS_X) => self.pos_x(0, e.value),
            (EV_ABS, ABS_Y) => self.pos_y(0, e.value),
            (EV_KEY, BTN_TOUCH) | (EV_KEY, BTN_LEFT) => {
                self.slots[0].pending = if e.value != 0 { Pending::Down(0) } else { Pending::Lift };
            }
            _ => {}
        }
    }

    fn pos_x(&mut self, slot: usize, v: i32) {
        let s = &mut self.slots[slot];
        s.x = self.map.sx(v);
        s.moved = true;
    }

    fn pos_y(&mut self, slot: usize, v: i32) {
        let s = &mut self.slots[slot];
        s.y = self.map.sy(v);
        s.moved = true;
    }

    /// `SYN_REPORT`: chiude il frame e scrive i contatti in `out`. Ritorna quanti.
    pub fn sync(&mut self, at: u64, out: &mut [Contact; FRAME_OUT]) -> usize {
        let mut n = 0;
        for s in self.slots.iter_mut() {
            match s.pending {
                Pending::Lift => {
                    if let Some(id) = s.active.take() {
                        out[n] = Contact::Up { id, at };
                        n += 1;
                    }
                }
                Pending::Down(id) => {
                    if let Some(old) = s.active.take() {
                        out[n] = Contact::Up { id: old, at };
                        n += 1;
                    }
                    s.active = Some(id);
                    out[n] = Contact::Down { id, x: s.x, y: s.y, at };
                    n += 1;
                }
                Pending::None => {
                    if let (Some(id), true) = (s.active, s.moved) {
                        out[n] = Contact::Move { id, x: s.x, y: s.y, at };
                        n += 1;
                    }
                }
            }
            s.pending = Pending::None;
            s.moved = false;
        }
        n
    }
}
