//! Navigazione e tocco: traduce un tocco (x, y) in azione sullo stato `Phone`.
//! Le posizioni vengono da `layout`, le stesse usate da `draw`.

use crate::layout::{self, Screen, Tab, ROW_H};
use crate::phone::{CallState, Phone};
use crate::telephony::Modem;

pub struct Ui {
    pub tab: Tab,
    /// Numero della conversazione aperta nella scheda Messaggi.
    pub open: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Self {
        Ui { tab: Tab::Phone, open: None }
    }

    /// Gestisce un tocco in (x, y). Il tocco fuori da ogni bersaglio non fa nulla.
    pub fn tap<M: Modem>(&mut self, p: &mut Phone<M>, x: u32, y: u32, s: Screen) {
        for (t, a) in layout::tab_bar(s) {
            if a.contains(x, y) {
                self.tab = t;
                self.open = None;
                return;
            }
        }
        match self.tab {
            Tab::Phone => self.tap_phone(p, x, y, s),
            Tab::Messages => self.tap_messages(p, x, y, s),
            Tab::Contacts => self.tap_contacts(p, x, y, s),
        }
    }

    fn tap_phone<M: Modem>(&mut self, p: &mut Phone<M>, x: u32, y: u32, s: Screen) {
        for (k, a) in layout::keypad(s) {
            if a.contains(x, y) {
                p.press(k);
                return;
            }
        }
        if layout::call_button(s).contains(x, y) {
            if p.call == CallState::Idle {
                let _ = p.call(); // errori (numero vuoto, linea occupata) restano nello stato
            } else {
                p.hangup();
            }
        }
    }

    fn tap_messages<M: Modem>(&mut self, p: &mut Phone<M>, x: u32, y: u32, s: Screen) {
        if y < ROW_H {
            self.open = None; // intestazione: torna all'elenco
            return;
        }
        let peers: Vec<String> = p.peers().iter().map(|s| s.to_string()).collect();
        for (i, peer) in peers.iter().enumerate() {
            if layout::row(i as u32, s).contains(x, y) {
                p.thread(peer); // segna come letti
                self.open = Some(peer.clone());
                return;
            }
        }
    }

    fn tap_contacts<M: Modem>(&mut self, p: &mut Phone<M>, x: u32, y: u32, s: Screen) {
        let phones: Vec<String> = p
            .book
            .search("")
            .iter()
            .map(|c| c.phones.first().cloned().unwrap_or_default())
            .collect();
        for (i, num) in phones.iter().enumerate() {
            if layout::row(i as u32, s).contains(x, y) && !num.is_empty() {
                // Un tocco sul contatto porta il numero nel tastierino: la chiamata parte solo con Chiama.
                p.dial_buf = num.clone();
                self.tab = Tab::Phone;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::PHONE_PORTRAIT as S;
    use crate::telephony::{Event, SimModem};

    #[test]
    fn tab_bar_switches_tab() {
        let mut p = Phone::new(SimModem::new());
        let mut ui = Ui::new();
        let contacts = layout::tab_bar(S)[2].1;
        ui.tap(&mut p, contacts.x + 1, contacts.y + 1, S);
        assert_eq!(ui.tab, Tab::Contacts);
    }

    #[test]
    fn keypad_tap_then_call_button_dials() {
        let mut p = Phone::new(SimModem::new());
        let mut ui = Ui::new();
        let (_, key1) = layout::keypad(S)[0];
        let (_, key2) = layout::keypad(S)[1];
        let (_, key3) = layout::keypad(S)[2];
        ui.tap(&mut p, key1.x + 1, key1.y + 1, S);
        ui.tap(&mut p, key2.x + 1, key2.y + 1, S);
        ui.tap(&mut p, key3.x + 1, key3.y + 1, S);
        assert_eq!(p.dial_buf, "123");
        let b = layout::call_button(S);
        ui.tap(&mut p, b.x + 1, b.y + 1, S);
        assert!(matches!(p.call, CallState::Dialing(_)));
        ui.tap(&mut p, b.x + 1, b.y + 1, S);
        assert_eq!(p.call, CallState::Idle);
    }

    #[test]
    fn tapping_a_thread_opens_and_reads_it() {
        let mut p = Phone::new(SimModem::new());
        p.modem.push(Event::Sms { from: "+39123".into(), text: "ciao".into() });
        p.poll();
        let mut ui = Ui::new();
        ui.tab = Tab::Messages;
        let r = layout::row(0, S);
        ui.tap(&mut p, r.x + 1, r.y + 1, S);
        assert_eq!(ui.open.as_deref(), Some("+39123"));
        assert_eq!(p.unread(), 0);
        ui.tap(&mut p, 1, 1, S); // intestazione
        assert_eq!(ui.open, None);
    }

    #[test]
    fn tapping_contact_fills_dialer() {
        let mut p = Phone::new(SimModem::new());
        p.book.add("Anna", &["+39555"], &[]).unwrap();
        let mut ui = Ui::new();
        ui.tab = Tab::Contacts;
        let r = layout::row(0, S);
        ui.tap(&mut p, r.x + 1, r.y + 1, S);
        assert_eq!(ui.tab, Tab::Phone);
        assert_eq!(p.dial_buf, "+39555");
        assert_eq!(p.call, CallState::Idle);
    }
}
