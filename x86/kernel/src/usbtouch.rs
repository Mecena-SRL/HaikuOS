//! Schermi a tocco e puntatori assoluti USB (HID) sul kernel x86-64. Il formato dei report è nel crate
//! `haiku-touch`, i gesti li fa la scrivania (`Desk::dito`). Qui si trovano le interfacce e si leggono i
//! report; gli endpoint li tiene `usbhid.rs`, con quelli di tastiere e mouse.
use alloc::boxed::Box;
use alloc::vec::Vec;

use haiku_desk::input::Dito;
use haiku_hid::Field;
use haiku_touch::{self as touch, Assembler, Event, Layout, Pointer, Tracker, MAX_EVENTS};

use crate::xhci::{Dev, Hc};

/// Report più lungo che si legge: dieci dita stanno in un centinaio di byte.
pub const MAX_REPORT: usize = 512;
const HID: u8 = 3;
const HID_DESC: u8 = 0x21;
/// Interfacce HID di cui si legge il descrittore.
const MAX_ASK: usize = 4;

enum What {
    Screen(Layout, Assembler, Tracker),
    Point(Pointer),
    /// Controller di gioco: i campi del report e i tasti tenuti.
    Pad(Vec<Field>, u8),
    /// Tastiera o mouse senza protocollo boot: il descrittore, il mouse se c'è, i tasti multimediali giù.
    Keys(Vec<u8>, Option<haiku_usb::hid::MouseLayout>, u8),
}

/// Un report di tastiera o mouse, nella forma del protocollo boot.
pub enum Boot {
    Keys([u8; 8]),
    Mouse(Vec<[u8; 4]>),
    /// Tasti multimediali prima e dopo (bit di `hid::MEDIA`).
    Media(u8, u8),
    None,
}

/// Un'interfaccia che dice dove, non di quanto.
pub struct Touch {
    what: What,
    /// Byte da chiedere per ogni report.
    pub len: u32,
}

/// Interfaccia, endpoint interrupt IN, pacchetto, bInterval.
pub type Place = (u8, u8, u32, u8);

/// Interfacce HID dell'impostazione 0 col loro endpoint e la lunghezza del descrittore dei report.
/// Tastiere e mouse boot restano fuori: li prende `usbhid::boot_ifs`.
fn faces(c: &[u8]) -> Vec<(Place, u16)> {
    let (mut v, mut cur) = (Vec::new(), None);
    for d in haiku_usb::desc::iter(c).map_while(Result::ok) {
        let x = d.bytes;
        match d.kind {
            haiku_usb::desc::INTERFACE if x.len() >= 9 => cur = (x[5] == HID && x[3] == 0 && !(x[6] == 1 && matches!(x[7], 1 | 2))).then_some((x[2], 0u16)),
            HID_DESC if x.len() >= 9 && x[6] == 0x22 => {
                if let Some(k) = &mut cur {
                    k.1 = u16::from_le_bytes([x[7], x[8]]);
                }
            }
            haiku_usb::desc::ENDPOINT if x.len() >= 7 && x[2] & 0x80 != 0 && x[3] & 3 == 3 => {
                if let Some((i, len)) = cur.take().filter(|k| (1..=4096).contains(&k.1)) {
                    let mps = (u16::from_le_bytes([x[4], x[5]]) & 0x7FF).clamp(1, 1024) as u32;
                    v.push(((i, x[2], mps, x[6]), len));
                }
            }
            _ => {}
        }
    }
    v
}

/// Lo schermo a tocco o il puntatore assoluto della configurazione `c`, se c'è. Solo letture standard.
pub fn find(hc: &mut Hc, d: &mut Dev, c: &[u8]) -> Option<(Place, Box<Touch>, Vec<Field>)> {
    let mut keys = None;
    for (at, len) in faces(c).into_iter().take(MAX_ASK) {
        let Some(n) = hc.control(d, 0x81, 6, 0x2200, at.0 as u16, len) else { continue };
        let desc = hc.ctrl_buf(n.min(len as usize)).to_vec();
        let mut f = alloc::vec![Field::default(); 256];
        let Ok(n) = haiku_hid::parse(&desc, &mut f) else { continue };
        f.truncate(n);
        if haiku_usb::pad::e_un_pad(&desc) {
            let longest = touch::longest(&f, |f| f.input);
            if longest <= MAX_REPORT && at.2 as usize <= MAX_REPORT {
                let t = Touch { what: What::Pad(f.clone(), 0), len: (longest as u32).max(at.2) };
                return Some((at, Box::new(t), f));
            }
            continue;
        }
        let what = match Layout::screen(&desc, &f) {
            Ok(l) => What::Screen(l, Assembler::new(), Tracker::new()),
            Err(_) => match Pointer::new(&desc, &f) {
                Some(p) => What::Point(p),
                None => {
                    // Tastiera o mouse solo «report»: per ultimi, e se non ce n'è di boot accanto.
                    let (k, m) = haiku_usb::hid::layouts(&desc).unwrap_or((None, None));
                    let k = k.is_some() || f.iter().any(|f| f.input && f.usage_page == haiku_usb::hid::PAGE_KEYS);
                    let longest = touch::longest(&f, |f| f.input);
                    if keys.is_none() && (k || m.is_some()) && longest <= MAX_REPORT && at.2 as usize <= MAX_REPORT {
                        keys = Some((at, Box::new(Touch { what: What::Keys(desc, m, 0), len: (longest as u32).max(at.2) }), f));
                    }
                    continue;
                }
            },
        };
        let longest = touch::longest(&f, |f| f.input);
        // Un trasferimento finisce col pacchetto corto o quando il buffer è pieno: mai meno di un pacchetto.
        if longest > MAX_REPORT || at.2 as usize > MAX_REPORT {
            continue;
        }
        return Some((at, Box::new(Touch { what, len: (longest as u32).max(at.2) }), f));
    }
    keys.filter(|_| crate::usbhid::boot_ifs(c).is_empty())
}

