//! PPP lato client contro un modem PPP simulato nel test (frame costruiti a mano).

use haiku_net::ppp::{
    encode, fcs16, Phase, Ppp, FCS_GOOD, FCS_INIT, PROTO_IP, PROTO_IPCP, PROTO_LCP, PROTO_PAP,
};

/// Decodifica indipendente dei frame inviati dal client: unescape, FCS, intestazione.
fn frames(raw: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    for chunk in raw.split(|&b| b == 0x7E).filter(|c| !c.is_empty()) {
        let mut f = Vec::new();
        let mut esc = false;
        for &b in chunk {
            if b == 0x7D {
                esc = true;
            } else {
                f.push(if esc { b ^ 0x20 } else { b });
                esc = false;
            }
        }
        assert_eq!(fcs16(FCS_INIT, &f), FCS_GOOD, "FCS del client errato");
        assert_eq!(&f[..2], &[0xFF, 0x03]);
        let proto = u16::from_be_bytes([f[2], f[3]]);
        out.push((proto, f[4..f.len() - 2].to_vec()));
    }
    out
}

/// Pacchetto di controllo: codice, id, lunghezza, dati.
fn ctl(code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut p = vec![code, id];
    p.extend_from_slice(&((4 + data.len()) as u16).to_be_bytes());
    p.extend_from_slice(data);
    p
}

fn wire(proto: u16, payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 4000];
    let n = encode(proto, payload, &mut b).unwrap();
    b.truncate(n);
    b
}

/// Client più cattura di quello che scrive sulla porta.
struct Banco {
    ppp: Ppp,
    tx: Vec<u8>,
    t: u64,
}

impl Banco {
    fn new() -> Self {
        let mut b = Banco {
            ppp: Ppp::new(),
            tx: Vec::new(),
            t: 0,
        };
        let tx = &mut b.tx;
        b.ppp.start(0, &mut |d: &[u8]| tx.extend_from_slice(d));
        b
    }
    fn modem(&mut self, proto: u16, payload: &[u8]) -> Vec<(u16, Vec<u8>)> {
        self.tx.clear();
        let tx = &mut self.tx;
        self.ppp
            .input(self.t, &wire(proto, payload), &mut |d: &[u8]| {
                tx.extend_from_slice(d)
            });
        frames(&self.tx)
    }
    fn uscita(&mut self) -> Vec<(u16, Vec<u8>)> {
        let f = frames(&self.tx);
        self.tx.clear();
        f
    }
}

/// Porta il client fino a IPCP aperto: 10.0.0.5, DNS 8.8.8.8.
fn aperto() -> Banco {
    let mut b = Banco::new();
    let req = b.uscita();
    assert_eq!(req, vec![(PROTO_LCP, ctl(1, 1, &[]))]);
    // Il modem chiede ACCM e Magic: accettati.
    let r = b.modem(PROTO_LCP, &ctl(1, 7, &[2, 6, 0, 0, 0, 0, 5, 6, 1, 2, 3, 4]));
    assert_eq!(
        r,
        vec![(PROTO_LCP, ctl(2, 7, &[2, 6, 0, 0, 0, 0, 5, 6, 1, 2, 3, 4]))]
    );
    // Ack alla nostra richiesta: parte IPCP con indirizzo e DNS a zero.
    let r = b.modem(PROTO_LCP, &ctl(2, 1, &[]));
    assert_eq!(b.ppp.phase(), Phase::Network);
    assert_eq!(
        r,
        vec![(
            PROTO_IPCP,
            ctl(1, 1, &[3, 6, 0, 0, 0, 0, 129, 6, 0, 0, 0, 0])
        )]
    );
    let r = b.modem(PROTO_IPCP, &ctl(1, 3, &[3, 6, 10, 64, 64, 64]));
    assert_eq!(r, vec![(PROTO_IPCP, ctl(2, 3, &[3, 6, 10, 64, 64, 64]))]);
    let r = b.modem(
        PROTO_IPCP,
        &ctl(3, 1, &[3, 6, 10, 0, 0, 5, 129, 6, 8, 8, 8, 8]),
    );
    assert_eq!(
        r,
        vec![(
            PROTO_IPCP,
            ctl(1, 2, &[3, 6, 10, 0, 0, 5, 129, 6, 8, 8, 8, 8])
        )]
    );
    b.modem(
        PROTO_IPCP,
        &ctl(2, 2, &[3, 6, 10, 0, 0, 5, 129, 6, 8, 8, 8, 8]),
    );
    assert_eq!(b.ppp.phase(), Phase::Open);
    b
}

