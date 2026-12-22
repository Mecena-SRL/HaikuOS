//! SAE: vettori di IEEE 802.11-2020 allegato J.10 (gli stessi dei test di hostapd) e scambi completi.
use haiku_wifi::sae::{self, Sae, SaeError};
use p256::elliptic_curve::sec1::ToEncodedPoint;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}
fn h32(s: &str) -> [u8; 32] {
    hex(s).try_into().unwrap()
}

const A1: [u8; 6] = [0x4d, 0x3f, 0x2f, 0xff, 0xe3, 0x87];
const A2: [u8; 6] = [0xa5, 0xd8, 0xaa, 0x95, 0x8e, 0x3c];

#[test]
fn hunting_and_pecking_vettore_ieee() {
    let pwe = sae::pwe_hnp(b"mekmitasdigoat", A1, A2).unwrap();
    let rand = h32("992465fd3daa3c60aa6565b7f62a2a7f2e12dd12f198faf4fbed89d7ff1ace94");
    let mask = h32("9507a90f777a044d6a0830b91ea3d5dd70bece44e1acffb86983b5e1bf9fb322");
    let mut s = Sae::new(pwe, A1, A2, false, rand, mask).unwrap();
    let mut c = [0u8; 98];
    assert_eq!(s.commit(&[], &mut c), Ok(98));
    assert_eq!(c.to_vec(), hex("13002e2c0f0db52440ad146d967114ce005ce1eab0aa2c2e5c2871b774f6c2575c65d5ad9e00829707aa36ba8b859738fc961d08243505f47c035376d7ac4bc8d7b95083bf43827d0fc31ed778dd3671fd21a46d1091d64b6f9a1e1272621325dbe1"));
    let peer = hex("1300591b96f3397fb945100848e7b550543b6720d88337ee93fc49fd6df7e08b5223e71b9bb048d3873f20556953a96c91536fd8ee6ca9b4a68a148b056a909be03e83ae208f60f8ef5537858074db06687032399862999b511e0a1552a5fea317c2");
    s.process_commit(&peer).unwrap();
    assert_eq!(s.kck().to_vec(), hex("1e733f6d9bd53256287304338831b09a39406d121017073a5c30db36f36cb81a"));
    assert_eq!(s.pmkid().to_vec(), hex("8747a600eea3f9f22475df58ca1e5498"));
    // Il vettore non ha la conferma del peer: la PMK si legge direttamente.
    assert_eq!(s.pmk_unchecked().to_vec(), hex("4e4dfab1a2dd8ac1a91790f953faaa452ae5c6873ab75b63605ba663f8a7fe59"));
}

#[test]
fn h2e_vettore_ieee() {
    let pt = sae::pt(b"byteme", b"mekmitasdigoat", Some(b"psk4internet"));
    let pwe = sae::pwe_h2e(&pt, [0x00, 0x09, 0x5b, 0x66, 0xec, 0x1e], [0x00, 0x0b, 0x6b, 0xd9, 0x02, 0x46]);
    let e = pwe.to_encoded_point(false);
    assert_eq!(e.x().unwrap().to_vec(), hex("c93049b9e64000f848201649e999f2b5c22dea69b5632c9df4d633b8aa1f6c1e"));
    assert_eq!(e.y().unwrap().to_vec(), hex("73634e94b53d82e7383a8d258199d9dc1a5ee8269d060382ccbf33e614ff59a0"));
}

fn scambio(pw_sta: &[u8], pw_ap: &[u8], h2e: bool) -> (Sae, Sae) {
    let (sta, ap) = ([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]);
    let pwe = |pw: &[u8]| if h2e { sae::pwe_h2e(&sae::pt(b"casa", pw, None), sta, ap) } else { sae::pwe_hnp(pw, sta, ap).unwrap() };
    let mut s = Sae::new(pwe(pw_sta), sta, ap, h2e, [7; 32], [8; 32]).unwrap();
    let mut a = Sae::new(pwe(pw_ap), ap, sta, h2e, [5; 32], [6; 32]).unwrap();
    let (mut cs, mut ca) = ([0u8; 98], [0u8; 98]);
    s.commit(&[], &mut cs).unwrap();
    a.commit(&[], &mut ca).unwrap();
    s.process_commit(&ca).unwrap();
    a.process_commit(&cs).unwrap();
    (s, a)
}

