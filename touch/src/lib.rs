//! Digitalizzatori HID: touchscreen e touchpad (pagina 0x0D "Digitizers"). Sta sopra `haiku-hid`:
//! prende i campi già letti dal descrittore, trova dove stanno le dita nel report e le decodifica.
//! Nessun I/O, nessuna allocazione.
//!
//! Modello (HID Usage Tables 1.4, pagina 0x0D; Windows "Precision Touchpad" e touch Win8):
//! - un report contiene fino a N "slot" di contatto, ognuno con tip switch, id, X, Y, ...;
//! - un campo "Contact Count" dice quante dita ha il fotogramma intero;
//! - se le dita sono più degli slot (modo ibrido) il fotogramma arriva in più report:
//!   il primo ha il conteggio, i seguenti hanno conteggio 0.
//!
//! Limiti noti (tutti **da verificare** con dispositivi veri):
//! - Un solo report id di tocco per dispositivo.
#![cfg_attr(not(test), no_std)]

pub mod pad;
pub mod screen;

use haiku_hid::Field;

pub const PAGE_GENERIC_DESKTOP: u16 = 0x01;
pub const PAGE_BUTTONS: u16 = 0x09;
pub const PAGE_DIGITIZER: u16 = 0x0D;

// Usage della pagina 0x0D.
pub const USAGE_TOUCH_SCREEN: u16 = 0x04;
pub const USAGE_TOUCH_PAD: u16 = 0x05;
const U_PRESSURE: u16 = 0x30;
const U_TIP: u16 = 0x42;
const U_CONFIDENCE: u16 = 0x47;
const U_WIDTH: u16 = 0x48;
const U_HEIGHT: u16 = 0x49;
const U_ID: u16 = 0x51;
const U_DEVICE_MODE: u16 = 0x52;
const U_COUNT: u16 = 0x54;
const U_SURFACE: u16 = 0x57;
const U_BUTTONS: u16 = 0x58;
// Pagina 0x01.
const U_X: u16 = 0x30;
const U_Y: u16 = 0x31;

/// Massimo di dita per fotogramma.
pub const MAX_CONTACTS: usize = 10;
/// Eventi al massimo per fotogramma (una fine per ogni dito sparito, più uno per ogni dito presente).
pub const MAX_EVENTS: usize = 2 * MAX_CONTACTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nei campi non c'è nessun contatto.
    NoTouch,
    /// Più di [`MAX_CONTACTS`] slot dichiarati.
    Full,
    /// Il report è più corto di quanto dichiara il descrittore.
    Truncated,
    /// Il primo byte non è il report id del tocco.
    WrongReport,
}

/// Tipo di dispositivo, dall'usage dell'applicazione (collezione di primo livello).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    TouchScreen,
    TouchPad,
}

impl Kind {
    pub fn from_application_usage(u: u16) -> Option<Kind> {
        match u {
            USAGE_TOUCH_SCREEN => Some(Kind::TouchScreen),
            USAGE_TOUCH_PAD => Some(Kind::TouchPad),
            _ => None,
        }
    }
}

/// Posizione di un valore nel report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bits {
    /// Offset dall'inizio dei dati (l'eventuale byte del report id è escluso: lo si somma in lettura).
    bit: u32,
    size: u8,
    signed: bool,
}