#[test]
fn fcs_vettore_standard_x25() {
    // CRC-16/X-25 di "123456789" = 0x906E: lo stesso FCS di RFC 1662.
    assert_eq!(!fcs16(FCS_INIT, b"123456789"), 0x906E);
}

#[test]
fn frame_con_escape_dei_byte_di_controllo() {
    let w = wire(PROTO_LCP, &ctl(1, 1, &[]));
    // 7E FF 7D 23 C0 21 7D 21 7D 21 7D 20 7D 24 ... 7E
    assert_eq!(
        &w[..14],
        &[0x7E, 0xFF, 0x7D, 0x23, 0xC0, 0x21, 0x7D, 0x21, 0x7D, 0x21, 0x7D, 0x20, 0x7D, 0x24]
    );
    assert_eq!(*w.last().unwrap(), 0x7E);
    assert!(w[1..w.len() - 1].iter().all(|&b| b >= 0x20 && b != 0x7E));
}

#[test]
fn negoziazione_completa_assegna_indirizzo_e_dns() {
    let b = aperto();
    assert_eq!(b.ppp.local_ip(), Some([10, 0, 0, 5]));
    assert_eq!(b.ppp.peer_ip(), Some([10, 64, 64, 64]));
    assert_eq!(b.ppp.dns(), Some([8, 8, 8, 8]));
}

#[test]
fn opzioni_non_supportate_vengono_rifiutate() {
    let mut b = Banco::new();
    b.uscita();
    // PFC (7) e ACFC (8): niente compressione.
    let r = b.modem(PROTO_LCP, &ctl(1, 1, &[2, 6, 0, 0, 0, 0, 7, 2, 8, 2]));
    assert_eq!(r, vec![(PROTO_LCP, ctl(4, 1, &[7, 2, 8, 2]))]);
    assert_eq!(b.ppp.phase(), Phase::Establish);
}

#[test]
fn pap_se_il_modem_lo_chiede_chap_no() {
    let mut b = Banco::new();
    b.uscita();
    // CHAP (C223, MD5): proponiamo PAP.
    let r = b.modem(PROTO_LCP, &ctl(1, 1, &[3, 5, 0xC2, 0x23, 5]));
    assert_eq!(r, vec![(PROTO_LCP, ctl(3, 1, &[3, 4, 0xC0, 0x23]))]);
    let r = b.modem(PROTO_LCP, &ctl(1, 2, &[3, 4, 0xC0, 0x23]));
    assert_eq!(r, vec![(PROTO_LCP, ctl(2, 2, &[3, 4, 0xC0, 0x23]))]);
    // LCP aperto: parte PAP con utente e password vuoti.
    let r = b.modem(PROTO_LCP, &ctl(2, 1, &[]));
    assert_eq!(b.ppp.phase(), Phase::Authenticate);
    assert_eq!(r, vec![(PROTO_PAP, ctl(1, 1, &[0, 0]))]);
    let r = b.modem(PROTO_PAP, &ctl(2, 1, &[0]));
    assert_eq!(b.ppp.phase(), Phase::Network);
    assert_eq!(r[0].0, PROTO_IPCP);
}

#[test]
fn credenziali_pap_dell_apn() {
    let mut b = Banco {
        ppp: Ppp::new(),
        tx: Vec::new(),
        t: 0,
    };
    b.ppp.set_credentials(b"web", b"pw");
    let tx = &mut b.tx;
    b.ppp.start(0, &mut |d: &[u8]| tx.extend_from_slice(d));
    b.uscita();
    b.modem(PROTO_LCP, &ctl(1, 1, &[3, 4, 0xC0, 0x23]));
    let r = b.modem(PROTO_LCP, &ctl(2, 1, &[]));
    assert_eq!(
        r,
        vec![(PROTO_PAP, ctl(1, 1, &[3, b'w', b'e', b'b', 2, b'p', b'w']))]
    );
}

