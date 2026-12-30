use super::*;

fn app(w: u32, h: u32) -> Messaggi {
    let mut a = Messaggi::new();
    a.key(K_SYS | w << 12 | h);
    a.key(K_SYS | SYS_FONT | (8 * 64) << 12 | 20 << 6 | 13);
    a
}
fn type_(a: &mut Messaggi, s: &str) {
    for c in s.chars() {
        a.key(c as u32);
    }
}
fn paint(a: &mut Messaggi) -> Vec<u8> {
    let mut o = Vec::new();
    a.paint(&mut o);
    o
}

#[test]
fn arriva_si_ordina_e_si_legge() {
    let mut a = app(800, 500);
    a.tick(1000);
    a.receive(Chan::Sms, "+39333", "Anna", "ciao");
    a.tick(1005);
    a.receive(Chan::Trama, "bob", "Bob", "eccomi");
    assert_eq!(a.unread(), 2);
    assert_eq!(a.chats[a.rows[0]].name, "Bob", "l'ultimo messaggio in cima");
    a.chats[0].pinned = true;
    a.refresh();
    assert_eq!(a.chats[a.rows[0]].name, "Anna", "fissata in cima");
    a.go("+39333");
    assert_eq!(a.unread(), 1);
}

#[test]
fn scrive_e_spedisce() {
    let mut a = app(800, 500);
    a.go("+39333");
    type_(&mut a, "ciao mondo");
    assert_eq!(a.key(13), Some(true));
    assert_eq!(a.out, vec![(Chan::Sms, "+39333".into(), "ciao mondo".into())]);
    assert_eq!(a.cur().unwrap().msgs.len(), 1);
    assert!(a.compose.is_empty());
    assert!(!paint(&mut a).is_empty());
}

#[test]
fn cerca_nei_messaggi_e_nuovo_dal_testo() {
    let mut a = app(800, 500);
    a.receive(Chan::Trama, "bob", "Bob", "la pizza è pronta");
    a.receive(Chan::Trama, "eva", "Eva", "domani");
    a.key(K_CTRL | 'f' as u32);
    type_(&mut a, "PIZZA");
    assert_eq!(a.rows.len(), 1);
    a.key(27);
    assert_eq!(a.rows.len(), 2);
    a.key(K_CTRL | 'f' as u32);
    type_(&mut a, "3331234567");
    a.key(13);
    assert_eq!(a.cur().unwrap().peer, "3331234567");
    assert_eq!(a.cur().unwrap().chan, Chan::Sms);
}

#[test]
fn spariscono_col_tempo() {
    let mut a = app(800, 500);
    a.tick(100);
    a.receive(Chan::Trama, "bob", "Bob", "segreto");
    a.chats[0].timer = 60;
    assert!(!a.tick(150));
    assert!(a.tick(161));
    assert!(a.chats[0].msgs.is_empty());
}

#[test]
fn cartelle_e_stile() {
    let mut a = app(800, 500);
    a.folders = vec!["Lavoro".into()];
    a.receive(Chan::Trama, "bob", "Bob", "x");
    a.receive(Chan::Sms, "anna", "Anna", "y");
    a.go("bob");
    a.menu(7);
    a.folder = 1;
    a.refresh();
    assert_eq!(a.rows.len(), 1);
    a.menu(42);
    assert_eq!(a.style_of(&a.chats[0]).kind, Kind::Gradiente);
    assert_eq!(a.style.kind, Kind::Classica, "lo stile è solo di questa conversazione");
    a.menu(50);
    assert_eq!(a.style_of(&a.chats[0]).kind, Kind::Classica);
    for k in 0..6 {
        a.menu(40 + k);
        a.menu(49);
        a.menu(48);
        assert!(paint(&mut a).len() > 100);
    }
}

#[test]
fn salva_e_ricarica() {
    let mut a = app(800, 500);
    a.folders = vec!["Casa\tdolce".into()];
    a.receive(Chan::Trama, "bob", "Bob", "riga1\nriga2\ttab\\");
    a.chats[0].timer = 1440;
    a.chats[0].style = Some(Style { kind: Kind::Linee, radius: 4, tail: false, time: TimePos::Never });
    let s = a.save();
    let mut b = app(800, 500);
    b.load(&s);
    assert_eq!(b.save(), s);
    assert_eq!(b.chats[0].msgs[0].text, "riga1\nriga2\ttab\\");
    assert_eq!(b.chats[0].style.unwrap().kind, Kind::Linee);
}

#[test]
fn stretto_un_foglio_alla_volta() {
    let mut a = app(240, 320);
    a.receive(Chan::Trama, "bob", "Bob", "ciao");
    assert!(!a.page);
    a.key(K_DOWN);
    a.key(13);
    assert!(a.page);
    assert!(!paint(&mut a).is_empty());
    a.key(27);
    assert!(!a.page);
}

#[test]
fn tocco_apre_e_allarga_l_intestazione() {
    let mut a = app(800, 500);
    a.receive(Chan::Trama, "bob", "Bob", "ciao");
    paint(&mut a);
    let r = a.hits.iter().find(|h| h.1 == Hit::Row(0)).unwrap().0;
    a.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    assert_eq!(a.sel, Some(a.chats[0].id));
    paint(&mut a);
    let r = a.hits.iter().find(|h| h.1 == Hit::Head).unwrap().0;
    a.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    assert!(a.head_open);
    // Aperta: i comandi più usati in tondi (qui «Fissa»).
    paint(&mut a);
    let r = a.hits.iter().find(|h| h.1 == Hit::Voce(3)).unwrap().0;
    a.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    assert!(a.head_open && a.cur().unwrap().pinned);
    let mut d = Vec::new();
    a.declare(&mut d);
    assert!(!d.is_empty());
}

#[test]
fn il_campo_cresce_e_maiusc_invio_va_a_capo() {
    let mut a = app(800, 560);
    a.receive(Chan::Sms, "333", "Bob", "ciao");
    a.open(a.chats[0].id);
    let invia = |a: &mut Messaggi| {
        paint(a);
        a.hits.iter().find(|h| h.1 == Hit::Send).unwrap().0
    };
    // Dove comincia il campo: più righe, più in alto; dopo sei resta lì.
    let alto = |a: &mut Messaggi| {
        let mut o = Vec::new();
        a.composi(&mut o, &mut Vec::new(), [0, 0, 500, 560], false)
    };
    "uno".chars().for_each(|c| _ = a.key(c as u32));
    let una = alto(&mut a);
    a.key(K_SHIFT | 13);
    "due".chars().for_each(|c| _ = a.key(c as u32));
    assert_eq!((a.compose.as_str(), a.cur().unwrap().msgs.len()), ("uno\ndue", 1), "va a capo, non parte");
    let due = alto(&mut a);
    for _ in 0..4 {
        a.key(K_SHIFT | 13);
    }
    let sei = alto(&mut a);
    a.key(K_SHIFT | 13);
    assert!(due < una && sei < due && alto(&mut a) == sei, "{una} {due} {sei}");
    // Nel mezzo del testo (il punto lo dice il sistema), poi parte col tondo Invia.
    a.key(K_TUTTO);
    "ca".chars().for_each(|c| _ = a.key(c as u32));
    a.key(K_SYS | SYS_TESTO | 1);
    a.key('i' as u32);
    a.key('a' as u32);
    let r = invia(&mut a);
    a.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    let c = a.cur().unwrap();
    assert_eq!((c.msgs.last().unwrap().text.as_str(), a.compose.is_empty()), ("ciaa", true));
    // Lo stile di partenza: le mie colorate. Chi aveva quello vecchio di partenza passa a questo, chi l'aveva scelto no.
    assert_eq!(a.style.kind, Kind::Classica);
    a.load("S\t0\t18\t1\t0\t1\t10\t0\n");
    assert_eq!(a.style, Style::default());
    a.style.kind = Kind::Intreccio;
    a.style.radius = 18;
    let s = a.save();
    a.load(&s);
    assert_eq!(a.style.kind, Kind::Intreccio);
}