impl Bits {
    fn get(&self, data: &[u8], skip: u32) -> Option<i32> {
        let start = self.bit + skip;
        let end = start + self.size as u32;
        if self.size == 0 || self.size > 32 || end as usize > data.len() * 8 {
            return None;
        }
        let mut v: u64 = 0;
        for i in 0..self.size as u32 {
            let b = start + i;
            v |= (((data[(b / 8) as usize] >> (b % 8)) & 1) as u64) << i;
        }
        if self.signed && self.size < 32 && v & (1 << (self.size - 1)) != 0 {
            v |= !0u64 << self.size;
        }
        Some(v as u32 as i32)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ContactLayout {
    tip: Option<Bits>,
    confidence: Option<Bits>,
    id: Option<Bits>,
    x: Option<Bits>,
    y: Option<Bits>,
    width: Option<Bits>,
    height: Option<Bits>,
    pressure: Option<Bits>,
}

impl ContactLayout {
    fn slot(&mut self, role: Role) -> &mut Option<Bits> {
        match role {
            Role::Tip => &mut self.tip,
            Role::Confidence => &mut self.confidence,
            Role::Id => &mut self.id,
            Role::X => &mut self.x,
            Role::Y => &mut self.y,
            Role::Width => &mut self.width,
            Role::Height => &mut self.height,
            Role::Pressure => &mut self.pressure,
        }
    }
    fn is_empty(&self) -> bool {
        *self == ContactLayout::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Tip,
    Confidence,
    Id,
    X,
    Y,
    Width,
    Height,
    Pressure,
}

fn role_of(page: u16, usage: u16) -> Option<Role> {
    match (page, usage) {
        (PAGE_DIGITIZER, U_TIP) => Some(Role::Tip),
        (PAGE_DIGITIZER, U_CONFIDENCE) => Some(Role::Confidence),
        (PAGE_DIGITIZER, U_ID) => Some(Role::Id),
        (PAGE_DIGITIZER, U_WIDTH) => Some(Role::Width),
        (PAGE_DIGITIZER, U_HEIGHT) => Some(Role::Height),
        (PAGE_DIGITIZER, U_PRESSURE) => Some(Role::Pressure),
        (PAGE_GENERIC_DESKTOP, U_X) => Some(Role::X),
        (PAGE_GENERIC_DESKTOP, U_Y) => Some(Role::Y),
        _ => None,
    }
}

/// Dove stanno le dita nel report.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub report_id: u8,
    contacts: [ContactLayout; MAX_CONTACTS],
    slots: usize,
    count: Option<Bits>,
    x_range: (i32, i32),
    y_range: (i32, i32),
    /// Larghezza e altezza della superficie in micrometri (0 = non dichiarate).
    pub um: (u32, u32),
    /// Primo pulsante e quanti.
    buttons: Option<(Bits, u8)>,
    /// Touchscreen o touchpad, se il descrittore lo dice.
    pub kind: Option<Kind>,
}

impl Layout {
    /// Costruisce il layout dai campi di `haiku_hid::parse`.
    pub fn from_fields(fields: &[Field]) -> Result<Layout, Error> {
        // Prima un'applicazione che è davvero un tocco: le penne usano gli stessi usage.
        let kind = |f: &Field| Kind::from_application_usage(f.app as u16).filter(|_| f.app >> 16 == PAGE_DIGITIZER as u32);
        let part = |f: &&Field| usable(f) && (role_of(f.usage_page, f.usage).is_some() || is_count(f));
        let first = fields.iter().filter(part).find(|f| kind(f).is_some());
        let first = first.or_else(|| fields.iter().filter(part).find(|f| f.app >> 16 != PAGE_GENERIC_DESKTOP as u32)).ok_or(Error::NoTouch)?;
        let rid = first.report_id;
        let mut l = Layout {
            report_id: rid,
            contacts: [ContactLayout::default(); MAX_CONTACTS],
            slots: 0,
            count: None,
            x_range: (0, 0),
            y_range: (0, 0),
            um: (0, 0),
            buttons: None,
            kind: kind(first),
        };
        let mut cur = ContactLayout::default();
        for f in fields.iter().filter(|f| usable(f) && f.report_id == rid) {
            let bits = Bits { bit: f.bit, size: f.size.min(32) as u8, signed: f.logical_min < 0 };
            if is_count(f) {
                l.count = Some(bits);
                continue;
            }
            if f.usage_page == PAGE_BUTTONS && f.size == 1 {
                // In fila o in campi separati: valgono se il posto è quello subito dopo.
                match &mut l.buttons {
                    Some((b, n)) if b.bit + *n as u32 == f.bit => *n = (*n as u32 + f.count).min(8) as u8,
                    Some(_) => {}
                    None => l.buttons = Some((bits, f.count.min(8) as u8)),
                }
                continue;
            }
            let Some(role) = role_of(f.usage_page, f.usage) else { continue };
            // "Usage X, Usage Y, Count 2": hid ha tenuto solo X; il secondo valore è Y.
            let pair = role == Role::X && f.count == 2;
            let items: [Option<(Role, Bits)>; 2] =
                [Some((role, bits)), pair.then_some((Role::Y, Bits { bit: f.bit + f.size, ..bits }))];
            for (role, bits) in items.into_iter().flatten() {
                if cur.slot(role).is_some() {
                    l.push(cur)?;
                    cur = ContactLayout::default();
                }
                *cur.slot(role) = Some(bits);
                match role {
                    Role::X if l.x_range == (0, 0) => (l.x_range, l.um.0) = ((f.logical_min, f.logical_max), f.um),
                    Role::Y if l.y_range == (0, 0) => (l.y_range, l.um.1) = ((f.logical_min, f.logical_max), f.um),
                    _ => {}
                }
            }
        }
        if !cur.is_empty() {
            l.push(cur)?;
        }
        if l.slots == 0 {
            return Err(Error::NoTouch);
        }
        Ok(l)
    }

    fn push(&mut self, c: ContactLayout) -> Result<(), Error> {
        if self.slots == MAX_CONTACTS {
            return Err(Error::Full);
        }
        self.contacts[self.slots] = c;
        self.slots += 1;
        Ok(())
    }

    /// Dita per report.
    pub fn slots(&self) -> usize {
        self.slots
    }
    /// Vero se il dispositivo dichiara il conteggio dei contatti.
    pub fn has_count(&self) -> bool {
        self.count.is_some()
    }
    pub fn x_range(&self) -> (i32, i32) {
        self.x_range
    }
    pub fn y_range(&self) -> (i32, i32) {
        self.y_range
    }

    /// X normalizzata su 0..=65535.
    pub fn norm_x(&self, x: i32) -> u16 {
        norm(x, self.x_range)
    }
    pub fn norm_y(&self, y: i32) -> u16 {
        norm(y, self.y_range)
    }

    /// Legge un report. Il primo byte è il report id se il descrittore ne usa.
    pub fn decode(&self, report: &[u8]) -> Result<Decoded, Error> {
        let skip = if self.report_id != 0 {
            if report.first() != Some(&self.report_id) {
                return Err(Error::WrongReport);
            }
            8
        } else {
            0
        };
        let mut d = Decoded { count: None, contacts: [Contact::default(); MAX_CONTACTS], slots: self.slots, buttons: 0 };
        if let Some(b) = self.count {
            d.count = Some(b.get(report, skip).ok_or(Error::Truncated)? as u32 as u8);
        }
        if let Some((b, n)) = self.buttons {
            d.buttons = Bits { size: n, ..b }.get(report, skip).ok_or(Error::Truncated)? as u8;
        }
        for (i, c) in self.contacts[..self.slots].iter().enumerate() {
            let get = |b: Option<Bits>| -> Result<Option<i32>, Error> {
                b.map(|b| b.get(report, skip).ok_or(Error::Truncated)).transpose()
            };
            d.contacts[i] = Contact {
                // Senza tip switch (digitalizzatori a penna/dito semplici) il contatto è sempre premuto.
                tip: get(c.tip)?.map_or(true, |v| v != 0),
                confident: get(c.confidence)?.map_or(true, |v| v != 0),
                id: get(c.id)?.unwrap_or(i as i32) as u8,
                x: get(c.x)?.unwrap_or(0),
                y: get(c.y)?.unwrap_or(0),
                width: get(c.width)?,
                height: get(c.height)?,
                pressure: get(c.pressure)?,
            };
        }
        Ok(d)
    }
}

fn usable(f: &Field) -> bool {
    f.input && !f.constant && f.variable
}

fn is_count(f: &Field) -> bool {
    f.usage_page == PAGE_DIGITIZER && f.usage == U_COUNT
}

fn norm(v: i32, (min, max): (i32, i32)) -> u16 {
    if max <= min {
        return 0;
    }
    let v = v.clamp(min, max) as i64;
    ((v - min as i64) * 65535 / (max as i64 - min as i64)) as u16
}

/// Un dito.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub id: u8,
    /// Appoggiato.
    pub tip: bool,
    /// Falso se il dispositivo pensa che sia un palmo o un tocco involontario.
    pub confident: bool,
    pub x: i32,
    pub y: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub pressure: Option<i32>,
}

/// Un report decodificato: tutti gli slot, anche quelli non validi.
#[derive(Clone, Copy, Debug)]
pub struct Decoded {
    pub count: Option<u8>,
    pub contacts: [Contact; MAX_CONTACTS],
    pub slots: usize,
    /// Pulsanti premuti: bit 0 il primo (la superficie che si schiaccia).
    pub buttons: u8,
}

/// Fotogramma completo: tutte le dita di un istante.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub contacts: [Contact; MAX_CONTACTS],
    pub n: usize,
    pub buttons: u8,
}

