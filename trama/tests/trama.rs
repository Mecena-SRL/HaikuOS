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

#[test]
fn finestre_si_incontrano() {
    use haiku_trama::finestre::*;
    let k = s(9);
    assert_eq!((common(5, 10), common(5, 30), common(7, 1)), (10, 30, 10), "intervalli portati a quelli ammessi");
    // 5 e 30 minuti: nelle 24 ore ci si trova esattamente alle finestre da 30.
    let mut t = 0;
    let mut v = Vec::new();
    while t < 6 * 3600 {
        let n = next(&k, 5, 30, t);
        assert_eq!(n, next(&k, 30, 5, t), "uguale da entrambe le parti");
        if n < 6 * 3600 {
            v.push(n);
        }
        t = n + OPEN_S;
    }
    assert_eq!(v.len(), 12);
    assert!(v.windows(2).all(|w| (1800 - SPREAD_S..=1800 + SPREAD_S).contains(&(w[1] - w[0]))));
    assert!(is_open(&k, 5, 30, v[3]) && is_open(&k, 5, 30, v[3] + OPEN_S - 1));
    assert!(!is_open(&k, 5, 30, v[3] + OPEN_S));
    // Altro segreto, altri orari: da fuori non si prevedono.
    assert_ne!(next(&s(8), 5, 30, 1000), next(&k, 5, 30, 1000));
}

#[test]
fn tunnel_diretto_senza_server() {
    use haiku_trama::tunnel::*;
    let (a, b) = (Identity::new(s(1)), Identity::new(s(2)));
    let psk = s(77);
    let (mut ta, mut tb) = (Tunnel::new(&a, &b.public(), psk, 1), Tunnel::new(&b, &a.public(), psk, 2));
    // Alice ha una busta pronta, il tunnel non c'è ancora: aspetta.
    let blob = seal_for(&b.public().agree, &s(5), b"ciao diretto").unwrap();
    assert!(ta.send(0, &blob).unwrap().is_empty() && ta.waiting() == 1);
    let hello = ta.hello(s(3), 1_700_000_000).unwrap();
    let mut got = Vec::new();
    let mut to_a: Vec<Vec<u8>> = vec![];
    let mut to_b: Vec<Vec<u8>> = vec![hello];
    for _ in 0..4 {
        for d in core::mem::take(&mut to_b) {
            for o in tb.on_datagram(s(4), 10, &d) {
                match o { Out::Send(x) => to_a.push(x), Out::Deliver(x) => got.push(x) }
            }
        }
        for d in core::mem::take(&mut to_a) {
            for o in ta.on_datagram(s(6), 10, &d) {
                match o { Out::Send(x) => to_b.push(x), Out::Deliver(x) => got.push(x) }
            }
        }
    }
    assert_eq!(got.len(), 1, "la busta in coda è arrivata una volta");
    assert_eq!(b.open_sealed(&got[0]).unwrap(), b"ciao diretto");
    assert!(ta.established(10) && tb.established(10));
    // Con un'altra chiave condivisa non ci si parla.
    let mut tc = Tunnel::new(&b, &a.public(), s(1), 3);
    let hello = Tunnel::new(&a, &b.public(), psk, 9).hello(s(3), 5).unwrap();
    assert!(tc.on_datagram(s(4), 10, &hello).iter().all(|o| matches!(o, Out::Deliver(_)) == false) && !tc.established(10));
    assert!(ta.send(0, &[0; 20_000]).is_none());
    // Una busta grande si spezza in pezzi e si ricompone.
    let big: Vec<u8> = (0..3500u32).map(|i| (i * 7) as u8).collect();
    let sends = ta.send(20, &big).unwrap();
    assert_eq!(sends.len(), 4);
    let mut got = Vec::new();
    for o in sends {
        if let Out::Send(d) = o {
            for r in tb.on_datagram(s(8), 21, &d) {
                if let Out::Deliver(x) = r { got.push(x) }
            }
        }
    }
    assert_eq!(got, vec![big]);
}

#[test]
fn busta_ibrida_post_quantum() {
    use haiku_trama::pq::*;
    let bob = Identity::new(s(2));
    let ek = bob.pq_public();
    assert_eq!(ek.len(), EK_LEN);
    let blob = seal_pq(&bob.public().agree, &ek, &s(9), &s(10), b"segreto quantistico").unwrap();
    assert_eq!(blob[0], 2);
    assert!(blob.len() > CT_LEN + 33);
    assert_eq!(bob.open_sealed(&blob).unwrap(), b"segreto quantistico");
    assert!(Identity::new(s(3)).open_sealed(&blob).is_err());
    let mut bad = blob.clone();
    bad[40] ^= 1; // dentro il testo cifrato ML-KEM
    assert!(bob.open_sealed(&bad).is_err());
    let mut bad = blob.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(bob.open_sealed(&bad).is_err());
    // Anche la busta vecchia (solo X25519) si apre ancora.
    let old = seal_for(&bob.public().agree, &s(9), b"classica").unwrap();
    assert_eq!(old[0], 1);
    assert_eq!(bob.open_sealed(&old).unwrap(), b"classica");
}