#[test]
fn scambio_completo() {
    for h2e in [true, false] {
        let (mut s, mut a) = scambio(b"una password", b"una password", h2e);
        let (fs, fa) = (s.confirm().unwrap(), a.confirm().unwrap());
        let pmk_ap = a.check_confirm(&fs).unwrap();
        let pmk_sta = s.check_confirm(&fa).unwrap();
        assert_eq!(pmk_ap, pmk_sta);
        assert_eq!(s.pmkid(), a.pmkid());
    }
}

#[test]
fn password_sbagliata_e_riflessione() {
    let (mut s, a) = scambio(b"giusta", b"sbagliata", true);
    assert_eq!(a.check_confirm(&s.confirm().unwrap()), Err(SaeError::Confirm));
    // Il nostro commit rimandato indietro va rifiutato.
    let mut own = [0u8; 98];
    s.commit(&[], &mut own).unwrap();
    assert_eq!(s.process_commit(&own), Err(SaeError::Invalid));
    // Gruppo diverso, elemento fuori dalla curva.
    let mut bad = own;
    bad[0] = 20;
    assert_eq!(s.process_commit(&bad), Err(SaeError::Group));
    let mut bad = own;
    bad[97] ^= 1;
    assert_eq!(s.process_commit(&bad), Err(SaeError::Invalid));
}

#[test]
fn frame_di_autenticazione() {
    let mut b = [0u8; 64];
    let n = sae::auth_body(1, sae::STATUS_H2E, &[1, 2, 3], &mut b).unwrap();
    assert_eq!(sae::parse_auth(&b[..n]), Some((1, sae::STATUS_H2E, &[1u8, 2, 3][..])));
}

#[test]
fn wpa3_completo_sae_piu_4way_con_igtk() {
    use haiku_wifi::wpa::{ap, ptk_for, Akm, Gtk, Igtk, Install, Supplicant, WpaError};
    let (sta, apm) = ([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]);
    let pt = sae::pt(b"casa", b"una password", None);
    let mut s = Sae::new(sae::pwe_h2e(&pt, sta, apm), sta, apm, true, [7; 32], [8; 32]).unwrap();
    let mut a = Sae::new(sae::pwe_h2e(&pt, apm, sta), apm, sta, true, [5; 32], [6; 32]).unwrap();
    let (mut cs, mut ca) = ([0u8; 98], [0u8; 98]);
    s.commit(&[], &mut cs).unwrap();
    a.commit(&[], &mut ca).unwrap();
    s.process_commit(&ca).unwrap();
    a.process_commit(&cs).unwrap();
    let pmk_ap = a.check_confirm(&s.confirm().unwrap()).unwrap();
    let pmk = s.check_confirm(&a.confirm().unwrap()).unwrap();

    let gtk = Gtk { id: 1, key: [0x11; 16], rsc: 0 };
    let igtk = Igtk { id: 4, ipn: 7, key: [0x22; 16] };
    let anonce = [0x33; 32];
    let (mut m, mut out) = ([0u8; 256], [0u8; 256]);
    let mut c = Supplicant::with_akm(Akm::Sae, pmk, sta, apm, [0x44; 32]);
    let n = ap::msg1_for(Akm::Sae, &mut m, 1, &anonce);
    let r = match c.receive(&m[..n], &mut out).unwrap() { Install::Reply(r) => r, x => panic!("{x:?}") };
    let p = ptk_for(Akm::Sae, &pmk_ap, apm, sta, &anonce, &[0x44; 32]);
    assert_eq!(ap::verify(&out[..r], &p), Some([0x44; 32]));
    // Il messaggio 2 annuncia l'AKM SAE.
    assert!(out[..r].windows(4).any(|w| w == [0x00, 0x0f, 0xac, 8]));

    // Senza IGTK il messaggio 3 di WPA3 va rifiutato.
    let n = ap::msg3(&mut m, 2, &anonce, &p, &gtk);
    assert_eq!(c.receive(&m[..n], &mut out), Err(WpaError::KeyData));
    let n = ap::msg3_igtk(&mut m, 3, &anonce, &p, &gtk, Some(&igtk));
    match c.receive(&m[..n], &mut out).unwrap() {
        Install::Keys { reply, tk, gtk: g, igtk: i } => {
            assert_eq!((tk, g, i), (p.tk, gtk, Some(igtk)));
            assert!(ap::verify(&out[..reply], &p).is_some());
        }
        x => panic!("{x:?}"),
    }
    // Un messaggio WPA2 (versione 2) non passa su una sessione WPA3.
    let n = ap::msg1(&mut m, 9, &anonce);
    assert_eq!(c.receive(&m[..n], &mut out), Err(WpaError::Malformed));
}
