//! Messaggi (SMS), finché non arriva la sua app: le conversazioni del telefono (`haiku-phonecore`).
//! Il Telefono è `phone.rs`. Il modem è quello finto finché il kernel non collega il vero.
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::TextField;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_phonecore::phone::Phone;
use haiku_phonecore::telephony::SimModem;

pub struct Messages {
    pub phone: Phone<SimModem>,
    /// Conversazione aperta, e quella scelta nell'elenco (telefono a tasti).
    pub peer: Option<String>,
    sel: usize,
    pub field: TextField,
    hits: Hits,
}

impl Default for Messages {
    fn default() -> Self {
        Self::new()
    }
}

impl Messages {
    pub fn new() -> Messages {
        Messages { phone: Phone::new(SimModem::new()), peer: None, sel: 0, field: TextField::new(""), hits: Hits::default() }
    }
    fn send(&mut self) {
        if let Some(to) = self.peer.clone() {
            if self.phone.send_sms(&to, &self.field.text).is_ok() {
                self.field.set("");
            }
        }
    }
    fn peers(&self) -> Vec<String> {
        self.phone.peers().iter().map(|s| s.to_string()).collect()
    }
}

impl App for Messages {
    fn go(&mut self, to: &str) {
        self.peer = Some(to.into());
    }
    fn kind(&self) -> AppKind {
        AppKind::Messages
    }
    fn title(&self, _fs: &Fs) -> String {
        "Messaggi".into()
    }
    fn size(&self) -> (i32, i32) {
        (380, 520)
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let n = self.phone.sms.len();
        self.phone.poll();
        n != self.phone.sms.len()
    }
    fn typing(&self) -> bool {
        self.peer.is_some()
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        let small = cx.forma == crate::config::Forma::Tastierino;
        let (pad, y) = if small { (4, r.y + 6) } else { (12, r.y + 12) };
        if let Some(peer) = self.peer.clone() {
            if !small {
                self.hits.button(p, &th, Rect::new(r.x + pad, y, 70, 28), "Indietro", false, 2);
            }
            p.text(r.x + if small { 8 } else { 92 }, y + 4, th.fs, &peer, th.text);
            let mut yy = y + 40;
            for m in self.phone.thread(&peer).iter().rev().take(if small { 3 } else { 8 }).rev() {
                let x = if m.incoming { r.x + pad } else { r.x + r.w / 3 };
                p.rrect(Rect::new(x, yy, r.w * 2 / 3 - pad, th.fs * 2), 8, if m.incoming { th.control } else { th.sel_soft });
                p.text_fit(x + 8, yy + th.fs / 2, th.fs, &m.text, th.text, r.w * 2 / 3 - pad - 16, crate::text::Weight::Regular);
                yy += th.fs * 2 + 6;
            }
            let fw = if small { r.w - 2 * pad } else { r.w - 104 };
            let fr = Rect::new(r.x + pad, r.b() - th.row_h - 8, fw, th.row_h);
            mini::field(p, &th, fr, &self.field.text, "Messaggio", true);
            if !small {
                self.hits.button(p, &th, Rect::new(r.r() - 84, fr.y, 72, fr.h), "Invia", true, 3);
            }
            return;
        }
        let peers = self.peers();
        if peers.is_empty() {
            p.text(r.x + pad + 4, y, th.fs, "Nessun messaggio", th.text3);
        }
        for (i, n) in peers.iter().enumerate() {
            let rr = Rect::new(r.x + pad, y + i as i32 * th.row_h, r.w - 2 * pad, th.row_h - 2);
            mini::row(p, &th, rr, n, "", small && i == self.sel);
            self.hits.area(rr, 1000 + i as u16);
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(2) => self.peer = None,
            Some(3) => self.send(),
            Some(i) if i >= 1000 => self.peer = self.peers().get(i as usize - 1000).cloned(),
            _ => {}
        }
    }
    /// ▲ ▼ tra le conversazioni, Invio apre o invia, Esc torna all'elenco.
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match (self.peer.is_some(), k) {
            (true, Key::Enter) => self.send(),
            (true, Key::Esc) => self.peer = None,
            (true, _) => return self.field.key(k, m),
            (_, Key::Down | Key::Up) => {
                let n = self.peers().len().max(1);
                self.sel = if k == Key::Down { (self.sel + 1) % n } else { (self.sel + n - 1) % n };
            }
            (_, Key::Enter) => self.peer = self.peers().get(self.sel).cloned(),
            _ => return false,
        }
        true
    }
}
