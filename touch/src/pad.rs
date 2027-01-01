//! Gesti del touchpad: dai fotogrammi di dita ai rapporti di un mouse `[pulsanti, dx, dy, rotella]`
//! (dy verso il basso, rotella positiva = su), gli stessi del protocollo boot USB.
//!
//! - due dita che si allargano o si stringono: pizzico, cioè la rotella col segno [`PINCH`];
//! - due dita di lato: la rotella col segno [`SIDE`]; alzate di slancio, lo scorrimento continua e rallenta;
//! - tre dita che scorrono: un gesto solo, [`UP`], [`TO_LEFT`] o [`TO_RIGHT`];
//! - un dito muove il puntatore, con accelerazione; due dita scorrono (il contenuto segue le dita);
//! - tocco breve con uno, due o tre dita: clic sinistro, destro, centrale;
//! - tocco e poi dito giù: trascinamento; due tocchi: doppio clic;
//! - superficie che si schiaccia: il pulsante dipende da quante dita ci sono sopra;
//! - i tocchi nati mentre si scrive sulla tastiera non contano.
//!
//! Tutto in micrometri e microsecondi: con le misure del descrittore la mano sente lo stesso
//! movimento su ogni touchpad. Senza misure si assume una superficie larga 100 mm.

use crate::{Contact, Frame, Layout, MAX_CONTACTS};

/// Un tocco è un clic se dura meno di così, e se il dito resta entro [`SLOP`].
const TAP: u64 = 180_000;
/// Dopo un clic da tocco, quanto si aspetta un secondo tocco o un trascinamento.
const DRAG: u64 = 180_000;
const SLOP: i32 = 1_300;
/// Sotto questo spostamento dal punto d'appoggio il puntatore resta fermo.
const START: i32 = 300;
/// Uno scatto di rotella ogni tanti micrometri.
const NOTCH: i32 = 4_000;
/// Dopo un tasto, i nuovi tocchi non contano per questo tempo.
const TYPING: u64 = 300_000;
/// Punti per millimetro da fermo e in corsa, e la velocità (mm/s) a cui si arriva al massimo.
const SLOW: i64 = 12;
const FAST: i64 = 40;
const SPEED: i64 = 300;

pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
pub const MIDDLE: u8 = 4;
/// Nel primo byte di un rapporto: la rotella è un pizzico, positiva se le dita si allargano.
pub const PINCH: u8 = 8;
/// Quanto deve cambiare la distanza fra due dita perché sia un pizzico, e di quanto scorrono per escluderlo.
const OPEN: i32 = 1_500;
const SCROLL: i32 = 2_000;
/// Nel primo byte: la rotella è di lato, negativa se le dita vanno a sinistra.
pub const SIDE: u8 = 128;
/// Nel primo byte, tre dita che scorrono, una volta per gesto: in su (tutte le finestre), verso il tavolo di
/// sinistra o di destra. Come sul Mac, le dita vanno dalla parte opposta.
pub const UP: u8 = 16;
pub const TO_LEFT: u8 = 32;
pub const TO_RIGHT: u8 = 64;
/// Quanta strada fanno tre dita prima che scatti.
const SWIPE: i32 = 8_500;
/// Passo dell'inerzia (µs), e la velocità (µm per passo) da cui parte e a cui si ferma.
const COAST: u64 = 16_000;
const FLING: i32 = 430;
const STILL: i32 = 85;

/// Le scelte delle Impostazioni › Trackpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scelte {
    /// Velocità del puntatore, in percento.
    pub velocita: i32,
    pub tocco: bool,
    pub destro: bool,
    /// Il contenuto segue le dita.
    pub naturale: bool,
    pub inerzia: bool,
    pub zoom: bool,
    pub tre: bool,
}

