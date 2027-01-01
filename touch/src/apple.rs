//! Trackpad Apple coi dati grezzi delle dita: quelli interni dei MacBook dal 2008 al 2015 («wellspring»),
//! quelli dei Mac col chip T2, e il Magic Trackpad 2 col cavo. Da soli fanno i mouse a un dito; messi nel modo
//! grezzo dicono dove sono tutte le dita, e i gesti li fa [`crate::pad`], gli stessi di ogni altro touchpad.
//! Formati da Linux 7.4 (`bcm5974.c`, `hid-magicmouse.c`) e dalle patch di t2linux: fatti, non codice.
use crate::{pad::Pad, Contact, Frame, MAX_CONTACTS};

/// Byte del rapporto più lungo: sedici dita da 30 byte; sul T2 il firmware ne dichiara fino a 1751.
pub const BUF: usize = 1024;
pub const BUF_T2: usize = 2048;
/// Il produttore.
pub const VENDOR: u16 = 0x05AC;

/// Come si chiedono i dati grezzi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Li manda già.
    None,
    /// Rapporto feature 0, 8 byte, interfaccia 0: si legge, e il primo byte diventa 1.
    Old,
    /// Rapporto feature 2 all'interfaccia del trackpad: `02 01`.
    New,
}

#[derive(Clone, Copy, Debug)]
enum Format {
    /// Byte del pulsante, del primo dito e di ogni dito; e quello con quante sono, se c'è.
    Fingers { button: usize, first: usize, size: usize, delta: usize, count: Option<usize> },
    /// Magic Trackpad 2: 12 byte, poi 9 per dito, coi numeri delle dita.
    Magic,
}

const TYPE2: Format = Format::Fingers { button: 15, first: 30, size: 28, delta: 0, count: None };
const TYPE3: Format = Format::Fingers { button: 23, first: 38, size: 28, delta: 0, count: None };
const TYPE4: Format = Format::Fingers { button: 31, first: 46, size: 30, delta: 2, count: None };
const T2: Format = Format::Fingers { button: 1, first: 46, size: 30, delta: 2, count: Some(30) };

/// Primo e ultimo prodotto, formato, modo, x e y (in su) agli estremi, e quanto è grande in µm (0: circa 94 unità
/// per millimetro, dai modelli che lo dicono).
type Model = (u16, u16, Format, Switch, (i32, i32), (i32, i32), (u32, u32));
const MODELS: [Model; 18] = [
    (0x0236, 0x0238, TYPE2, Switch::Old, (-4460, 5166), (-75, 6700), (0, 0)),
    (0x023F, 0x0241, TYPE2, Switch::Old, (-4620, 5140), (-150, 6600), (0, 0)),
    (0x0242, 0x0244, TYPE2, Switch::Old, (-4616, 5112), (-142, 5234), (0, 0)),
    (0x0245, 0x0247, TYPE2, Switch::Old, (-4415, 5050), (-55, 6680), (0, 0)),
    (0x0249, 0x024E, TYPE2, Switch::Old, (-4620, 5140), (-150, 6600), (0, 0)),
    (0x0252, 0x0254, TYPE2, Switch::Old, (-4750, 5280), (-150, 6730), (0, 0)),
    (0x0259, 0x025B, TYPE2, Switch::Old, (-4750, 5280), (-150, 6730), (0, 0)),
    (0x0262, 0x0264, TYPE2, Switch::Old, (-4750, 5280), (-150, 6730), (0, 0)),
    (0x0290, 0x0292, TYPE3, Switch::None, (-4620, 5140), (-150, 6600), (0, 0)),
    (0x0272, 0x0274, TYPE4, Switch::New, (-4828, 5345), (-203, 6803), (0, 0)),
    // T2: MacBook Air 2018-2020, Pro 13" e 16"; i nomi in codice di Apple sono J140K, J132, J680 (due), J213, J214K, J223, J230K, J152F.
    (0x0278, 0x0278, T2, Switch::New, (-7456, 7976), (-163, 9283), (160_000, 100_000)),
    (0x027A, 0x027A, T2, Switch::New, (-5318, 5787), (-157, 7102), (121_000, 82_000)),
    (0x027B, 0x027B, T2, Switch::New, (-6243, 6749), (-170, 7685), (135_000, 84_000)),
    (0x027C, 0x027C, T2, Switch::New, (-7456, 7976), (-163, 9283), (160_000, 100_000)),
    (0x027D, 0x027D, T2, Switch::New, (-6243, 6749), (-170, 7685), (135_000, 84_000)),
    (0x027E, 0x027F, T2, Switch::New, (-6046, 6536), (-164, 7439), (132_000, 82_000)),
    (0x0280, 0x0280, T2, Switch::New, (-5318, 5787), (-157, 7102), (121_000, 82_000)),
    (0x0340, 0x0340, T2, Switch::New, (-7456, 7976), (-163, 9283), (160_000, 100_000)),
];
/// Il Magic Trackpad 2, anche quello con l'USB-C. La y l'ha già in giù chi la legge.
const MAGIC: [u16; 2] = [0x0265, 0x0324];

/// Un dito resta lo stesso se da un rapporto all'altro si sposta meno di così (unità: circa 2 cm).
const NEAR: i64 = 1_900;

pub struct Trackpad {
    pub switch: Switch,
    format: Format,
    pad: Pad,
    /// Le dita del rapporto di prima, coi loro numeri.
    last: [Option<(u8, i32, i32)>; MAX_CONTACTS],
    /// Il modo grezzo è stato chiesto l'ultima volta (µs), e va richiesto.
    asked: u64,
    lost: bool,
}

