use haiku_wifi::ccmp::{self, CcmpError};
use haiku_wifi::wpa::{self, ap, pmk, prf, Gtk, Install, Supplicant, WpaError};

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn pmk_vettore_ieee() {
    // IEEE 802.11i, allegato H.4.
    assert_eq!(pmk(b"password", b"IEEE").to_vec(), hex("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e"));
}

#[test]
fn prf_vettore_ieee() {
    // IEEE 802.11, allegato J.3 (PRF-512, test 1).
    let mut out = [0u8; 64];
    prf(&[0x0b; 20], b"prefix", b"Hi There", &mut out);
    assert_eq!(
        out.to_vec(),
        hex("bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a")
    );
}

/// Trama di gestione protetta: IEEE 802.11-2012, M.9.2.
#[test]
fn ccmp_gestione_protetta() {
    let hex = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
    let tk: [u8; 16] = hex("66ed21042f9f26d7115706e40414cf2e").try_into().unwrap();
    let head = hex("c00000000200000001000200000000000200000000006000");
    let mut f = [&head[..], &[0; 8], &[2, 0], &[0; 8]].concat();
    let n = f.len() - 8;
    let n = ccmp::encrypt(&tk, 0, 1, &mut f, n).unwrap();
    assert_eq!(f[32..n], hex("1d07cafd0409bb8bafef"));
    let ((a, b), pn) = ccmp::decrypt(&tk, None, &mut f[..n]).unwrap();
    assert_eq!((&f[a..b], pn), (&[2u8, 0][..], 1));
    // Le trame di controllo non si cifrano.
    let mut c = [0u8; 64];
    c[0] = 0xb4;
    assert!(ccmp::encrypt(&tk, 0, 1, &mut c, 40).is_err());
}

#[test]
fn ccmp_vettore_ieee() {
    // IEEE 802.11i, allegato H.6.4.
    let tk: [u8; 16] = hex("c97c1f67ce371185514a8a19f2bdd52f").try_into().unwrap();
    let pn = 0xB5039776E70C;
    let hdr = hex("08 48 c3 2c 0f d2 e1 28 a5 7c 50 30 f1 84 44 08 ab ae a5 b8 fc ba 80 33");
    let data = hex("f8 ba 1a 55 d0 2f 85 ae 96 7b b6 2f b6 cd a8 eb 7e 78 a0 50");
    let mut f = hdr.clone();
    f.extend_from_slice(&[0; 8]);
    f.extend_from_slice(&data);
    let len = f.len();
    f.extend_from_slice(&[0; 8]);
    let n = ccmp::encrypt(&tk, 0, pn, &mut f, len).unwrap();
    assert_eq!(n, f.len());
    assert_eq!(f[24..32].to_vec(), hex("0c e7 00 20 76 97 03 b5"));
    assert_eq!(f[32..].to_vec(), hex("f3 d0 a2 fe 9a 3d bf 23 42 a6 43 e4 32 46 e8 0c 3c 04 d0 19 78 45 ce 0b 16 f9 76 23"));
    let mut g = f.clone();
    let ((a, b), got_pn) = ccmp::decrypt(&tk, None, &mut g).unwrap();
    assert_eq!(g[a..b].to_vec(), data);
    assert_eq!(got_pn, pn);
    // Replay e manomissione.
    assert_eq!(ccmp::decrypt(&tk, Some(pn), &mut f.clone()), Err(CcmpError::Replay));
    let mut t = f.clone();
    t[40] ^= 1;
    assert_eq!(ccmp::decrypt(&tk, None, &mut t), Err(CcmpError::Mic));
}

const AA: [u8; 6] = [0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5];
const SPA: [u8; 6] = [0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb5];

#[test]
fn handshake_completo_e_chiave_di_gruppo() {
    let pm = pmk(b"una password lunga", b"Casa");
    let mut s = Supplicant::new(pm, SPA, AA, [0x5a; 32]);
    let anonce = [0xa7; 32];
    let gtk = Gtk { id: 1, key: [0x77; 16], rsc: 0 };
    let (mut m, mut out) = ([0u8; 256], [0u8; 256]);
    let n = ap::msg1(&mut m, 1, &anonce);
    let r = match s.receive(&m[..n], &mut out).unwrap() { Install::Reply(r) => r, x => panic!("{x:?}") };
    // L'AP calcola la stessa PTK dallo SNonce e verifica il messaggio 2.
    let snonce = Key2(&out[..r]).snonce();
    let p = wpa::ptk(&pm, AA, SPA, &anonce, &snonce);
    assert_eq!(ap::verify(&out[..r], &p), Some([0x5a; 32]));
    let n = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    match s.receive(&m[..n], &mut out).unwrap() {
        Install::Keys { reply, tk, gtk: g, .. } => {
            assert_eq!(tk, p.tk);
            assert_eq!(g, gtk);
            assert!(ap::verify(&out[..reply], &p).is_some());
        }
        x => panic!("{x:?}"),
    }
    assert!(s.established());
    // Messaggio 3 ripetuto: replay.
    assert_eq!(s.receive(&m[..n], &mut out), Err(WpaError::Replay));
    // Nuova chiave di gruppo.
    let g2 = Gtk { id: 2, key: [0x88; 16], rsc: 0 };
    let n = ap::group1(&mut m, 3, &p, &g2);
    assert!(matches!(s.receive(&m[..n], &mut out).unwrap(), Install::Group { gtk, .. } if gtk == g2));
}

struct Key2<'a>(&'a [u8]);
impl Key2<'_> {
    fn snonce(&self) -> [u8; 32] {
        self.0[17..49].try_into().unwrap()
    }
}

#[test]
fn password_sbagliata_e_manomissioni() {
    let anonce = [0xa7; 32];
    let gtk = Gtk { id: 1, key: [0x77; 16], rsc: 0 };
    let (mut m, mut out) = ([0u8; 256], [0u8; 256]);
    // L'AP ha un'altra password: il messaggio 3 non passa la verifica.
    let mut s = Supplicant::new(pmk(b"sbagliata!", b"Casa"), SPA, AA, [0x5a; 32]);
    let n = ap::msg1(&mut m, 1, &anonce);
    s.receive(&m[..n], &mut out).unwrap();
    let p = wpa::ptk(&pmk(b"giusta!!", b"Casa"), AA, SPA, &anonce, &[0x5a; 32]);
    let n = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    assert_eq!(s.receive(&m[..n], &mut out), Err(WpaError::Mic));
    // Password giusta ma frame alterato.
    let pm = pmk(b"giusta!!", b"Casa");
    let mut s = Supplicant::new(pm, SPA, AA, [0x5a; 32]);
    let n = ap::msg1(&mut m, 1, &anonce);
    s.receive(&m[..n], &mut out).unwrap();
    let n = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    let mut bad = m[..n].to_vec();
    bad[n - 3] ^= 1;
    assert_eq!(s.receive(&bad, &mut out), Err(WpaError::Mic));
    // Messaggio 3 senza messaggio 1: fuori sequenza.
    let mut fresh = Supplicant::new(pm, SPA, AA, [0x5a; 32]);
    assert_eq!(fresh.receive(&m[..n], &mut out), Err(WpaError::State));
    // Frame troncato.
    assert_eq!(s.receive(&m[..50], &mut out), Err(WpaError::Malformed));
}