impl Default for Scelte {
    fn default() -> Scelte {
        Scelte { velocita: 100, tocco: true, destro: true, naturale: true, inerzia: true, zoom: true, tre: true }
    }
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u8,
    /// Posizione e punto d'appoggio, in micrometri.
    at: (i32, i32),
    from: (i32, i32),
    /// Ha superato la soglia di partenza.
    moving: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tap {
    /// Nessun tocco in corso.
    Idle,
    /// Dita giù da `since`: può ancora essere un clic. `held`: il clic di prima tiene il pulsante.
    Down { since: u64, most: u8, held: bool },
    /// Pulsante premuto da un tocco: si lascia a `until`, se il dito non torna.
    Click { until: u64 },
    /// Il dito è tornato e si è mosso: trascina.
    Drag,
    /// Dita giù, ma non più un clic.
    Moved,
}

/// Che cosa fanno due dita, da quando sono in due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Two {
    /// Non si sa ancora: distanza e somma delle posizioni all'inizio.
    Start(i32, (i32, i32)),
    Scroll,
    /// L'ultima distanza.
    Pinch(i32),
}

/// Stato di un touchpad.
#[derive(Clone, Debug)]
pub struct Pad {
    pub scelte: Scelte,
    /// Micrometri per unità, in 1/256.
    scale: (i64, i64),
    min: (i32, i32),
    fingers: [Option<Finger>; MAX_CONTACTS],
    tap: Tap,
    /// Pulsante da tocco e pulsante fisico tenuti adesso.
    soft: u8,
    hard: u8,
    sent: u8,
    last: u64,
    typed: Option<u64>,
    /// Le dita giù adesso sono nate mentre si scriveva.
    ignore: bool,
    /// Resti: puntatore in 1/65536 di punto, rotella in micrometri.
    rest: (i64, i64),
    wheel: i32,
    two: Two,
    /// Scorrimento di lato o no, deciso all'inizio; la sua velocità (µm per `COAST`) e quando si è mosso.
    side: Option<bool>,
    speed: i32,
    scrolled: u64,
    /// Inerzia: quando tocca al prossimo passo.
    coast: Option<u64>,
    /// Le dita al massimo in questo tocco, la strada di tre, e se il gesto è già scattato.
    most: usize,
    swipe: (i32, i32, bool),
}

impl Pad {
    pub fn new(l: &Layout) -> Pad {
        Pad::with(l.x_range(), l.y_range(), l.um)
    }

    /// Dagli estremi delle coordinate (y in giù) e dalla misura in micrometri.
    pub fn with(x: (i32, i32), y: (i32, i32), um: (u32, u32)) -> Pad {
        let one = |(a, b): (i32, i32), um: u32| {
            let span = (b as i64 - a as i64).max(1);
            (span, um as i64 * 256 / span)
        };
        let (w, h) = (one(x, um.0), one(y, um.1));
        // Misure mancanti o assurde (fuori da 2..40 cm): 100 mm di larghezza, unità quadrate.
        let sane = |um: u32| (20_000..400_000).contains(&um);
        let scale = if sane(um.0) && sane(um.1) { (w.1, h.1) } else { (100_000 * 256 / w.0, 100_000 * 256 / w.0) };
        Pad {
            scelte: Scelte::default(),
            scale: (scale.0.max(1), scale.1.max(1)),
            min: (x.0, y.0),
            fingers: [None; MAX_CONTACTS],
            tap: Tap::Idle,
            soft: 0,
            hard: 0,
            sent: 0,
            last: 0,
            typed: None,
            ignore: false,
            rest: (0, 0),
            wheel: 0,
            two: Two::Scroll,
            side: None,
            speed: 0,
            scrolled: 0,
            coast: None,
            most: 0,
            swipe: (0, 0, false),
        }
    }

    /// È stato premuto un tasto.
    pub fn typing(&mut self, now: u64) {
        self.typed = Some(now);
    }

    /// Quante dita ci sono sopra.
    pub fn down(&self) -> usize {
        self.fingers.iter().flatten().count()
    }

    fn um(&self, c: &Contact) -> (i32, i32) {
        let one = |v: i32, min: i32, k: i64| ((v as i64 - min as i64) * k / 256) as i32;
        (one(c.x, self.min.0, self.scale.0), one(c.y, self.min.1, self.scale.1))
    }

