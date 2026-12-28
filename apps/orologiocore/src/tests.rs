use super::*;
use haiku_testo::draw::MAX_PAINT;

/// Lunedì 14 dicembre 2026 a Roma.
const DAY: i32 = 9844;

fn orologio(w: u32, h: u32) -> Orologio {
    let mut c = Orologio::new();
    c.key(K_SYS | w << 12 | h);
    c.key(K_SYS | SYS_FONT | (8 * 64) << 12 | 20 << 6 | 13);
    c.set_now(1000, DAY, 12 * 3600);
    c
}

fn typ(c: &mut Orologio, s: &str) {
    s.chars().for_each(|ch| _ = c.key(ch as u32));
}

#[test]
fn date_e_ora_legale() {
    assert_eq!((days(2026, 12, 14), ymd(DAY), ymd(0), wd(DAY)), (DAY, (2026, 12, 14), (2000, 1, 1), 0));
    // Europa: ultime domeniche di marzo e ottobre; Stati Uniti: seconda di marzo, prima di novembre.
    assert_eq!((sunday(2026, 3, 5), sunday(2026, 10, 5), sunday(2026, 3, 2), sunday(2026, 11, 1)), (29, 25, 8, 1));
    let u = |m, d, h: i64| days(2026, m, d) as i64 * 86_400 + h * 3600;
    let off = |n: &str, t| CITIES.iter().find(|c| c.name == n).unwrap().offset(t) / 3600;
    assert_eq!((off("New York", u(12, 14, 11)), off("New York", u(7, 1, 12))), (-5, -4));
    assert_eq!((off("Sydney", u(12, 14, 11)), off("Sydney", u(7, 1, 12))), (11, 10));
    assert_eq!((off("Auckland", u(12, 14, 11)), off("Tokyo", u(7, 1, 12))), (13, 9));
    // Roma: le 12 d'inverno sono le 11 di Greenwich, d'estate le 10; l'ora cambia all'1 di Greenwich.
    assert_eq!((utc(u(12, 14, 12)), utc(u(7, 1, 12))), (u(12, 14, 11), u(7, 1, 10)));
    assert_eq!((off("Londra", u(3, 29, 0)), off("Londra", u(3, 29, 1))), (0, 1));
}

#[test]
fn mondo() {
    let mut c = orologio(620, 520);
    c.sample();
    let t = |c: &Orologio, n: &str| c.city_time(CITIES.iter().position(|c| c.name == n).unwrap());
    assert_eq!(t(&c, "New York"), ("06:00".into(), "Oggi, 6 ore indietro".into(), true));
    assert_eq!(t(&c, "Tokyo"), ("20:00".into(), "Oggi, 8 ore avanti".into(), false));
    assert_eq!(t(&c, "Nuova Delhi").1, "Oggi, 4 ore e 30 avanti");
    c.set_now(1000, DAY, 20 * 3600);
    assert_eq!(t(&c, "Tokyo").1, "Domani, 8 ore avanti");
    assert_eq!(c.status(), "Roma: ora solare (UTC+1)");
    // Si scrive il nome e si aggiunge; Canc toglie, Ctrl+Z rimette.
    typ(&mut c, "syd");
    assert_eq!(c.pick.as_deref(), Some("syd"));
    assert_eq!(c.key(13), Some(true));
    assert_eq!((c.cities.len(), CITIES[c.cities[3]].name, c.sel[0]), (4, "Sydney", 3));
    c.key(K_DEL);
    assert_eq!(c.cities.len(), 3);
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(CITIES[c.cities[3]].name, "Sydney");
    // La ricerca guarda anche il paese, senza accenti.
    c.key(K_CTRL | 'n' as u32);
    typ(&mut c, "giappone");
    assert!(c.picks().is_empty());
    c.key(27);
    c.key(K_CTRL | 'n' as u32);
    typ(&mut c, "citta");
    assert_eq!(CITIES[c.picks()[0]].name, "Città del Messico");
}

