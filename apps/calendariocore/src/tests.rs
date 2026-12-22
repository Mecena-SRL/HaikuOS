use super::*;

fn cal() -> Cal {
    let mut c = Cal::new();
    c.m = Metrics { w: 920, h: 560, adv64: 8 * 64, lh: 20, fs: 13, cells: false, dito: false };
    c.set_now(days(2026, 12, 14), 9 * 60 + 15);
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
    let e = Ev { day: days(2026, 1, 31), rep: 3, ..Ev::default() };
    assert!(e.on(days(2026, 3, 31)) && !e.on(days(2026, 2, 28)) && !e.on(days(2025, 12, 31)));
    let e = Ev { day: days(2024, 2, 29), rep: 4, ..Ev::default() };
    assert!(e.on(days(2028, 2, 29)) && !e.on(days(2027, 2, 28)));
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
    assert!(c.evs[n + 1].all && c.evs[n + 1].on(days(2028, 1, 1)));
    // Lo stesso UID sostituisce.
    assert_eq!(c.import(&f.replace("Concerto", "Prova")), 2);
    assert_eq!(c.evs.len(), n + 2 + 1);
    assert!(c.evs[n].title.starts_with("Prova"));
    // Righe lunghe piegate a 75 byte.
    c.evs[0].title = "è".repeat(60);
    assert!(c.save().split("\r\n").all(|l| l.len() <= 75));
}