fn trama(seed: u8) -> Messaggi {
    let mut a = app(800, 500);
    a.vault = Some(cifra::Cassaforte::new([seed; 32]));
    a
}

fn say(a: &mut Messaggi, t: &str) -> String {
    type_(a, t);
    a.key(13);
    a.out.pop().unwrap().2
}

#[test]
fn trama_fra_due_telefoni() {
    let (mut a, mut b) = (trama(1), trama(2));
    let (ba, bb) = (a.vault.as_ref().unwrap().address(), b.vault.as_ref().unwrap().address());
    let bundle = b.vault.as_ref().unwrap().bundle();
    let to = a.vault.as_mut().unwrap().know(bundle).unwrap();
    assert_eq!(to, bb);
    a.add(Chan::Trama, "Bob", &to);
    a.go(&to);
    a.chats[0].chan = Chan::Trama;
    let w1 = say(&mut a, "ciao Bob");
    assert!(!w1.contains("ciao"), "sul filo non c'è il testo in chiaro");
    assert!(b.receive_wire(&w1));
    assert!(b.chats.is_empty() && b.requests.len() == 1, "uno sconosciuto è una richiesta");
    b.accept();
    assert_eq!(b.chats[0].peer, ba);
    assert_eq!(b.chats[0].msgs[0].text, "ciao Bob");
    b.go(&ba);
    let w2 = say(&mut b, "ciao Alice");
    assert!(a.receive_wire(&w2));
    assert_eq!(a.chats[0].msgs.last().unwrap().text, "ciao Alice");
    let w3 = say(&mut a, "bene");
    assert!(b.receive_wire(&w3));
    assert_eq!(a.chats[0].safety, b.chats[0].safety, "stesso numero di sicurezza");
    assert!(!a.chats[0].safety.is_empty());
    // Un messaggio alterato non entra.
    let mut bad = w3.clone().into_bytes();
    let n = bad.len() - 3;
    bad[n] = if bad[n] == b'0' { b'1' } else { b'0' };
    assert!(!b.receive_wire(core::str::from_utf8(&bad).unwrap()));
    assert!(!b.receive_wire("zz"));
}

#[test]
fn trama_senza_chiavi_non_parte() {
    let mut a = app(800, 500);
    a.receive(Chan::Trama, "xx", "Xx", "ciao");
    a.go("xx");
    a.chats[0].chan = Chan::Trama;
    type_(&mut a, "segreto");
    a.key(13);
    assert!(a.out.is_empty());
    assert!(a.cur().unwrap().msgs.len() == 1, "non finisce nella chat");
}

#[test]
fn sfondo_si_spegne_e_si_salva() {
    let mut a = app(800, 500);
    a.receive(Chan::Sms, "1", "Anna", "ciao");
    a.go("1");
    assert!(!a.sfondo, "di default lo sfondo è spento");
    let senza = paint(&mut a).len();
    a.menu(51);
    assert!(a.sfondo);
    assert!(paint(&mut a).len() > senza);
    let mut b = app(800, 500);
    b.load(&a.save());
    assert!(b.sfondo);
}

#[test]
fn trama_sopravvive_al_riavvio() {
    let (mut a, mut b) = (trama(1), trama(2));
    let bundle = b.vault.as_ref().unwrap().bundle();
    let to = a.vault.as_mut().unwrap().know(bundle).unwrap();
    a.add(Chan::Trama, "Bob", &to);
    a.go(&to);
    let w1 = say(&mut a, "uno");
    assert!(b.receive_wire(&w1));
    b.accept();
    let (sa, sb) = (a.save(), b.save());
    let (mut a2, mut b2) = (app(800, 500), app(800, 500));
    a2.load(&sa);
    b2.load(&sb);
    assert_eq!(a2.save(), sa);
    a2.go(&to);
    let w2 = say(&mut a2, "due");
    assert!(b2.receive_wire(&w2));
    assert_eq!(b2.chats[0].msgs.len(), 2);
    b2.go(&a2.vault.as_ref().unwrap().address());
    let w3 = say(&mut b2, "tre");
    assert!(a2.receive_wire(&w3));
}

#[test]
fn trama_passa_dal_relay() {
    use haiku_trama::relay::Relay;
    let (mut a, mut b) = (trama(1), trama(2));
    let mut relay = Relay::default();
    let bundle = b.vault.as_ref().unwrap().bundle();
    let to = a.vault.as_mut().unwrap().know(bundle).unwrap();
    a.add(Chan::Trama, "Bob", &to);
    a.go(&to);
    type_(&mut a, "via relay");
    a.key(13);
    // Chi ospita il cuore porta le buste: `out` → relay → cassetta di Bob.
    for (chan, peer, wire) in core::mem::take(&mut a.out) {
        assert_eq!(chan, Chan::Trama);
        let mb: [u8; 32] = cifra::unhex(&peer).unwrap().try_into().unwrap();
        assert!(relay.put(mb, 5, &cifra::unhex(&wire).unwrap()));
    }
    assert_eq!(relay.waiting(), 2, "il nome e il messaggio");
    let mb = b.vault.as_ref().unwrap().mailbox();
    for blob in relay.take(&mb, 6) {
        assert!(b.receive_wire(&cifra::hex(&blob)));
    }
    b.accept();
    assert_eq!(b.chats[0].msgs[0].text, "via relay");
}

#[test]
fn invito_richiesta_accetta_o_rifiuta() {
    let (mut a, mut b, mut c) = (trama(1), trama(2), trama(3));
    // Bob dà il suo invito (per SMS, QR…): Alice lo legge e scrive.
    let code = b.invite().unwrap();
    assert!(code.starts_with("trama:") && !a.accept_invite("trama:zz", "X") && !a.accept_invite("ciao", "X"));
    assert!(a.accept_invite(&code, "Bob"));
    let w = say(&mut a, "ciao, sono Alice");
    assert!(b.receive_wire(&w));
    assert_eq!((b.requests.len(), b.chats.len(), b.unread()), (1, 0, 0), "prima una richiesta");
    // Si ricorda anche dopo il riavvio.
    let mut b2 = app(800, 500);
    b2.load(&b.save());
    assert_eq!(b2.requests.len(), 1);
    b.refuse();
    assert!(b.requests.is_empty() && b.chats.is_empty());
    // Carla invece è accettata.
    let wc = {
        assert!(c.accept_invite(&b.invite().unwrap(), "Bob"));
        say(&mut c, "ehi")
    };
    assert!(b.receive_wire(&wc));
    b.menu(60);
    assert_eq!(b.chats[0].msgs[0].text, "ehi");
    assert_eq!(b.requests.len(), 0);
}

