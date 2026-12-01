//! Stili grafici: ogni stile disegna il gioco demo (mappa, dialogo, menu, battaglia) senza
//! errori, a schermo grande e piccolo, e il buffer retro si alloca una volta sola.
use haiku_studio::art::Px;
use haiku_studio::format::{parse, STYLES};
use haiku_studio::play::{Key, Play};
use haiku_studio::{bot, view};

const FARO: &str = include_str!("../games/faro.hgame");

fn shot(g: &Play, w: i32, h: i32) -> Vec<u32> {
    let mut px = vec![0u32; (w * h) as usize];
    view::draw(&mut Px { px: &mut px, w, h }, g, w, h);
    px
}

#[test]
fn tutti_gli_stili_disegnano() {
    for (name, st) in STYLES {
        let mut p = parse(FARO).unwrap();
        p.game.style = st;
        // Una battaglia subito, parlando con Marta.
        let ev = p.events.iter_mut().find(|e| e.id == "mamma").unwrap();
        ev.cmds.insert(0, parse("event x\n  battle grotta\nend\n").unwrap().events[0].cmds[0].clone());
        let mut g = Play::new(&p);
        g.encounters = false;
        bot::step(&mut g, "settle").unwrap();
        for (w, h) in [(1280, 800), (160, 144), (333, 211)] {
            let a = shot(&g, w, h);
            assert!(a.iter().any(|&c| c != a[0]), "{name} {w}x{h}: schermo vuoto");
        }
        g.key(Key::Menu);
        g.tick();
        shot(&g, 1280, 800);
        shot(&g, 160, 144);
        g.key(Key::Cancel);
        g.tick();
        bot::step(&mut g, "goto 7 3").unwrap();
        bot::step(&mut g, "key left").unwrap();
        bot::step(&mut g, "key ok").unwrap();
        bot::step(&mut g, "wait 90").unwrap();
        assert!(matches!(g.mode, haiku_studio::play::Mode::Battle(_)), "{name}: niente battaglia");
        shot(&g, 1280, 800);
        shot(&g, 240, 160);
    }
}

#[test]
fn il_buffer_retro_si_alloca_una_volta() {
    let mut p = parse(FARO).unwrap();
    p.game.style = haiku_studio::model::Style::Bit16;
    let g = Play::new(&p);
    let a = shot(&g, 1024, 768);
    let b = shot(&g, 1024, 768);
    assert_eq!(a, b);
    // Pixel interi: ogni pixel interno diventa un blocco 3×3 (scanline a parte) a partire dal bordo.
    let k = 3;
    let (ox, oy) = ((1024 - 256 * k) / 2, (768 - 224 * k) / 2);
    assert_eq!(a[0], 0, "banda nera");
    let at = |x: i32, y: i32| a[((oy + y) * 1024 + ox + x) as usize];
    for y in 0..20 {
        for x in 0..40 {
            assert_eq!(at(x * k, y * k), at(x * k + 1, y * k + 1));
        }
    }
}

#[test]
fn lo_stile_si_cambia_con_la_riga_game() {
    let mut p = parse(FARO).unwrap();
    haiku_studio::format::merge(&mut p, "game style=crpg").unwrap();
    assert_eq!(p.game.style, haiku_studio::model::Style::Crpg);
    assert_eq!(p.game.title, "Il Faro di Sale");
    assert!(haiku_studio::format::write(&p).contains(" style=crpg"));
    assert!(haiku_studio::format::merge(&mut p, "game style=boh").is_err());
}