    fn send(&mut self, d: (i32, i32), wheel: i32, out: &mut dyn FnMut([u8; 4])) {
        let b = self.soft | self.hard;
        let (mut x, mut y, mut w) = (d.0, d.1, wheel);
        if b == self.sent && (x, y, w) == (0, 0, 0) {
            return;
        }
        self.sent = b;
        let kind = match self.two {
            _ if wheel == 0 => 0,
            Two::Pinch(_) => PINCH,
            _ if self.side == Some(true) => SIDE,
            _ => 0,
        };
        // La rotella del pacchetto PS/2 va da -8 a 7.
        let cut = |v: &mut i32, m: i32| {
            let c = (*v).clamp(-m, m);
            *v -= c;
            c as i8 as u8
        };
        loop {
            out([b | kind, cut(&mut x, 127), cut(&mut y, 127), cut(&mut w, 7)]);
            if (x, y, w) == (0, 0, 0) {
                return;
            }
        }
    }

    /// `d` micrometri di rotella: gli scatti che fanno.
    fn notches(&mut self, d: i32) -> i32 {
        self.wheel += d;
        let n = self.wheel / NOTCH;
        self.wheel -= n * NOTCH;
        n
    }

    /// Il tempo passa: lascia il pulsante di un tocco, e porta avanti lo scorrimento che continua da sé.
    /// Da chiamare anche senza fotogrammi.
    pub fn tick(&mut self, now: u64, out: &mut dyn FnMut([u8; 4])) {
        if matches!(self.tap, Tap::Click { until } if now >= until) {
            self.tap = Tap::Idle;
            self.soft = 0;
            self.send((0, 0), 0, out);
        }
        if let Some(t) = self.coast.filter(|&t| now >= t) {
            let n = self.notches(self.speed);
            self.send((0, 0), n, out);
            self.speed = self.speed * 31 / 32;
            self.coast = (self.speed.abs() > STILL).then_some(t.max(now.saturating_sub(COAST)) + COAST);
        }
    }

    /// Lascia tutto: il dispositivo è sparito o si riparte.
    pub fn release(&mut self, out: &mut dyn FnMut([u8; 4])) {
        self.fingers = [None; MAX_CONTACTS];
        (self.tap, self.soft, self.hard, self.coast, self.most) = (Tap::Idle, 0, 0, None, 0);
        self.send((0, 0), 0, out);
    }

