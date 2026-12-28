//! Trackpad interno dei MacBook (USB, «wellspring»): dai rapporti grezzi a puntatore, clic,
//! scorrimento e pizzico a due dita. Formato e identificativi dal driver FreeBSD `wsp` (BSD-2-Clause,
//! Huang Wen Hui, 2012); codice nostro.

/// Byte del rapporto grezzo più lungo che si legge (16 dita, tipo 3).
pub const BUF: usize = 512;
const FINGER: usize = 28;
pub const PIZZICO: u8 = 8;
/// Tre dita che scorrono, una volta per gesto: in su (tutte le finestre), a sinistra o a destra (tavoli).
pub const SU: u8 = 16;
pub const SINISTRA: u8 = 32;
pub const DESTRA: u8 = 64;

#[derive(Default)]
pub struct Pad {
    /// Dove stanno il bottone e il primo dito: dipende dal modello.
    button: usize,
    fingers: usize,
    /// Va chiesta la modalità grezza (rapporto feature); il tipo 3 la manda già.
    pub switch: bool,
    /// Primo dito, quante dita, e con due quanto sono lontane.
    last: Option<(i32, i32, usize, i32)>,
    rest: (i32, i32, i32, i32),
    /// Tocco in corso: inizio (µs), strada fatta, dita al massimo, se c'è stato un clic.
    start: u64,
    moved: i32,
    most: usize,
    clicked: bool,
    /// Strada fatta con tre dita, e se il gesto è già scattato.
    swipe: (i32, i32, bool),
}

/// Il trackpad del prodotto Apple `product`: MacBook Pro Retina del 2012-2013 (10,x e 11,x).
pub fn pad(product: u16) -> Option<Pad> {
    let (button, fingers, switch) = match product {
        0x0259..=0x025B | 0x0262..=0x0264 => (15, 30, true),
        0x0290..=0x0292 => (23, 38, false),
        _ => return None,
    };
    Some(Pad { button, fingers, switch, ..Pad::default() })
}

impl Pad {
    /// Un rapporto grezzo al tempo `now` (µs): chiama `out` con rapporti di mouse HID
    /// (bottoni, dx, dy, rotella). Il bottone `PIZZICO` dice che la rotella è un pizzico
    /// (positiva = dita che si allargano).
    pub fn feed(&mut self, r: &[u8], now: u64, mut out: impl FnMut([u8; 4])) {
        if r.len() < self.fingers {
            return;
        }
        let le = |o: usize| i16::from_le_bytes([r[o], r[o + 1]]) as i32;
        let (mut n, mut x, mut y, mut via) = (0, 0, 0, 0);
        for f in r[self.fingers..].chunks_exact(FINGER) {
            let o = f.as_ptr() as usize - r.as_ptr() as usize;
            if le(o + 16) > 0 {
                if n == 0 {
                    (x, y) = (le(o + 2), le(o + 4));
                } else if n == 1 {
                    // Distanza tra le prime due dita, senza radici: basta per vedere se cambia.
                    via = (le(o + 2) - x).abs() + (le(o + 4) - y).abs();
                }
                n += 1;
            }
        }
        let press = r[self.button] & 1 != 0;
        let mut b = [0u8; 4];
        // Con due dita il clic è quello di destra.
        b[0] = if press { if n >= 2 { 2 } else { 1 } } else { 0 };
        if n > 0 {
            if self.most == 0 {
                (self.start, self.moved, self.clicked, self.rest) = (now, 0, false, (0, 0, 0, 0));
                self.swipe = (0, 0, false);
            }
            self.most = self.most.max(n);
            self.clicked |= press;
            // Il delta vale solo con le stesse dita di prima: se no il puntatore salta.
            if let Some((ox, oy, _, prima)) = self.last.filter(|l| l.2 == n) {
                let (dx, dy) = (x - ox, oy - y); // nel trackpad y cresce verso l'alto
                self.moved += dx.abs() + dy.abs();
                let apre = via - prima;
                // Si allontanano più di quanto il primo dito scorra: un dito fermo e l'altro che si muove, o tutti e due.
                if n == 2 && !press && apre.abs() > (dx.abs() + dy.abs()) * 3 / 2 {
                    self.moved += apre.abs();
                    self.rest.3 += apre;
                    b[3] = (self.rest.3 / 400).clamp(-8, 7) as i8 as u8;
                    self.rest.3 %= 400;
                    if b[3] != 0 {
                        b[0] = PIZZICO;
                    }
                } else if n >= 3 && !press {
                    let (sx, sy, fatto) = &mut self.swipe;
                    (*sx, *sy) = (*sx + dx, *sy + dy);
                    if !*fatto && sx.abs().max(sy.abs()) > 800 {
                        *fatto = true;
                        // Come sul Mac: le dita a sinistra portano al tavolo di destra. `dy` cresce verso il basso.
                        b[0] = if sx.abs() > sy.abs() { if *sx < 0 { DESTRA } else { SINISTRA } } else if *sy < 0 { SU } else { 0 };
                    }
                } else if n == 2 && !press {
                    // Scorrimento «naturale» come sul Mac: il contenuto segue le dita.
                    self.rest.2 += dy;
                    b[3] = (self.rest.2 / 250).clamp(-8, 7) as i8 as u8;
                    self.rest.2 %= 250;
                } else {
                    (self.rest.0, self.rest.1) = (self.rest.0 + dx, self.rest.1 + dy);
                    b[1] = (self.rest.0 / 12).clamp(-127, 127) as i8 as u8;
                    b[2] = (self.rest.1 / 12).clamp(-127, 127) as i8 as u8;
                    (self.rest.0, self.rest.1) = (self.rest.0 % 12, self.rest.1 % 12);
                }
            }
            self.last = Some((x, y, n, via));
            out(b);
        } else {
            // Tocco breve e fermo: clic (due dita: destro).
            if self.most > 0 && !self.clicked && !press && now - self.start < 200_000 && self.moved < 200 {
                out([if self.most >= 2 { 2 } else { 1 }, 0, 0, 0]);
            }
            (self.last, self.most) = (None, 0);
            out(b);
        }
    }
}
