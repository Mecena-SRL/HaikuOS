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
    let mut px = vec![0u32; 640 * 400];
    haiku_studio::view::draw(&mut haiku_studio::art::Px { px: &mut px, w: 640, h: 400 }, &g, 640, 400);
    // Vista iso RPG: la porta della capanna funziona.
    bot::step(&mut g, "settle").unwrap();
    bot::step(&mut g, "goto 3 4").unwrap();
    assert_eq!(g.cur_map().id, "capanna");
    bot::step(&mut g, "goto 3 5").unwrap();
    assert_eq!(g.cur_map().id, "approdo");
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

/// Col mouse: pulsante del pannello, poi clic sulla mappa = cantiere; trascinare = selezione.
#[test]
fn mouse_places_and_selects() {
    use haiku_studio::{simview, sim::Focus};
    let p = parse(CITTA).unwrap();
    let mut g = Play::new(&p);
    g.start_sim("fondazione");
    let (w, h) = (1280, 800);
    let l = simview::layout(w, h);
    g.mouse(l.panel[0] + 20, l.rows + 5, w, h, true, false);
    g.mouse(l.panel[0] + 20, l.rows + 5, w, h, false, false);
    let Mode::Sim(s) = &g.mode else { panic!() };
    assert!(matches!(s.focus, Focus::Place(_)));
    let iso = simview::proj(s, &l);
    let (x, y) = iso.center(18, 15);
    g.mouse(x, y, w, h, true, false);
    g.mouse(x, y, w, h, false, false);
    let Mode::Sim(s) = &g.mode else { panic!() };
    assert!(s.blds.iter().any(|b| (b.x, b.y) == (18, 15)), "{}", s.describe());
    // Riquadro intorno ai contadini.
    let iso = simview::proj(s, &l);
    let (a, b) = (iso.center(12, 13), iso.center(18, 15));
    g.mouse(a.0 - 60, a.1 - 60, w, h, true, false);
    g.mouse(b.0 + 60, b.1 + 60, w, h, true, false);
    g.mouse(b.0 + 60, b.1 + 60, w, h, false, false);
    let Mode::Sim(s) = &g.mode else { panic!() };
    assert!(s.sel.len() >= 3, "{:?}", s.sel);
    let mut px = vec![0u32; (w * h) as usize];
    haiku_studio::view::draw(&mut haiku_studio::art::Px { px: &mut px, w, h }, &g, w, h);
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
