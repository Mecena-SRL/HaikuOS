//! Dati dopo il collegamento, contro un access point simulato con le sue chiavi.
use haiku_wifi::ar9271::rx::Frame;
use haiku_wifi::mac::{parse_bss, Link, Step};
use haiku_wifi::traffic::{Got, Traffic};
use haiku_wifi::wpa::{self, ap, Akm, Gtk, Igtk, Ptk};
use haiku_wifi::{ccmp, htc, sae};

const STA: [u8; 6] = [2, 0, 0, 0, 0, 1];
const AP: [u8; 6] = [2, 0, 0, 0, 0, 2];
const PC: [u8; 6] = [2, 0, 0, 0, 0, 3];
const ALL: [u8; 6] = [0xff; 6];
const G1: Gtk = Gtk { id: 1, key: [0x77; 16], rsc: 0 };

struct Ap {
    ptk: Option<Ptk>,
    pn: u64,
    seq: u16,
}

impl Ap {
    fn frame(&mut self, fc: [u8; 2], to: [u8; 6], from: [u8; 6], body: &[u8], key: Option<(&[u8; 16], u8)>) -> Vec<u8> {
        self.seq += 1;
        let mut f = vec![fc[0], fc[1], 0, 0];
        [to, AP, from].iter().for_each(|a| f.extend(a));
        f.extend((self.seq << 4).to_le_bytes());
        if fc[0] & 0x80 != 0 && fc[0] & 0xc == 8 {
            f.extend([5, 0]);
        }
        let Some((k, id)) = key else {
            f.extend(body);
            return f;
        };
        f.extend([0; 8]);
        f.extend(body);
        let n = f.len();
        f.extend([0; 8]);
        self.pn += 1;
        ccmp::encrypt(k, id, self.pn, &mut f, n).unwrap();
        f
    }
    fn data(&mut self, to: [u8; 6], ty: [u8; 2], p: &[u8], key: Option<(&[u8; 16], u8)>) -> Vec<u8> {
        self.frame([0x08, 0x02], to, PC, &[&[0xaa, 0xaa, 3, 0, 0, 0], &ty[..], p].concat(), key)
    }
}

/// Traffico su una rete `sec` già collegata.
fn up(sec: &[u8]) -> (Traffic, Ap) {
    let mut a = Ap { ptk: None, pn: 0, seq: 0 };
    let mut b = vec![0u8; 12];
    b[10] = if sec.is_empty() { 1 } else { 0x11 };
    b.extend(b"\0\x04Casa\x03\x01\x06");
    b.extend(sec);
    let bss = parse_bss(&a.frame([0x80, 0], ALL, AP, &b, None), -40).unwrap();
    let mut out = [0u8; 512];
    let wpa3 = sec == wpa::RSN_IE_SAE;
    let (mut l, s) = Link::start(bss, STA, b"una password", [5; 96], &mut out).unwrap();
    let mut pmk = wpa::pmk(b"una password", b"Casa");
    if wpa3 {
        let Step::Send(n) = s else { panic!() };
        let mut x = sae::Sae::new(sae::pwe_hnp(b"una password", AP, STA).unwrap(), AP, STA, false, [3; 32], [4; 32]).unwrap();
        x.process_commit(sae::parse_auth(&out[24..n]).unwrap().2).unwrap();
        let mut c = [0u8; 98];
        x.commit(&[], &mut c).unwrap();
        let Step::Send(n) = l.receive(&a.frame([0xb0, 0], STA, AP, &[&[3, 0, 1, 0, 0, 0], &c[..]].concat(), None), &mut out) else { panic!() };
        pmk = x.check_confirm(sae::parse_auth(&out[24..n]).unwrap().2).unwrap();
        l.receive(&a.frame([0xb0, 0], STA, AP, &[&[3, 0, 2, 0, 0, 0], &x.confirm().unwrap()[..]].concat(), None), &mut out);
    } else {
        l.receive(&a.frame([0xb0, 0], STA, AP, &[0, 0, 2, 0, 0, 0], None), &mut out);
    }
    let s = l.receive(&a.frame([0x10, 0], STA, AP, &[1, 0, 0, 0, 1, 0xc0], None), &mut out);
    if sec.is_empty() {
        assert_eq!(s, Step::Up { send: 0, tk: None, gtk: None });
        return (Traffic::new(l, None, None, 0), a);
    }
    let akm = if wpa3 { Akm::Sae } else { Akm::Psk };
    let p = wpa::ptk_for(akm, &pmk, AP, STA, &[7; 32], &[5; 32]);
    a.ptk = Some(p);
    let mut m = [0u8; 256];
    let n = ap::msg1_for(akm, &mut m, 1, &[7; 32]);
    l.receive(&a.data(STA, [0x88, 0x8e], &m[..n], None), &mut out);
    let n = ap::msg3_igtk(&mut m, 2, &[7; 32], &p, &G1, wpa3.then_some(&Igtk { id: 4, ipn: 0, key: [9; 16] }));
    let Step::Up { tk, gtk, .. } = l.receive(&a.data(STA, [0x88, 0x8e], &m[..n], None), &mut out) else { panic!() };
    assert_eq!((tk, gtk), (Some(p.tk), Some(G1)));
    (Traffic::new(l, tk, gtk, 0), a)
}