impl Frame {
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts[..self.n]
    }
}

/// Riunisce i report di un fotogramma (modo ibrido).
#[derive(Clone, Copy, Debug, Default)]
pub struct Assembler {
    frame: Frame,
    expected: usize,
    pending: bool,
}

impl Assembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggiunge un report. Ritorna il fotogramma quando è completo.
    pub fn push(&mut self, l: &Layout, report: &[u8]) -> Result<Option<Frame>, Error> {
        let d = l.decode(report)?;
        match d.count {
            Some(c) if c > 0 => {
                self.expected = (c as usize).min(MAX_CONTACTS);
                self.frame = Frame::default();
                self.pending = true;
            }
            // Conteggio 0 senza fotogramma in corso: tutte le dita sono state alzate.
            Some(_) if !self.pending => return Ok(Some(Frame { buttons: d.buttons, ..Frame::default() })),
            Some(_) => {}
            None => {
                self.expected = l.slots;
                self.frame = Frame::default();
                self.pending = true;
            }
        }
        self.frame.buttons |= d.buttons;
        let take = (self.expected - self.frame.n).min(d.slots);
        for c in &d.contacts[..take] {
            self.frame.contacts[self.frame.n] = *c;
            self.frame.n += 1;
        }
        if self.frame.n >= self.expected {
            self.pending = false;
            return Ok(Some(self.frame));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down { id: u8, x: i32, y: i32 },
    Move { id: u8, x: i32, y: i32 },
    Up { id: u8, x: i32, y: i32 },
}

/// Trasforma i fotogrammi in eventi giù / muovi / su. Un dito non sicuro (palmo) conta come assente.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tracker {
    active: [Option<(u8, i32, i32)>; MAX_CONTACTS],
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggiorna e scrive gli eventi in `out`. Ritorna quanti.
    pub fn update(&mut self, f: &Frame, out: &mut [Event; MAX_EVENTS]) -> usize {
        let mut n = 0;
        let live = |c: &&Contact| c.tip && c.confident;
        // Dita sparite.
        for slot in self.active.iter_mut() {
            if let Some((id, x, y)) = *slot {
                if !f.contacts().iter().filter(live).any(|c| c.id == id) {
                    out[n] = Event::Up { id, x, y };
                    n += 1;
                    *slot = None;
                }
            }
        }
        // Dita presenti.
        for c in f.contacts().iter().filter(live) {
            if let Some(s) = self.active.iter_mut().flatten().find(|s| s.0 == c.id) {
                if (s.1, s.2) != (c.x, c.y) {
                    *s = (c.id, c.x, c.y);
                    out[n] = Event::Move { id: c.id, x: c.x, y: c.y };
                    n += 1;
                }
            } else if let Some(free) = self.active.iter_mut().find(|s| s.is_none()) {
                *free = Some((c.id, c.x, c.y));
                out[n] = Event::Down { id: c.id, x: c.x, y: c.y };
                n += 1;
            }
        }
        n
    }
}