#[test]
fn pezzi_si_ricompongono_in_disordine() {
    use haiku_trama::frag::*;
    let blob: Vec<u8> = (0..4500u32).map(|i| (i * 13) as u8).collect();
    let mut p = split(7, &blob);
    assert_eq!(p.len(), 5);
    p.reverse();
    let mut r = Reasm::default();
    let out: Vec<_> = p.iter().filter_map(|d| r.push(d)).collect();
    assert_eq!(out, vec![blob]);
    assert!(r.push(&[1, 0, 9, 3, 0]).is_none(), "pezzo fuori numero");
    assert!(r.push(&[1]).is_none());
}

#[test]
fn relay_serve_put_e_get_firmato() {
    use haiku_trama::{frag::*, relay::Relay};
    let bob = Identity::new(s(2));
    let blob: Vec<u8> = (0..2600u32).map(|i| (i * 3) as u8).collect();
    let mut r = Relay::default();
    for p in split(5, &blob) {
        assert!(r.serve(77, 100, &[&[b'P'][..], &bob.public().address(), &p].concat()).is_empty());
    }
    assert_eq!(r.waiting(), 1);
    // Un altro non può ritirare con la sua firma.
    let eve = Identity::new(s(3));
    assert!(r.serve(1, 100, &eve.get_request(100)).iter().all(|d| d == b"E"));
    // Una richiesta vecchia di troppo non vale.
    assert!(r.serve(1, 100, &bob.get_request(50)).is_empty());
    // Bob ritira e ricompone.
    let mut re = Reasm::default();
    let mut got = vec![];
    let replies = r.serve(1, 101, &bob.get_request(100));
    assert_eq!(replies.last().unwrap(), b"E");
    for d in &replies[..replies.len() - 1] {
        assert_eq!(d[0], b'B');
        got.extend(re.push(&d[1..]));
    }
    assert_eq!(got, vec![blob]);
    assert_eq!(r.waiting(), 0);
    // Richiesta manomessa: niente.
    let mut bad = bob.get_request(101);
    bad[70] ^= 1;
    assert!(r.serve(1, 101, &bad).is_empty());
}

#[test]
fn fantasma_tre_salti() {
    use haiku_trama::fantasma::{peel, wrap, Hop, Peeled, CELL};
    let ids: Vec<Identity> = (10..13u8).map(|i| Identity::new([i; 32])).collect();
    let h = |i: usize| Hop { agree: ids[i].public().agree, next: ([10, 0, 0, i as u8 + 1], 4650) };
    let hops = [h(0), h(1), h(2)];
    let seeds = [[21u8; 32], [22; 32], [23; 32]];
    for payload in [&b"x"[..], &b"busta per Bob"[..], &[7u8; 1056][..]] {
        let cell = wrap(&hops, &seeds, &[9; 32], payload).unwrap();
        assert_eq!(cell.len(), CELL, "tutte le celle uguali");
        // Un salto sbagliato non apre.
        assert!(peel(&ids[1], &cell, &[1; 32]).is_err());
        let Peeled::Forward { next, cell: c1 } = peel(&ids[0], &cell, &[2; 32]).unwrap() else { panic!() };
        assert_eq!((next, c1.len()), (([10, 0, 0, 1], 4650), CELL));
        let Peeled::Forward { next, cell: c2 } = peel(&ids[1], &c1, &[3; 32]).unwrap() else { panic!() };
        assert_eq!((next, c2.len()), (([10, 0, 0, 2], 4650), CELL));
        let Peeled::Deliver(d) = peel(&ids[2], &c2, &[4; 32]).unwrap() else { panic!() };
        assert_eq!(d, payload);
        assert!(!c1.windows(5).any(|w| w == b"busta"));
    }
    assert!(wrap(&hops, &seeds, &[9; 32], &[0; 1057]).is_err());
}

#[test]
fn registro_di_trasparenza() {
    use haiku_trama::merkle::{leaf, verify, Log};
    let mut log = Log::default();
    for i in 0..11u8 {
        log.append(&[i; 5]);
    }
    let old = log.root_at(7).unwrap();
    log.append(b"nuova chiave");
    assert_eq!(log.root_at(7).unwrap(), old, "il passato non cambia");
    assert_ne!(log.root(), old);
    for i in 0..log.len() {
        let l = leaf(&if i == 11 { b"nuova chiave".to_vec() } else { vec![i as u8; 5] });
        let p = log.proof(i).unwrap();
        assert!(verify(&l, i, log.len(), &p, &log.root()), "foglia {i}");
        assert!(!verify(&leaf(b"falsa"), i, log.len(), &p, &log.root()));
    }
    assert!(!verify(&leaf(&[0; 5]), 1, log.len(), &log.proof(0).unwrap(), &log.root()));
}