fn rx(t: &mut Traffic, f: &[u8]) -> (Got, Vec<u8>) {
    let (mut f, mut eth, mut out) = (f.to_vec(), [0u8; 1514], [0u8; 1600]);
    let g = t.receive(&mut f, &mut eth, &mut out, 0);
    let v = match g {
        Got::Ethernet(n) => eth[..n].to_vec(),
        Got::Send(n) => out[..n].to_vec(),
        _ => vec![],
    };
    (g, v)
}

/// Contenuto di una trama nostra, decifrata con `k`.
fn open(k: &[u8; 16], f: &[u8]) -> (Vec<u8>, u64) {
    let mut f = f.to_vec();
    let ((a, b), pn) = ccmp::decrypt(k, None, &mut f).unwrap();
    (f[a..b].to_vec(), pn)
}

fn eth(to: [u8; 6], from: [u8; 6], n: usize) -> Vec<u8> {
    [&to[..], &from, &[8, 0], &vec![0x5a; n]].concat()
}

#[test]
fn aperta_andata_e_ritorno() {
    let (mut t, mut a) = up(&[]);
    let mut out = [0u8; 1600];
    let n = t.send(&eth(PC, STA, 1500), &mut out).unwrap();
    assert_eq!((n, &out[..2]), (24 + 8 + 1500, &[8, 1][..]));
    assert_eq!((&out[4..10], &out[10..16], &out[16..22]), (&AP[..], &STA[..], &PC[..]));
    assert_eq!(&out[24..32], &[0xaa, 0xaa, 3, 0, 0, 0, 8, 0]);
    assert!(t.send(&eth(PC, STA, 1501), &mut out).is_none());
    let f = a.data(STA, [8, 0], &[0x5a; 100], None);
    assert_eq!(rx(&mut t, &f), (Got::Ethernet(114), eth(STA, PC, 100)));
    // La stessa ripetuta dalla radio, un pezzo, una per altri, una cifrata.
    let mut r = f.clone();
    r[1] |= 8;
    assert_eq!(rx(&mut t, &r).0, Got::Nothing);
    let mut g = a.data(STA, [8, 0], &[1; 9], None);
    g[1] |= 4;
    assert_eq!(rx(&mut t, &g).0, Got::Nothing);
    assert_eq!(rx(&mut t, &a.data(PC, [8, 0], &[1; 9], None)).0, Got::Nothing);
    assert_eq!(rx(&mut t, &a.data(STA, [8, 0], &[1; 9], Some((&[1; 16], 0)))).0, Got::Nothing);
    // La nostra a tutti, rimandata dall'AP.
    let f = a.frame([8, 2], ALL, STA, &[0xaa, 0xaa, 3, 0, 0, 0, 8, 6, 1, 1], None);
    assert_eq!(rx(&mut t, &f).0, Got::Nothing);
    assert_eq!(rx(&mut t, &a.frame([0xc0, 0], STA, AP, &[7, 0], None)).0, Got::Down);
}