#[test]
fn sveglie() {
    let mut c = orologio(620, 520);
    c.key(K_ALT | '2' as u32);
    c.key(K_CTRL | 'n' as u32);
    assert_eq!(c.ed.as_ref().unwrap().time, "13:00");
    (0..5).for_each(|_| _ = c.key(8));
    typ(&mut c, "730");
    c.key(9);
    for _ in 0..5 {
        c.key(32);
        c.key(K_RIGHT);
    }
    c.key(9);
    typ(&mut c, "Lavoro");
    assert_eq!(c.key(13), Some(true));
    let a = &c.alarms[0];
    assert_eq!((a.at, a.days, a.on, a.name.as_str(), repeat(a.days)), (450, 0x1F, true, "Lavoro", "Dal lunedì al venerdì".into()));
    assert_eq!(c.status(), "Prossima sveglia: domani alle 07:30");
    // Il sistema la sa per otto giorni, senza sabato e domenica.
    let up = c.upcoming();
    assert_eq!((up.len(), up[0].clone()), (5, ((DAY + 1) as u32 * 86_400 + 450 * 60, "Sveglia delle 07:30: Lavoro".into())));
    // Martedì alle 7:30 suona; Spazio rimanda di 10 minuti, Invio ferma.
    assert!(c.set_now(2000, DAY + 1, 450 * 60 + 5));
    assert_eq!(c.ring, Some(Ring::Alarm(0)));
    c.key(32);
    assert_eq!((c.ring, c.alarms[0].again), (None, (DAY + 1) as u32 * 86_400 + 460 * 60));
    assert!(c.set_now(3000, DAY + 1, 460 * 60 + 1));
    c.key(13);
    assert!(c.ring.is_none() && c.alarms[0].on && c.alarms[0].again == 0);
    // Spazio la spegne, Canc la toglie e Ctrl+Z la rimette.
    c.key(32);
    assert!(!c.alarms[0].on && c.upcoming().is_empty());
    c.key(K_DEL);
    assert!(c.alarms.is_empty());
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(c.alarms.len(), 1);
    // Ora sbagliata: si resta nel modulo.
    c.key(13);
    (0..5).for_each(|_| _ = c.key(8));
    typ(&mut c, "99");
    c.key(13);
    assert!(c.ed.is_some() && c.status().starts_with("Ora non valida"));
    // Una volta sola: dopo che ha suonato si spegne; passata a Orologio chiuso anche.
    c.key(27);
    c.alarms[0] = Alarm { at: 461, days: 0, on: true, name: String::new(), snooze: 5, again: 0 };
    c.key(32);
    c.key(32);
    assert_eq!(c.upcoming()[0].0, (DAY + 1) as u32 * 86_400 + 461 * 60);
    c.set_now(4000, DAY + 1, 461 * 60);
    c.key(13);
    assert!(!c.alarms[0].on);
    c.key(32);
    c.set_now(5000, DAY + 4, 0);
    assert!(!c.alarms[0].on && c.ring.is_none());
}

#[test]
fn cronometro_e_timer() {
    let mut c = orologio(620, 520);
    c.key(K_ALT | '3' as u32);
    c.key(32);
    c.set_now(3500, DAY, 12 * 3600 + 2);
    c.key(13);
    c.set_now(4700, DAY, 12 * 3600 + 3);
    c.key(32);
    assert_eq!((watch(c.sw()), c.laps.len()), ("00:03,7".into(), 1));
    assert_eq!(c.status(), "Giri: 1, il più veloce 00:02,5");
    assert_eq!(watch(3_725_400), "1:02:05,4");
    c.key(8);
    assert_eq!((c.sw(), c.laps.len()), (0, 0));
    // Timer: le durate pronte (Invio sui 5 minuti), poi una scritta.
    c.key(K_ALT | '4' as u32);
    c.key(13);
    assert_eq!((c.timers[0].dur, c.timers[0].end), (300, 12 * 3600 + 3 + DAY as u32 * 86_400 + 300));
    c.set_now(9000, DAY, 12 * 3600 + 63);
    assert_eq!(clock(c.left(&c.timers[0])), "04:00");
    c.key(32);
    assert_eq!((c.timers[0].end, c.timers[0].left), (0, 240));
    c.key(K_CTRL | 'n' as u32);
    typ(&mut c, "1:30");
    c.key(13);
    assert_eq!((c.timers.len(), c.timers[1].title()), (2, "1 minuto e 30 secondi".into()));
    assert!(c.upcoming().iter().any(|u| u.1 == "Timer finito: 1 minuto e 30 secondi"));
    // Finisce e suona; Invio lo ferma e lo rimette pronto.
    assert!(c.set_now(99_000, DAY, 12 * 3600 + 63 + 90));
    assert_eq!(c.ring, Some(Ring::Timer(1)));
    c.key(13);
    assert_eq!((c.ring, c.timers[1].end, c.timers[1].left), (None, 0, 90));
    // Finito a Orologio chiuso (l'ha detto il sistema): si ritrova pronto, senza suonare.
    c.timers[1].end = DAY as u32 * 86_400 + 12 * 3600;
    assert!(!c.set_now(99_500, DAY, 12 * 3600 + 400) || c.ring.is_none());
    assert_eq!((c.ring, c.timers[1].end), (None, 0));
    assert_eq!((parse_span("7"), parse_span("1:00:00"), parse_span("0"), parse_span("x")), (Some(420), Some(3600), None, None));
}