#[test]
fn richiesta_si_disegna_e_si_tocca() {
    let (mut a, mut b) = (trama(1), trama(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "Bob"));
    let w = say(&mut a, "ciao");
    b.receive_wire(&w);
    paint(&mut b);
    let r = b.hits.iter().find(|h| h.1 == Hit::Requests).unwrap().0;
    b.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    assert!(b.req_open);
    paint(&mut b);
    let r = b.hits.iter().find(|h| h.1 == Hit::Accept).unwrap().0;
    b.key(K_CLICK | (r[0] as u32 + 5) << 12 | (r[1] as u32 + 5));
    assert_eq!((b.chats.len(), b.requests.len(), b.req_open), (1, 0, false));
}

#[test]
fn trama_diretta_dopo_il_primo_incontro() {
    let (mut a, mut b) = (trama(1), trama(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "Bob"));
    let ba = a.vault.as_ref().unwrap().address();
    let bb = b.vault.as_ref().unwrap().address();
    // Il primo messaggio passa dal relay (qui consegnato a mano), Bob accetta.
    let w = say(&mut a, "primo");
    assert!(b.receive_wire(&w));
    b.accept();
    // Poi, dentro la finestra, Alice apre il tunnel e Bob risponde: niente relay.
    let hello = a.link_hello(&bb, 1_700_000_000).unwrap();
    let mut to_a = Vec::new();
    let mut to_b = vec![hello];
    for _ in 0..4 {
        for d in core::mem::take(&mut to_b) {
            to_a.extend(b.link_in(10, &d));
        }
        for d in core::mem::take(&mut to_a) {
            to_b.extend(a.link_in(10, &d));
        }
    }
    b.go(&ba);
    // Il messaggio ibrido con la chiave ML-KEM dentro è grosso: viaggia a pezzi nel tunnel.
    let w2 = say(&mut b, "secondo, diretto");
    let d = b.link_send(&ba, 10, &w2);
    assert!(d.len() > 1, "{}", d.len());
    for x in &d {
        assert!(a.link_in(10, x).is_empty());
    }
    assert_eq!(a.chats[0].msgs.last().unwrap().text, "secondo, diretto");
    // Un datagramma qualunque non fa niente.
    assert!(a.link_in(10, &[1, 2, 3]).is_empty());
}

#[test]
fn finestre_impostazione_e_indirizzo() {
    let (mut a, mut b) = (trama(1), trama(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "Bob"));
    let bb = b.vault.as_ref().unwrap().address();
    assert_eq!(a.sync_min, 10);
    a.menu(70);
    assert_eq!(a.sync_min, 15);
    a.go(&bb);
    a.menu(71);
    assert_eq!(a.window_of(a.cur().unwrap()), 5, "la chat ha la sua");
    say(&mut a, "ciao");
    a.seen_at(&bb, "203.0.113.7:51820", 30);
    let w = a.next_window(&bb, 1000).unwrap();
    assert!(w >= 1000 - 20);
    // Con 5 e 30 ci si incontra ogni 30 minuti.
    assert_eq!(w / 1800, haiku_trama::finestre::next(&a.vault.as_ref().unwrap().window_key(&bb).unwrap(), 5, 30, 1000) / 1800);
    let s = a.save();
    let mut a2 = app(800, 500);
    a2.load(&s);
    assert_eq!((a2.sync_min, a2.chats[0].endpoint.as_str(), a2.chats[0].window, a2.chats[0].peer_min), (15, "203.0.113.7:51820", 5, 30));
    assert_eq!(a2.save(), s);
    assert!(paint(&mut a2).len() > 100);
    for k in 0..7 {
        a.menu(70);
        assert!(haiku_trama::finestre::INTERVALS.contains(&a.sync_min), "{k}");
    }
}

#[test]
fn post_quantum_dal_secondo_messaggio() {
    let (mut a, mut b) = (trama(1), trama(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "Bob"));
    let (ba, bb) = (a.vault.as_ref().unwrap().address(), b.vault.as_ref().unwrap().address());
    let kind = |w: &str| cifra::unhex(w).unwrap()[0];
    let w1 = say(&mut a, "uno");
    assert_eq!(kind(&w1), 1, "il primo messaggio è solo classico: Bob non ha ancora la chiave di Alice");
    assert!(b.receive_wire(&w1));
    b.accept();
    b.go(&ba);
    let w2 = say(&mut b, "due");
    assert_eq!(kind(&w2), 2, "Bob ora ha la chiave ML-KEM di Alice: busta ibrida");
    assert!(a.receive_wire(&w2));
    a.go(&bb);
    let w3 = say(&mut a, "tre");
    assert_eq!(kind(&w3), 2, "e Alice ha quella di Bob");
    assert!(b.receive_wire(&w3));
    let w4 = say(&mut b, "quattro");
    assert!(a.receive_wire(&w4));
    assert_eq!(a.chats[0].msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["uno", "due", "tre", "quattro"]);
    // Dopo la risposta ibrida non si rimanda più la chiave: la busta si accorcia.
    let w5 = say(&mut a, "cinque");
    assert!(w5.len() + 2000 < w2.len(), "senza la chiave ML-KEM dentro");
    assert!(b.receive_wire(&w5));
    // Stato salvato e ripreso: continua a funzionare.
    let mut b2 = app(800, 500);
    b2.load(&b.save());
    let w6 = say(&mut a, "sei");
    assert!(b2.receive_wire(&w6));
}

/// `a` scrive a `b` (invito, primo messaggio), `b` accetta: da qui si parlano.
fn meet(a: &mut Messaggi, b: &mut Messaggi) {
    assert!(a.accept_invite(&b.invite().unwrap(), "x"));
    a.chats.last_mut().unwrap().name = "x".into();
    let w = say(a, "ciao");
    assert!(b.receive_wire(&w));
    b.accept();
}

