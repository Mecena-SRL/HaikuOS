//! Disegno delle tre schede su schermo verticale. Usa solo il trait `Canvas` di `haiku-gui`
//! (fill e text) e i token di colore: nessun colore fisso, così segue il tema di sistema.

use crate::layout::{self, Rect as LRect, Screen, Tab, DISPLAY_H, ROW_H};
use crate::phone::{CallState, Phone};
use crate::telephony::Modem;
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

fn r(a: LRect) -> Rect {
    Rect { x: a.x as i32, y: a.y as i32, w: a.w as i32, h: a.h as i32 }
}

/// Disegna la scheda `tab` su tutto lo schermo `s`.
pub fn draw<C: Canvas, M: Modem>(c: &mut C, p: &Phone<M>, tab: Tab, s: Screen) {
    c.fill(Rect { x: 0, y: 0, w: s.w as i32, h: s.h as i32 }, Tok::T0);
    match tab {
        Tab::Phone => phone_tab(c, p, s),
        Tab::Messages => messages_tab(c, p, s),
        Tab::Contacts => contacts_tab(c, p, s),
    }
    tab_bar(c, tab, p.unread(), s);
}

fn tab_bar<C: Canvas>(c: &mut C, active: Tab, unread: usize, s: Screen) {
    for (t, a) in layout::tab_bar(s) {
        let fill = if t == active { Tok::T3 } else { Tok::T1 };
        c.fill(r(a), fill);
        let label = match t {
            Tab::Phone => "Telefono",
            Tab::Messages => "Messaggi",
            Tab::Contacts => "Rubrica",
        };
        c.text(a.x as i32 + 12, a.y as i32 + 22, label, Tok::T0);
    }
    if unread > 0 {
        // Pallino con il numero dei messaggi non letti, sopra la scheda Messaggi.
        let a = layout::tab_bar(s)[1].1;
        c.fill(Rect { x: a.x as i32 + a.w as i32 - 40, y: a.y as i32 + 4, w: 32, h: 24 }, Tok::A(3));
    }
}

fn state_label(st: &CallState) -> &str {
    match st {
        CallState::Idle => "Pronto",
        CallState::Ringing(_) => "Chiamata in arrivo",
        CallState::Dialing(_) => "Composizione...",
        CallState::Active(_) => "In chiamata",
    }
}

fn phone_tab<C: Canvas, M: Modem>(c: &mut C, p: &Phone<M>, s: Screen) {
    let content = layout::content(s);
    // Display: stato e numero composto (o il numero della chiamata in corso).
    c.fill(r(LRect { x: 0, y: 0, w: content.w, h: DISPLAY_H }), Tok::T1);
    c.text(16, 24, state_label(&p.call), Tok::T2);
    let shown: &str = match &p.call {
        CallState::Idle => &p.dial_buf,
        CallState::Ringing(n) | CallState::Dialing(n) | CallState::Active(n) => n,
    };
    c.text(16, 88, shown, Tok::T0);

    // Tasto chiama, o chiudi se una chiamata è in corso.
    let btn = LRect { x: s.w - 160, y: 96, w: 144, h: 56 };
    let (label, fill) = match p.call {
        CallState::Idle => ("Chiama", Tok::A(10)),
        _ => ("Chiudi", Tok::A(11)),
    };
    c.fill(r(btn), fill);
    c.text(btn.x as i32 + 24, btn.y as i32 + 18, label, Tok::T0);

    for (k, a) in layout::keypad(s) {
        c.fill(r(a), Tok::T1);
        let mut buf = [0u8; 4];
        let t = k.encode_utf8(&mut buf);
        c.text(a.x as i32 + a.w as i32 / 2 - 8, a.y as i32 + a.h as i32 / 2 - 12, t, Tok::T0);
    }
}

fn messages_tab<C: Canvas, M: Modem>(c: &mut C, p: &Phone<M>, s: Screen) {
    let content = layout::content(s);
    c.text(16, 24, "Conversazioni", Tok::T2);
    let rows = layout::visible_rows(content) as usize;
    for (i, peer) in p.peers().iter().take(rows).enumerate() {
        let y = (i as u32 * ROW_H) as i32 + ROW_H as i32;
        c.fill(r(LRect { x: 0, y: y as u32, w: content.w, h: ROW_H - 2 }), Tok::T1);
        c.text(16, y + 24, peer, Tok::T0);
    }
}

fn contacts_tab<C: Canvas, M: Modem>(c: &mut C, p: &Phone<M>, s: Screen) {
    let content = layout::content(s);
    c.text(16, 24, "Rubrica", Tok::T2);
    let rows = layout::visible_rows(content) as usize;
    for (i, ct) in p.book.search("").into_iter().take(rows).enumerate() {
        let y = (i as u32 * ROW_H) as i32 + ROW_H as i32;
        c.fill(r(LRect { x: 0, y: y as u32, w: content.w, h: ROW_H - 2 }), Tok::T1);
        c.text(16, y + 24, &ct.name, Tok::T0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telephony::SimModem;

    /// Canvas di prova: registra i testi disegnati.
    #[derive(Default)]
    struct Rec {
        texts: Vec<String>,
        fills: usize,
    }

    impl Canvas for Rec {
        fn fill(&mut self, _r: Rect, _t: Tok) {
            self.fills += 1;
        }
        fn text(&mut self, _x: i32, _y: i32, s: &str, _t: Tok) {
            self.texts.push(s.to_string());
        }
    }

    #[test]
    fn phone_tab_shows_dialed_number_and_keys() {
        let mut p = Phone::new(SimModem::new());
        p.press('1');
        p.press('2');
        let mut c = Rec::default();
        draw(&mut c, &p, Tab::Phone, layout::PHONE_PORTRAIT);
        assert!(c.texts.iter().any(|t| t == "12"));
        assert!(c.texts.iter().any(|t| t == "#"));
        assert!(c.texts.iter().any(|t| t == "Chiama"));
    }

    #[test]
    fn contacts_tab_lists_names() {
        let mut p = Phone::new(SimModem::new());
        p.book.add("Mario Rossi", &["+39111222"], &[]).unwrap();
        let mut c = Rec::default();
        draw(&mut c, &p, Tab::Contacts, layout::PHONE_PORTRAIT);
        assert!(c.texts.iter().any(|t| t == "Mario Rossi"));
    }
}
