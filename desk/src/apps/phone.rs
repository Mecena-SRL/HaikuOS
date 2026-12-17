//! Telefono e Messaggi: stessa logica del telefono (`haiku-phonecore`), vista da scrivania.
//! Il modem è quello finto finché il kernel non collega il vero (`Modem`).
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::TextField;
use alloc::string::{String, ToString};
use haiku_phonecore::phone::{CallState, Phone};
use haiku_phonecore::telephony::SimModem;

pub struct PhoneApp {
    pub phone: Phone<SimModem>,
    /// 0 tastierino, 1 messaggi.
    pub tab: u8,
    pub peer: Option<String>,
    /// Conversazione scelta nell'elenco (telefono a tasti).
    sel: usize,
    pub field: TextField,
    hits: Hits,
}

impl PhoneApp {
    pub fn new() -> PhoneApp {
        PhoneApp { phone: Phone::new(SimModem::new()), tab: 0, peer: None, sel: 0, field: TextField::new(""), hits: Hits::default() }
    }
    fn send(&mut self) {
        let to = self.peer.clone().unwrap_or_else(|| self.phone.dial_buf.clone());
        if self.phone.send_sms(&to, &self.field.text).is_ok() {
            self.field.set("");
        }
    }
}

impl PhoneApp {
    /// Telefono a tasti (docs/tastierino.md): niente tastierino a schermo, i tasti sono quelli veri.
    /// ◄ ► cambiano tra Telefono e Messaggi, OK apre o invia, Chiama (verde) compone, C cancella.
    fn draw_tasti(&mut self, th: &crate::theme::Theme, p: &mut Painter, r: Rect) {
        let un = self.phone.unread();
        let (a, b) = ("Telefono", if un > 0 { "Messaggi *" } else { "Messaggi" });
        for (i, n) in [a, b].iter().enumerate() {
            let x = r.x + 4 + i as i32 * (r.w - 8) / 2;
            let w = (r.w - 8) / 2 - 2;
            let on = self.tab as usize == i;
            p.rrect(Rect::new(x, r.y + 2, w, th.row_h - 2), 3, if on { th.text } else { th.control });
            p.text_center(Rect::new(x, r.y + 2, w, th.row_h - 2), th.fs_small, n, if on { th.window } else { th.text }, crate::text::Weight::Medium);
        }
        let y = r.y + th.row_h + 8;
        if self.tab == 0 {
            let st = match &self.phone.call {
                CallState::Idle => "Scrivi il numero",
                CallState::Ringing(_) => "Chiamata in arrivo",
                CallState::Dialing(_) => "Composizione...",
                CallState::Active(_) => "In chiamata",
            };
            p.text(r.x + 8, y, th.fs_small, st, th.text2);
            let n = &self.phone.dial_buf;
            // Il numero lungo scorre: si vedono le ultime cifre, come sul Nokia.
            let big = th.fs * 3 / 2;
            let keep = ((r.w - 16) / (big * 6 / 10)).max(4) as usize;
            let s: String = n.chars().rev().take(keep).collect::<alloc::vec::Vec<_>>().into_iter().rev().collect();
            p.text(r.x + 8, y + th.fs + 8, big, &s, th.text);
            p.text(r.x + 8, y + th.fs + big + 20, th.fs_small, if self.phone.call == CallState::Idle { "Chiama: tasto verde" } else { "Fine: tasto rosso" }, th.text3);
        } else if let Some(peer) = self.peer.clone() {
            p.text(r.x + 8, y - 4, th.fs, &peer, th.text);
            let mut yy = y + th.fs + 4;
            for m in self.phone.thread(&peer).iter().rev().take(3).rev() {
                let w = r.w - 24;
                let x = if m.incoming { r.x + 4 } else { r.x + 20 };
                p.rrect(Rect::new(x, yy, w, th.fs * 2), 4, if m.incoming { th.control } else { th.sel_soft });
                p.text_fit(x + 5, yy + th.fs / 2, th.fs_small, &m.text, th.text, w - 10, crate::text::Weight::Regular);
                yy += th.fs * 2 + 3;
            }
            let fr = Rect::new(r.x + 4, r.b() - th.row_h - 2, r.w - 8, th.row_h);
            mini::field(p, th, fr, &self.field.text, "Scrivi il messaggio", true);
        } else {
            let peers: alloc::vec::Vec<String> = self.phone.peers().iter().map(|s| s.to_string()).collect();
            if peers.is_empty() {
                p.text(r.x + 8, y, th.fs, "Nessun messaggio", th.text3);
            }
            for (i, n) in peers.iter().enumerate() {
                let rr = Rect::new(r.x + 4, y + i as i32 * th.row_h, r.w - 8, th.row_h - 2);
                mini::row(p, th, rr, n, "", i == self.sel);
            }
        }
    }
}

const KEYS: [char; 12] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];