#[test]
fn chiavi_del_mittente_in_un_gruppo() {
    use haiku_trama::senderkey::{RecvChain, SendChain};
    let alice = Identity::new(s(1));
    let mut mine = SendChain::new(s(50));
    // Bob riceve la catena una volta sola.
    let mut bob = RecvChain::from_export(&mine.export()).unwrap();
    let ad = b"gruppo-7";
    let m: Vec<Vec<u8>> = (0..5).map(|i| mine.encrypt(&alice, ad, format!("msg {i}").as_bytes())).collect();
    let sg = alice.public().sign;
    assert_eq!(bob.decrypt(&sg, ad, &m[0]).unwrap(), b"msg 0");
    // Fuori ordine: il 3 prima del 1 e del 2.
    assert_eq!(bob.decrypt(&sg, ad, &m[3]).unwrap(), b"msg 3");
    assert_eq!(bob.decrypt(&sg, ad, &m[1]).unwrap(), b"msg 1");
    assert_eq!(bob.decrypt(&sg, ad, &m[2]).unwrap(), b"msg 2");
    // Già letto, alterato, di un altro gruppo o firmato da un altro: no.
    assert!(bob.decrypt(&sg, ad, &m[1]).is_err());
    let mut bad = m[4].clone();
    bad[6] ^= 1;
    assert!(bob.decrypt(&sg, ad, &bad).is_err());
    assert!(bob.decrypt(&sg, b"altro", &m[4]).is_err());
    assert!(bob.decrypt(&Identity::new(s(2)).public().sign, ad, &m[4]).is_err());
    assert_eq!(bob.decrypt(&sg, ad, &m[4]).unwrap(), b"msg 4");
    // Lo stato si salva e si riprende.
    let mut b2 = RecvChain::from_export(&bob.export()).unwrap();
    let next = mine.encrypt(&alice, ad, b"dopo");
    assert_eq!(b2.decrypt(&sg, ad, &next).unwrap(), b"dopo");
}

#[test]
fn cassetta_di_gruppo_si_legge_senza_svuotarla() {
    use haiku_trama::relay::Relay;
    use haiku_trama::frag::{split, Reasm};
    let mut r = Relay::default();
    let g = Identity::new(s(77)); // identità derivata dal segreto del gruppo
    let mb = g.public().address();
    for i in 0..3u8 {
        for p in split(1 + i as u16, &vec![i; 1500]) {
            r.serve(1, 100, &[&[b'Q'][..], &mb, &p].concat());
        }
    }
    let read = |r: &mut Relay, since: u32| -> (Vec<Vec<u8>>, u32) {
        let mut re = Reasm::default();
        let (mut blobs, mut next) = (vec![], since);
        for d in r.serve(2, 101, &g.group_get_request(100, since)) {
            match d[0] {
                b'b' => blobs.extend(re.push(&d[1..])),
                b'e' => next = u32::from_le_bytes(d[33..37].try_into().unwrap()),
                _ => {}
            }
        }
        (blobs, next)
    };
    let (a, next) = read(&mut r, 0);
    assert_eq!((a.len(), next), (3, 3));
    // Un altro membro legge lo stesso, e dopo il 3 non c'è altro.
    assert_eq!(read(&mut r, 0).0.len(), 3);
    assert_eq!(read(&mut r, next), (vec![], 3));
    // Uno che non ha la chiave del gruppo non legge niente.
    let eve = Identity::new(s(78));
    assert!(r.serve(3, 101, &eve.group_get_request(100, 0)).iter().all(|d| d[0] == b'e'));
    assert_eq!(r.waiting(), 0, "le cassette personali sono un'altra cosa");
}

#[test]
fn relay_sopravvive_al_riavvio_e_frena_il_traffico() {
    use haiku_trama::relay::Relay;
    let mut r = Relay::default();
    r.put([1; 32], 10, b"una");
    r.put([1; 32], 11, b"due");
    r.put_group([2; 32], 12, b"gruppo");
    assert!(r.dirty());
    let b = r.to_bytes(1 << 20).unwrap();
    assert!(!r.dirty());
    let mut r2 = Relay::default();
    assert!(r2.load(&b));
    assert_eq!(r2.take(&[1; 32], 20), vec![b"una".to_vec(), b"due".to_vec()]);
    assert_eq!(r2.read_group(&[2; 32], 0, 20).0, vec![b"gruppo".to_vec()]);
    // File troncato o rovinato: si riparte vuoti, senza panico.
    assert!(!Relay::default().load(&b[..b.len() - 3]));
    assert!(!Relay::default().load(b"niente"));
    // Troppo grande per il limite: non si salva.
    assert!(r.to_bytes(10).is_none());
    // Freno: dopo 2400 datagrammi (una foto ne fa decine) in un minuto da uno stesso mittente non risponde più; un altro sì.
    let bob = Identity::new(s(2));
    let mut r = Relay::default();
    let req = bob.get_request(100);
    let ok = (0..2500).filter(|_| !r.serve(7, 100, &req).is_empty()).count();
    assert_eq!(ok, 2400);
    assert!(!r.serve(8, 100, &req).is_empty());
    assert!(!r.serve(7, 101, &req).is_empty(), "il minuto dopo si riparte");
}
