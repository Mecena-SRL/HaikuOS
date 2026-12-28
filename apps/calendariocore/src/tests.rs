use super::*;

fn cal() -> Cal {
    let mut c = Cal::new();
    c.m = Metrics { w: 920, h: 560, adv64: 8 * 64, lh: 20, fs: 13, cells: false, dito: false };
    c.set_now(days(2026, 12, 14), 9 * 60 + 15);
    c.sample();
    c
}

fn keys(c: &mut Cal, s: &str) {
    for ch in s.chars() {
        c.key(ch as u32);
    }
}

#[test]
fn date() {
    assert_eq!(days(2000, 1, 1), 0);
    assert_eq!(wd(days(2026, 12, 14)), 0); // lunedì
    for n in -800..20_000 {
        let (y, m, d) = ymd(n);
        assert_eq!(days(y, m, d), n);
    }
    assert_eq!((month_len(2028, 2), month_len(2026, 2), month_len(2026, 12)), (29, 28, 31));
    assert_eq!(ymd(add_months(days(2026, 1, 31), 1)), (2026, 2, 28));
}

/// I giorni (da `a` per `len`) in cui cade una regola che comincia il giorno `a`.
fn hits(a: i32, rule: &str, len: i32) -> Vec<(u32, u32)> {
    let mut e = Ev { day: a, ..Ev::default() };
    e.set_rule(rule);
    (a..a + len).filter(|&n| e.starts(n)).map(|n| (ymd(n).1, ymd(n).2)).collect()
}

#[test]
fn ripetizioni() {
    let lun = days(2026, 12, 14);
    assert_eq!(hits(days(2026, 1, 31), "FREQ=MONTHLY", 100), [(1, 31), (3, 31)]);
    assert_eq!(hits(days(2026, 12, 25), "FREQ=YEARLY", 800).len(), 3);
    assert_eq!(hits(lun, "FREQ=DAILY;INTERVAL=3;COUNT=4", 100), [(12, 14), (12, 17), (12, 20), (12, 23)]);
    assert_eq!(hits(lun, "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR", 20), [(12, 14), (12, 18), (12, 28), (1, 1)]);
    assert_eq!(hits(lun, "FREQ=WEEKLY;UNTIL=20261228T235959Z", 60), [(12, 14), (12, 21), (12, 28)]);
    // Il secondo lunedì e l'ultimo venerdì del mese; l'ultimo giorno feriale con BYSETPOS.
    assert_eq!(hits(lun, "FREQ=MONTHLY;BYDAY=2MO", 70), [(12, 14), (1, 11), (2, 8)]);
    assert_eq!(hits(days(2026, 12, 25), "FREQ=MONTHLY;BYDAY=-1FR", 70), [(12, 25), (1, 29), (2, 26)]);
    assert_eq!(hits(days(2026, 12, 31), "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", 70), [(12, 31), (1, 29), (2, 26)]);
    assert_eq!(hits(lun, "FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU", 500)[1..], [(3, 28), (3, 26)]);
}

#[test]
fn una_sola_o_tutta_la_serie() {
    let mut c = cal();
    let palestra = c.evs.iter().position(|e| e.title == "Palestra").unwrap();
    let martedi = c.today + 1;
    // Solo questa: le altre restano.
    c.open(palestra, martedi + 7);
    assert_eq!(c.ed.as_ref().unwrap().field(), F::Title);
    keys(&mut c, "!");
    c.done();
    let titles = |c: &Cal, n| c.of(n).into_iter().map(|i| c.evs[i].title.clone()).collect::<Vec<_>>();
    assert!(titles(&c, martedi + 7).contains(&"Palestra!".into()) && !titles(&c, martedi + 7).contains(&"Palestra".into()));
    assert!(titles(&c, martedi).contains(&"Palestra".into()) && titles(&c, martedi + 14).contains(&"Palestra".into()));
    // Canc toglie quella sola, Ctrl+Z la rimette.
    (c.sel, c.pick) = (martedi + 14, Some(palestra));
    c.delete();
    assert!(!titles(&c, martedi + 14).contains(&"Palestra".into()) && titles(&c, martedi).contains(&"Palestra".into()));
    c.restore();
    assert!(titles(&c, martedi + 14).contains(&"Palestra".into()));
    // Tutta la serie, un giorno dopo: si sposta tutta.
    let palestra = c.evs.iter().position(|e| e.title == "Palestra" && e.orig.is_none()).unwrap();
    c.open(palestra, martedi);
    c.ed.as_mut().unwrap().series = true;
    c.ed.as_mut().unwrap().e.day += 1;
    c.done();
    assert!(titles(&c, martedi + 22).contains(&"Palestra".into()) && !titles(&c, martedi + 21).contains(&"Palestra".into()));
}

