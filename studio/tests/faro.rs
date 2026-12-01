//! Il gioco demo si carica e si riscrive identico.
use haiku_studio::format::{parse, write};

const FARO: &str = include_str!("../games/faro.hgame");

#[test]
fn faro_parses_and_roundtrips() {
    let p = parse(FARO).unwrap_or_else(|e| panic!("riga {}: {}", e.line, e.msg));
    assert_eq!(p.maps.len(), 11);
    assert_eq!(parse(&write(&p)).unwrap(), p);
}

use haiku_studio::{bot, play::Play};

/// Soluzione completa del gioco demo, dal risveglio al finale.
const WALKTHROUGH: &[&str] = &[
    "settle", "talk 6 3", "talk 8 2", "goto 3 7",            // casa: mamma, forziere, uscita
    "goto 4 11", "talk 4 3", "goto 5 7",                      // Nonno Ettore
    "goto 10 4", "talk 2 2", "goto 5 7",                      // locanda: si dorme
    "goto 9 14",                                              // esce dal villaggio
    "goto 6 5", "talk 19 11", "talk 3 2", "goto 16 2",        // foresta: spada, etere, capanna
    "talk 5 3", "goto 4 7", "goto 10 13",                     // Teo si unisce
    "goto 16 7",                                              // la runa apre la grotta
    "talk 3 2", "talk 10 1", "talk 14 11",                    // forzieri della grotta
    "talk 17 8", "talk 18 8", "goto 10 13",                   // golem e cristallo
    "goto 19 3", "talk 6 5", "goto 4 1",                                  // faro: lanterna e finale
];

fn play_through(encounters: bool) -> Play {
    let p = parse(FARO).unwrap();
    let mut g = Play::new(&p);
    g.encounters = encounters;
    for s in WALKTHROUGH {
        bot::step(&mut g, s).unwrap_or_else(|e| panic!("passo '{s}': {e}\n{}", g.describe()));
        assert!(!g.lost, "sconfitta al passo '{s}'\n{}", g.describe());
    }
    g
}

#[test]
fn faro_is_winnable() {
    let g = play_through(false);
    assert!(g.won, "{}", g.describe());
    assert_eq!(g.party.len(), 2);
}

#[test]
fn faro_is_winnable_with_encounters() {
    let g = play_through(true);
    assert!(g.won, "{}", g.describe());
}