#[test]
fn gruppo_a_tre() {
    let (mut a, mut b, mut c) = (trama(1), trama(2), trama(3));
    meet(&mut a, &mut b);
    meet(&mut a, &mut c);
    meet(&mut b, &mut c);
    let (ab, ac) = (b.vault.as_ref().unwrap().address(), c.vault.as_ref().unwrap().address());
    let aa = a.vault.as_ref().unwrap().address();
    assert!(a.new_group("Gita", &["sconosciuto"]).is_none());
    let g = a.new_group("Gita", &[&ab, &ac]).unwrap();
    a.sel = Some(g);
    let before = a.out.len();
    type_(&mut a, "si parte alle 8");
    a.key(13);
    let wires: Vec<_> = a.out.drain(before..).collect();
    assert_eq!(wires.len(), 2, "uno per ogni membro");
    for (_, to, w) in wires {
        let m = if to == ab { &mut b } else { &mut c };
        assert!(m.receive_wire(&w));
    }
    for m in [&b, &c] {
        let gc = m.chats.iter().find(|c| c.peer.starts_with("g:")).unwrap();
        assert_eq!((gc.name.as_str(), gc.members.len()), ("Gita", 2));
        assert!(gc.msgs[0].text.ends_with("si parte alle 8"));
    }
    // B risponde nel gruppo: arriva a A e a C.
    let gid = b.chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().id;
    b.sel = Some(gid);
    let before = b.out.len();
    type_(&mut b, "ok!");
    b.key(13);
    let wires: Vec<_> = b.out.drain(before..).collect();
    assert_eq!(wires.len(), 2);
    for (_, to, w) in wires {
        let m = if to == aa { &mut a } else { &mut c };
        assert!(m.receive_wire(&w));
    }
    assert!(a.chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().msgs.last().unwrap().text.ends_with("ok!"));
    assert_eq!(c.chats.iter().filter(|c| c.peer.starts_with("g:")).count(), 1, "un solo gruppo");
    let s = a.save();
    let mut a2 = app(800, 500);
    a2.load(&s);
    assert_eq!(a2.chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().members.len(), 2);
}

#[test]
fn allegato_a_pezzi_fra_due_telefoni() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    let ab = b.vault.as_ref().unwrap().address();
    let id = a.chats.iter().find(|c| c.peer == ab).unwrap().id;
    a.sel = Some(id);
    let foto: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let before = a.out.len();
    assert!(a.attach("mare.jpg", &foto));
    let wires: Vec<_> = a.out.drain(before..).collect();
    assert_eq!(wires.len(), 3, "10 000 byte = 3 pezzi");
    assert!(a.chats.iter().find(|c| c.id == id).unwrap().msgs.last().unwrap().text.starts_with("Allegato: mare.jpg"));
    for (i, (_, _, w)) in wires.iter().enumerate() {
        assert!(b.receive_wire(w));
        assert_eq!(b.inbox.len(), (i == 2) as usize, "il file è intero solo dopo l'ultimo pezzo");
    }
    assert_eq!((b.inbox[0].0.as_str(), b.inbox[0].1.as_slice()), ("mare.jpg", foto.as_slice()));
    let aa = a.vault.as_ref().unwrap().address();
    let c = b.chats.iter().find(|c| c.peer == aa).unwrap();
    assert!(c.msgs.last().unwrap().text.contains("Allegato: mare.jpg · 9 KB"));
    // Troppo grande, e SMS: no.
    assert!(!a.attach("grosso", &vec![0u8; MAX_ATT + 1]));
    assert!(a.note.contains("512 KB"));
    a.go("+39333");
    assert!(!a.attach("x", b"ciao"));
}

#[test]
fn allegato_a_un_gruppo() {
    let (mut a, mut b, mut c) = (trama(1), trama(2), trama(3));
    meet(&mut a, &mut b);
    meet(&mut a, &mut c);
    let (ab, ac) = (b.vault.as_ref().unwrap().address(), c.vault.as_ref().unwrap().address());
    let g = a.new_group("Gita", &[&ab, &ac]).unwrap();
    a.sel = Some(g);
    let before = a.out.len();
    assert!(a.attach("mappa.jpg", b"abc"));
    let wires: Vec<_> = a.out.drain(before..).collect();
    assert_eq!(wires.len(), 2, "un pezzo per ciascun membro");
    for (_, to, w) in wires {
        let m = if to == ab { &mut b } else { &mut c };
        assert!(m.receive_wire(&w));
    }
    assert_eq!((b.inbox.len(), c.inbox.len()), (1, 1));
}

#[test]
fn allegato_con_miniatura_riserva_il_posto() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    let ab = b.vault.as_ref().unwrap().address();
    a.sel = Some(a.chats.iter().find(|c| c.peer == ab).unwrap().id);
    assert!(a.attach("mare.jpg", b"abc"));
    paint(&mut a);
    assert!(a.slots.is_empty(), "senza miniatura nessun posto");
    a.have.push(att_key("mare.jpg", 3));
    paint(&mut a);
    assert_eq!(a.slots.len(), 1);
    assert!(a.slots[0].1[2] >= 40 && a.slots[0].1[3] >= 30);
}

#[test]
fn carte_nella_chat() {
    assert_eq!(super::plain("ciao"), "ciao");
    let t = super::card_from_command_for_test("/luogo Bar Sport | via Roma 3");
    assert_eq!(super::card(&t), Some(("luogo", "Bar Sport", "via Roma 3")));
    assert_eq!(super::plain(&t), "Luogo: Bar Sport, via Roma 3");
    assert_eq!(super::card_from_command_for_test("/boh x"), "/boh x");
    assert!(super::card("\u{3}altro\u{3}a\u{3}b").is_none());
}

#[test]
fn carta_scritta_e_disegnata() {
    let mut a = app(800, 500);
    a.go("+39333");
    type_(&mut a, "/evento Cena | sabato alle 20");
    a.key(13);
    // Un SMS porta il testo leggibile, la chat tiene la carta.
    assert_eq!(a.out, vec![(Chan::Sms, "+39333".into(), "Evento: Cena, sabato alle 20".into())]);
    assert_eq!(super::card(&a.cur().unwrap().msgs[0].text), Some(("evento", "Cena", "sabato alle 20")));
    assert!(!paint(&mut a).is_empty());
}

/// Porta le buste in uscita da `x` a chi ha quell'indirizzo; torna quante ne ha consegnate.
fn deliver(x: &mut Messaggi, all: &mut [&mut Messaggi]) -> usize {
    let mut n = 0;
    for (_, to, w) in core::mem::take(&mut x.out) {
        for y in all.iter_mut() {
            if y.vault.as_ref().is_some_and(|v| v.address() == to) {
                n += y.receive_wire(&w) as usize;
            }
        }
    }
    n
}

fn person(seed: u8) -> Messaggi {
    let mut a = app(800, 500);
    a.vault = Some(cifra::Cassaforte::new([seed; 32]));
    a
}