#[test]
fn salva_e_rilegge() {
    let mut c = orologio(620, 520);
    c.sample();
    c.alarms.push(Alarm { at: 450, days: 0x1F, on: true, name: "Lavoro presto".into(), snooze: 10, again: 0 });
    c.timers.push(Timer { dur: 300, name: "Pasta al dente".into(), end: 0, left: 120 });
    let mut d = Orologio::new();
    d.load(&c.save());
    assert_eq!((&d.cities, &d.alarms, &d.timers), (&c.cities, &c.alarms, &c.timers));
}

#[test]
fn disegno_largo_e_stretto() {
    for (w, h) in [(620, 520), (480, 186)] {
        let mut c = orologio(w, h);
        c.sample();
        c.alarms.push(Alarm { at: 450, days: 0x1F, on: true, name: "Lavoro".into(), snooze: 10, again: 0 });
        let mut o = Vec::new();
        for v in 0..4 {
            c.key(K_ALT | ('1' as u32 + v));
            c.paint(&mut o);
            assert!(o.len() > 50 && o.len() < MAX_PAINT);
            c.declare(&mut o);
            assert!(o.len() < 4096);
        }
        // Clic sulla vista Sveglie, poi sulla sveglia: il modulo.
        c.paint(&mut o);
        let click = |c: &mut Orologio, h: Hit| {
            let r = c.hits.iter().find(|x| x.1 == h).unwrap().0;
            c.key(K_CLICK | ((r[0] + 3) as u32) << 12 | (r[1] + 3) as u32)
        };
        click(&mut c, Hit::View(1));
        c.paint(&mut o);
        click(&mut c, Hit::Switch(0));
        assert!(!c.alarms[0].on);
        c.paint(&mut o);
        click(&mut c, Hit::Row(0));
        assert!(c.ed.is_some());
        c.paint(&mut o);
        click(&mut c, Hit::Day(6));
        assert_eq!(c.ed.as_ref().unwrap().days, 0x5F);
        c.key(27);
        // Timer dalla griglia; poi suona e si vede a tutta area.
        c.key(K_ALT | '4' as u32);
        c.paint(&mut o);
        click(&mut c, Hit::Preset(0));
        c.set_now(9000, DAY, 12 * 3600 + 61);
        c.paint(&mut o);
        click(&mut c, Hit::Stop);
        assert!(c.ring.is_none());
    }
}

#[test]
fn il_fuso_scelto_dice_la_sua_tz() {
    let tz = |n: &str| CITIES.iter().find(|c| c.name == n).map(City::posix).unwrap();
    assert_eq!(tz("Roma"), "<+0100>-1:00<+0200>,M3.5.0/2,M10.5.0/3");
    assert_eq!(tz("Londra"), "<+0000>-0:00<+0100>,M3.5.0/1,M10.5.0/2");
    assert_eq!(tz("New York"), "<-0500>+5:00<-0400>,M3.2.0/2,M11.1.0/2");
    assert_eq!(tz("Nuova Delhi"), "<+0530>-5:30");
}

#[test]
fn sveglia_nuova_timer_col_nome_e_giri() {
    let mut c = orologio(620, 520);
    for (at, name) in [(720 + 1, "a"), (720 + 2, "b")] {
        c.alarms.push(Alarm { at, days: 0x7F, on: true, name: name.into(), snooze: 10, again: 0 });
    }
    // La prima non fermata lascia il posto alla seconda.
    c.set_now(2000, DAY, 12 * 3600 + 60);
    c.set_now(3000, DAY, 12 * 3600 + 120);
    assert_eq!(c.ring, Some(Ring::Alarm(1)));
    c.key(13);
    // «7 Pasta» e un minuto in più.
    c.key(K_ALT | '4' as u32);
    typ(&mut c, "7 Pasta");
    c.key(13);
    c.key('+' as u32);
    assert_eq!((c.timers[0].title().as_str(), c.timers[0].dur, c.left(&c.timers[0])), ("Pasta", 480, 480));
    // I giri che non ci stanno si scorrono.
    c.key(K_ALT | '3' as u32);
    c.laps = (1..=40).map(|i| i * 1000).collect();
    let mut o = Vec::new();
    c.paint(&mut o);
    c.key(K_DOWN);
    assert_eq!(c.top[2], 1);
    // L'ora della sveglia senza tastiera.
    c.key(K_ALT | '2' as u32);
    c.key(K_CTRL | 'n' as u32);
    c.key(K_RIGHT);
    c.key(K_PGUP);
    assert_eq!(c.ed.as_ref().unwrap().time, "14:05");
}