#[test]
fn wpa2_cifrata() {
    let (mut t, mut a) = up(&wpa::RSN_IE);
    let tk = a.ptk.unwrap().tk;
    let mut out = [0u8; 1600];
    for pn in 1..4 {
        let n = t.send(&eth(PC, STA, 60), &mut out).unwrap();
        let (p, got) = open(&tk, &out[..n]);
        assert_eq!((got, &p[6..8], p.len()), (pn, &[8, 0][..], 68));
    }
    let f = a.data(STA, [8, 0], &[0x5a; 100], Some((&tk, 0)));
    assert_eq!(rx(&mut t, &f), (Got::Ethernet(114), eth(STA, PC, 100)));
    assert_eq!(rx(&mut t, &f).0, Got::Nothing, "replay");
    let g = a.data(ALL, [8, 0], &[0x5a; 50], Some((&G1.key, 1)));
    assert_eq!(rx(&mut t, &g), (Got::Ethernet(64), eth(ALL, PC, 50)));
    assert_eq!(rx(&mut t, &g).0, Got::Nothing, "replay di gruppo");
    // La chiave di gruppo l'hanno tutti: non apre trame per noi solo.
    assert_eq!(rx(&mut t, &a.data(STA, [8, 0], &[1; 9], Some((&G1.key, 1)))).0, Got::Nothing);
    assert_eq!(rx(&mut t, &a.data(STA, [8, 0], &[1; 9], None)).0, Got::Nothing, "in chiaro");
    let q = a.frame([0x88, 2], STA, PC, &[0xaa, 0xaa, 3, 0, 0, 0, 8, 0, 1, 2], Some((&tk, 0)));
    assert_eq!(rx(&mut t, &q).0, Got::Ethernet(16), "con priorità");
}

#[test]
fn chiavi_rinnovate() {
    let (mut t, mut a) = up(&wpa::RSN_IE);
    let p = a.ptk.unwrap();
    let (mut m, mut out) = ([0u8; 256], [0u8; 1600]);
    let n = t.send(&eth(PC, STA, 60), &mut out).unwrap();
    assert_eq!(open(&p.tk, &out[..n]).1, 1);
    // Messaggio 3 ripetuto in chiaro: risposta in chiaro, e il contatore non riparte.
    let k = ap::msg3(&mut m, 3, &[7; 32], &p, &G1);
    let (g, r) = rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], None));
    assert!(matches!(g, Got::Send(_)) && ap::verify(&r[32..], &p).is_some());
    let n = t.send(&eth(PC, STA, 60), &mut out).unwrap();
    assert_eq!(open(&p.tk, &out[..n]).1, 2, "KRACK");
    // Messaggio 1 in chiaro e firma falsa: ignorati.
    let k = ap::msg1(&mut m, 9, &[8; 32]);
    assert_eq!(rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], None)).0, Got::Nothing);
    let bad = Ptk { kck: [0; 16], ..p };
    let k = ap::group1(&mut m, 9, &bad, &G1);
    assert_eq!(rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], None)).0, Got::Nothing);
    // Chiave di gruppo nuova: vale da subito, da dopo il contatore dell'AP.
    let g2 = Gtk { id: 2, key: [0x88; 16], rsc: 0 };
    let k = ap::group1(&mut m, 4, &p, &g2);
    let (g, r) = rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], Some((&p.tk, 0))));
    assert!(matches!(g, Got::Send(_)) && ap::verify(&open(&p.tk, &r).0[8..], &p).is_some());
    assert_eq!(rx(&mut t, &a.data(ALL, [8, 0], &[1; 9], Some((&g2.key, 2)))).0, Got::Ethernet(23));
    // Chiave di coppia nuova: il messaggio 4 parte con la vecchia, i dati dopo con la nuova.
    let new = wpa::ptk(&wpa::pmk(b"una password", b"Casa"), AP, STA, &[6; 32], &[5; 32]);
    let k = ap::msg1(&mut m, 5, &[6; 32]);
    assert!(matches!(rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], Some((&p.tk, 0)))).0, Got::Send(_)));
    let k = ap::msg3(&mut m, 6, &[6; 32], &new, &g2);
    let (_, r) = rx(&mut t, &a.data(STA, [0x88, 0x8e], &m[..k], Some((&p.tk, 0))));
    assert!(ap::verify(&open(&p.tk, &r).0[8..], &new).is_some());
    let n = t.send(&eth(PC, STA, 60), &mut out).unwrap();
    assert_eq!(open(&new.tk, &out[..n]).1, 1);
    a.pn = 0;
    assert_eq!(rx(&mut t, &a.data(STA, [8, 0], &[1; 9], Some((&new.tk, 0)))).0, Got::Ethernet(23));
}