#[test]
fn due_dispositivi_una_persona() {
    let (mut m, mut d, mut bob) = (person(1), person(3), person(2));
    // Alice (principale) e Bob si conoscono: lei scrive, lui accetta e risponde.
    assert!(m.accept_invite(&bob.invite().unwrap(), "Bob"));
    type_(&mut m, "ciao");
    m.key(13);
    deliver(&mut m, &mut [&mut bob]);
    bob.accept();
    let alice = m.vault.as_ref().unwrap().address();
    // Il secondo telefono di Alice (D) si collega.
    let inv = d.invite().unwrap();
    assert!(m.link_device(&inv));
    deliver(&mut m, &mut [&mut d, &mut bob]);
    assert!(d.link_req.is_some(), "il collegamento va accettato a mano");
    assert!(d.chats.is_empty());
    assert!(d.accept_link());
    deliver(&mut d, &mut [&mut m]);
    deliver(&mut m, &mut [&mut d]);
    assert_eq!(d.chats.len(), 1, "i contatti arrivano sul nuovo dispositivo");
    assert_eq!(bob.alts.len(), 1, "Bob sa del secondo telefono");
    // Bob scrive: arriva a tutti e due.
    bob.go(&alice);
    type_(&mut bob, "a tutti e due");
    bob.key(13);
    deliver(&mut bob, &mut [&mut m, &mut d]);
    let last = |x: &Messaggi| x.chats[0].msgs.last().map(|m| (m.mine, m.text.clone()));
    assert_eq!(last(&m), Some((false, "a tutti e due".into())));
    assert_eq!(last(&d), Some((false, "a tutti e due".into())));
    // D risponde: Bob lo vede nella stessa chat con Alice, e M ne riceve la copia.
    let bob_addr = bob.vault.as_ref().unwrap().address();
    d.go(&bob_addr);
    type_(&mut d, "dal secondo");
    d.key(13);
    deliver(&mut d, &mut [&mut m, &mut bob]);
    assert_eq!(bob.chats.iter().find(|c| c.peer == alice).and_then(|c| c.msgs.last()).map(|m| m.text.as_str()), Some("dal secondo"));
    assert_eq!(last(&m), Some((true, "dal secondo".into())));
    // Password: tutti e due chiedono di mandarsi le voci al collegamento; D manda le sue, solo M le riceve.
    assert!(m.vault_want && d.vault_want);
    assert!(d.sync_vault(b"voci di prova"));
    deliver(&mut d, &mut [&mut m, &mut bob]);
    assert_eq!(m.vault_in, vec![b"voci di prova".to_vec()]);
    assert!(bob.vault_in.is_empty(), "le password non escono dai miei dispositivi");
    // Cassetto condiviso: Bob lo manda ad Alice, arriva a tutti e due i suoi dispositivi col nome di Bob.
    assert!(bob.send_shared(&alice, b"cassetto"));
    deliver(&mut bob, &mut [&mut m, &mut d]);
    let bob_a = bob.vault.as_ref().unwrap().address();
    assert_eq!((m.shared_in.len(), d.shared_in.len(), m.shared_in[0].0 == bob_a), (1, 1, true));
    // Lo storico: un dispositivo collegato dopo riceve gli ultimi messaggi.
    let mut d2 = person(6);
    let inv2 = d2.invite().unwrap();
    assert!(m.link_device(&inv2));
    deliver(&mut m, &mut [&mut d2, &mut bob]);
    assert!(d2.accept_link());
    deliver(&mut d2, &mut [&mut m]);
    for _ in 0..3 {
        deliver(&mut m, &mut [&mut d2]);
    }
    let texts: Vec<&str> = d2.chats[0].msgs.iter().map(|m| m.text.as_str()).collect();
    assert!(texts.contains(&"ciao") && texts.contains(&"a tutti e due") && texts.contains(&"dal secondo"), "{texts:?}");
    // Togliere un dispositivo: Bob lo dimentica e il dispositivo si scollega.
    let d2_addr = d2.vault.as_ref().unwrap().address();
    assert_eq!(bob.alts.len(), 2);
    type_(&mut m, &format!("/scollega {}", &d2_addr[..10]));
    m.key(13);
    deliver(&mut m, &mut [&mut d2, &mut bob]);
    assert_eq!(bob.alts.len(), 1, "Bob non scrive più a quel dispositivo");
    assert!(d2.main.is_empty() && !m.devices.contains(&d2_addr));
    // Si salva e si ricarica.
    let s = m.save();
    let mut m2 = person(1);
    m2.load(&s);
    assert_eq!(m2.devices, m.devices);
    let s = bob.save();
    let mut b2 = person(2);
    b2.load(&s);
    assert_eq!(b2.alts, bob.alts);
    // Un collegamento non voluto non si fa da solo: un estraneo non ottiene copie.
    let mut eve = person(9);
    let mut v = person(5);
    assert!(eve.link_device(&v.invite().unwrap()));
    deliver(&mut eve, &mut [&mut v]);
    assert!(v.link_req.is_some() && v.main.is_empty());
    v.reject_link();
    assert!(!v.accept_link());
}

#[test]
fn carta_arriva_su_trama() {
    let (mut a, mut b) = (person(1), person(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "B"));
    type_(&mut a, "/luogo Bar | via Roma");
    a.key(13);
    assert_eq!(deliver(&mut a, &mut [&mut b]), 3, "prechiave, nome e carta");
    b.accept();
    assert_eq!(super::card(&b.chats[0].msgs[0].text), Some(("luogo", "Bar", "via Roma")));
}

