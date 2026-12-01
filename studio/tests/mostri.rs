//! Demo del preset `mostri` ("Cronache di Vallebruna"): si carica, si riscrive identica e il
//! giocatore automatico la vince dall'inizio al finale, con e senza incontri nell'erba alta.
use haiku_studio::format::{parse, write};
use haiku_studio::{bot, check, play::Play};

const MOSTRI: &str = include_str!("../games/mostri.hgame");

#[test]
fn mostri_parses_checks_and_roundtrips() {
    let p = parse(MOSTRI).unwrap_or_else(|e| panic!("riga {}: {}", e.line, e.msg));
    assert!(p.creatures.len() >= 15 && p.elements.len() >= 8);
    assert_eq!(parse(&write(&p)).unwrap(), p);
    let v = check::check(&p);
    assert!(v.is_empty(), "{v:?}");
}

/// Soluzione completa: starter, rivale, sentiero, bosco, città, serra, rivale, finale.
const WALKTHROUGH: &[&str] = &[
    "settle", "goto 4 6",                       // casa: esce
    "goto 15 4", "talk 5 2", "goto 4 6",        // studio di Furu: prima creatura e prima sfida di Origa
    "goto 9 0",                                 // verso nord
    "talk 13 4", "talk 18 9", "goto 9 0",       // sentiero: Tito, cartigli
    "talk 4 5", "talk 2 8", "goto 10 2", "goto 10 0", // bosco: Lina, tè, seconda sfida di Origa
    "goto 4 5", "talk 3 2", "goto 4 6",         // Pratoalto: casa del tè di Nonna Kaki
    "goto 16 5", "talk 6 4", "talk 6 1", "goto 5 8", // serra: giardiniere e Ginka
    "talk 10 8",                                // ultima sfida di Origa e finale
];

fn play_through(encounters: bool) -> Play {
    let p = parse(MOSTRI).unwrap();
    let mut g = Play::new(&p);
    g.encounters = encounters;
    for s in WALKTHROUGH {
        bot::step(&mut g, s).unwrap_or_else(|e| panic!("passo '{s}': {e}\n{}", g.describe()));
        assert!(!g.lost, "sconfitta al passo '{s}'\n{}", g.describe());
    }
    g
}

#[test]
fn mostri_is_winnable() {
    let g = play_through(false);
    assert!(g.won, "{}", g.describe());
    assert!(g.switch("sigillo") && g.switch("origa3"));
    assert_eq!(g.mons.team[0].sp, "fornace", "Cocciolo diventa Fornace lungo la strada");
}

#[test]
fn mostri_is_winnable_with_encounters() {
    let g = play_through(true);
    assert!(g.won, "{}", g.describe());
    assert!(g.mons.caught.len() >= 3, "il bot cattura creature nuove: {:?} visti {:?} borsa {:?}", g.mons.caught, g.mons.seen, g.bag);
}