    /// Un fotogramma completo all'istante `now`.
    pub fn frame(&mut self, f: &Frame, now: u64, out: &mut dyn FnMut([u8; 4])) {
        self.tick(now, out);
        let dt = now.saturating_sub(self.last).clamp(1_000, 50_000) as i64;
        self.last = now;
        let live = |c: &&Contact| c.tip && c.confident;
        let before = self.down();
        for s in self.fingers.iter_mut() {
            if s.is_some_and(|s| !f.contacts().iter().filter(live).any(|c| c.id == s.id)) {
                *s = None;
            }
        }
        // Spostamento delle dita che c'erano già; quelle nuove non muovono niente.
        let (mut sum, mut far, mut n, mut fresh) = ((0i32, 0i32), (0i32, 0i32), 0, false);
        for c in f.contacts().iter().filter(live) {
            let at = self.um(c);
            if let Some(s) = self.fingers.iter_mut().flatten().find(|s| s.id == c.id) {
                let gone = (at.0 - s.from.0).abs().max((at.1 - s.from.1).abs());
                let d = (at.0 - s.at.0, at.1 - s.at.1);
                if gone > SLOP {
                    if let Tap::Down { held, .. } = self.tap {
                        self.tap = if held { Tap::Drag } else { Tap::Moved };
                    }
                }
                s.moving |= gone > START;
                s.at = at;
                if s.moving {
                    sum = (sum.0 + d.0, sum.1 + d.1);
                    if d.0.abs() + d.1.abs() > far.0.abs() + far.1.abs() {
                        far = d;
                    }
                }
                n += 1;
            } else if let Some(s) = self.fingers.iter_mut().find(|s| s.is_none()) {
                *s = Some(Finger { id: c.id, at, from: at, moving: false });
                fresh = true;
            }
        }
        let count = self.down();
        if before == 0 && count > 0 {
            self.ignore = self.typed.is_some_and(|t| now.saturating_sub(t) < TYPING);
            (self.rest, self.wheel, self.most) = ((0, 0), 0, 0);
            (self.side, self.speed, self.swipe) = (None, 0, (0, 0, false));
        }
        self.most = self.most.max(count);
        // Toccare mentre scorre da sé lo ferma, e non è un clic.
        let stopped = count > 0 && self.coast.take().is_some();
        if fresh || before != count {
            self.two = self.spread().map_or(Two::Scroll, |(gap, at)| Two::Start(gap, at));
        }
        self.button(f.buttons, count);
        if !self.ignore || self.hard != 0 {
            self.taps(before, count, now, out);
        }
        if stopped && self.hard == 0 {
            self.tap = Tap::Moved;
        }
        // Due dita alzate di slancio: lo scorrimento continua.
        if before > 0 && count == 0 {
            let fling = self.scelte.inerzia && self.most == 2 && self.hard == 0 && !self.ignore;
            if fling && self.side.is_some() && now.saturating_sub(self.scrolled) < 80_000 && self.speed.abs() > FLING {
                self.coast = Some(now + COAST);
            }
            self.most = 0;
        }
        if (self.ignore && self.hard == 0) || n == 0 {
            return self.send((0, 0), 0, out);
        }
        if self.hard != 0 || matches!(self.tap, Tap::Drag) || count == 1 {
            // Con la superficie schiacciata comanda il dito che si muove di più, non quello che preme.
            let d = if count == 1 { sum } else { far };
            let step = self.pointer(d, dt);
            return self.send(step, 0, out);
        }
        let mut notches = 0;
        if count == 2 {
            let d = (sum.0 / 2, sum.1 / 2);
            if d != (0, 0) {
                self.side.get_or_insert(d.0.abs() > d.1.abs());
            }
            let along = if self.side == Some(true) { d.0 } else { d.1 } * if self.scelte.naturale { 1 } else { -1 };
            let step = self.two(along);
            if matches!(self.two, Two::Pinch(_)) {
                self.speed = 0;
            } else if along != 0 {
                self.speed = (self.speed + (along as i64 * COAST as i64 / dt).clamp(-20_000, 20_000) as i32) / 2;
                self.scrolled = now;
            }
            notches = self.notches(step);
        } else if self.scelte.tre && !self.swipe.2 {
            let k = count as i32;
            (self.swipe.0, self.swipe.1) = (self.swipe.0 + sum.0 / k, self.swipe.1 + sum.1 / k);
            let (x, y, _) = self.swipe;
            if x.abs().max(y.abs()) > SWIPE {
                self.swipe.2 = true;
                let way = if x.abs() > y.abs() { if x < 0 { TO_RIGHT } else { TO_LEFT } } else if y < 0 { UP } else { 0 };
                if way != 0 {
                    out([self.soft | way, 0, 0, 0]);
                }
            }
        }
        self.send((0, 0), notches, out)
    }

    /// Distanza e somma delle posizioni delle prime due dita.
    fn spread(&self) -> Option<(i32, (i32, i32))> {
        let mut f = self.fingers.iter().flatten().map(|f| f.at);
        let (a, b) = (f.next()?, f.next()?);
        Some(((a.0 - b.0).abs() + (a.1 - b.1).abs(), (a.0 + b.0, a.1 + b.1)))
    }

