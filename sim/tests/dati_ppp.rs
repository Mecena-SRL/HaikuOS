//! Dati mobili: AT (APN, CONNECT) poi PPP con un modem finto che risponde a copione.
use haiku_alloc_sim::dati::Dati;
use haiku_alloc_sim::radio::RadioError;
use haiku_alloc_sim::sim7600::{AtPort, Sim7600};
use haiku_net::ppp::{encode, PROTO_IPCP, PROTO_LCP};
use haiku_strumenti::{Fase, Rete};

#[derive(Default)]
struct Porta {
    rx: Vec<u8>,
    tx: Vec<u8>,
}
impl AtPort for Porta {
    fn write(&mut self, b: &[u8]) -> Result<(), RadioError> {
        self.tx.extend_from_slice(b);
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.rx.len());
        buf[..n].copy_from_slice(&self.rx[..n]);
        self.rx.drain(..n);
        n
    }
}

fn ctl(code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut p = vec![code, id];
    p.extend_from_slice(&((4 + data.len()) as u16).to_be_bytes());
    p.extend_from_slice(data);
    p
}

fn wire(proto: u16, payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 400];
    let n = encode(proto, payload, &mut b).unwrap();
    b.truncate(n);
    b
}

#[test]
fn apn_connect_ppp_e_rete_attiva() {
    let mut d = Dati::new(Sim7600::new(Porta::default()));
    let mut r = Rete::new();
    assert!(d.avvia(&mut r, b"web;ATH").is_err());
    d.avvia(&mut r, b"ibox.tim.it").unwrap();
    assert_eq!((r.fase, r.apn()), (Fase::Connessione, "ibox.tim.it"));
    d.modem.port_mut().rx.extend_from_slice(b"\r\nOK\r\n");
    d.pump(&mut r, 0);
    assert!(d.modem.port_mut().tx.ends_with(b"ATD*99#\r"));
    // CONNECT e subito dopo i frame del modem: LCP, IPCP con indirizzo 10.0.0.5 e DNS 8.8.8.8.
    let mut rx = b"\r\nCONNECT 150000000\r\n".to_vec();
    d.modem.port_mut().rx.extend_from_slice(&rx);
    d.pump(&mut r, 10);
    assert_eq!(r.fase, Fase::Connessione);
    rx.clear();
    for (p, c) in [
        (PROTO_LCP, ctl(1, 7, &[])),
        (PROTO_LCP, ctl(2, 1, &[])),
        (PROTO_IPCP, ctl(1, 3, &[3, 6, 10, 64, 64, 64])),
        (PROTO_IPCP, ctl(3, 1, &[3, 6, 10, 0, 0, 5, 129, 6, 8, 8, 8, 8])),
        (PROTO_IPCP, ctl(2, 2, &[3, 6, 10, 0, 0, 5, 129, 6, 8, 8, 8, 8])),
    ] {
        rx.extend(wire(p, &c));
    }
    d.modem.port_mut().rx.extend_from_slice(&rx);
    d.pump(&mut r, 20);
    assert_eq!((r.fase, r.ip, r.dns), (Fase::Attiva, Some([10, 0, 0, 5]), Some([8, 8, 8, 8])));
    d.chiudi(&mut r, 30);
    assert_eq!((r.fase, r.ip), (Fase::Spenta, None));
}

#[test]
fn senza_copertura_la_rete_resta_spenta() {
    let mut d = Dati::new(Sim7600::new(Porta::default()));
    let mut r = Rete::new();
    d.avvia(&mut r, b"web").unwrap();
    d.modem.port_mut().rx.extend_from_slice(b"\r\nOK\r\n\r\nNO CARRIER\r\n");
    d.pump(&mut r, 0);
    d.pump(&mut r, 1);
    assert_eq!(r.fase, Fase::Spenta);
}
