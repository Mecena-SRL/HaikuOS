//! Il modulo vero (SIM7600G-H) dietro `Modem`.
use haiku_alloc_sim::sim7600::{AtPort, Sim7600, Voce};
use haiku_phonecore::telephony::{Event, Modem, ModemError};

/// Avvolge `Sim7600` (la regola dei tipi esterni vieta l'impl diretta).
pub struct AtModem<P: AtPort>(pub Sim7600<P>);

/// Il modulo vero (SIM7600G-H) dietro `Modem`: gli AT restano dentro `sim7600.rs`,
/// qui arrivano solo eventi tipizzati.
impl<P: AtPort> Modem for AtModem<P> {
    fn dial(&mut self, number: &str) -> Result<(), ModemError> {
        Sim7600::dial(&mut self.0, number.as_bytes()).map_err(|_| ModemError::NoService)
    }
    fn hangup(&mut self) {
        let _ = Sim7600::hangup(&mut self.0);
    }
    fn answer(&mut self) -> Result<(), ModemError> {
        Sim7600::answer(&mut self.0).map_err(|_| ModemError::NoService)
    }
    fn send_sms(&mut self, to: &str, text: &str) -> Result<(), ModemError> {
        Sim7600::send_sms(&mut self.0, to.as_bytes(), text.as_bytes()).map_err(|_| ModemError::NoService)
    }
    fn poll(&mut self) -> Option<Event> {
        let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        loop {
            return Some(match self.0.poll_voce()? {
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
        let mut m = AtModem(Sim7600::new(Porta::default()));
        let md: &mut dyn Modem = &mut m;
        md.dial("+3902").unwrap();
        assert_eq!(md.dial("1;ATH"), Err(ModemError::NoService));
        md.send_sms("+3902", "ciao").unwrap();
        m.0.port_mut().0.extend_from_slice(b"\r\nOK\r\n\r\n> \r\n+CMGS: 1\r\n\r\n+CMT: \"+3903\",,\"x\"\r\nehi\r\n\r\nVOICE CALL: BEGIN\r\n");
        let md: &mut dyn Modem = &mut m;
        assert_eq!(md.poll(), Some(Event::Sms { from: "+3903".into(), text: "ehi".into() }));
        assert_eq!(md.poll(), Some(Event::Connected));
        assert_eq!(md.poll(), None);
        assert_eq!(m.0.port_mut().1, b"ATD+3902;\rAT+CMGS=\"+3902\"\rciao\x1a");
    }
}