impl App for PhoneApp {
    fn kind(&self) -> AppKind {
        AppKind::Phone
    }
    fn title(&self, _fs: &Fs) -> String {
        "Telefono".into()
    }
    fn size(&self) -> (i32, i32) {
        (380, 520)
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let n = self.phone.sms.len();
        let c = self.phone.call.clone();
        self.phone.poll();
        n != self.phone.sms.len() || c != self.phone.call
    }
    fn typing(&self) -> bool {
        self.tab == 1 && self.peer.is_some()
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        if cx.forma == crate::config::Forma::Tastierino {
            return self.draw_tasti(&th, p, r);
        }
        let un = self.phone.unread();
        for (i, n) in ["Telefono", if un > 0 { "Messaggi *" } else { "Messaggi" }].iter().enumerate() {
            self.hits.button(p, &th, Rect::new(r.x + 12 + i as i32 * (r.w - 24) / 2, r.y + 10, (r.w - 24) / 2 - 6, 28), n, self.tab as usize == i, 200 + i as u16);
        }
        let y = r.y + 52;
        if self.tab == 0 {
            let st = match &self.phone.call {
                CallState::Idle => "Pronto",
                CallState::Ringing(_) => "Chiamata in arrivo",
                CallState::Dialing(_) => "Composizione...",
                CallState::Active(_) => "In chiamata",
            };
            p.text(r.x + 16, y, th.fs, st, th.text2);
            p.text(r.x + 16, y + th.fs + 6, th.fs_title, &self.phone.dial_buf, th.text);
            let (bw, bh) = ((r.w - 48) / 3, 44);
            for (k, c) in KEYS.iter().enumerate() {
                let (cx_, cy) = ((k % 3) as i32, (k / 3) as i32);
                self.hits.button(p, &th, Rect::new(r.x + 16 + cx_ * (bw + 8), y + 60 + cy * (bh + 8), bw, bh), &c.to_string(), false, *c as u16);
            }
            let idle = self.phone.call == CallState::Idle;
            self.hits.button(p, &th, Rect::new(r.x + 16, y + 60 + 4 * (bh + 8), r.w - 32, bh), if idle { "Chiama" } else { "Termina" }, idle, 1);
        } else if let Some(peer) = self.peer.clone() {
            self.hits.button(p, &th, Rect::new(r.x + 12, y, 70, 28), "Indietro", false, 2);
            p.text(r.x + 92, y + 4, th.fs, &peer, th.text);
            let mut yy = y + 40;
            for m in self.phone.thread(&peer).iter().rev().take(8).rev() {
                let x = if m.incoming { r.x + 12 } else { r.x + r.w / 3 };
                p.rrect(Rect::new(x, yy, r.w * 2 / 3 - 12, th.fs * 2), 8, if m.incoming { th.control } else { th.sel_soft });
                p.text_fit(x + 8, yy + th.fs / 2, th.fs, &m.text, th.text, r.w * 2 / 3 - 28, crate::text::Weight::Regular);
                yy += th.fs * 2 + 6;
            }
            let fr = Rect::new(r.x + 12, r.b() - 44, r.w - 104, 30);
            mini::field(p, &th, fr, &self.field.text, "Messaggio", true);
            self.hits.button(p, &th, Rect::new(r.r() - 84, r.b() - 44, 72, 30), "Invia", true, 3);
        } else {
            let peers: alloc::vec::Vec<String> = self.phone.peers().iter().map(|s| s.to_string()).collect();
            if peers.is_empty() {
                p.text(r.x + 16, y, th.fs, "Nessun messaggio", th.text3);
            }
            for (i, n) in peers.iter().enumerate() {
                let rr = Rect::new(r.x + 12, y + i as i32 * th.fs * 3, r.w - 24, th.fs * 3 - 2);
                mini::row(p, &th, rr, n, "", false);
                self.hits.area(rr, 1000 + i as u16);
            }
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(i @ 200..=201) => self.tab = (i - 200) as u8,
            Some(1) => {
                if self.phone.call == CallState::Idle {
                    let _ = self.phone.call();
                } else {
                    self.phone.hangup();
                }
            }
            Some(2) => self.peer = None,
            Some(3) => self.send(),
            Some(i) if i >= 1000 => self.peer = self.phone.peers().get(i as usize - 1000).map(|s| s.to_string()),
            Some(i) if i < 128 => self.phone.press(i as u8 as char),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Telefono a tasti: ◄ ► tra Telefono e Messaggi, ▲ ▼ tra le conversazioni, Esc esce dalla
        // conversazione, Ctrl+Invio è il tasto Chiama.
        if cx.forma == crate::config::Forma::Tastierino {
            let writing = self.tab == 1 && self.peer.is_some();
            match k {
                Key::Enter if m.ctrl => {
                    if self.phone.call == CallState::Idle {
                        let _ = self.phone.call();
                    } else {
                        self.phone.hangup();
                    }
                    return true;
                }
                Key::Left | Key::Right if !writing => {
                    self.tab = (k == Key::Right) as u8;
                    return true;
                }
                Key::Down | Key::Up if self.tab == 1 && !writing => {
                    let n = self.phone.peers().len().max(1);
                    self.sel = if k == Key::Down { (self.sel + 1) % n } else { (self.sel + n - 1) % n };
                    return true;
                }
                Key::Enter if self.tab == 1 && !writing => {
                    self.peer = self.phone.peers().get(self.sel).map(|s| s.to_string());
                    return true;
                }
                Key::Esc if writing => {
                    self.peer = None;
                    return true;
                }
                _ => {}
            }
        }
        match (self.tab, k) {
            (0, Key::Char(c)) => self.phone.press(c),
            (0, Key::Backspace) => self.phone.backspace(),
            (0, Key::Enter) => {
                let _ = self.phone.call();
            }
            (1, Key::Enter) => self.send(),
            (1, _) if self.peer.is_some() => return self.field.key(k, m),
            _ => return false,
        }
        true
    }
}