#[test]
fn wpa3_non_si_stacca_con_una_trama_falsa() {
    let (mut t, mut a) = up(&wpa::RSN_IE_SAE);
    let tk = a.ptk.unwrap().tk;
    let mut out = [0u8; 1600];
    let ask = |t: &mut Traffic, out: &mut [u8], now| match t.tick(now, out) {
        Got::Send(n) => {
            let b = open(&tk, &out[..n]).0;
            assert_eq!((out[0], &b[..2]), (0xd0, &[8, 0][..]));
            [b[2], b[3]]
        }
        x => panic!("{x:?}"),
    };
    assert_eq!(rx(&mut t, &a.frame([0xc0, 0], STA, AP, &[7, 0], None)).0, Got::Nothing);
    let id = ask(&mut t, &mut out, 0);
    assert_eq!(t.tick(100, &mut out), Got::Nothing);
    assert_eq!(ask(&mut t, &mut out, 200), id, "ripetuta");
    assert_eq!(rx(&mut t, &a.frame([0xd0, 0], STA, AP, &[8, 1, id[0], id[1]], Some((&tk, 0)))).0, Got::Nothing);
    assert_eq!(t.tick(5_000, &mut out), Got::Nothing, "l'AP ci conosce");
    // Alla domanda dell'AP si risponde.
    let (g, r) = rx(&mut t, &a.frame([0xd0, 0], STA, AP, &[8, 0, 3, 4], Some((&tk, 0))));
    assert!(matches!(g, Got::Send(_)));
    assert_eq!(open(&tk, &r).0, [8, 1, 3, 4]);
    // L'AP non risponde più: è vero.
    rx(&mut t, &a.frame([0xa0, 0], ALL, AP, &[7, 0], None));
    ask(&mut t, &mut out, 0);
    assert_eq!(t.tick(1_001, &mut out), Got::Down);
    let (mut t, mut a) = up(&wpa::RSN_IE_SAE);
    assert_eq!(rx(&mut t, &a.frame([0xc0, 0], STA, AP, &[7, 0], Some((&tk, 0)))).0, Got::Down, "firmata");
}

#[test]
fn silenzio() {
    let (mut t, _) = up(&[]);
    let mut out = [0u8; 64];
    assert_eq!(t.tick(10_000, &mut out), Got::Nothing);
    assert_eq!(t.tick(10_001, &mut out), Got::Down);
    t.back(10_001);
    assert_eq!(t.tick(10_002, &mut out), Got::Nothing);
    assert_eq!((t.away(true, &mut out), &out[..2]), (24, &[0x48, 0x11][..]));
}

#[test]
fn flusso_e_riempimento_del_chip() {
    // Un pacchetto a cavallo di due trasferimenti.
    let mut s = vec![];
    for n in [5usize, 9] {
        s.extend((n as u16).to_le_bytes());
        s.extend([0, 0x4e]);
        s.extend(vec![n as u8; n]);
        s.resize((s.len() + 3) & !3, 0);
    }
    let mut at = 0;
    assert_eq!(htc::rx_next(&s[..18], &mut at), Some(4..9));
    assert_eq!((htc::rx_next(&s[..18], &mut at), at), (None, 12));
    assert_eq!(htc::rx_next(&s, &mut at), Some(16..25));
    assert_eq!((htc::rx_next(&s, &mut at), at), (None, s.len()));
    at = 1;
    assert_eq!((htc::rx_next(&s, &mut at), at), (None, s.len()), "flusso rotto");
    // Intestazione QoS di 26 byte: il chip ne mette altri 2.
    let mut d = vec![0x88u8, 2];
    d.resize(26, 1);
    d.extend([0xee, 0xee, 7, 8]);
    let mut f = Frame { tsf: 0, status: 0x18, rssi: 0, rate: 0, data: &d };
    let mut out = [0u8; 64];
    assert!(f.good());
    assert_eq!((f.unpad(&mut out), &out[24..28]), (Some(28), &[1, 1, 7, 8][..]));
    f = Frame { status: 9, data: &d[..24], ..f };
    assert!(!f.good());
    assert_eq!(f.unpad(&mut out), Some(24));
}
