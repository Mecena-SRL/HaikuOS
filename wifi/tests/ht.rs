use haiku_wifi::ht::*;

const CARD: Caps = Caps { streams: 2, width: 80, vht: true, ldpc: true, stbc: true };

/// HT, HT in uso, VHT, VHT in uso, WMM di un AP a due flussi da 80 MHz sul canale 44.
fn ap(second: u8, vht: Option<(u8, u8)>, wmm: bool) -> Vec<(u8, Vec<u8>)> {
    let mut h = vec![0u8; 26];
    (h[0], h[1], h[2], h[3], h[4]) = (0x6f, 0x01, 3 | 4 << 2, 0xff, 0xff);
    let mut o = vec![0u8; 22];
    (o[0], o[1], o[2]) = (44, second | 4, 1);
    let mut v = vec![(45, h), (61, o)];
    if let Some((w, c)) = vht {
        v.push((191, vec![0x30, 1, 0x80, 3, 0xfa, 0xff, 0, 0, 0xfa, 0xff, 0, 0]));
        v.push((192, vec![w, c, 0, 0, 0]));
    }
    if wmm {
        v.push((221, vec![0, 0x50, 0xf2, 2, 1, 1, 0, 0]));
    }
    v
}
fn air(ch: u8, v: &[(u8, Vec<u8>)]) -> Air {
    Air::parse(ch, v.iter().map(|(i, b)| (*i, &b[..])))
}

#[test]
fn accordo_con_l_ap() {
    let a = air(44, &ap(1, Some((1, 42)), true));
    assert_eq!((a.mode, a.width, a.center, a.mcs, a.short_gi, a.group, a.spacing), (Mode::Vht, 80, 42, [0x3ff; 2], 7, 7, 4));
    let p = a.plan(&CARD, 44, 80);
    assert_eq!((p, p.streams(), p.top()), (a, 2, 866));
    // Il paese permette solo 40, poi solo 20: la metà giusta del blocco.
    let p = a.plan(&CARD, 44, 40);
    assert_eq!((p.width, p.center, p.short_gi), (40, 46, 3));
    let p = a.plan(&CARD, 44, 20);
    assert_eq!((p.width, p.center, p.short_gi, p.mcs[0]), (20, 44, 1, 0x1ff), "a 20 MHz niente MCS 9");
    // Scheda solo 802.11n a un flusso.
    let p = a.plan(&Caps { streams: 1, width: 40, vht: false, ldpc: false, stbc: true }, 44, 80);
    assert_eq!((p.mode, p.width, p.center, p.mcs, p.ldpc, p.stbc, p.group), (Mode::Ht, 40, 46, [0xff, 0], false, false, 3));
    assert_eq!(p.top(), 150);
    // Centro che non torna, o blocco che non esiste: 40 MHz.
    assert_eq!(air(44, &ap(1, Some((1, 58)), true)).width, 40);
    assert_eq!(air(165, &ap(3, Some((1, 155)), true)).width, 40);
    // Senza VHT, senza WMM, senza HT.
    let a = air(44, &ap(1, None, true));
    assert_eq!((a.mode, a.width, a.center), (Mode::Ht, 40, 46));
    assert_eq!(air(44, &ap(1, Some((1, 42)), false)), Air::default());
    assert_eq!(air(44, &[]), Air::default());
    // A 2,4 GHz sempre 20.
    let a = air(6, &ap(1, None, true));
    assert_eq!((a.mode, a.width, a.center), (Mode::Ht, 20, 6));
}

#[test]
fn elementi_della_richiesta() {
    let mut b = [0u8; 80];
    let p = air(44, &ap(1, Some((1, 42)), true)).plan(&CARD, 44, 80);
    let n = elements(&p, &CARD, &mut b).unwrap();
    assert_eq!(n, 28 + 14 + 9);
    assert_eq!(b[..8], [45, 26, 0x6f, 1, 0x17, 0xff, 0xff, 0]);
    assert_eq!(b[28..38], [191, 12, 0x30, 1, 0x80, 3, 0xfa, 0xff, 0, 0]);
    assert_eq!(b[42..51], [221, 7, 0, 0x50, 0xf2, 2, 0, 1, 0]);
    assert_eq!(elements(&Air::default(), &CARD, &mut b), Some(0));
    assert_eq!(elements(&p, &CARD, &mut b[..40]), None);
}

fn h(sn: u16) -> Held {
    Held { tid: 0, sn: sn & 0xfff, len: sn, pn: 1, store: 0 }
}
/// Mette e prende: i numeri consegnati, con la trama in ordine al suo posto.
fn give(b: &mut BlockAck, sn: u16, now: u64) -> Vec<u16> {
    let mut v = vec![];
    if b.put(h(sn), now) == Put::Pass {
        v.push(sn & 0xfff);
    }
    v.extend(std::iter::from_fn(|| b.pop(now)).map(|h| h.sn));
    v
}

