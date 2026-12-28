use super::*;
use alloc::string::ToString;

const AMICI: &str = include_str!("../../../desk/src/amici.vcf");

fn rubrica(w: u32, h: u32) -> Rubrica {
    let mut c = Rubrica::new();
    c.key(K_SYS | w << 12 | h);
    c.key(K_SYS | SYS_FONT | (8 * 64) << 12 | 20 << 6 | 13);
    c.today = (2026, 12, 15);
    c.load(AMICI);
    c
}

fn typ(c: &mut Rubrica, s: &str) {
    s.chars().for_each(|ch| _ = c.key(ch as u32));
}

fn names(c: &Rubrica) -> Vec<String> {
    c.rows.iter().map(|r| match r {
        Row::Fav => "*".into(),
        Row::Letter(l) => l.to_string(),
        Row::C(id) => c.book.get(*id).unwrap().name.clone(),
    }).collect()
}

#[test]
fn vcard_ed_elenco() {
    let mut c = rubrica(820, 560);
    assert_eq!(c.book.len(), 8);
    let a = c.book.all()[0].clone();
    assert_eq!((a.org.as_str(), a.phones[0].as_str(), a.addr.as_str(), a.bday, a.fav), ("Studio Rossi Architetti", "+393331234567", "Via Roma 12, Milano, 20121, Italia", 19901218, true));
    assert_eq!(c.book.all()[2].bday, 308);
    assert_eq!(c.book.all()[4].note, "Conosciuta al corso di ceramica, le piacciono i fiori di campo.");
    // Preferiti in cima, poi le lettere.
    assert_eq!(names(&c)[..6], ["*", "Anna Rossi", "Chiara Bianchi", "B", "Bruno Esposito", "D"]);
    // Andata e ritorno: stessi dati, niente doppioni.
    let mut b = Book::new();
    assert_eq!(b.read_vcard(&c.save()), (8, 0));
    assert_eq!(b.all()[..], c.book.all()[..]);
    c.import(AMICI);
    assert_eq!((c.book.len(), c.note.as_str()), (8, "I contatti del file c'erano già"));
    // Per cognome: Bianchi, Conti, Esposito...
    c.menu(11);
    assert_eq!(names(&c)[..8], ["*", "Chiara Bianchi", "Anna Rossi", "C", "Davide Conti", "E", "Bruno Esposito", "F"]);
}

#[test]
fn cerca_mentre_si_scrive() {
    let mut c = rubrica(820, 560);
    typ(&mut c, "conti");
    assert!(c.finding);
    assert_eq!(names(&c), ["Davide Conti"]);
    assert_eq!(c.cur().unwrap().name, "Davide Conti");
    c.key(27);
    typ(&mut c, "4455");
    assert_eq!(names(&c), ["Davide Conti"]);
    c.key(27);
    typ(&mut c, "BIBLIO");
    assert_eq!(names(&c), ["Luca Moretti"]);
    c.key(27);
    typ(&mut c, "esempio.it");
    assert_eq!(c.rows.len(), 4);
    c.key(27);
    assert!(!c.finding && c.find.is_empty() && c.rows.len() > 8);
}

#[test]
fn nuovo_modifica_elimina_annulla() {
    let mut c = rubrica(820, 560);
    c.key(K_CTRL | 'n' as u32);
    typ(&mut c, "Élise Durand");
    c.key(9);
    c.key(9);
    typ(&mut c, "+33 6 12 34 56 78");
    // Il telefono scritto fa comparire una riga vuota per il secondo.
    let ed = c.ed.as_ref().unwrap();
    assert_eq!(ed.f.iter().filter(|f| f.0 == 2).count(), 2);
    c.key(9);
    c.key(9);
    typ(&mut c, "non-email");
    assert_eq!(c.key(13), Some(false));
    assert_eq!(c.note, "Email non valida");
    (0..9).for_each(|_| _ = c.key(8));
    typ(&mut c, "elise@esempio.fr");
    c.key(K_DOWN);
    c.key(K_DOWN);
    c.key(K_DOWN);
    typ(&mut c, "31/1/1992");
    c.key(K_CTRL | 'd' as u32);
    assert_eq!(c.key(13), Some(true));
    let e = c.cur().unwrap().clone();
    assert_eq!((e.name.as_str(), e.phones.clone(), e.emails[0].as_str(), e.bday, e.fav), ("Élise Durand", alloc::vec!["+33612345678".to_string()], "elise@esempio.fr", 19920131, true));
    // «É» va con la E, tra i preferiti.
    assert_eq!(names(&c)[..4], ["*", "Anna Rossi", "Chiara Bianchi", "Élise Durand"]);
    // Modifica: Invio apre, il compleanno sbagliato lo dice.
    c.key(13);
    assert_eq!(c.ed.as_ref().unwrap().f[7], (5, "31/01/1992".into(), 0));
    c.ed.as_mut().unwrap().f[7].1 = "31/13".into();
    c.key(13);
    assert!(c.note.starts_with("Compleanno"));
    c.key(27);
    // Canc e Ctrl+Z.
    assert_eq!(c.key(K_DEL), Some(true));
    assert_eq!((c.book.len(), c.note.as_str()), (8, "Eliminato «Élise Durand»: Ctrl+Z lo rimette"));
    assert_eq!(c.cur().unwrap().name, "Bruno Esposito");
    assert_eq!(c.key(K_CTRL | 'z' as u32), Some(true));
    assert_eq!((c.book.len(), c.cur().unwrap().id), (9, e.id));
}

