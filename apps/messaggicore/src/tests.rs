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
    type_(&mut a, "zzz");
    a.key(13);
    assert_eq!(a.cur().unwrap().peer, "zzz");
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
    assert_eq!(a.style.kind, Kind::Intreccio, "lo stile è solo di questa conversazione");
    a.menu(50);
    assert_eq!(a.style_of(&a.chats[0]).kind, Kind::Intreccio);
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
    let mut d = Vec::new();
    a.declare(&mut d);
    assert!(!d.is_empty());
}

#[test]
fn a_capo_non_perde_lettere() {
    let l = super::draw::wrap_for_test("una parola lunghissima qui", 8);
    assert!(l.iter().all(|s| s.chars().count() <= 8));
    assert_eq!(l.concat().replace(' ', ""), "unaparolalunghissimaqui");
}
