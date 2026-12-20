use haiku_trama::*;

fn s(n: u8) -> [u8; 32] {
    [n; 32]
}

/// Alice scrive a Bob: restituisce le due sessioni e l'ad.
fn pair() -> (Session, Session, Vec<u8>) {
    let (a, b) = (Identity::new(s(1)), Identity::new(s(2)));
    let spk = s(3);
    let bundle = Bundle::new(&b, &spk);
    let (sk, eph_pub) = start(&a, &s(4), &bundle).unwrap();
    let sk_b = accept(&b, &spk, &a.public(), &eph_pub).unwrap();
    assert_eq!(sk, sk_b);
    let ad = [a.public().address(), b.public().address()].concat();
    (Session::alice(sk, bundle.spk, s(5)).unwrap(), Session::bob(sk_b, spk), ad)
}

#[test]
fn andata_e_ritorno() {
    let (mut a, mut b, ad) = pair();
    let m1 = a.encrypt(&ad, b"ciao").unwrap();
    assert_eq!(b.decrypt(s(6), &ad, &m1).unwrap(), b"ciao");
    let m2 = b.encrypt(&ad, b"ci sono").unwrap();
    assert_eq!(a.decrypt(s(7), &ad, &m2).unwrap(), b"ci sono");
    for i in 0..5u8 {
        let m = a.encrypt(&ad, &[i]).unwrap();
        assert_eq!(b.decrypt(s(10 + i), &ad, &m).unwrap(), [i]);
        let m = b.encrypt(&ad, &[i, i]).unwrap();
        assert_eq!(a.decrypt(s(20 + i), &ad, &m).unwrap(), [i, i]);
    }
}

#[test]
fn disordine_e_perdite() {
    let (mut a, mut b, ad) = pair();
    let m: Vec<_> = (0..4u8).map(|i| a.encrypt(&ad, &[i]).unwrap()).collect();
    assert_eq!(b.decrypt(s(6), &ad, &m[3]).unwrap(), [3]);
    assert_eq!(b.decrypt(s(6), &ad, &m[1]).unwrap(), [1]);
    assert_eq!(b.decrypt(s(6), &ad, &m[0]).unwrap(), [0]);
    assert_eq!(b.decrypt(s(6), &ad, &m[2]).unwrap(), [2]);
    // un messaggio già visto non si riapre
    assert_eq!(b.decrypt(s(6), &ad, &m[2]), Err(Error::Message));
}

#[test]
fn alterato_non_cambia_lo_stato() {
    let (mut a, mut b, ad) = pair();
    let mut m = a.encrypt(&ad, b"vero").unwrap();
    let ok = m.clone();
    *m.last_mut().unwrap() ^= 1;
    assert_eq!(b.decrypt(s(6), &ad, &m), Err(Error::Message));
    assert_eq!(b.decrypt(s(6), &ad, &ok).unwrap(), b"vero");
    // altre identità: dati autenticati diversi
    let m = a.encrypt(&ad, b"x").unwrap();
    assert_eq!(b.decrypt(s(6), b"altro", &m), Err(Error::Message));
}

#[test]
fn bob_non_scrive_per_primo() {
    let (_, mut b, ad) = pair();
    assert_eq!(b.encrypt(&ad, b"x"), Err(Error::NoSendChain));
}

#[test]
fn prechiave_falsa() {
    let (a, b) = (Identity::new(s(1)), Identity::new(s(2)));
    let mut bundle = Bundle::new(&b, &s(3));
    bundle.spk = public_key(&s(9));
    assert_eq!(start(&a, &s(4), &bundle), Err(Error::Bundle));
}

#[test]
fn numero_di_sicurezza_uguale_da_entrambe_le_parti() {
    let (a, b, c) = (Identity::new(s(1)).public(), Identity::new(s(2)).public(), Identity::new(s(8)).public());
    assert_eq!(safety_number(&a, &b), safety_number(&b, &a));
    assert_ne!(safety_number(&a, &b), safety_number(&a, &c));
    assert!(safety_number(&a, &b).0.iter().all(|g| *g < 100_000));
}

#[test]
fn stato_salvato_e_ripreso() {
    let (mut a, mut b, ad) = pair();
    let m1 = a.encrypt(&ad, b"uno").unwrap();
    let m2 = a.encrypt(&ad, b"due").unwrap();
    b.decrypt(s(6), &ad, &m2).unwrap(); // fuori ordine: «uno» resta fra i saltati
    let mut b2 = Session::from_bytes(&b.to_bytes()).unwrap();
    assert_eq!(b2.decrypt(s(7), &ad, &m1).unwrap(), b"uno");
    let r = b2.encrypt(&ad, b"ok").unwrap();
    assert_eq!(a.decrypt(s(8), &ad, &r).unwrap(), b"ok");
    assert!(Session::from_bytes(&b.to_bytes()[1..]).is_none());
}

#[test]
fn busta_sigillata_e_relay() {
    use haiku_trama::relay::Relay;
    let bob = Identity::new(s(2));
    let blob = seal_for(&bob.public().agree, &s(9), b"segreto").unwrap();
    assert!(!blob.windows(7).any(|w| w == b"segreto"));
    assert_eq!(bob.open_sealed(&blob).unwrap(), b"segreto");
    assert!(Identity::new(s(3)).open_sealed(&blob).is_err(), "solo il destinatario apre");
    let mut bad = blob.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(bob.open_sealed(&bad).is_err());
    let mut r = Relay::default();
    (r.ttl, r.max_box) = (10, 2);
    let to = bob.public().address();
    assert!(r.put(to, 0, &blob) && r.put(to, 1, b"x"));
    assert!(!r.put(to, 2, b"y"), "cassetta piena");
    assert!(!r.put(to, 2, &[0; 20_000]), "busta troppo grande");
    assert_eq!(r.waiting(), 2);
    assert!(r.take(&s(7), 3).is_empty(), "un'altra cassetta è vuota");
    assert_eq!(r.take(&to, 3).len(), 2);
    assert!(r.take(&to, 3).is_empty(), "ritirate una volta sola");
    r.put(to, 0, b"vecchia");
    assert!(r.take(&to, 50).is_empty(), "scadute");
}