    /// Con due dita: di quanto gira la rotella, per uno scorrimento di `down` o per un pizzico. Deciso
    /// quale dei due, resta quello finché le dita non cambiano.
    fn two(&mut self, down: i32) -> i32 {
        let Some((gap, at)) = self.spread() else { return 0 };
        match self.two {
            Two::Start(first, from) => {
                // Un dito fermo e l'altro che si muove è un pizzico: il centro fa metà strada.
                let (open, gone) = ((gap - first).abs(), ((at.0 - from.0).abs() + (at.1 - from.1).abs()) / 2);
                if self.scelte.zoom && open > OPEN && open > gone * 3 / 2 {
                    self.two = Two::Pinch(gap);
                    self.wheel = 0;
                    return gap - first;
                }
                if gone > SCROLL {
                    self.two = Two::Scroll;
                }
                down
            }
            Two::Scroll => down,
            Two::Pinch(last) => {
                self.two = Two::Pinch(gap);
                gap - last
            }
        }
    }

    /// Pulsanti fisici: uno solo (superficie che si schiaccia) prende il senso dal numero di dita.
    fn button(&mut self, b: u8, count: usize) {
        if b == 0 {
            self.hard = 0;
        } else if self.hard == 0 {
            self.hard = match (b, count) {
                (LEFT, 2) if self.scelte.destro => RIGHT,
                (LEFT, 2) => LEFT,
                (LEFT, 3..) => MIDDLE,
                _ => b & 7,
            };
            // Il clic vero vince su quello da tocco.
            self.soft = 0;
            self.tap = Tap::Moved;
        }
    }

    fn taps(&mut self, before: usize, count: usize, now: u64, out: &mut dyn FnMut([u8; 4])) {
        if self.hard != 0 {
            return;
        }
        match self.tap {
            Tap::Idle | Tap::Moved if before == 0 && count > 0 => self.tap = Tap::Down { since: now, most: count as u8, held: false },
            // Un dito torna entro il tempo: trascinamento o doppio clic. Più dita: è un altro gesto.
            Tap::Click { .. } if count > 0 => {
                let held = count == 1 && self.soft == LEFT;
                if !held {
                    self.soft = 0;
                    self.send((0, 0), 0, out);
                }
                self.tap = Tap::Down { since: now, most: count as u8, held };
            }
            Tap::Down { since, most, held } if count > 0 => {
                self.tap = if now - since < TAP {
                    Tap::Down { since, most: most.max(count as u8), held }
                } else if held {
                    Tap::Drag
                } else {
                    Tap::Moved
                };
            }
            Tap::Down { since, most, held } => {
                // Dita alzate: è un clic se il tempo è quello di un tocco.
                if held {
                    self.soft = 0;
                    self.send((0, 0), 0, out);
                }
                self.tap = Tap::Idle;
                if self.scelte.tocco && now - since < TAP {
                    self.soft = match most {
                        1 => LEFT,
                        2 if !self.scelte.destro => LEFT,
                        2 => RIGHT,
                        _ => MIDDLE,
                    };
                    self.send((0, 0), 0, out);
                    self.tap = Tap::Click { until: now + DRAG };
                }
            }
            Tap::Drag | Tap::Moved if count == 0 => {
                self.soft = 0;
                self.tap = Tap::Idle;
            }
            _ => {}
        }
    }

    /// Micrometri → punti, con accelerazione: `SLOW` punti al millimetro piano, `FAST` di corsa.
    fn pointer(&mut self, d: (i32, i32), dt: i64) -> (i32, i32) {
        let (ax, ay) = (d.0.unsigned_abs() as i64, d.1.unsigned_abs() as i64);
        // Lunghezza approssimata (errore sotto il 4%): max + 3/8 min, µm in µs = m/s; per 1000, mm/s.
        let len = ax.max(ay) + ax.min(ay) * 3 / 8;
        let speed = (len * 1000 / dt).min(SPEED);
        let gain = SLOW * 65_536 + (FAST - SLOW) * 65_536 * speed / SPEED;
        let gain = gain * self.scelte.velocita as i64 / 100;
        let one = |v: i32, rest: &mut i64| {
            *rest += v as i64 * gain / 1000;
            let whole = *rest / 65_536;
            *rest -= whole * 65_536;
            whole as i32
        };
        (one(d.0, &mut self.rest.0), one(d.1, &mut self.rest.1))
    }
}

#[cfg(test)]
mod tests;
