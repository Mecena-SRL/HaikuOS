//! Collegamento completo contro un access point simulato: rete aperta, WPA2, WPA3.
use haiku_wifi::mac::{self, parse_bss, Bss, Fail, Link, Scan, Security, Step};
use haiku_wifi::sae::{self, Sae};
use haiku_wifi::wpa::{self, ap, Akm, Gtk, Igtk};

const STA: [u8; 6] = [2, 0, 0, 0, 0, 1];
const AP: [u8; 6] = [2, 0, 0, 0, 0, 2];

/// Frame di gestione dall'AP verso di noi.
fn from_ap(sub: u8, body: &[u8]) -> Vec<u8> {
    let mut f = vec![sub << 4, 0, 0, 0];
    f.extend(STA);
    f.extend(AP);
    f.extend(AP);
    f.extend([0, 0]);
    f.extend(body);
    f
}

/// EAPOL dall'AP in un frame dati.
fn eapol(e: &[u8]) -> Vec<u8> {
    let mut f = from_ap(0, &[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e]);
    f[0] = 0x08;
    f[1] = 0x02;
    f.extend(e);
    f
}

fn beacon(ssid: &[u8], rsn: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 8];
    b.extend(100u16.to_le_bytes());
    b.extend((if rsn.is_empty() { 1u16 } else { 0x11 }).to_le_bytes());
    b.extend([0, ssid.len() as u8]);
    b.extend(ssid);
    b.extend([3, 1, 6]);
    b.extend(rsn);
    let mut f = from_ap(8, &b);
    f[4..10].copy_from_slice(&mac::BROADCAST);
    f
}

fn bss(sec: &[u8]) -> Bss {
    parse_bss(&beacon(b"Casa", sec), -40).unwrap()
}

#[test]
fn reti_trovate() {
    let b = bss(&wpa::RSN_IE);
    assert_eq!((b.ssid(), b.channel, b.security, b.bssid), (&b"Casa"[..], 6, Security::Wpa2, AP));
    assert_eq!(bss(&wpa::RSN_IE_SAE).security, Security::Wpa3);
    assert_eq!(bss(&[]).security, Security::Open);
    assert!(parse_bss(&from_ap(11, &[0; 20]), 0).is_none(), "non è un beacon");
    let mut s = Scan::<2>::default();
    for (i, r) in [(1u8, -70i8), (2, -30), (3, -50), (2, -35)] {
        let mut b = bss(&[]);
        b.bssid[5] = i;
        b.rssi = r;
        s.add(b);
    }
    let got: Vec<_> = s.iter().map(|b| (b.bssid[5], b.rssi)).collect();
    assert_eq!(got, [(2, -35), (3, -50)], "la più debole esce, stesso BSSID aggiornato");
}

#[test]
fn velocita_per_banda() {
    let mut out = [0u8; 256];
    let n = mac::assoc_request(&mut out, STA, AP, b"Casa", 6, &[], 1).unwrap();
    assert!(out[..n].windows(3).any(|w| w == [1, 8, 0x82]) && out[..n].ends_with(&[50, 4, 0x30, 0x48, 0x60, 0x6c]));
    let n = mac::assoc_request(&mut out, STA, AP, b"Casa", 36, &[], 1).unwrap();
    assert!(out[..n].ends_with(&[1, 8, 0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c]), "a 5 GHz niente CCK");
}

fn send(s: Step) -> usize {
    match s {
        Step::Send(n) => n,
        x => panic!("{x:?}"),
    }
}

#[test]
fn rete_aperta() {
    let mut out = [0u8; 512];
    let (mut l, s) = Link::start(bss(&[]), STA, b"", [9; 96], &mut out).unwrap();
    let n = send(s);
    assert_eq!((out[0], &out[24..30]), (0xb0, &[0, 0, 1, 0, 0, 0][..]), "autenticazione aperta");
    assert_eq!(n, 30);
    let n = send(l.receive(&from_ap(11, &[0, 0, 2, 0, 0, 0]), &mut out));
    assert_eq!(out[0], 0x00, "associazione");
    assert!(out[..n].windows(6).any(|w| w == b"\0\x04Casa"));
    assert_eq!(l.receive(&from_ap(1, &[1, 0, 0, 0, 1, 0xc0]), &mut out), Step::Up { send: 0, tk: None, gtk: None });
    assert!(l.up());
    assert_eq!(l.bss().1, 1, "AID senza i due bit alti");
}

