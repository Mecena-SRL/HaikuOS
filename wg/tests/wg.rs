use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use haiku_wg::*;

fn key(b: u8) -> [u8; 32] { [b; 32] }

/// Pacchetto IPv4 minimo (20 byte di header + payload).
fn ipv4(payload: &[u8]) -> Vec<u8> {
    let len = 20 + payload.len();
    let mut p = vec![0x45, 0, (len >> 8) as u8, len as u8, 0, 0, 0, 0, 64, 17, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2];
    p.extend_from_slice(payload);
    p
}

fn pair() -> (Peer, Peer) {
    let (a, b) = (key(1), key(2));
    (Peer::new(a, public_key(&b), Some(key(9)), 7), Peer::new(b, public_key(&a), Some(key(9)), 8))
}

/// Handshake completo fra due nostri peer; ritorna (initiator, responder) con sessione confermata.
fn handshake() -> (Peer, Peer) {
    let (mut i, mut r) = pair();
    let mut m = [0u8; 256];
    let mut o = [0u8; 256];
    let n = i.initiate(key(3), tai64n(1_700_000_000, 0), &mut m).unwrap();
    let resp = match r.receive(key(4), 0, &m[..n], &mut o).unwrap() { Recv::Reply(x) => x.to_vec(), x => panic!("{x:?}") };
    let ka = match i.receive(key(5), 0, &resp, &mut m).unwrap() { Recv::Reply(x) => x.to_vec(), x => panic!("{x:?}") };
    assert_eq!(r.receive(key(6), 0, &ka, &mut o).unwrap(), Recv::Keepalive);
    assert!(i.established(0) && r.established(0));
    (i, r)
}

#[test]
fn dati_nei_due_sensi() {
    let (mut i, mut r) = handshake();
    let mut c = [0u8; 2048];
    let mut o = [0u8; 2048];
    for k in 0..2 {
        let (tx, rx) = if k == 0 { (&mut i, &mut r) } else { (&mut r, &mut i) };
        let p = ipv4(b"ciao haiku");
        let n = tx.encrypt(0, &p, &mut c).unwrap();
        assert_eq!(n % 16, 0);
        assert_eq!(rx.receive([0; 32], 0, &c[..n], &mut o).unwrap(), Recv::Packet(&p[..]));
    }
}

#[test]
fn replay_e_manomissione_rifiutati() {
    let (mut i, mut r) = handshake();
    let mut c = [0u8; 2048];
    let mut o = [0u8; 2048];
    let n = i.encrypt(0, &ipv4(b"x"), &mut c).unwrap();
    let pkt = c[..n].to_vec();
    r.receive([0; 32], 0, &pkt, &mut o).unwrap();
    assert_eq!(r.receive([0; 32], 0, &pkt, &mut o), Err(WgError::Replay));
    let n = i.encrypt(0, &ipv4(b"y"), &mut c).unwrap();
    c[n - 1] ^= 1;
    assert_eq!(r.receive([0; 32], 0, &c[..n], &mut o), Err(WgError::Decrypt));
}

#[test]
fn mac1_e_chiave_sbagliata_rifiutati() {
    let (mut i, mut r) = pair();
    let mut m = [0u8; 256];
    let mut o = [0u8; 256];
    let n = i.initiate(key(3), tai64n(1, 0), &mut m).unwrap();
    let mut bad = m[..n].to_vec();
    bad[120] ^= 1;
    assert_eq!(r.receive(key(4), 0, &bad, &mut o), Err(WgError::Mac1));
    // Un estraneo con chiave diversa non passa.
    let mut x = Peer::new(key(11), public_key(&key(2)), Some(key(9)), 1);
    let n = x.initiate(key(3), tai64n(2, 0), &mut m).unwrap();
    assert!(r.receive(key(4), 0, &m[..n], &mut o).is_err());
    // Timestamp vecchio (replay dell'handshake) rifiutato.
    let n = i.initiate(key(3), tai64n(5, 0), &mut m).unwrap();
    let first = m[..n].to_vec();
    r.receive(key(4), 0, &first, &mut o).unwrap();
    assert!(r.receive(key(4), 0, &first, &mut o).is_err());
}

fn bt(own: u8, peer: u8) -> Tunn {
    let peer_pub = PublicKey::from(&StaticSecret::from(key(peer)));
    Tunn::new(StaticSecret::from(key(own)), peer_pub, Some(key(9)), None, 100, None)
}

#[test]
fn interop_noi_iniziamo_boringtun_risponde() {
    let mut me = Peer::new(key(1), public_key(&key(2)), Some(key(9)), 7);
    let mut them = bt(2, 1);
    let mut m = [0u8; 2048];
    let mut d = [0u8; 2048];
    let n = me.initiate(key(3), tai64n(1_700_000_000, 0), &mut m).unwrap();
    let resp = match them.decapsulate(None, &m[..n], &mut d) { TunnResult::WriteToNetwork(x) => x.to_vec(), TunnResult::Err(e) => panic!("{e:?}"), _ => panic!("niente risposta") };
    let ka = match me.receive(key(5), 0, &resp, &mut m).unwrap() { Recv::Reply(x) => x.to_vec(), x => panic!("{x:?}") };
    assert!(matches!(them.decapsulate(None, &ka, &mut d), TunnResult::Done));
    // Noi -> boringtun
    let p = ipv4(b"da haiku");
    let n = me.encrypt(0, &p, &mut m).unwrap();
    match them.decapsulate(None, &m[..n], &mut d) { TunnResult::WriteToTunnelV4(x, _) => assert_eq!(x, &p[..]), _ => panic!("dati non ricevuti") }
    // boringtun -> noi
    let q = ipv4(b"da boringtun");
    let c = match them.encapsulate(&q, &mut d) { TunnResult::WriteToNetwork(x) => x.to_vec(), _ => panic!() };
    assert_eq!(me.receive([0; 32], 0, &c, &mut m).unwrap(), Recv::Packet(&q[..]));
}

#[test]
fn interop_boringtun_inizia_noi_rispondiamo() {
    let mut me = Peer::new(key(1), public_key(&key(2)), Some(key(9)), 7);
    let mut them = bt(2, 1);
    let mut m = [0u8; 2048];
    let mut d = [0u8; 2048];
    let init = match them.format_handshake_initiation(&mut d, false) { TunnResult::WriteToNetwork(x) => x.to_vec(), _ => panic!() };
    let resp = match me.receive(key(4), 0, &init, &mut m).unwrap() { Recv::Reply(x) => x.to_vec(), x => panic!("{x:?}") };
    // boringtun conferma con keepalive (o subito i dati in coda).
    let ka = match them.decapsulate(None, &resp, &mut d) { TunnResult::WriteToNetwork(x) => x.to_vec(), _ => panic!("niente keepalive") };
    assert_eq!(me.receive([0; 32], 0, &ka, &mut m).unwrap(), Recv::Keepalive);
    let q = ipv4(b"da boringtun");
    let c = match them.encapsulate(&q, &mut d) { TunnResult::WriteToNetwork(x) => x.to_vec(), _ => panic!() };
    assert_eq!(me.receive([0; 32], 0, &c, &mut m).unwrap(), Recv::Packet(&q[..]));
    let p = ipv4(b"da haiku");
    let n = me.encrypt(0, &p, &mut m).unwrap();
    match them.decapsulate(None, &m[..n], &mut d) { TunnResult::WriteToTunnelV4(x, _) => assert_eq!(x, &p[..]), _ => panic!() }
}
