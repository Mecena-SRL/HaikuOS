//! Integrazione sul simulatore: SIM con PIN (Uicc) sblocca la radio attraverso il livello AT
//! confinato del SIM7600. Tutto host, nessuna scheda.

use haiku_alloc_sim::baseband::LinkBaseband;
use haiku_alloc_sim::radio::{Radio, RadioError, Reg, State};
use haiku_alloc_sim::simcard::{SimError, Transport, Uicc};
use haiku_alloc_sim::sim7600::{AtPort, Sim7600};

/// Carta finta con un solo PIN: VERIFY con tre tentativi.
struct Carta {
    pin: Vec<u8>,
    tries: u8,
}

impl Transport for Carta {
    fn transmit(&mut self, a: &[u8], resp: &mut [u8]) -> Result<usize, SimError> {
        let lc = a[4] as usize;
        let data = &a[5..5 + lc];
        let sw: u16 = if a[1] == 0x20 {
            if self.tries == 0 {
                0x6983
            } else if data == self.pin.as_slice() {
                self.tries = 3;
                0x9000
            } else {
                self.tries -= 1;
                0x63C0 | u16::from(self.tries)
            }
        } else {
            0x6D00
        };
        resp[0] = (sw >> 8) as u8;
        resp[1] = sw as u8;
        Ok(2)
    }
}

/// Porta finta del modulo: il modem "dice" righe AT, e i comandi inviati si registrano.
struct Porta {
    rx: Vec<u8>,
}

impl AtPort for Porta {
    fn write(&mut self, _bytes: &[u8]) -> Result<(), RadioError> {
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.rx.len());
        buf[..n].copy_from_slice(&self.rx[..n]);
        self.rx.drain(..n);
        n
    }
}

type Stack = Radio<LinkBaseband<Sim7600<Porta>>>;

fn stack() -> Stack {
    Radio::new(LinkBaseband::new(Sim7600::new(Porta { rx: Vec::new() })))
}

fn modem_dice(r: &mut Stack, testo: &str) {
    r.backend_mut().link_mut().port_mut().rx.extend_from_slice(testo.as_bytes());
}

#[test]
fn pin_corretto_sblocca_la_radio() {
    // Il PIN 1234 è impacchettato come nibble BCD con riempimento F.
    let mut uicc = Uicc::new(Carta { pin: vec![0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], tries: 3 });
    let mut r = stack();
    r.power(true).unwrap();
    modem_dice(&mut r, "OK\r\n+CPIN: NOT INSERTED\r\n");
    r.pump();
    assert_eq!(r.state(), State::NoSim);

    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Ok(()));
    modem_dice(&mut r, "+CPIN: READY\r\n+CREG: 2\r\n+CREG: 1\r\n");
    r.pump();
    assert_eq!(r.state(), State::Registered(Reg::Home));
}

#[test]
fn pin_errato_non_sblocca_e_conta_i_tentativi() {
    let mut uicc = Uicc::new(Carta { pin: vec![0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], tries: 3 });
    let mut r = stack();
    r.power(true).unwrap();
    modem_dice(&mut r, "OK\r\n+CPIN: NOT INSERTED\r\n");
    r.pump();

    assert_eq!(uicc.verify_pin(&[9, 9, 9, 9]), Err(SimError::PinWrong(2)));
    // Nessun segnale di SIM pronta: la radio resta senza SIM.
    r.pump();
    assert_eq!(r.state(), State::NoSim);
}

#[test]
fn pin_bloccato_non_arriva_alla_radio() {
    let mut uicc = Uicc::new(Carta { pin: vec![0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], tries: 3 });
    for _ in 0..3 {
        let _ = uicc.verify_pin(&[9, 9, 9, 9]);
    }
    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Err(SimError::PinBlocked));
    let mut r = stack();
    r.power(true).unwrap();
    modem_dice(&mut r, "OK\r\n+CPIN: NOT INSERTED\r\n");
    r.pump();
    assert_eq!(r.state(), State::NoSim);
}
