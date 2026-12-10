//! Logica dell'app Telefono: tastiera, stato chiamata, SMS e rubrica.
//! Nessun disegno: la UI legge lo stato e usa `layout` per le posizioni.

use crate::contacts::Book;
use crate::telephony::{Event, Modem, ModemError};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Lunghezza massima del numero composto.
pub const MAX_DIAL: usize = 20;
/// Lunghezza massima di un SMS (caratteri ASCII, un solo segmento).
pub const MAX_SMS: usize = 160;
/// Messaggi conservati in memoria.
pub const MAX_SMS_STORED: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Ringing(String),
    Dialing(String),
    Active(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sms {
    pub peer: String,
    pub text: String,
    pub incoming: bool,
    pub read: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhoneError {
    BadNumber,
    Empty,
    TooLong,
    Full,
    Busy,
    Modem(ModemError),
}

impl From<ModemError> for PhoneError {
    fn from(e: ModemError) -> Self {
        PhoneError::Modem(e)
    }
}

/// Numero valido: cifre, `+` iniziale ammesso, `*` e `#` per i servizi; 3-20 caratteri.
pub fn valid_number(n: &str) -> bool {
    let body = n.strip_prefix('+').unwrap_or(n);
    let len = n.chars().count();
    (3..=MAX_DIAL).contains(&len)
        && body
            .chars()
            .all(|c| c.is_ascii_digit() || c == '*' || c == '#')
}

pub struct Phone<M: Modem> {
    pub modem: M,
    pub book: Book,
    pub dial_buf: String,
    pub call: CallState,
    pub sms: Vec<Sms>,
}

impl<M: Modem> Phone<M> {
    pub fn new(modem: M) -> Self {
        Phone {
            modem,
            book: Book::new(),
            dial_buf: String::new(),
            call: CallState::Idle,
            sms: Vec::new(),
        }
    }

    /// Un tasto della tastiera (`0-9`, `*`, `#`, `+`). Ignorato oltre il limite.
    pub fn press(&mut self, key: char) {
        let ok = key.is_ascii_digit() || matches!(key, '*' | '#' | '+');
        if ok && self.dial_buf.len() < MAX_DIAL {
            self.dial_buf.push(key);
        }
    }

    pub fn backspace(&mut self) {
        self.dial_buf.pop();
    }

    /// Avvia una chiamata verso il numero composto.
    pub fn call(&mut self) -> Result<(), PhoneError> {
        if self.call != CallState::Idle {
            return Err(PhoneError::Busy);
        }
        if self.dial_buf.is_empty() {
            return Err(PhoneError::Empty);
        }
        if !valid_number(&self.dial_buf) {
            return Err(PhoneError::BadNumber);
        }
        self.modem.dial(&self.dial_buf)?;
        self.call = CallState::Dialing(self.dial_buf.clone());
        Ok(())
    }

    pub fn hangup(&mut self) {
        self.modem.hangup();
        self.call = CallState::Idle;
    }

    /// Invia un SMS e lo salva nella conversazione.
    pub fn send_sms(&mut self, to: &str, text: &str) -> Result<(), PhoneError> {
        if !valid_number(to) {
            return Err(PhoneError::BadNumber);
        }
        if text.is_empty() {
            return Err(PhoneError::Empty);
        }
        if text.len() > MAX_SMS {
            return Err(PhoneError::TooLong);
        }
        if self.sms.len() >= MAX_SMS_STORED {
            return Err(PhoneError::Full);
        }
        self.modem.send_sms(to, text)?;
        self.sms.push(Sms {
            peer: to.to_string(),
            text: text.to_string(),
            incoming: false,
            read: true,
        });
        Ok(())
    }

    /// Legge gli eventi del modem e aggiorna lo stato. Va chiamata a ogni frame.
    pub fn poll(&mut self) {
        while let Some(e) = self.modem.poll() {
            match e {
                Event::Ringing(n) if self.call == CallState::Idle => {
                    self.call = CallState::Ringing(n)
                }
                Event::Ringing(_) => {} // già in chiamata: ignorata
                Event::Connected => {
                    if let CallState::Dialing(n) | CallState::Ringing(n) = self.call.clone() {
                        self.call = CallState::Active(n);
                    }
                }
                Event::Ended => self.call = CallState::Idle,
                Event::Sms { from, text } => {
                    if self.sms.len() < MAX_SMS_STORED {
                        self.sms.push(Sms {
                            peer: from,
                            text,
                            incoming: true,
                            read: false,
                        });
                    }
                }
            }
        }
    }

    pub fn unread(&self) -> usize {
        self.sms.iter().filter(|m| m.incoming && !m.read).count()
    }

    /// Conversazione con un numero, in ordine di arrivo. Segna come letti i ricevuti.
    pub fn thread(&mut self, peer: &str) -> Vec<Sms> {
        for m in self.sms.iter_mut().filter(|m| m.peer == peer) {
            m.read = true;
        }
        self.sms
            .iter()
            .filter(|m| m.peer == peer)
            .cloned()
            .collect()
    }

    /// Numeri con cui c'è almeno un messaggio, senza duplicati, in ordine di prima apparizione.
    pub fn peers(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for m in &self.sms {
            if !out.contains(&m.peer.as_str()) {
                out.push(&m.peer);
            }
        }
        out
    }

    /// Chiama il primo numero di un contatto in rubrica.
    pub fn call_contact(&mut self, id: u32) -> Result<(), PhoneError> {
        let num = self
            .book
            .get(id)
            .and_then(|c| c.phones.first().cloned())
            .ok_or(PhoneError::BadNumber)?;
        self.dial_buf = num;
        self.call()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use crate::telephony::SimModem;

    fn phone() -> Phone<SimModem> {
        Phone::new(SimModem::new())
    }

    #[test]
    fn dial_and_call_flow() {
        let mut p = phone();
        for k in "+39123".chars() {
            p.press(k);
        }
        p.call().unwrap();
        assert_eq!(p.call, CallState::Dialing("+39123".into()));
        p.modem.push(Event::Connected);
        p.poll();
        assert_eq!(p.call, CallState::Active("+39123".into()));
        p.modem.push(Event::Ended);
        p.poll();
        assert_eq!(p.call, CallState::Idle);
    }

    #[test]
    fn rejects_bad_numbers_and_busy_line() {
        let mut p = phone();
        assert_eq!(p.call(), Err(PhoneError::Empty));
        p.press('a'); // ignorato
        p.press('1');
        assert_eq!(p.call(), Err(PhoneError::BadNumber));
        p.press('2');
        p.press('3');
        p.call().unwrap();
        assert_eq!(p.call(), Err(PhoneError::Busy));
    }

    #[test]
    fn incoming_call_and_sms_are_unread_until_opened() {
        let mut p = phone();
        p.modem.push(Event::Ringing("+391".into()));
        p.modem.push(Event::Sms {
            from: "+391".into(),
            text: "ciao".into(),
        });
        p.poll();
        assert_eq!(p.call, CallState::Ringing("+391".into()));
        assert_eq!(p.unread(), 1);
        assert_eq!(p.thread("+391").len(), 1);
        assert_eq!(p.unread(), 0);
    }

    #[test]
    fn sms_limits_and_storage() {
        let mut p = phone();
        assert!(p.send_sms("123", "ok").is_ok());
        assert_eq!(p.send_sms("12a", "x"), Err(PhoneError::BadNumber));
        assert_eq!(
            p.send_sms("123", &"x".repeat(MAX_SMS + 1)),
            Err(PhoneError::TooLong)
        );
        assert_eq!(p.peers(), vec!["123"]);
        assert_eq!(p.modem.sent, vec![("123".to_string(), "ok".to_string())]);
    }

    #[test]
    fn offline_modem_reports_no_service() {
        let mut m = SimModem::new();
        m.online = false;
        let mut p = Phone::new(m);
        p.press('1');
        p.press('1');
        p.press('2');
        assert_eq!(p.call(), Err(PhoneError::Modem(ModemError::NoService)));
        assert_eq!(p.call, CallState::Idle);
    }
}
