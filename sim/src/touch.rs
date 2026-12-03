//! Tocco del telefono nel simulatore: da contatti grezzi (giù, spostamento, su) a gesti base:
//! tocco, pressione lunga, scorrimento. Nessun hardware. Soglie **da verificare** sul display reale.
//! Regole: docs/phone.md (sezione 3).

/// Spostamento oltre cui un contatto è uno scorrimento, non un tocco.
pub const SLOP_PX: i32 = 8;
/// Tenuta oltre cui un contatto fermo è una pressione lunga (millisecondi).
pub const LONG_MS: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contact {
    Down { x: i32, y: i32, at: u64 },
    Move { x: i32, y: i32, at: u64 },
    Up { at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Tap { x: i32, y: i32 },
    LongPress { x: i32, y: i32 },
    Swipe { dx: i32, dy: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Track {
    x0: i32,
    y0: i32,
    t0: u64,
    x: i32,
    y: i32,
    moved: bool,
    long_done: bool,
}

#[derive(Default)]
pub struct Touch {
    track: Option<Track>,
}

impl Touch {
    pub fn new() -> Self {
        Touch { track: None }
    }

    /// Un contatto alla volta. Un evento fuori ordine (Move o Up senza Down) è ignorato.
    pub fn feed(&mut self, c: Contact) -> Option<Gesture> {
        match c {
            Contact::Down { x, y, at } => {
                self.track = Some(Track { x0: x, y0: y, t0: at, x, y, moved: false, long_done: false });
                None
            }
            Contact::Move { x, y, .. } => {
                let t = self.track.as_mut()?;
                t.x = x;
                t.y = y;
                if (x - t.x0).abs() > SLOP_PX || (y - t.y0).abs() > SLOP_PX {
                    t.moved = true;
                }
                None
            }
            Contact::Up { .. } => {
                let t = self.track.take()?;
                if t.long_done {
                    None
                } else if t.moved {
                    Some(Gesture::Swipe { dx: t.x - t.x0, dy: t.y - t.y0 })
                } else {
                    Some(Gesture::Tap { x: t.x0, y: t.y0 })
                }
            }
        }
    }

    /// Da chiamare periodicamente: emette la pressione lunga una sola volta, a contatto fermo.
    pub fn tick(&mut self, at: u64) -> Option<Gesture> {
        let t = self.track.as_mut()?;
        if !t.moved && !t.long_done && at.saturating_sub(t.t0) >= LONG_MS {
            t.long_done = true;
            return Some(Gesture::LongPress { x: t.x0, y: t.y0 });
        }
        None
    }
}

/// Un gesto cade su un bersaglio se il punto è dentro il rettangolo.
pub fn hit(x: i32, y: i32, tx: i32, ty: i32, tw: i32, th: i32) -> bool {
    x >= tx && y >= ty && x < tx + tw && y < ty + th
}