#[test]
fn numeri_da_leggere() {
    assert_eq!(tel("+393331234567"), "+39 333 123 4567");
    assert_eq!(tel("+15551234567"), "+1 555 123 4567");
    assert_eq!(tel("0244556677"), "024 455 6677");
    assert_eq!(tel("112"), "112");
}

#[test]
fn compleanni_e_riga_in_fondo() {
    let mut c = rubrica(820, 560);
    assert_eq!(c.status(), "Compleanno di Anna Rossi: tra 3 giorni, 36 anni");
    c.today = (2026, 12, 18);
    assert_eq!(c.status(), "Compleanno di Anna Rossi: oggi, 36 anni");
    c.today = (2026, 12, 19);
    assert_eq!(c.status(), "Compleanno di Sofia Greco: tra 21 giorni, 29 anni");
    c.today = (2026, 2, 20);
    assert_eq!(c.status(), "Compleanno di Chiara Bianchi: tra 16 giorni");
    c.today = (2026, 7, 1);
    assert_eq!(c.status(), "8 contatti, preferiti: 2");
    assert_eq!((c.age(19901218), c.age(308)), (Some(35), None));
}

#[test]
fn disegno_largo_e_stretto() {
    let mut o = Vec::new();
    // Largo: elenco e scheda; un clic su una riga la sceglie.
    let mut c = rubrica(820, 560);
    c.paint(&mut o);
    assert!(o.len() > 500 && o.len() < MAX);
    let (r, _) = *c.hits.iter().find(|h| h.1 == Hit::Row(4)).unwrap();
    c.key(K_CLICK | ((r[0] + 5) as u32) << 12 | (r[1] + 5) as u32);
    assert_eq!(c.cur().unwrap().name, "Bruno Esposito");
    c.declare(&mut o);
    assert_eq!((o[0], o[1]), (6, 1));
    // Stretto (PSP): l'elenco, Invio la scheda, Esc torna; la scheda scorre.
    let mut c = rubrica(480, 200);
    c.paint(&mut o);
    assert!(!c.page);
    c.key(13);
    c.paint(&mut o);
    assert!(c.page && c.tall > 0);
    c.key(K_DOWN);
    assert_eq!(c.stop, 20);
    c.key(27);
    assert!(!c.page);
    // Modulo stretto e rubrica vuota.
    c.key(K_CTRL | 'n' as u32);
    c.paint(&mut o);
    let mut e = Rubrica::new();
    e.paint(&mut o);
    assert!(e.hits.iter().any(|h| h.1 == Hit::New));
}

#[test]
fn esporta() {
    let mut c = rubrica(820, 560);
    c.menu(6);
    let v = c.export.take().unwrap();
    assert!(v.starts_with("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Anna Rossi\r\nN:Rossi;Anna;;;\r\n"));
    assert!(v.contains("BDAY:--0308\r\n") && v.contains("CATEGORIES:Preferiti\r\n") && v.contains("NOTE:Conosciuta al corso di ceramica\\, le"));
    assert_eq!(c.note, "Esportati: 8 contatti, in Documenti come Contatti.vcf");
}

const MAX: usize = haiku_testo::draw::MAX_PAINT;

#[test]
fn gruppi_doppioni_e_unione() {
    let mut c = rubrica(820, 560);
    let mut g = c.book.get(1).unwrap().clone();
    g.groups = alloc::vec!["Famiglia".into(), "Amici".into()];
    c.book.put(g).unwrap();
    c.refresh();
    // I gruppi vanno e vengono con la vCard; un gruppo filtra l'elenco; Ctrl+G passa al prossimo.
    let mut b = Book::new();
    b.read_vcard(&c.save());
    assert_eq!(b.get(1).unwrap().groups, ["Famiglia", "Amici"]);
    assert_eq!(c.groups(), ["Amici", "Famiglia"]);
    c.key(K_CTRL | 'g' as u32);
    assert_eq!(c.group.as_deref(), Some("Amici"));
    assert_eq!(names(&c).iter().filter(|n| n.len() > 1).count(), 1);
    c.key(K_CTRL | 'g' as u32);
    c.key(K_CTRL | 'g' as u32);
    assert_eq!(c.group, None);
    // Una seconda scheda con lo stesso numero: da unire, senza perdere nulla; Ctrl+Z annulla.
    let (n0, tel0) = (c.book.len(), c.book.get(1).unwrap().phones[0].clone());
    c.book.put(Contact { name: "A. Rossi".into(), phones: alloc::vec![tel0, "0255501".into()], emails: alloc::vec!["a@esempio.it".into()], ..Contact::default() }).unwrap();
    assert_eq!(c.pairs().len(), 1);
    c.menu(13);
    assert!(c.dup);
    c.key(13);
    assert_eq!((c.book.len(), c.pairs().len(), c.dup), (n0, 0, false));
    let m = c.book.get(1).unwrap();
    assert_eq!((m.phones.len(), m.emails.contains(&"a@esempio.it".to_string())), (2, true));
    c.key(K_CTRL | 'z' as u32);
    assert_eq!((c.book.len(), c.pairs().len()), (n0 + 1, 1));
    // «Non sono la stessa» non la propone più.
    c.menu(13);
    c.key(9);
    assert!(c.pairs().is_empty() && !c.dup);
}