/// Modo del dispositivo (usage 0x52). Valori di Windows: 0 = mouse, 3 = touchpad di precisione.
/// Si scrive con SET_REPORT (richiesta di classe HID standard, non è scoperta: cambia il modo).
/// **Da verificare**: non tutti i touchscreen hanno il campo, e molti touchpad partono in modo mouse.
pub fn device_mode_set_report(report_id: u8, interface: u8, mode: u8) -> ([u8; 8], [u8; 2]) {
    // bmRequestType 0x21, SET_REPORT 0x09, wValue = tipo report (3 = feature) << 8 | id.
    ([0x21, 0x09, report_id, 0x03, interface, 0, 2, 0], [report_id, mode])
}

/// Vero se il campo è il modo del dispositivo (così il chiamante sa che esiste un report feature).
pub fn is_device_mode(f: &Field) -> bool {
    f.usage_page == PAGE_DIGITIZER && f.usage == U_DEVICE_MODE
}

/// Interruttori di superficie (0x57) e pulsanti (0x58) dei touchpad di precisione: devono valere 1
/// perché il dispositivo mandi dita e pulsanti.
pub fn is_switch(f: &Field) -> bool {
    f.usage_page == PAGE_DIGITIZER && matches!(f.usage, U_SURFACE | U_BUTTONS)
}

#[cfg(test)]
mod tests;