#[test]
fn riordino() {
    let mut b = BlockAck::default();
    assert_eq!(b.put(h(9), 0), Put::Pass, "nessuna finestra");
    b.open(0, 4094);
    assert_eq!(give(&mut b, 4094, 0), [4094]);
    assert_eq!(give(&mut b, 1, 0), []);
    assert_eq!(give(&mut b, 0, 0), []);
    assert_eq!(give(&mut b, 4095, 1), [4095, 0, 1], "attraverso il giro dei numeri");
    assert_eq!(b.put(h(0), 1), Put::Drop, "doppia");
    // Un buco che non si riempie: si aspetta, poi si va avanti; la ritardataria è vecchia.
    assert_eq!(give(&mut b, 3, 10), []);
    assert_eq!(b.put(h(3), 11), Put::Drop);
    assert_eq!(b.pop(109), None);
    assert_eq!(b.pop(110).map(|h| h.sn), Some(3));
    assert_eq!(b.pop(110), None);
    assert_eq!(b.put(h(2), 111), Put::Drop);
    // Oltre la finestra: escono quelle dal fondo.
    assert_eq!(give(&mut b, 5, 200), []);
    assert_eq!(give(&mut b, 5 + 64, 200), [5]);
    assert_eq!(give(&mut b, 6, 200), [6]);
    // La scheda dice fin dove è finita.
    b.release(0, 69);
    assert_eq!(b.pop(200).map(|h| h.sn), Some(69));
    b.release(0, 80);
    assert_eq!(b.pop(200), None);
    assert_eq!(give(&mut b, 80, 200), [80]);
    // Chiave nuova: quelle in attesa si perdono, e non si aspetta nessuno.
    assert_eq!(give(&mut b, 83, 200), []);
    b.drop_held();
    assert_eq!(b.pop(200), None);
    assert_eq!(give(&mut b, 84, 200), [84]);
    assert_eq!(give(&mut b, 87, 200), []);
    // Chiusura: quello che c'è esce subito, poi non c'è più finestra.
    b.close(0);
    assert_eq!((b.pop(200).map(|h| h.sn), b.pop(200)), (Some(87), None));
    assert_eq!(b.put(h(3), 200), Put::Pass);
}

#[test]
fn a_caso_niente_si_perde_ne_si_ripete() {
    // Trame ripetute e mescolate dentro la finestra, senza perdite: escono tutte, in ordine.
    let (mut b, mut x) = (BlockAck::default(), 12345u32);
    b.open(0, 0);
    let mut rnd = |n: u32| {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 8) % n
    };
    let (mut out, mut from) = (vec![], 0u32);
    let mut got = std::collections::BTreeSet::new();
    while from < 20_000 {
        let sn = from + rnd(WINDOW as u32);
        out.extend(give(&mut b, (sn & 0xfff) as u16, 0));
        got.insert(sn);
        while got.remove(&from) {
            from += 1;
        }
    }
    assert!(out.len() >= 20_000);
    assert!(out.iter().enumerate().all(|(i, &s)| s as usize == i & 0xfff));
}

#[test]
fn richieste_dell_ap() {
    // Priorità 5, finestra 256, conferma immediata, più pacchetti permessi.
    let p: u16 = 1 | 2 | 5 << 2 | 256 << 6;
    let r = [3, 0, 7, p as u8, (p >> 8) as u8, 0, 0, 0x30, 0x12];
    let Some(Ask::Open { tid, first, token, params }) = ask(&r) else { panic!() };
    assert_eq!((tid, first, token), (5, 0x123, 7));
    let mut b = BlockAck::default();
    let g = b.grant(tid, params);
    assert_eq!(g, Some(64));
    let q: u16 = 2 | 5 << 2 | 64 << 6;
    assert_eq!(BlockAck::answer(token, params, g), [3, 1, 7, 0, 0, q as u8, (q >> 8) as u8, 0, 0]);
    // Due finestre in tutto; la terza si rifiuta, la stessa si riapre.
    b.open(5, 0);
    b.open(0, 0);
    assert_eq!((b.grant(1, params), b.grant(5, params)), (None, Some(64)));
    assert_eq!(BlockAck::answer(7, params, None)[3], 37);
    assert_eq!(b.grant(5, params & !2), None);
    assert_eq!(ask(&[3, 2, 0, 0x58, 1, 0]), Some(Ask::Close { tid: 5 }));
    assert_eq!((ask(&[3, 2, 0, 0x50, 1, 0]), ask(&[8, 0, 1, 2]), ask(&[3, 0, 1])), (Some(Ask::Stop { tid: 5 }), None, None));
    // Verso opposto: la nostra richiesta e la risposta dell'AP, che rifiuta o accorcia.
    assert_eq!(request(9, 0, 0x57), [3, 0, 9, 2, 0x10, 0, 0, 0x70, 5]);
    assert_eq!(ask(&[3, 1, 9, 0, 0, 2, 8, 0, 0]), Some(Ask::Granted { tid: 0, token: 9, window: 32 }));
    assert_eq!(ask(&[3, 1, 9, 37, 0, 2, 8, 0, 0]), Some(Ask::Granted { tid: 0, token: 9, window: 0 }));
}