#[test]
fn telefono_riga_del_titolo_del_sistema() {
    let mut c = rubrica(384, 640);
    let mut o = Vec::new();
    c.declare(&mut o);
    c.key(13);
    c.declare(&mut o);
    c.paint(&mut o);
    assert!(c.page);
}

#[test]
fn verbi_della_scheda() {
    let mut c = rubrica(820, 560);
    c.sel = Some(1);
    c.key(K_CTRL | 13);
    assert_eq!(c.go.take(), Some((0, c.book.get(1).unwrap().phones[0].clone())));
    c.menu(22);
    assert_eq!(c.go.take().map(|g| g.0), Some(2));
    c.sel = Some(4);
    c.menu(21);
    assert_eq!(c.go.take().map(|g| g.0), Some(1));
}

#[test]
fn filtri_della_ricerca() {
    let mut c = rubrica(820, 560);
    let mut n = |q: &str| {
        c.find = q.into();
        c.refresh();
        c.ids().count()
    };
    let (tutti, tel) = (n(""), n("con:telefono "));
    assert!(tel > 0 && tel < tutti && n("con:telefono solo:preferiti ") < tel);
    assert_eq!((n("con:telefono anna"), n("con:telefono")), (1, 0), "senza lo spazio è ancora una parola");
    c.find = "con:telefono ".into();
    assert!(c.filtri().iter().any(|f| f.2 == "con:telefono" && f.1 == tel));
}

#[test]
fn testata_coi_comandi() {
    let mut c = rubrica(820, 560);
    c.paint(&mut Vec::new());
    let premi = |c: &mut Rubrica, h: Hit| {
        let r = c.hits.iter().find(|x| x.1 == h).expect("un tondo").0;
        c.key(K_CLICK | ((r[0] + r[2] / 2) as u32) << 12 | (r[1] + 10) as u32);
    };
    let era = c.cur().unwrap().fav;
    premi(&mut c, Hit::Fav);
    assert_eq!(c.cur().unwrap().fav, !era);
    premi(&mut c, Hit::Go(2));
    assert_eq!(c.go.take(), Some((2, "anna.rossi@esempio.it".into())));
}

#[test]
fn due_omonimi_restano_due_e_reimportare_non_raddoppia() {
    let v = "BEGIN:VCARD\nFN:Marco Rossi\nTEL:3331\nEND:VCARD\nBEGIN:VCARD\nFN:Marco Rossi\nTEL:3332\nEND:VCARD\n";
    let mut r = Rubrica::new();
    r.load(v);
    assert_eq!(r.book.len(), 2);
    r.import(v);
    assert_eq!(r.book.len(), 2);
}

#[test]
fn il_biglietto_torna_fedele_e_le_etichette_restano() {
    let v = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:abc\r\nFN:Anna De Luca\r\nN:De Luca;Anna;;;\r\nNICKNAME:Nina\r\nTEL;TYPE=CELL,VOICE:3331112222\r\nTEL;type=WORK:021234\r\nPHOTO;ENCODING=b:AAAA\r\nitem1.X-ABLABEL:Mare\r\nEND:VCARD\r\n";
    let mut r = Rubrica::new();
    r.load(v);
    // Modificare senza toccare nulla non perde niente.
    r.menu(2);
    r.key(13);
    let out = r.save();
    for x in ["UID:abc", "NICKNAME:Nina", "N:De Luca;Anna", "TEL;TYPE=CELL:3331112222", "TEL;TYPE=WORK:021234", "item1.X-ABLABEL:Mare"] {
        assert!(out.contains(x), "{x} in {out}");
    }
    assert!(!out.contains("PHOTO"));
    // Ctrl+T sul primo numero: Cellulare → Casa.
    r.menu(2);
    r.key(9);
    r.key(9);
    r.key(K_CTRL | 't' as u32);
    r.key(13);
    assert!(r.save().contains("TEL;TYPE=HOME:3331112222"));
}

#[test]
fn le_foto_dei_biglietti() {
    let v = "BEGIN:VCARD\r\nFN:Ada\r\nPHOTO;ENCODING=b;TYPE=JPEG:YWJj\r\n ZGVm\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Bo\r\nPHOTO:data:image/png;base64,eHk=\r\nEND:VCARD\r\n";
    let f = foto_di(v);
    assert_eq!(f, [("Ada".into(), b"abcdef".to_vec()), ("Bo".into(), b"xy".to_vec())]);
}