#[test]
fn fusi_avvisi_attivita_e_inviti() {
    let mut c = cal();
    c.load("");
    // Un fuso col suo VTIMEZONE (non di quelli noti), un evento a cavallo della mezzanotte di qui, un avviso,
    // un'attività, un invito e righe che non si usano.
    let f = "BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:Isola
BEGIN:STANDARD
TZOFFSETFROM:+0530
TZOFFSETTO:+0530
DTSTART:19700101T000000
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
UID:a
DTSTART;TZID=Isola:20261215T030000
DTEND;TZID=Isola:20261215T040000
SUMMARY:Lontano
GEO:1;2
ORGANIZER;CN=\"Ada: la prima\":mailto:ada@x.it
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:io@x.it
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-PT1H30M
END:VALARM
END:VEVENT
BEGIN:VEVENT
UID:ny
DTSTART;TZID=America/New_York:20261216T200000
DURATION:PT1H
SUMMARY:New York
END:VEVENT
BEGIN:VTODO
UID:t
SUMMARY:Comprare il latte
END:VTODO
BEGIN:VTODO
UID:u
DUE;VALUE=DATE:20261216
SUMMARY:Bolletta
END:VTODO
END:VCALENDAR
";
    assert_eq!(c.import(f), 4);
    c.me = alloc::vec!["io@x.it".into()];
    // Le 3:00 a +5:30 sono le 22:30 (a Roma) del giorno prima.
    let a = c.occ(0, c.today).unwrap();
    assert_eq!((a.day, a.from, a.to), (c.today, 22 * 60 + 30, 23 * 60 + 30));
    assert_eq!((c.evs[0].alarm, c.evs[0].people.len(), c.evs[0].people[0].name.as_str()), (Some(-90), 2, "Ada: la prima"));
    // Le 20:00 di New York sono le 2:00 del giorno dopo.
    let b = c.occ(1, c.today + 3).unwrap();
    assert_eq!((b.from, b.to), (120, 180));
    assert!(c.evs[2].todo && c.evs[2].day == SENZA && c.agenda().iter().any(|r| r.0 == SENZA));
    c.check(3);
    // Rispondere e salvare: nel file restano le righe sconosciute, il fuso e l'ora.
    c.open(0, c.today);
    let at = c.ed.as_ref().unwrap().fields().iter().position(|&f| f == F::Reply).unwrap();
    c.ed.as_mut().unwrap().at = at;
    c.step(1);
    c.done();
    let s = c.resource("a");
    for l in ["DTSTART;TZID=Isola:20261215T030000", "TZOFFSETTO:+0530", "GEO:1;2", "PARTSTAT=ACCEPTED", "TRIGGER:-PT90M", "SEQUENCE:1"] {
        assert!(s.replace("
 ", "").contains(l), "{l} in {s}");
    }
    assert!(!s.contains("X-HAIKU") && !s.contains("Bolletta"));
    assert!(c.resource("u").contains("STATUS:COMPLETED"));
    // Riletto dall'app è uguale.
    let mut d = cal();
    d.load(&c.save());
    assert_eq!(d.evs, c.evs);
    assert_eq!(d.books, c.books);
    // Il Foglio del giorno: l'evento all'ora d'inizio, l'avviso a parte che suona prima.
    let t = c.today as u32 * 86_400 + (22 * 60 + 30) * 60;
    let v = c.in_arrivo();
    assert!(v.contains(&(t + 1, "Lontano".into())) && v.contains(&(t - 90 * 60 + 2, "Lontano: alle 22:30".into())), "{v:?}");
}

#[test]
fn eventi_e_viste() {
    let mut c = cal();
    assert_eq!(c.of(c.today).len(), 2);
    assert_eq!(c.status(), "Prossimo: 10:00 Revisione di HaikuOS");
    // Ctrl+N, titolo, luogo, il giorno dopo, Invio.
    c.key(K_CTRL | 'n' as u32);
    keys(&mut c, "Dentista");
    c.key(9);
    keys(&mut c, "Via Po");
    c.key(K_DOWN);
    c.key(K_RIGHT);
    assert_eq!(c.key(13), Some(true));
    let i = c.pick.unwrap();
    assert_eq!((c.evs[i].day, c.evs[i].from, c.evs[i].place.as_str()), (c.today + 1, 540, "Via Po"));
    // Settimana: le frecce spostano l'ora, Invio su una casella vuota crea alle 14.
    c.key(K_ALT | '2' as u32);
    c.key(K_LEFT);
    for _ in 0..10 {
        c.key(K_DOWN);
    }
    c.key(13);
    let ed = c.ed.as_ref().unwrap();
    assert_eq!((ed.e.day, ed.e.from, ed.e.to), (c.today, 14 * 60, 15 * 60));
    c.key(27);
    assert!(c.ed.is_none());
    // Tab sceglie, Canc elimina, Ctrl+Z rimette.
    let n = c.evs.len();
    c.key(9);
    c.key(K_DEL);
    assert_eq!(c.evs.len(), n - 1);
    assert!(c.status().starts_with("Eliminato «Caffè con Giulia»"));
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(c.evs.len(), n);
    // Cerca: l'Agenda con le palestre di un anno avanti e indietro.
    c.key(K_CTRL | 'f' as u32);
    keys(&mut c, "palestra");
    assert_eq!(c.view, AGENDA);
    assert!(c.agenda().len() >= 52 && c.agenda().iter().all(|r| c.evs[r.1].title == "Palestra"));
    c.key(27);
    assert!(c.find.is_none());
    // Calendario nascosto: Lavoro via.
    c.menu(21);
    assert_eq!(c.of(c.today).len(), 1);
    // Tutte le viste si disegnano nei comandi.
    let mut o = Vec::new();
    for (w, h) in [(920, 560), (480, 200), (360, 640)] {
        c.m.w = w;
        c.m.h = h;
        for v in 0..4 {
            c.set_view(v);
            c.paint(&mut o);
            assert!(o.len() < haiku_testo::draw::MAX_PAINT);
        }
    }
}

#[test]
fn stretto() {
    let mut c = cal();
    c.m.w = 480;
    c.key(13);
    assert_eq!(c.view, GIORNO);
    c.key(27);
    assert_eq!(c.view, MESE);
    c.key(K_CTRL | 'n' as u32);
    let mut o = Vec::new();
    c.paint(&mut o);
    c.key(27);
    assert!(c.ed.is_none());
}

#[test]
fn ics() {
    let mut c = cal();
    let s = c.save();
    assert!(s.starts_with("BEGIN:VCALENDAR\r\n") && s.contains("RRULE:FREQ=WEEKLY") && s.contains("DTSTART;VALUE=DATE:20261212"));
    let mut d = Cal::new();
    d.load(&s);
    assert_eq!(d.evs, c.evs);
    // Un .ics di fuori: righe piegate, testo con \, e \n, un allarme col suo SUMMARY, un fuso.
    let f = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x1\r\nDTSTART;TZID=Europe/Rome:20261218T183000\r\nDTEND;TZID=Europe/Rome:20261218T200000\r\nSUMMARY:Concerto\\, coro\r\n  di Natale\r\nLOCATION:Duomo\\nentrata B\r\nCATEGORIES:LAVORO\r\nBEGIN:VALARM\r\nSUMMARY:Promemoria\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20270101\r\nSUMMARY:Capodanno\r\nRRULE:FREQ=YEARLY;INTERVAL=1\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let n = c.evs.len();
    assert_eq!(c.import(f), 2);
    let e = &c.evs[n];
    assert_eq!((e.title.as_str(), e.place.as_str(), e.from, e.to, e.cal), ("Concerto, coro di Natale", "Duomo\nentrata B", 18 * 60 + 30, 20 * 60, 1));
    assert!(c.evs[n + 1].all && c.occ(n + 1, days(2028, 1, 1)).is_some());
    // Lo stesso UID sostituisce.
    assert_eq!(c.import(&f.replace("Concerto", "Prova")), 2);
    assert_eq!(c.evs.len(), n + 2 + 1);
    assert!(c.evs.iter().any(|e| e.uid == "x1" && e.title.starts_with("Prova")) && !c.evs.iter().any(|e| e.title.starts_with("Concerto")));
    // Righe lunghe piegate a 75 byte.
    c.evs[0].title = "è".repeat(60);
    assert!(c.save().split("\r\n").all(|l| l.len() <= 75));
}

#[test]
fn compleanni_nomi_e_trascinamento() {
    let mut c = Cal::new();
    c.set_now(crate::days(2026, 12, 28), 600);
    let book = "BEGIN:VCARD\r\nFN:Ada\r\nBDAY:1990-12-30\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Bo\r\nBDAY:--0105\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Cy\r\nEND:VCARD\r\n";
    assert!(c.birthdays(book) && !c.birthdays(book));
    assert_eq!(c.of(crate::days(2027, 12, 30)).len(), 1);
    assert_eq!(c.of(crate::days(2027, 1, 5)).len(), 1);
    assert!(!c.save().contains("Compleann"), "non si salvano né vanno sul server");
    // Un calendario nuovo e rinominato.
    assert!(c.save_name(None, "Sport") && !c.save_name(None, "Sport"));
    let k = c.books.len() - 1;
    assert!(c.save_name(Some(k), "Corsa") && c.save().contains("X-HAIKU-BOOK:Corsa"));
    // Trascinare: nel mese da un giorno a un altro, poi Ctrl+Z.
    c.import("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:t\nDTSTART:20261228T100000\nDTEND:20261228T110000\nSUMMARY:Corsa\nEND:VEVENT\nEND:VCALENDAR\n");
    let mut o = Vec::new();
    c.paint(&mut o);
    let at = |c: &Cal, want: &dyn Fn(&crate::Hit) -> bool| {
        let r = c.hits.iter().find(|h| want(&h.1)).unwrap().0;
        ((r[0] + r[2] / 2) as u32) << 12 | (r[1] + r[3] / 2) as u32
    };
    let ev = at(&c, &|h| matches!(h, crate::Hit::Ev(..)));
    let to = at(&c, &|h| matches!(h, crate::Hit::Day(n) if *n == crate::days(2026, 12, 22)));
    c.key(crate::K_CLICK | ev);
    c.key(crate::K_CLICK | crate::K_SHIFT | to);
    let i = c.of(crate::days(2026, 12, 22));
    assert_eq!((i.len(), c.of(crate::days(2026, 12, 28)).len()), (1, 0));
    assert!(c.undo.is_some() && c.ed.is_none());
}