#[test]
fn pacchetti_ip_nei_due_sensi() {
    let mut b = aperto();
    let pkt = [
        0x45u8, 0, 0, 20, 0, 1, 0, 0, 64, 1, 0, 0, 10, 0, 0, 5, 1, 1, 1, 1,
    ];
    b.modem(PROTO_IP, &pkt);
    let mut out = [0u8; 1500];
    assert_eq!(b.ppp.recv_ip(&mut out), Some(20));
    assert_eq!(&out[..20], &pkt);
    let tx = &mut b.tx;
    assert!(b.ppp.send_ip(&pkt, &mut |d: &[u8]| tx.extend_from_slice(d)));
    assert_eq!(b.uscita(), vec![(PROTO_IP, pkt.to_vec())]);
}

#[test]
fn ip_rifiutato_prima_dell_apertura() {
    let mut b = Banco::new();
    let tx = &mut b.tx;
    assert!(!b
        .ppp
        .send_ip(&[0x45; 20], &mut |d: &[u8]| tx.extend_from_slice(d)));
}

#[test]
fn echo_protocol_reject_e_chiusura() {
    let mut b = aperto();
    let r = b.modem(PROTO_LCP, &ctl(9, 4, &[9, 9, 9, 9, b'x']));
    assert_eq!(r, vec![(PROTO_LCP, ctl(10, 4, &[0, 0, 0, 0, b'x']))]);
    // IPv6CP (8057) non supportato: Protocol-Reject con il protocollo e il pacchetto.
    let r = b.modem(0x8057, &ctl(1, 1, &[]));
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].1[0], 8);
    assert_eq!(&r[0].1[4..6], &[0x80, 0x57]);
    let r = b.modem(PROTO_LCP, &ctl(5, 6, &[]));
    assert_eq!(r, vec![(PROTO_LCP, ctl(6, 6, &[]))]);
    assert_eq!(b.ppp.phase(), Phase::Terminated);
}

#[test]
fn rumore_e_fcs_errato_vengono_scartati() {
    let mut b = Banco::new();
    b.uscita();
    let mut w = wire(PROTO_LCP, &ctl(1, 1, &[]));
    let k = w.len() - 2;
    w[k] ^= 0x01; // FCS rovinato
    let tx = &mut b.tx;
    b.ppp.input(0, &w, &mut |d: &[u8]| tx.extend_from_slice(d));
    assert_eq!(b.ppp.scartati, 1);
    assert!(b.tx.is_empty());
    // Un XON (0x11) non preceduto da 7D in mezzo al frame è rumore: il frame resta valido.
    let mut w = wire(PROTO_LCP, &ctl(1, 2, &[]));
    w.insert(3, 0x11);
    let tx = &mut b.tx;
    b.ppp.input(0, &w, &mut |d: &[u8]| tx.extend_from_slice(d));
    assert_eq!(frames(&b.tx), vec![(PROTO_LCP, ctl(2, 2, &[]))]);
}

#[test]
fn ritrasmissione_e_resa_dopo_dieci_tentativi() {
    let mut b = Banco::new();
    b.uscita();
    for i in 1..=9u64 {
        let tx = &mut b.tx;
        b.ppp
            .tick(i * 1000, &mut |d: &[u8]| tx.extend_from_slice(d));
        assert_eq!(b.uscita().len(), 1, "ritrasmissione {i}");
    }
    let tx = &mut b.tx;
    b.ppp.tick(10_000, &mut |d: &[u8]| tx.extend_from_slice(d));
    assert_eq!(b.ppp.phase(), Phase::Dead);
}

#[test]
fn modem_senza_indirizzo_riceve_un_nak() {
    // Il peer propone 0.0.0.0 (non sa il suo indirizzo, come slirp): Nak con 10.64.64.64.
    let mut b = Banco::new();
    b.uscita();
    b.modem(PROTO_LCP, &ctl(2, 1, &[]));
    b.modem(PROTO_LCP, &ctl(1, 1, &[]));
    let r = b.modem(PROTO_IPCP, &ctl(1, 7, &[3, 6, 0, 0, 0, 0]));
    assert_eq!(r, vec![(PROTO_IPCP, ctl(3, 7, &[3, 6, 10, 64, 64, 64]))]);
    let r = b.modem(PROTO_IPCP, &ctl(1, 8, &[3, 6, 10, 64, 64, 64]));
    assert_eq!(r, vec![(PROTO_IPCP, ctl(2, 8, &[3, 6, 10, 64, 64, 64]))]);
}