#[test]
fn gruppo_grande_con_cassetta_di_gruppo() {
    use crate::relayc::{Client, GroupEvent, Relay};
    // Nove persone: Alice crea il gruppo, tutte hanno già accettato Alice (e le altre se serve).
    let mut p: Vec<Messaggi> = (1..=9u8).map(person).collect();
    let addrs: Vec<String> = p.iter().map(|m| m.vault.as_ref().unwrap().address()).collect();
    for i in 0..9 {
        for j in 0..9 {
            if i != j {
                let inv = p[j].invite().unwrap();
                assert!(p[i].accept_invite(&inv, &format!("P{}", j + 1)));
            }
        }
    }
    let members: Vec<&str> = addrs[1..].iter().map(|a| a.as_str()).collect();
    assert!(p[0].new_big_group("Condominio", &members).is_some());
    // Distribuzione: il gruppo nuovo arriva a coppie (da Alice), le catene dalla cassetta.
    for (_, to, w) in core::mem::take(&mut p[0].out) {
        let j = addrs.iter().position(|a| *a == to).unwrap();
        p[j].receive_wire(&w);
    }
    assert!(p.iter().all(|m| m.big.len() == 1 && m.big[0].mine.is_some()));
    // Il relay tiene la cassetta di gruppo; tutti la leggono senza svuotarla.
    let mut relay = Relay::default();
    let (mut cl, now) = (Client::default(), 6_000u64);
    // Gli annunci delle catene (uno per membro) vanno nella cassetta e tutti li leggono.
    for m in p.iter_mut() {
        for (mb, blob) in core::mem::take(&mut m.gout) {
            for d in cl.put_group(mb, &blob) {
                relay.serve(1, (now / 60) as u32, &d);
            }
        }
    }
    let leggi = |m: &mut Messaggi, relay: &mut Relay, src: u64| {
        let mut c = Client::default();
        let boxes = m.group_boxes();
        for req in c.poll_groups(&boxes, now, 0) {
            for r in relay.serve(src, (now / 60) as u32, &req) {
                match c.recv_group(&r) {
                    Some(GroupEvent::Blob(b)) => _ = m.receive_wire(&cifra::hex(&b)),
                    Some(GroupEvent::End(mb, next)) => m.group_read_to(&mb, next),
                    None => {}
                }
            }
        }
    };
    for k in 0..9 {
        // Il relay dà al massimo 8 buste per volta: si ripete finché non c'è altro.
        for _ in 0..2 {
            leggi(&mut p[k], &mut relay, 100 + k as u64);
        }
    }
    assert_eq!(p.iter().map(|m| m.big[0].chains.len()).collect::<Vec<_>>(), vec![8; 9], "ogni membro ha la catena degli altri otto");
    // Un messaggio, una busta sola.
    let gp = format!("g:{}", p[0].big[0].id);
    p[0].go(&gp);
    p[0].sel = p[0].chats.iter().find(|c| c.peer.starts_with("g:")).map(|c| c.id);
    type_(&mut p[0], "assemblea giovedì");
    p[0].key(13);
    assert_eq!(p[0].gout.len(), 1);
    assert!(p[0].out.is_empty(), "niente messaggio per ciascuno");
    for (mb, blob) in core::mem::take(&mut p[0].gout) {
        for d in cl.put_group(mb, &blob) {
            relay.serve(1, (now / 60) as u32, &d);
        }
    }
    for k in 1..9 {
        leggi(&mut p[k], &mut relay, 200 + k as u64);
        let chat = p[k].chats.iter().find(|c| c.peer.starts_with("g:")).unwrap();
        assert_eq!(chat.msgs.last().map(|m| m.text.as_str()), Some("P1: assemblea giovedì"), "membro {k}");
    }
    // Un altro scrive, e salvare e ricaricare non perde le catene.
    let s = p[4].save();
    let mut again = person(5);
    again.load(&s);
    assert_eq!(again.big[0].chains.len(), 8);
    assert!(again.big[0].since >= 1);
    // Alice toglie P9: segreto nuovo, cassetta nuova; P9 non legge più, gli altri sì.
    p[0].sel = p[0].chats.iter().find(|c| c.peer.starts_with("g:")).map(|c| c.id);
    let old_mb = p[0].big[0].mailbox();
    type_(&mut p[0], &format!("/togli {}", &addrs[8][..10]));
    p[0].key(13);
    assert_ne!(p[0].big[0].mailbox(), old_mb);
    assert_eq!(p[0].chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().members.len(), 7);
    for (_, to, w) in core::mem::take(&mut p[0].out) {
        let j = addrs.iter().position(|a| *a == to).unwrap();
        assert_ne!(j, 8, "chi esce non riceve il segreto nuovo");
        p[j].receive_wire(&w);
    }
    for m in p.iter_mut().take(8) {
        for (mb, blob) in core::mem::take(&mut m.gout) {
            for d in cl.put_group(mb, &blob) {
                relay.serve(1, (now / 60) as u32, &d);
            }
        }
    }
    for k in 0..8 {
        for _ in 0..2 {
            leggi(&mut p[k], &mut relay, 300 + k as u64);
        }
    }
    assert_eq!(p[3].big[0].chains.len(), 7);
    type_(&mut p[0], "senza P9");
    p[0].key(13);
    for (mb, blob) in core::mem::take(&mut p[0].gout) {
        for d in cl.put_group(mb, &blob) {
            relay.serve(1, (now / 60) as u32, &d);
        }
    }
    leggi(&mut p[8], &mut relay, 400);
    assert_ne!(p[8].chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().msgs.last().map(|m| m.text.as_str()), Some("P1: senza P9"));
    leggi(&mut p[2], &mut relay, 401);
    assert_eq!(p[2].chats.iter().find(|c| c.peer.starts_with("g:")).unwrap().msgs.last().map(|m| m.text.as_str()), Some("P1: senza P9"));
}

#[test]
fn carte_e_adesivi_dal_menu() {
    let mut m = person(1);
    let b = person(2);
    assert!(m.accept_invite(&b.invite().unwrap(), "Bea"));
    m.sel = m.chats.last().map(|c| c.id);
    m.menu(81);
    assert_eq!(m.compose, "/evento ");
    type_(&mut m, "Cena | venerdì 20");
    m.key(13);
    assert_eq!(super::card(&m.chats.last().unwrap().msgs.last().unwrap().text), Some(("evento", "Cena", "venerdì 20")));
    m.menu(84);
    let t = m.chats.last().unwrap().msgs.last().unwrap().text.clone();
    assert_eq!(super::card(&t), Some(("adesivo", "Bravo", "")));
    assert!(m.compose.is_empty());
    assert!(!paint(&mut m).is_empty());
}

#[test]
fn data_breve_oltre_un_giorno() {
    // 1/1/2000 = giorno 0; 12 gennaio 2000 = giorno 11; 25 dicembre 2026.
    assert_eq!(super::when(20 * 1440, 11 * 1440), "12 gen");
    assert_eq!(super::when(5000 * 1440, 4 * 1440 + 90), "5 gen");
    assert_eq!(super::when(1440 + 5, 1440), "00:00");
}

#[test]
fn invito_incollato_arrivato_e_gruppo_dall_elenco() {
    let (mut a, mut b, mut c) = (person(1), person(2), person(3));
    // Incollato in Cerca + Invio: nasce la chat cifrata; l'invito arrivato per SMS si tocca.
    let inv = b.invite().unwrap();
    type_(&mut a, &inv);
    a.key(13);
    assert_eq!(a.cur().unwrap().chan, Chan::Trama);
    type_(&mut a, "/nome Bruno");
    a.key(13);
    assert_eq!(a.cur().unwrap().name, "Bruno");
    let sms = format!("Scrivimi qui: {}", c.invite().unwrap());
    a.receive(Chan::Sms, "+39333", "Carla", &sms);
    let id = a.chats.iter().find(|c| c.peer == "+39333").unwrap().id;
    a.open(id);
    paint(&mut a);
    let (r, _) = *a.hits.iter().find(|h| matches!(h.1, Hit::Invito(_))).expect("carta dell'invito");
    a.key(K_CLICK | ((r[0] + 2) as u32) << 12 | (r[1] + 2) as u32);
    assert_eq!((a.cur().unwrap().chan, a.cur().unwrap().name.as_str()), (Chan::Trama, "Carla"));
    // Nuovo gruppo: si scelgono le due persone cifrate e Invio.
    a.menu(13);
    assert_eq!(a.rows.len(), 2, "{:?} {:?}", a.picking, a.chats.iter().map(|c| (c.chan, c.peer.len(), c.name.clone())).collect::<Vec<_>>());
    for n in 0..2 {
        paint(&mut a);
        let (r, _) = *a.hits.iter().find(|h| h.1 == Hit::Row(n)).unwrap();
        a.key(K_CLICK | ((r[0] + 40) as u32) << 12 | (r[1] + 5) as u32);
    }
    a.key(13);
    assert_eq!(a.cur().unwrap().members.len(), 2);
    // Il nome nuovo arriva a tutti col messaggio seguente; chi esce sparisce dagli elenchi.
    type_(&mut a, "/nome Gita");
    a.key(13);
    type_(&mut a, "ciao");
    a.key(13);
    deliver(&mut a, &mut [&mut b, &mut c]);
    b.accept();
    c.accept();
    let g = b.chats.iter().position(|x| x.peer.starts_with("g:")).expect("gruppo da B");
    assert_eq!((b.chats[g].name.as_str(), b.chats[g].members.len()), ("Gita", 2));
    assert!(!b.news.is_empty(), "B è avvisato");
    let gid = b.chats[g].id;
    b.open(gid);
    b.menu(14);
    deliver(&mut b, &mut [&mut a, &mut c]);
    let g = a.chats.iter().find(|x| x.peer.starts_with("g:")).unwrap();
    assert_eq!(g.members.len(), 1, "B non c'è più");
}

