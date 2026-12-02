//! Astrazione della telefonia. L'app parla solo con `Modem`; il driver vero (modem o SIM)
//! sta dietro il monolite, come ogni altra risorsa (vedi docs/phone.md).

use haiku_alloc_sim::sim7600::{AtPort, Sim7600, Voce};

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

/// Il modulo vero (SIM7600G-H) dietro `Modem`: gli AT restano dentro `sim7600.rs`,
/// qui arrivano solo eventi tipizzati.
impl<P: AtPort> Modem for Sim7600<P> {
    fn dial(&mut self, number: &str) -> Result<(), ModemError> {
        Sim7600::dial(self, number.as_bytes()).map_err(|_| ModemError::NoService)
    }
    fn hangup(&mut self) {
        let _ = Sim7600::hangup(self);
    }
    fn answer(&mut self) -> Result<(), ModemError> {
        Sim7600::answer(self).map_err(|_| ModemError::NoService)
    }
    fn send_sms(&mut self, to: &str, text: &str) -> Result<(), ModemError> {
        Sim7600::send_sms(self, to.as_bytes(), text.as_bytes()).map_err(|_| ModemError::NoService)
    }
    fn poll(&mut self) -> Option<Event> {
        let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        loop {
            return Some(match self.poll_voce()? {
                Voce::Squillo(n) => Event::Ringing(s(n.as_bytes())),
                Voce::InCorso => Event::Connected,
                Voce::Fine => Event::Ended,
                Voce::Sms { da, testo } => Event::Sms { from: s(da.as_bytes()), text: s(testo.as_bytes()) },
                Voce::SmsInviato | Voce::SmsFallito | Voce::Dati | Voce::DatiFallito => continue,
                Voce::Posizione(_) | Voce::Operatore { .. } => continue,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_alloc_sim::radio::RadioError;

    #[derive(Default)]
    struct Porta(Vec<u8>, Vec<u8>);
    impl AtPort for Porta {
        fn write(&mut self, b: &[u8]) -> Result<(), RadioError> {
            self.1.extend_from_slice(b);
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> usize {
            let n = buf.len().min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0.drain(..n);
            n
        }
    }

    #[test]
    fn sim7600_come_modem_dell_app() {
        let mut m = Sim7600::new(Porta::default());
        let md: &mut dyn Modem = &mut m;
        md.dial("+3902").unwrap();
        assert_eq!(md.dial("1;ATH"), Err(ModemError::NoService));
        md.send_sms("+3902", "ciao").unwrap();
        m.port_mut().0.extend_from_slice(b"\r\nOK\r\n\r\n> \r\n+CMGS: 1\r\n\r\n+CMT: \"+3903\",,\"x\"\r\nehi\r\n\r\nVOICE CALL: BEGIN\r\n");
        let md: &mut dyn Modem = &mut m;
        assert_eq!(md.poll(), Some(Event::Sms { from: "+3903".into(), text: "ehi".into() }));
        assert_eq!(md.poll(), Some(Event::Connected));
        assert_eq!(md.poll(), None);
        assert_eq!(m.port_mut().1, b"ATD+3902;\rAT+CMGS=\"+3902\"\rciao\x1a");
    }
}