#[test]
fn wpa2_completo() {
    let mut out = [0u8; 512];
    let (mut l, s) = Link::start(bss(&wpa::RSN_IE), STA, b"una password", [5; 96], &mut out).unwrap();
    send(s);
    // Frame di un'altra rete: ignorato.
    let mut other = from_ap(11, &[0, 0, 2, 0, 0, 0]);
    other[10] = 9;
    assert_eq!(l.receive(&other, &mut out), Step::Nothing);
    let n = send(l.receive(&from_ap(11, &[0, 0, 2, 0, 0, 0]), &mut out));
    assert!(out[..n].ends_with(&wpa::RSN_IE), "associazione con RSN");
    assert_eq!(l.receive(&from_ap(1, &[0x11, 0, 0, 0, 1, 0xc0]), &mut out), Step::Nothing);
    let (anonce, gtk) = ([0xa7; 32], Gtk { id: 1, key: [0x77; 16], rsc: 0 });
    let mut m = [0u8; 256];
    let k = ap::msg1(&mut m, 1, &anonce);
    let n = send(l.receive(&eapol(&m[..k]), &mut out));
    assert_eq!((out[0], out[1], &out[24..32]), (0x08, 0x01, &[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e][..]));
    let p = wpa::ptk(&wpa::pmk(b"una password", b"Casa"), AP, STA, &anonce, &[5; 32]);
    assert_eq!(ap::verify(&out[32..n], &p), Some([5; 32]), "messaggio 2 verificato dall'AP");
    let k = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    match l.receive(&eapol(&m[..k]), &mut out) {
        Step::Up { send, tk, gtk: g } => {
            assert_eq!((tk, g), (Some(p.tk), Some(gtk)));
            assert!(ap::verify(&out[32..send], &p).is_some());
        }
        x => panic!("{x:?}"),
    }
    assert!(l.up());
    // Rinnovo della chiave di gruppo: la nuova arriva al driver, con la risposta da mandare.
    let nuova = Gtk { id: 2, key: [0x78; 16], rsc: 0 };
    let k = ap::group1(&mut m, 3, &p, &nuova);
    match l.receive(&eapol(&m[..k]), &mut out) {
        Step::Group { send, gtk } => {
            assert_eq!(gtk, nuova);
            assert!(ap::verify(&out[32..send], &p).is_some());
        }
        x => panic!("{x:?}"),
    }
    // Password sbagliata, vista dall'AP: tace e poi ci stacca.
    let (mut l, _) = Link::start(bss(&wpa::RSN_IE), STA, b"sbagliata!", [5; 96], &mut out).unwrap();
    l.receive(&from_ap(11, &[0, 0, 2, 0, 0, 0]), &mut out);
    assert!(!l.keying());
    l.receive(&from_ap(1, &[0x11, 0, 0, 0, 1, 0xc0]), &mut out);
    assert!(l.keying());
    assert_eq!(l.receive(&from_ap(12, &[15, 0]), &mut out), Step::Down(Fail::Password));
    // Rifiuto dell'AP e password sbagliata.
    let (mut l, _) = Link::start(bss(&wpa::RSN_IE), STA, b"sbagliata!", [5; 96], &mut out).unwrap();
    assert_eq!(l.receive(&from_ap(11, &[0, 0, 2, 0, 17, 0]), &mut out), Step::Down(Fail::Refused(17)));
    let (mut l, _) = Link::start(bss(&wpa::RSN_IE), STA, b"sbagliata!", [5; 96], &mut out).unwrap();
    l.receive(&from_ap(11, &[0, 0, 2, 0, 0, 0]), &mut out);
    l.receive(&from_ap(1, &[0x11, 0, 0, 0, 1, 0xc0]), &mut out);
    let k = ap::msg1(&mut m, 1, &anonce);
    l.receive(&eapol(&m[..k]), &mut out);
    let k = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    assert_eq!(l.receive(&eapol(&m[..k]), &mut out), Step::Down(Fail::Password));
}

/// Autenticazione SAE dall'AP: algoritmo 3, `seq`, stato 0.
fn sae_from_ap(seq: u16, body: &[u8]) -> Vec<u8> {
    let mut b = vec![3, 0];
    b.extend(seq.to_le_bytes());
    b.extend([0, 0]);
    b.extend(body);
    from_ap(11, &b)
}

#[test]
fn wpa3_completo() {
    let mut out = [0u8; 512];
    let (mut l, s) = Link::start(bss(&wpa::RSN_IE_SAE), STA, b"una password", [5; 96], &mut out).unwrap();
    let n = send(s);
    let (seq, st, commit) = sae::parse_auth(&out[24..n]).unwrap();
    assert_eq!((seq, st), (1, 0));
    let mut a = Sae::new(sae::pwe_hnp(b"una password", AP, STA).unwrap(), AP, STA, false, [3; 32], [4; 32]).unwrap();
    a.process_commit(commit).unwrap();
    let mut c = [0u8; 98];
    a.commit(&[], &mut c).unwrap();
    let n = send(l.receive(&sae_from_ap(1, &c), &mut out));
    let (seq, _, confirm) = sae::parse_auth(&out[24..n]).unwrap();
    assert_eq!(seq, 2);
    let pmk = a.check_confirm(confirm).unwrap();
    let n = send(l.receive(&sae_from_ap(2, &a.confirm().unwrap()), &mut out));
    assert!(out[..n].ends_with(&wpa::RSN_IE_SAE), "associazione WPA3");
    l.receive(&from_ap(1, &[0x11, 0, 0, 0, 1, 0xc0]), &mut out);
    let (anonce, gtk, igtk) = ([0x33; 32], Gtk { id: 1, key: [0x11; 16], rsc: 0 }, Igtk { id: 4, ipn: 7, key: [0x22; 16] });
    let mut m = [0u8; 256];
    let k = ap::msg1_for(Akm::Sae, &mut m, 1, &anonce);
    send(l.receive(&eapol(&m[..k]), &mut out));
    let p = wpa::ptk_for(Akm::Sae, &pmk, AP, STA, &anonce, &[5; 32]);
    let k = ap::msg3_igtk(&mut m, 2, &anonce, &p, &gtk, Some(&igtk));
    assert!(matches!(l.receive(&eapol(&m[..k]), &mut out), Step::Up { tk: Some(t), .. } if t == p.tk));
    assert!(l.up());
    // Password sbagliata: la conferma dell'AP non torna.
    let (mut l, s) = Link::start(bss(&wpa::RSN_IE_SAE), STA, b"altra", [5; 96], &mut out).unwrap();
    let n = send(s);
    let mut a = Sae::new(sae::pwe_hnp(b"una password", AP, STA).unwrap(), AP, STA, false, [3; 32], [4; 32]).unwrap();
    a.process_commit(sae::parse_auth(&out[24..n]).unwrap().2).unwrap();
    a.commit(&[], &mut c).unwrap();
    send(l.receive(&sae_from_ap(1, &c), &mut out));
    assert_eq!(l.receive(&sae_from_ap(2, &a.confirm().unwrap()), &mut out), Step::Down(Fail::Password));
}