#[test]
fn consegna_letto_rinvio_e_azioni() {
    let (mut a, mut b) = (person(1), person(2));
    assert!(a.accept_invite(&b.invite().unwrap(), "Bob"));
    a.tick(100);
    type_(&mut a, "uno");
    a.key(13);
    // La prima busta si perde: dopo un minuto riparte, e una sola copia arriva.
    a.out.clear();
    assert!(a.tick(101));
    deliver(&mut a, &mut [&mut b]);
    b.accept();
    deliver(&mut b, &mut [&mut a]);
    assert!(a.cur().unwrap().msgs[0].wait.is_empty(), "consegnato");
    assert!(a.cur().unwrap().msgs[0].seen, "Bob ha la chat aperta: letto");
    assert!(!a.tick(5000), "niente più rinvii");
    // Conferma persa: il rinvio non raddoppia il messaggio.
    type_(&mut a, "due");
    a.key(13);
    deliver(&mut a, &mut [&mut b]);
    b.out.clear();
    a.tick(5001);
    deliver(&mut a, &mut [&mut b]);
    deliver(&mut b, &mut [&mut a]);
    assert_eq!(b.cur().unwrap().msgs.len(), 2);
    assert!(a.cur().unwrap().msgs[1].wait.is_empty());
    // Risposta, reazione, modifica, cancellazione.
    b.picked = Some(0);
    b.menu(100);
    type_(&mut b, "eccomi");
    b.key(13);
    b.picked = Some(1);
    b.menu(111);
    deliver(&mut b, &mut [&mut a]);
    let c = a.cur().unwrap();
    assert_eq!(c.msgs[2].reply, c.msgs[0].id);
    assert_eq!(c.msgs[1].reacts[0].1, "Cuore");
    a.picked = Some(1);
    a.menu(103);
    a.compose = "due e mezzo".into();
    a.key(13);
    deliver(&mut a, &mut [&mut b]);
    assert!(b.cur().unwrap().msgs[1].edited);
    assert_eq!(b.cur().unwrap().msgs[1].text, "due e mezzo");
    // Quello che hanno scritto gli altri non si cancella per tutti.
    b.picked = Some(1);
    b.menu(104);
    assert_eq!(b.cur().unwrap().msgs.len(), 3);
    a.picked = Some(1);
    a.menu(104);
    deliver(&mut a, &mut [&mut b]);
    assert_eq!((a.cur().unwrap().msgs.len(), b.cur().unwrap().msgs.len()), (2, 2));
    // Tutto sopravvive al riavvio.
    let saved = a.save();
    let mut a2 = app(800, 500);
    a2.load(&saved);
    let (x, y) = (&a.chats[0].msgs, &a2.chats[0].msgs);
    assert!(x.iter().zip(y).all(|(p, q)| p.id == q.id && p.reply == q.reply && p.wait == q.wait && p.reacts == q.reacts));
}

#[test]
fn allegato_con_un_pezzo_perso_riparte_e_si_conferma() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    let ab = b.vault.as_ref().unwrap().address();
    let id = a.chats.iter().find(|c| c.peer == ab).unwrap().id;
    a.sel = Some(id);
    a.tick(100);
    a.out.clear();
    assert!(a.attach("mare.jpg", &vec![7u8; 10_000]));
    a.out.remove(1);
    deliver(&mut a, &mut [&mut b]);
    assert!(b.inbox.is_empty());
    assert!(a.tick(200), "senza conferma riparte");
    deliver(&mut a, &mut [&mut b]);
    assert_eq!(b.inbox.len(), 1);
    deliver(&mut b, &mut [&mut a]);
    assert!(a.chats.iter().find(|c| c.id == id).unwrap().msgs.last().unwrap().wait.is_empty());
    assert!(!a.tick(5000));
}

/// Consegna tutto quello che c'è in uscita, finché non resta niente.
fn consegna(all: &mut [Messaggi]) {
    let addr: Vec<String> = all.iter().map(|m| m.vault.as_ref().unwrap().address()).collect();
    loop {
        let wires: Vec<_> = all.iter_mut().flat_map(|m| core::mem::take(&mut m.out)).collect();
        if wires.is_empty() {
            return;
        }
        for (_, to, w) in wires {
            let i = addr.iter().position(|a| *a == to).unwrap();
            all[i].receive_wire(&w);
        }
    }
}

#[test]
fn gruppo_fra_chi_non_si_conosce() {
    let mut p = [trama(1), trama(2), trama(3)];
    // Bob e Carla incollano l'invito di Alice; fra loro non si sono mai scritti.
    let code = p[0].invite().unwrap();
    for i in [1, 2] {
        assert!(p[i].accept_invite(&code, "Alice"));
        type_(&mut p[i], "ciao");
        p[i].key(13);
        consegna(&mut p);
        p[0].accept();
    }
    let peers: Vec<String> = [1, 2].iter().map(|&i| p[i].vault.as_ref().unwrap().address()).collect();
    let g = p[0].new_group("Gita", &[&peers[0], &peers[1]]).unwrap();
    p[0].sel = Some(g);
    type_(&mut p[0], "si parte");
    p[0].key(13);
    consegna(&mut p);
    // Bob e Carla rispondono insieme, prima di aver ricevuto niente l'uno dall'altra.
    for (i, t) in [(1, "vengo"), (2, "anch'io")] {
        p[i].sel = p[i].chats.iter().find(|c| c.peer.starts_with("g:")).map(|c| c.id);
        type_(&mut p[i], t);
        p[i].key(13);
    }
    consegna(&mut p);
    for i in [1, 2] {
        type_(&mut p[i], "a dopo");
        p[i].key(13);
        consegna(&mut p);
    }
    for m in &p {
        let c = m.chats.iter().find(|c| c.peer.starts_with("g:")).unwrap();
        let all: String = c.msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("|");
        assert!(all.contains("vengo") && all.contains("anch'io") && all.matches("a dopo").count() == 2, "{all}");
        assert!(c.msgs.iter().filter(|m| m.mine).all(|m| m.wait.is_empty()), "consegne confermate");
        assert!(m.requests.is_empty());
    }
}

#[test]
fn silenzia_e_blocca() {
    let mut p = [trama(1), trama(2)];
    let code = p[0].invite().unwrap();
    assert!(p[1].accept_invite(&code, "A"));
    type_(&mut p[1], "ciao");
    p[1].key(13);
    consegna(&mut p);
    p[0].accept();
    p[0].page = false;
    p[0].news.clear();
    for (cmd, msgs, news) in [(16, 2, 0), (17, 2, 0), (17, 3, 1)] {
        // Silenziata: arriva senza avviso. Bloccata: non arriva. Sbloccata: di nuovo tutto.
        p[0].menu(cmd);
        type_(&mut p[1], "ehi");
        p[1].key(13);
        consegna(&mut p);
        assert_eq!((p[0].chats[0].msgs.len(), p[0].news.len()), (msgs, news), "voce {cmd}");
    }
    let mut again = app(800, 500);
    p[0].menu(16);
    again.load(&p[0].save());
    assert_eq!(again.chats[0].quiet, 1);
}