impl Trackpad {
    /// Quello del prodotto Apple `product`; `None` se non è un trackpad che si sa leggere.
    pub fn new(product: u16) -> Option<Trackpad> {
        let (format, switch, x, y, um) = if MAGIC.contains(&product) {
            (Format::Magic, Switch::New, (-3678, 3934), (-2478, 2587), (160_000, 114_900))
        } else {
            let &(_, _, f, s, x, y, um) = MODELS.iter().find(|m| (m.0..=m.1).contains(&product))?;
            let guess = |r: (i32, i32)| (r.1 - r.0) as u32 * 1000 / 94;
            (f, s, x, (-y.1, -y.0), if um.0 == 0 { (guess(x), guess(y)) } else { um })
        };
        Some(Trackpad { switch, format, pad: Pad::with(x, y, um), last: [None; MAX_CONTACTS], asked: 0, lost: false })
    }

    /// Un rapporto al tempo `now` (µs): chiama `out` con rapporti di mouse (pulsanti, dx, dy, rotella).
    pub fn feed(&mut self, r: &[u8], now: u64, out: &mut dyn FnMut([u8; 4])) {
        let mut f = Frame::default();
        let le = |o: usize| i16::from_le_bytes([r[o], r[o + 1]]) as i32;
        let one = |id, x, y, size| Contact { id, tip: true, confident: true, x, y, width: Some(size), ..Contact::default() };
        match self.format {
            Format::Fingers { button, first, size, delta, count } => {
                if r.len() < first || (r.len() - first) % size != 0 {
                    return self.mouse(r, now, out);
                }
                let n = count.map_or(usize::MAX, |c| r[c] as usize).min((r.len() - first) / size);
                for o in (0..n).map(|k| first + k * size + delta) {
                    if le(o + 16) > 0 && f.n < MAX_CONTACTS {
                        f.contacts[f.n] = one(0, le(o + 2), -le(o + 4), le(o + 16));
                        f.n += 1;
                    }
                }
                f.buttons = r[button] & 1;
                self.name(&mut f);
            }
            Format::Magic => {
                if r.first() != Some(&2) || r.len() < 12 || (r.len() - 12) % 9 != 0 {
                    return self.mouse(r, now, out);
                }
                for t in r[12..].chunks_exact(9).filter(|t| t[3] & 0xC0 == 0x80) {
                    if f.n < MAX_CONTACTS {
                        // Due numeri di 13 bit col segno, uno dietro l'altro.
                        let v = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
                        f.contacts[f.n] = one(t[8] & 15, (v << 19) as i32 >> 19, -((v << 6) as i32 >> 19), t[4] as i32);
                        f.n += 1;
                    }
                }
                f.buttons = r[1] & 1;
            }
        }
        self.pad.frame(&f, now, out);
    }

    /// Un rapporto da mouse: ha perso il modo grezzo, e al più una volta al secondo lo si richiede. Intanto
    /// il puntatore si muove, dove il rapporto si sa leggere.
    fn mouse(&mut self, r: &[u8], now: u64, out: &mut dyn FnMut([u8; 4])) {
        self.lost |= self.switch != Switch::None && (3..=8).contains(&r.len()) && now > self.asked + 1_000_000;
        if self.switch == Switch::New && r.len() >= 4 && r[0] == 2 {
            out([r[1] & 7, r[2], r[3], 0]);
        }
    }

    /// Questi trackpad non dicono quale dito è quale: è quello che stava più vicino.
    fn name(&mut self, f: &mut Frame) {
        let mut old = core::mem::replace(&mut self.last, [None; MAX_CONTACTS]);
        let mut done = [false; MAX_CONTACTS];
        let mut used = 0u32;
        loop {
            let mut best: Option<(i64, usize, usize)> = None;
            for (i, c) in f.contacts[..f.n].iter().enumerate().filter(|(i, _)| !done[*i]) {
                for (k, o) in old.iter().enumerate().filter_map(|(k, o)| o.map(|o| (k, o))) {
                    let (dx, dy) = ((c.x - o.1) as i64, (c.y - o.2) as i64);
                    let d = dx * dx + dy * dy;
                    if d < NEAR * NEAR && best.is_none_or(|b| d < b.0) {
                        best = Some((d, i, k));
                    }
                }
            }
            let Some((_, i, k)) = best else { break };
            if let Some(o) = old[k].take() {
                f.contacts[i].id = o.0;
                used |= 1 << o.0;
            }
            done[i] = true;
        }
        for i in 0..f.n {
            if !done[i] {
                let id = (!used).trailing_zeros() as u8;
                f.contacts[i].id = id;
                used |= 1 << id;
            }
            self.last[i] = Some((f.contacts[i].id, f.contacts[i].x, f.contacts[i].y));
        }
    }

    /// Il tempo passa: un tocco finito lascia il pulsante. Vero se va richiesto il modo grezzo.
    pub fn tick(&mut self, now: u64, out: &mut dyn FnMut([u8; 4])) -> bool {
        self.pad.tick(now, out);
        if self.lost {
            self.asked = now;
        }
        core::mem::take(&mut self.lost)
    }

    /// L'ultimo tasto premuto: i tocchi che nascono subito dopo sono dei palmi. Non su quello da tavolo.
    pub fn typing(&mut self, at: u64) {
        if at != 0 && !matches!(self.format, Format::Magic) {
            self.pad.typing(at);
        }
    }

    /// Le scelte delle Impostazioni › Trackpad.
    pub fn scelte(&mut self, c: crate::pad::Scelte) {
        self.pad.scelte = c;
    }

    pub fn release(&mut self, out: &mut dyn FnMut([u8; 4])) {
        self.last = [None; MAX_CONTACTS];
        self.pad.release(out);
    }
}
