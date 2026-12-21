//! Driver astratto del modem contro un collegamento finto: frame, eventi, sequenza di attach.

use haiku_alloc_sim::baseband::{decode, Link, LinkBaseband};
use haiku_alloc_sim::radio::{Event, Radio, RadioError, Reg, State};

/// Collegamento finto: i byte in arrivo si leggono a pezzi di `chunk`; i comandi si registrano.
struct FakeLink {
    rx: Vec<u8>,
    chunk: usize,
    tx: Vec<Vec<u8>>,
}

impl FakeLink {
    fn new(rx: &[u8], chunk: usize) -> Self {
        FakeLink { rx: rx.to_vec(), chunk, tx: Vec::new() }
    }
}

impl Link for FakeLink {
    fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        self.tx.push(bytes.to_vec());
        Ok(())
    }
    fn recv(&mut self, buf: &mut [u8]) -> usize {
        let n = self.chunk.min(buf.len()).min(self.rx.len());
        buf[..n].copy_from_slice(&self.rx[..n]);
        self.rx.drain(..n);
        n
    }
}

#[test]
fn comandi_di_accensione_e_spegnimento() {
    let mut r = Radio::new(LinkBaseband::new(FakeLink::new(&[], 64)));
    r.power(true).unwrap();
    r.power(false).unwrap();
    assert_eq!(r.backend_mut().link_mut().tx, vec![vec![0x01, 0], vec![0x00, 0]]);
}

#[test]
fn sequenza_di_attach_fino_alla_registrazione() {
    // PowerOn, SimMissing, SimReady, Found, Attached(casa): SIM prima assente poi presente.
    let rx = [0x10, 0, 0x13, 0, 0x12, 0, 0x14, 0, 0x15, 0];
    let mut r = Radio::new(LinkBaseband::new(FakeLink::new(&rx, 64)));
    assert_eq!(r.pump(), (5, 0));
    assert_eq!(r.state(), State::Registered(Reg::Home));
}

#[test]
fn frame_spezzati_vengono_ricomposti() {
    // Un byte alla volta: il driver deve ricomporre i frame.
    let rx = [0x10, 0, 0x14, 0, 0x15, 1];
    let mut r = Radio::new(LinkBaseband::new(FakeLink::new(&rx, 1)));
    assert_eq!(r.pump(), (3, 0));
    assert_eq!(r.state(), State::Registered(Reg::Roaming));
}

#[test]
fn codice_sconosciuto_viene_scartato_e_contato() {
    let rx = [0x10, 0, 0xEE, 0, 0x12, 0];
    let mut b = LinkBaseband::new(FakeLink::new(&rx, 64));
    use haiku_alloc_sim::radio::Baseband;
    assert_eq!(b.poll(), Some(Event::PowerOn));
    assert_eq!(b.poll(), Some(Event::SimReady));
    assert_eq!(b.poll(), None);
    assert_eq!(b.ignorati, 1);
}

#[test]
fn rifiuto_con_causa_resta_fermo_finche_non_si_spegne() {
    let rx = [0x10, 0, 0x14, 0, 0x16, 15];
    let mut r = Radio::new(LinkBaseband::new(FakeLink::new(&rx, 64)));
    assert_eq!(r.pump(), (3, 0));
    assert_eq!(r.state(), State::Denied(15));
}

#[test]
fn decode_copre_i_codici_noti() {
    assert_eq!(decode(0x15, 1), Some(Event::Attached(Reg::Roaming)));
    assert_eq!(decode(0x17, 0), Some(Event::Lost));
    assert_eq!(decode(0x99, 0), None);
}
