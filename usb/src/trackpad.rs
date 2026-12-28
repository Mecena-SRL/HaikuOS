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
/// La rotella è di lato (negativa = le dita vanno a sinistra).
pub const DI_LATO: u8 = 128;
/// Passo dell'inerzia, in µs.
const PASSO: u64 = 16_000;

/// Le scelte delle Impostazioni › Trackpad.
#[derive(Clone, Copy)]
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

#[derive(Default)]
pub struct Pad {
    pub scelte: Scelte,
    /// Dove stanno il bottone e il primo dito: dipende dal modello.
    button: usize,
    fingers: usize,
    /// Va chiesta la modalità grezza (rapporto feature); il tipo 3 la manda già.
    pub switch: bool,
    /// Ultimo rapporto: primo dito, quante dita, con due quanto sono lontane, secondo dito, quando.
    last: Option<(i32, i32, usize, i32, (i32, i32), u64)>,
    /// Scorrimento in corso: di lato o no (deciso all'inizio del gesto), velocità (unità ogni 16 ms).
    lato: Option<bool>,
    v: i32,
    scorso: u64,
    /// Inerzia: quando tocca il prossimo passo.
    inerzia: Option<u64>,
    /// Bottone del clic in corso: resta quello anche se poi si aggiunge un dito per trascinare.
    premuto: u8,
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
    /// (positiva = dita che si allargano), `DI_LATO` che scorre di lato.
    pub fn feed(&mut self, r: &[u8], now: u64, mut out: impl FnMut([u8; 4])) {
        if r.len() < self.fingers {
            return;
        }
        let le = |o: usize| i16::from_le_bytes([r[o], r[o + 1]]) as i32;
        let (mut n, mut x, mut y, mut x2, mut y2) = (0, 0, 0, 0, 0);
        for f in r[self.fingers..].chunks_exact(FINGER) {
            let o = f.as_ptr() as usize - r.as_ptr() as usize;
            if le(o + 16) > 0 {
                if n == 0 {
                    (x, y) = (le(o + 2), le(o + 4));
                } else if n == 1 {
                    (x2, y2) = (le(o + 2), le(o + 4));
                }
                n += 1;
            }
        }
        // Distanza tra le prime due dita, senza radici: basta per vedere se cambia.
        let via = if n >= 2 { (x2 - x).abs() + (y2 - y).abs() } else { 0 };
        let press = r[self.button] & 1 != 0;
        let mut b = [0u8; 4];
        // Con due dita il clic è quello di destra; premuto, resta quello con cui è cominciato.
        self.premuto = match (press, self.premuto) {
            (false, _) => 0,
            (true, 0) => if n >= 2 && self.scelte.destro { 2 } else { 1 },
            (true, p) => p,
        };
        b[0] = self.premuto;
        if n > 0 {
            if self.most == 0 {
                (self.start, self.moved, self.rest) = (now, 0, (0, 0, 0, 0));
                (self.swipe, self.lato, self.v) = ((0, 0, false), None, 0);
                // Toccare mentre scorre da sé lo ferma, e non è un clic.
                self.clicked = self.inerzia.take().is_some();
            }
            self.most = self.most.max(n);
            self.clicked |= press;
            // Il delta vale solo con le stesse dita di prima: se no il puntatore salta.
            if let Some((ox, oy, _, prima, o2, t)) = self.last.filter(|l| l.2 == n) {
                let (mut dx, mut dy) = (x - ox, oy - y); // nel trackpad y cresce verso l'alto
                let dt = now.saturating_sub(t).clamp(4_000, 100_000) as i32;
                self.moved += dx.abs() + dy.abs();
                let apre = via - prima;
                // Si allontanano più di quanto il primo dito scorra: un dito fermo e l'altro che si muove, o tutti e due.
                if self.scelte.zoom && n == 2 && !press && apre.abs() > (dx.abs() + dy.abs()) * 3 / 2 {
                    self.moved += apre.abs();
                    self.rest.3 += apre;
                    b[3] = (self.rest.3 / 400).clamp(-8, 7) as i8 as u8;
                    self.rest.3 %= 400;
                    self.v = 0;
                    if b[3] != 0 {
                        b[0] = PIZZICO;
                    }
                } else if self.scelte.tre && n >= 3 && !press {
                    let (sx, sy, fatto) = &mut self.swipe;
                    (*sx, *sy) = (*sx + dx, *sy + dy);
                    if !*fatto && sx.abs().max(sy.abs()) > 800 {
                        *fatto = true;
                        // Come sul Mac: le dita a sinistra portano al tavolo di destra. `dy` cresce verso il basso.
                        b[0] = if sx.abs() > sy.abs() { if *sx < 0 { DESTRA } else { SINISTRA } } else if *sy < 0 { SU } else { 0 };
                    }
                } else if n == 2 && !press {
                    // Scorrimento «naturale» come sul Mac: il contenuto segue le dita.
                    if dx != 0 || dy != 0 {
                        let lato = *self.lato.get_or_insert(dx.abs() > dy.abs());
                        let d = if lato { dx } else { dy } * if self.scelte.naturale { 1 } else { -1 };
                        self.v = (self.v + d.clamp(-2_000, 2_000) * PASSO as i32 / dt) / 2;
                        self.scorso = now;
                        b = self.scorri(d);
                    }
                } else {
                    // Trascinando con due dita (una preme, l'altra si muove) conta quella che si muove.
                    if n == 2 {
                        let (ex, ey) = (x2 - o2.0, o2.1 - y2);
                        if ex.abs() + ey.abs() > dx.abs() + dy.abs() {
                            (dx, dy) = (ex, ey);
                        }
                    }
                    // Accelerazione: piano per mirare, veloce per attraversare lo schermo (dal 75% al 250%).
                    let gain = (75 + (dx.abs() + dy.abs()) * 5_000 / dt).min(250) * self.scelte.velocita / 100;
                    (self.rest.0, self.rest.1) = (self.rest.0 + dx * gain, self.rest.1 + dy * gain);
                    b[1] = (self.rest.0 / 1200).clamp(-127, 127) as i8 as u8;
                    b[2] = (self.rest.1 / 1200).clamp(-127, 127) as i8 as u8;
                    (self.rest.0, self.rest.1) = (self.rest.0 % 1200, self.rest.1 % 1200);
                }
            }
            self.last = Some((x, y, n, via, (x2, y2), now));
            out(b);
        } else {
            // Tocco breve e fermo: clic (due dita: destro).
            if self.scelte.tocco && self.most > 0 && !self.clicked && !press && now - self.start < 200_000 && self.moved < 200 {
                out([if self.most >= 2 && self.scelte.destro { 2 } else { 1 }, 0, 0, 0]);
            }
            // Due dita alzate di slancio: lo scorrimento continua.
            if self.scelte.inerzia && self.most == 2 && self.lato.is_some() && now.saturating_sub(self.scorso) < 80_000 && self.v.abs() > 40 {
                self.inerzia = Some(now + PASSO);
            }
            (self.last, self.most) = (None, 0);
            out(b);
        }
    }

    /// Lo scorrimento che continua dopo aver alzato le dita: da chiamare spesso.
    pub fn tick(&mut self, now: u64, mut out: impl FnMut([u8; 4])) {
        let Some(t) = self.inerzia.filter(|&t| now >= t) else { return };
        let b = self.scorri(self.v);
        if b[3] != 0 {
            out(b);
        }
        self.v = self.v * 31 / 32;
        self.inerzia = (self.v.abs() > 8).then_some(t.max(now.saturating_sub(PASSO)) + PASSO);
    }

    /// `d` unità di scorrimento lungo l'asse del gesto: il rapporto con gli scatti che fanno.
    fn scorri(&mut self, d: i32) -> [u8; 4] {
        self.rest.2 += d;
        let z = (self.rest.2 / 250).clamp(-8, 7);
        self.rest.2 %= 250;
        let lato = if self.lato == Some(true) && z != 0 { DI_LATO } else { 0 };
        [lato, 0, 0, z as i8 as u8]
    }
}
