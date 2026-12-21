//! Astrazione della telefonia. L'app parla solo con `Modem`; il driver vero (modem o SIM)
//! sta dietro il monolite, come ogni altra risorsa (vedi docs/phone.md).

use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModemError {
    /// Nessuna rete o modem spento.
    NoService,
}

/// Eventi che arrivano dal modem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Ringing(String),
    Connected,
    Ended,
    Sms { from: String, text: String },
}

pub trait Modem {
    fn dial(&mut self, number: &str) -> Result<(), ModemError>;
    fn hangup(&mut self);
    /// Risponde alla chiamata in arrivo.
    fn answer(&mut self) -> Result<(), ModemError> {
        Ok(())
    }
    fn send_sms(&mut self, to: &str, text: &str) -> Result<(), ModemError>;
    /// Prossimo evento in coda, `None` se la coda è vuota.
    fn poll(&mut self) -> Option<Event>;
}

/// Modem finto per test e simulatore: registra le azioni e tiene una coda di eventi.
#[derive(Debug, Default)]
pub struct SimModem {
    pub dialed: Vec<String>,
    pub sent: Vec<(String, String)>,
    pub online: bool,
    events: Vec<Event>,
}

impl SimModem {
    pub fn new() -> Self {
        SimModem {
            online: true,
            ..Default::default()
        }
    }

    /// Simula un evento in arrivo (chiamata, SMS, fine chiamata). Escono in ordine di arrivo.
    pub fn push(&mut self, e: Event) {
        self.events.insert(0, e);
    }
}

impl Modem for SimModem {
    fn dial(&mut self, number: &str) -> Result<(), ModemError> {
        if !self.online {
            return Err(ModemError::NoService);
        }
        self.dialed.push(number.to_string());
        Ok(())
    }

    fn hangup(&mut self) {}

    fn send_sms(&mut self, to: &str, text: &str) -> Result<(), ModemError> {
        if !self.online {
            return Err(ModemError::NoService);
        }
        self.sent.push((to.to_string(), text.to_string()));
        Ok(())
    }

    fn poll(&mut self) -> Option<Event> {
        self.events.pop()
    }
}
