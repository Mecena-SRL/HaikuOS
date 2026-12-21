//! Multi-tocco del tablet e del telefono nel simulatore: fino a 10 dita con id, gesti continui
//! (pizzico, rotazione, scorrimento a più dita) e gesti a dito singolo (tocco, pressione lunga).
//! Solo aritmetica in `core`: radice e arcotangente sono approssimate (errore ~0,3°). Nessun hardware.
//! Soglie (8 px, 500 ms) **da verificare** sul display reale. Regole: docs/phone.md.

pub const MAX_FINGERS: usize = 10;
/// Spostamento oltre cui un dito è in movimento, non fermo (pixel).
pub const SLOP_PX: i32 = 8;
/// Tenuta oltre cui un dito fermo è una pressione lunga (millisecondi).
pub const LONG_MS: u64 = 500;

const PI: f32 = 3.141_592_7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contact {
    Down { id: u8, x: i32, y: i32, at: u64 },
    Move { id: u8, x: i32, y: i32, at: u64 },
    Up { id: u8, at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Tap { x: i32, y: i32 },
    LongPress { x: i32, y: i32 },
    /// Un dito in movimento, o un gesto a più dita fermato: spostamento complessivo.
    Swipe { fingers: u8, dx: i32, dy: i32 },
    /// Gesto continuo a più dita rispetto alla base della serie di dita attuale.
    /// `scale_permille` 1000 = nessun pizzico; `rotation_mdeg` in millesimi di grado.
    Transform { fingers: u8, dx: i32, dy: i32, scale_permille: i32, rotation_mdeg: i32 },
}

#[derive(Clone, Copy, Default)]
struct Slot {
    id: u8,
    used: bool,
    x0: i32,
    y0: i32,
    t0: u64,
    x: i32,
    y: i32,
    moved: bool,
}

/// Riferimento per i gesti continui: si rifà ogni volta che cambia il numero di dita.
#[derive(Clone, Copy)]
struct Base {
    cx: f32,
    cy: f32,
    r: f32,
    ang: f32,
}

pub struct MultiTouch {
    slots: [Slot; MAX_FINGERS],
    /// Massimo di dita contemporanee nella sessione corrente.
    peak: u8,
    long_done: bool,
    base: Option<Base>,
    origin: Option<(f32, f32)>,
    last: (f32, f32),
}

impl Default for MultiTouch {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiTouch {
    pub fn new() -> Self {
        MultiTouch {
            slots: [Slot::default(); MAX_FINGERS],
            peak: 0,
            long_done: false,
            base: None,
            origin: None,
            last: (0.0, 0.0),
        }
    }

    fn count(&self) -> usize {
        self.slots.iter().filter(|s| s.used).count()
    }

    fn find(&self, id: u8) -> Option<usize> {
        self.slots.iter().position(|s| s.used && s.id == id)
    }

    /// Centroide, raggio medio, e angolo del vettore tra le prime due dita.
    fn metrics(&self) -> Option<Base> {
        let n = self.count();
        if n < 2 {
            return None;
        }
        let mut cx = 0.0;
        let mut cy = 0.0;
        for s in self.slots.iter().filter(|s| s.used) {
            cx += s.x as f32;
            cy += s.y as f32;
        }
        cx /= n as f32;
        cy /= n as f32;
        let mut r = 0.0;
        for s in self.slots.iter().filter(|s| s.used) {
            r += sqrt_f((s.x as f32 - cx).powi2() + (s.y as f32 - cy).powi2());
        }
        r /= n as f32;
        let mut it = self.slots.iter().filter(|s| s.used);
        let a = it.next()?;
        let b = it.next()?;
        let ang = atan2_f((b.y - a.y) as f32, (b.x - a.x) as f32);
        Some(Base { cx, cy, r, ang })
    }

    fn reset_session(&mut self) {
        self.peak = 0;
        self.long_done = false;
        self.base = None;
        self.origin = None;
        self.last = (0.0, 0.0);
    }

    /// Un contatto alla volta per id. Evento fuori ordine: ignorato.
    pub fn feed(&mut self, c: Contact) -> Option<Gesture> {
        match c {
            Contact::Down { id, x, y, at } => {
                if self.count() == 0 {
                    self.reset_session();
                }
                let i = self.slots.iter().position(|s| !s.used)?;
                self.slots[i] = Slot { id, used: true, x0: x, y0: y, t0: at, x, y, moved: false };
                let n = self.count() as u8;
                self.peak = self.peak.max(n);
                if n >= 2 {
                    self.base = self.metrics();
                    if self.origin.is_none() {
                        if let Some(b) = self.base {
                            self.origin = Some((b.cx, b.cy));
                            self.last = (b.cx, b.cy);
                        }
                    }
                }
                None
            }
            Contact::Move { id, x, y, .. } => {
                let i = self.find(id)?;
                let s = &mut self.slots[i];
                s.x = x;
                s.y = y;
                if (x - s.x0).abs() > SLOP_PX || (y - s.y0).abs() > SLOP_PX {
                    s.moved = true;
                }
                let n = self.count();
                if n == 1 {
                    return None;
                }
                let m = self.metrics()?;
                self.last = (m.cx, m.cy);
                let b = self.base?;
                let mut d = m.ang - b.ang;
                while d > PI {
                    d -= 2.0 * PI;
                }
                while d < -PI {
                    d += 2.0 * PI;
                }
                Some(Gesture::Transform {
                    fingers: n as u8,
                    dx: (m.cx - b.cx) as i32,
                    dy: (m.cy - b.cy) as i32,
                    scale_permille: (m.r / b.r * 1000.0) as i32,
                    rotation_mdeg: (d * 180.0 / PI * 1000.0) as i32,
                })
            }
            Contact::Up { id, .. } => {
                let i = self.find(id)?;
                let s = self.slots[i];
                if self.count() > 1 {
                    self.slots[i].used = false;
                    if self.count() >= 2 {
                        self.base = self.metrics();
                    }
                    return None;
                }
                // Ultimo dito: la sessione finisce.
                self.slots[i].used = false;
                if self.peak <= 1 {
                    if self.long_done {
                        None
                    } else if s.moved {
                        Some(Gesture::Swipe { fingers: 1, dx: s.x - s.x0, dy: s.y - s.y0 })
                    } else {
                        Some(Gesture::Tap { x: s.x0, y: s.y0 })
                    }
                } else {
                    let o = self.origin?;
                    let (dx, dy) = ((self.last.0 - o.0) as i32, (self.last.1 - o.1) as i32);
                    if dx.abs() > SLOP_PX || dy.abs() > SLOP_PX {
                        Some(Gesture::Swipe { fingers: self.peak, dx, dy })
                    } else {
                        None
                    }
                }
            }
        }
    }

    /// Da chiamare periodicamente: pressione lunga a un dito fermo, una sola volta.
    pub fn tick(&mut self, at: u64) -> Option<Gesture> {
        if self.count() != 1 || self.peak != 1 || self.long_done {
            return None;
        }
        let s = self.slots.iter().find(|s| s.used)?;
        if !s.moved && at.saturating_sub(s.t0) >= LONG_MS {
            let g = Gesture::LongPress { x: s.x0, y: s.y0 };
            self.long_done = true;
            return Some(g);
        }
        None
    }
}

trait Square {
    fn powi2(self) -> f32;
}
impl Square for f32 {
    fn powi2(self) -> f32 {
        self * self
    }
}

/// Radice quadrata con Newton, in `core`.
fn sqrt_f(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    let mut x = if v > 1.0 { v } else { 1.0 };
    for _ in 0..24 {
        x = 0.5 * (x + v / x);
    }
    x
}

/// Arcotangente di y/x in radianti, approssimata (errore ~0,005 rad).
fn atan2_f(y: f32, x: f32) -> f32 {
    let ax = if x < 0.0 { -x } else { x };
    let ay = if y < 0.0 { -y } else { y };
    if ax == 0.0 && ay == 0.0 {
        return 0.0;
    }
    let swap = ay > ax;
    let a = if swap { ax / ay } else { ay / ax };
    let r = a * (PI / 4.0) + 0.273 * a * (1.0 - a);
    let r = if swap { PI / 2.0 - r } else { r };
    let r = if x < 0.0 { PI - r } else { r };
    if y < 0.0 {
        -r
    } else {
        r
    }
}