#[test]
fn vocale_col_microfono_al_posto_di_invia() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    a.out.clear();
    paint(&mut a);
    let mic = a.hits.iter().find(|h| h.1 == Hit::Micro).unwrap().0;
    a.key(K_CLICK | (mic[0] as u32 + 2) << 12 | (mic[1] as u32 + 2));
    paint(&mut a);
    assert!(a.voice == Some(0) && a.hits.iter().any(|h| h.1 == Hit::Annulla));
    let send = a.hits.iter().find(|h| h.1 == Hit::Send).unwrap().0;
    a.key(K_CLICK | (send[0] as u32 + 2) << 12 | (send[1] as u32 + 2));
    assert!(a.voice_done);
    a.voice = None;
    assert!(a.attach("Vocale-1-2.wav", &[0; 44 + 8000 * 12]));
    assert_eq!(a.cur().unwrap().msgs.last().unwrap().text, "Vocale 0:12");
    // Dopo il riavvio il vocale si riconosce ancora (e si può riascoltare).
    let key = a.cur().unwrap().msgs.last().unwrap().att;
    let mut c = trama(1);
    c.load(&a.save());
    assert!(c.chats.iter().flat_map(|c| &c.msgs).any(|m| m.att == key && key != 0));
    assert!(is_voice("Vocale-1-2.wav") && !is_voice("Vocale-../x.wav"));
}

#[test]
fn profilo_il_nome_arriva_con_la_tilde_e_resta() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    a.account = "Anna".into();
    a.told.clear();
    a.sel = a.chats.last().map(|c| c.id);
    a.out.clear();
    a.compose = "ciao".into();
    a.send();
    for (_, _, w) in core::mem::take(&mut a.out) {
        b.receive_wire(&w);
    }
    assert!(b.chats.iter().any(|c| c.name == "~Anna"), "{:?}", b.chats.iter().map(|c| &c.name).collect::<Vec<_>>());
    let mut c = trama(2);
    c.load(&b.save());
    assert!(c.chats.iter().any(|c| c.name == "~Anna"));
    // Chi non vuole dirlo, non lo dice.
    a.compose = "/profilo -".into();
    a.send();
    assert_eq!(a.my_name(), "");
    let mut s = trama(3);
    s.receive(Chan::Sms, "+39 333 1234567", "+39 333 1234567", "ciao");
    assert!(s.from_book(|_| Some("Carla".into())));
    assert_eq!(s.chats[0].name, "Carla");
}

#[test]
fn copia_e_ripristino_senza_sessioni() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    // La busta col nome e l'invito, rimasta in coda dal primo messaggio.
    for (_, _, w) in core::mem::take(&mut a.out) {
        b.receive_wire(&w);
    }
    let give = |from: &mut Messaggi, to: &mut Messaggi| {
        for (_, _, w) in core::mem::take(&mut from.out) {
            to.receive_wire(&w);
        }
    };
    let scrivi = |m: &mut Messaggi, t: &str| {
        m.sel = m.chats.first().map(|c| c.id);
        m.compose = t.into();
        m.send();
    };
    let has = |m: &Messaggi, t: &str| m.chats.iter().flat_map(|c| &c.msgs).any(|x| x.text == t);
    give(&mut b, &mut a);
    scrivi(&mut a, "prima");
    give(&mut a, &mut b);
    scrivi(&mut b, "risposta");
    give(&mut b, &mut a);
    let copy = a.copy_text();
    assert!(!copy.lines().any(|l| l.starts_with("P ")), "{copy}");
    let old = a.copy_text();
    // Apparecchio nuovo, con un altro seme.
    let mut n = trama(9);
    n.restore(&old, 7);
    assert_eq!(n.vault.as_ref().unwrap().address(), a.vault.as_ref().unwrap().address());
    assert!(has(&n, "prima") && has(&n, "risposta"));
    scrivi(&mut n, "dal nuovo");
    give(&mut n, &mut b);
    assert!(has(&b, "dal nuovo"));
    scrivi(&mut b, "ti leggo");
    give(&mut b, &mut n);
    assert!(has(&n, "ti leggo"));
    // Anche chi era stato invitato ricomincia: ha l'invito dell'altro, arrivato col nome.
    let mut m = trama(8);
    m.restore(&b.copy_text(), 9);
    scrivi(&mut m, "anch'io");
    give(&mut m, &mut n);
    assert!(has(&n, "anch'io"));
}

#[test]
fn profilo_senza_nome_manda_solo_l_invito() {
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    a.told.clear();
    a.sel = a.chats.last().map(|c| c.id);
    a.compose = "ciao".into();
    a.send();
    for (_, _, w) in core::mem::take(&mut a.out) {
        b.receive_wire(&w);
    }
    assert!(b.chats.iter().all(|c| !c.name.starts_with('~')), "{:?}", b.chats.iter().map(|c| &c.name).collect::<Vec<_>>());
    assert!(b.names.is_empty(), "{:?}", b.names);
}

#[test]
fn chiamata_invito_accetto_e_chiudi() {
    use crate::chiamata::Voce;
    let (mut a, mut b) = (trama(1), trama(2));
    meet(&mut a, &mut b);
    let pass = |from: &mut Messaggi, to: &mut Messaggi| {
        for (_, w) in core::mem::take(&mut from.ring) {
            to.receive_wire(&w);
        }
    };
    (a.now_s, b.now_s) = (1000, 1001);
    a.sel = a.chats.first().map(|c| c.id);
    a.start_call();
    assert!(matches!(a.voce.pop(), Some(Voce::Prepara(_))));
    a.call_ready(([10, 0, 0, 1], 4000), 1000);
    pass(&mut a, &mut b);
    assert!(matches!(b.voce.pop(), Some(Voce::Squilla(_))));
    b.call_ready(([10, 0, 0, 2], 5000), 1002);
    let Some(Voce::Avvia(k, r)) = b.voce.pop() else { panic!() };
    assert_eq!(r, ([10, 0, 0, 1], 4000));
    pass(&mut b, &mut a);
    assert_eq!(a.voce.pop(), Some(Voce::Avvia(k, ([10, 0, 0, 2], 5000))));
    b.call_closed();
    pass(&mut b, &mut a);
    assert_eq!(a.voce.pop(), Some(Voce::Chiudi));
    assert!(a.call.is_none() && b.call.is_none());
    // Senza risposta si smette; un invito vecchio non squilla.
    a.start_call();
    a.call_ready(([10, 0, 0, 1], 4000), 2000);
    a.call_tick(2061);
    assert!(a.call.is_none());
    a.ring.truncate(1);
    b.now_s = 2500;
    pass(&mut a, &mut b);
    assert!(b.call.is_none() && b.chats.iter().flat_map(|c| &c.msgs).any(|m| m.text == "Chiamata persa"));
}