impl Touch {
    /// A configurazione attiva: qualche schermo parte facendo il mouse, e va messo nel modo a più dita.
    pub fn start(&self, hc: &mut Hc, d: &mut Dev, iface: u8, fields: &[Field]) {
        if let What::Pad(..) = &self.what {
            crate::kprintln!("[ok] controller di gioco USB");
            return;
        }
        if let What::Keys(_, m, _) = &self.what {
            crate::kprintln!(&alloc::format!("[ok] {} USB senza protocollo boot", if m.is_some() { "mouse o tastiera" } else { "tastiera" }));
            return;
        }
        let What::Screen(l, ..) = &self.what else {
            crate::kprintln!("[ok] puntatore assoluto USB");
            return;
        };
        crate::kprintln!(&alloc::format!("[ok] schermo a tocco USB: {} dita per report", l.slots()));
        let Some(m) = fields.iter().find(|f| touch::is_device_mode(f)) else { return };
        let id = m.report_id;
        let len = touch::longest(fields, |f| f.feature && f.report_id == id) as u16;
        let at = 0x300 | id as u16;
        if len as usize > MAX_REPORT {
            return;
        }
        // Prima si legge: nel report possono esserci altri campi, che devono restare com'erano.
        let ok = hc.control(d, 0xA1, 0x01, at, iface as u16, len).is_some_and(|n| n >= len as usize)
            && touch::set_mode(m, hc.ctrl_buf_mut(len as usize), touch::MODE_MULTI).is_ok()
            && hc.control(d, 0x21, 0x09, at, iface as u16, len).is_some();
        if !ok {
            crate::kprintln!("[avviso] schermo a tocco: il modo a più dita non si imposta");
        }
    }

    /// Un report di una tastiera o di un mouse senza protocollo boot. `None`: non è una di loro.
    pub fn boot(&mut self, r: &[u8]) -> Option<Boot> {
        use haiku_usb::hid;
        let What::Keys(desc, m, down) = &mut self.what else { return None };
        if let Some(mut e) = m.as_ref().and_then(|m| hid::mouse(m, r)) {
            let mut v = Vec::new();
            while let Some(p) = hid::boot_mouse(&mut e, v.is_empty()).filter(|_| v.len() < 16) {
                v.push(p);
            }
            return Some(Boot::Mouse(v));
        }
        if let Some(k) = hid::boot_keys(desc, r) {
            return Some(Boot::Keys(k));
        }
        Some(match hid::media(desc, r) {
            Some(new) => Boot::Media(core::mem::replace(down, new), new),
            None => Boot::None,
        })
    }

    /// Un report di un controller: i tasti (set 1) che cambiano, con vero se rilasciati.
    pub fn tasti(&mut self, r: &[u8], mut on: impl FnMut(u8, bool)) -> bool {
        let What::Pad(campi, tenuti) = &mut self.what else { return false };
        if let Some(t) = haiku_usb::pad::tasti(campi, r) {
            for (k, &code) in haiku_usb::pad::TASTI.iter().enumerate() {
                if (t ^ *tenuti) >> k & 1 != 0 {
                    on(code, t >> k & 1 == 0);
                }
            }
            *tenuti = t;
        }
        true
    }

    /// Un report arrivato: che cosa hanno fatto le dita.
    pub fn report(&mut self, r: &[u8], mut on: impl FnMut(Dito)) {
        match &mut self.what {
            What::Point(p) => {
                if let Ok(q) = p.decode(r) {
                    on(Dito::Punta { x: q.x, y: q.y, sinistro: q.buttons & 1 != 0, destro: q.buttons & 2 != 0, ruota: q.wheel.clamp(-8, 8) });
                }
            }
            What::Pad(..) | What::Keys(..) => {}
            What::Screen(l, a, t) => {
                let Ok(Some(f)) = a.push(l, r) else { return };
                let mut out = [Event::Up { id: 0, x: 0, y: 0 }; MAX_EVENTS];
                let n = t.update(&f, &mut out);
                for e in &out[..n] {
                    on(match *e {
                        Event::Down { id, x, y } => Dito::Giu(id, l.norm_x(x), l.norm_y(y)),
                        Event::Move { id, x, y } => Dito::Muovi(id, l.norm_x(x), l.norm_y(y)),
                        Event::Up { id, .. } => Dito::Su(id),
                    });
                }
            }
        }
    }
}
