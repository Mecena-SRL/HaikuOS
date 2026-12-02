//! Livello AT del SIM7600G-H contro una porta finta: comandi AT (confinati) e frame verso la radio.

use haiku_alloc_sim::baseband::LinkBaseband;
use haiku_alloc_sim::radio::{Radio, RadioError, Reg, State};
use haiku_alloc_sim::sim7600::{AtPort, Sim7600};

/// Porta finta: scrive in `tx` (AT inviati), legge da `rx` a pezzi di `chunk`.
struct FakePort {
    rx: Vec<u8>,
    chunk: usize,
    tx: Vec<u8>,
}

impl FakePort {
    fn new(chunk: usize) -> Self {
        FakePort { rx: Vec::new(), chunk, tx: Vec::new() }
    }
    fn modem_says(&mut self, testo: &str) {
        self.rx.extend_from_slice(testo.as_bytes());
    }
}

impl AtPort for FakePort {
    fn write(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        self.tx.extend_from_slice(bytes);
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let n = self.chunk.min(buf.len()).min(self.rx.len());
        buf[..n].copy_from_slice(&self.rx[..n]);
        self.rx.drain(..n);
        n
    }
}

fn radio(chunk: usize) -> Radio<LinkBaseband<Sim7600<FakePort>>> {
    Radio::new(LinkBaseband::new(Sim7600::new(FakePort::new(chunk))))
}

fn porta(r: &mut Radio<LinkBaseband<Sim7600<FakePort>>>) -> &mut FakePort {
    r.backend_mut().link_mut().port_mut()
}

#[test]
fn accensione_manda_cfun_e_abilita_creg() {
    let mut r = radio(64);
    r.power(true).unwrap();
    assert_eq!(porta(&mut r).tx, b"AT+CFUN=1\r");
    porta(&mut r).modem_says("OK\r\n");
    r.pump();
    assert_eq!(state_dopo_pump(&mut r), State::Searching);
    assert!(porta(&mut r).tx.ends_with(b"AT+CREG=1;+CLIP=1;+CMGF=1;+CNMI=1,2,0,0,0\r"));
}

fn state_dopo_pump(r: &mut Radio<LinkBaseband<Sim7600<FakePort>>>) -> State {
    r.state()
}

#[test]
fn attach_completo_con_sim_mancante_poi_presente() {
    let mut r = radio(64);
    r.power(true).unwrap();
    porta(&mut r).modem_says("OK\r\n+CPIN: NOT INSERTED\r\n");
    r.pump();
    assert_eq!(r.state(), State::NoSim);
    porta(&mut r).modem_says("+CPIN: READY\r\n+CREG: 2\r\n+CREG: 1\r\n");
    r.pump();
    assert_eq!(r.state(), State::Registered(Reg::Home));
}

#[test]
fn roaming_e_rifiuto_dalla_rete() {
    let mut r = radio(64);
    r.power(true).unwrap();
    porta(&mut r).modem_says("OK\r\n+CREG: 2\r\n+CREG: 5\r\n");
    r.pump();
    assert_eq!(r.state(), State::Registered(Reg::Roaming));

    let mut r2 = radio(64);
    r2.power(true).unwrap();
    porta(&mut r2).modem_says("OK\r\n+CREG: 2\r\n+CREG: 3\r\n");
    r2.pump();
    assert_eq!(r2.state(), State::Denied(0));
}

#[test]
fn spegnimento_manda_cfun0() {
    let mut r = radio(64);
    r.power(true).unwrap();
    porta(&mut r).modem_says("OK\r\n");
    r.pump();
    r.power(false).unwrap();
    assert!(porta(&mut r).tx.ends_with(b"AT+CFUN=0\r"));
    porta(&mut r).modem_says("OK\r\n");
    r.pump();
    assert_eq!(r.state(), State::Off);
}

#[test]
fn risposte_spezzate_a_un_byte_vengono_ricomposte() {
    let mut r = radio(1);
    r.power(true).unwrap();
    porta(&mut r).modem_says("OK\r\n+CPIN: NOT INSERTED\r\n");
    r.pump();
    assert_eq!(r.state(), State::NoSim);
}
