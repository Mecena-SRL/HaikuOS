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
    // Introduzione, iscrizione (prima scelta: Fudino, Brezza, Coppa Pennello) e la coppa intera.
    for s in ["settle", "talk 10 5"] {
        bot::step(&mut g, s).unwrap_or_else(|e| panic!("passo '{s}': {e}\n{}", g.describe()));
    }
    assert!(g.switch("pennello_ok") || g.switch("lanterna_ok"), "{}", g.describe());
    if !g.won {
        bot::step(&mut g, "talk 10 5").unwrap_or_else(|e| panic!("{e}\n{}", g.describe()));
    }
    assert!(g.won, "{}", g.describe());
}

/// I piloti sono le mascotte: si disegnano nella posa da kart durante la corsa.
#[test]
fn kart_drivers_are_mascots() {
    use haiku_studio::play::{Key, Mode};
    let p = parse(KART).unwrap();
    for k in &p.race.karts {
        assert!(haiku_studio::mascots::find(&p, &k.look).is_some(), "{} non è una mascotte", k.id);
    }
    let mut g = Play::new(&p);
    for _ in 0..5000 {
        if matches!(g.mode, Mode::Race(_)) {
            break;
        }
        g.key(Key::Ok);
        g.tick();
    }
    assert!(matches!(g.mode, Mode::Race(_)), "{}", g.describe());
    bot::step(&mut g, "drive 400").unwrap();
    let mut px = vec![0u32; 320 * 200];
    haiku_studio::view::draw(&mut haiku_studio::art::Px { px: &mut px, w: 320, h: 200 }, &g, 320, 200);
    assert!(px.iter().any(|&c| c != px[0]));
}
