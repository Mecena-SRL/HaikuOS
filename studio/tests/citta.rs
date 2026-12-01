//! "Terre del Fiume": campagna di strategia e città in tre scenari, vinta dal giocatore automatico.
use haiku_studio::format::{parse, write};
use haiku_studio::play::{Mode, Play};
use haiku_studio::{bot, check};

const CITTA: &str = include_str!("../games/citta.hgame");

#[test]
fn citta_parses_checks_and_roundtrips() {
    let p = parse(CITTA).unwrap_or_else(|e| panic!("riga {}: {}", e.line, e.msg));
    assert_eq!(p.simdb.sims.len(), 3);
    assert_eq!(p.game.style, haiku_studio::model::Style::Crpg);
    let issues = check::check(&p);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(parse(&write(&p)).unwrap(), p);
}

#[test]
fn citta_is_winnable() {
    let p = parse(CITTA).unwrap();
    let mut g = Play::new(&p);
    for s in ["settle", "talk 6 7", "talk 13 7", "talk 18 8"] {
        bot::step(&mut g, s).unwrap_or_else(|e| panic!("passo '{s}': {e}\n{}", g.describe()));
        assert!(!g.lost, "sconfitta al passo '{s}'\n{}", g.describe());
        assert!(!matches!(g.mode, Mode::Sim(_)), "scenario non finito al passo '{s}'\n{}", g.describe());
    }
    assert!(g.won, "{}", g.describe());
    for s in ["sim_fondazione", "sim_mercato", "sim_assedio"] {
        assert!(g.switch(s), "{s}");
    }
}

/// Ogni scenario da solo, con il tempo di gioco impiegato dal giocatore automatico.
#[test]
fn citta_scenarios_take_minutes() {
    let p = parse(CITTA).unwrap();
    let mut total = 0;
    for id in ["fondazione", "mercato", "assedio"] {
        let mut s = haiku_studio::sim::Sim::new(&p, id).unwrap();
        s.bot = true;
        while s.over.is_none() && s.secs() < 1500 {
            s.tick();
        }
        assert_eq!(s.over, Some(true), "{}", s.describe());
        eprintln!("{id}: {} s", s.secs());
        total += s.secs();
    }
    assert!(total > 300, "troppo breve: {total} s");
}
