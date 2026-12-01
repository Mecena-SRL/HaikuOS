//! Il gioco demo di corse si carica, si riscrive identico e il bot vince entrambe le coppe.
use haiku_studio::format::{parse, write};
use haiku_studio::{bot, check, play::Play};

const KART: &str = include_str!("../games/kart.hgame");

#[test]
fn kart_parses_and_roundtrips() {
    let p = parse(KART).unwrap_or_else(|e| panic!("riga {}: {}", e.line, e.msg));
    assert_eq!(p.race.karts.len(), 8);
    assert_eq!(p.race.tracks.len(), 8);
    assert_eq!(p.race.cups.len(), 2);
    assert_eq!(parse(&write(&p)).unwrap(), p);
}

#[test]
fn kart_has_no_errors() {
    let p = parse(KART).unwrap();
    let errs: Vec<_> = check::check(&p).into_iter().filter(|i| i.level == check::Level::Error).collect();
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn kart_two_cups_with_bot() {
    let p = parse(KART).unwrap();
    let mut g = Play::new(&p);
    // Introduzione, iscrizione (prima scelta: Rocco, 50cc, Coppa Girasole) e la coppa intera.
    for s in ["settle", "talk 10 5"] {
        bot::step(&mut g, s).unwrap_or_else(|e| panic!("passo '{s}': {e}\n{}", g.describe()));
    }
    assert!(g.switch("girasole_ok") || g.switch("cometa_ok"), "{}", g.describe());
    if !g.won {
        bot::step(&mut g, "talk 10 5").unwrap_or_else(|e| panic!("{e}\n{}", g.describe()));
    }
    assert!(g.won, "{}", g.describe());
}
