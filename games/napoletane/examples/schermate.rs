//! Schermate dell'interfaccia: `cargo run --release --example schermate -- <cartella> [W H]`.
//! Scrive PPM: menu, regole, punteggi, distribuzione, scelta della presa, presa in volo,
//! Briscola a 4, schermata coperta (gioco a turni), riepilogo di fine mano.
mod raster;
use napoletane::app::{App, Key, Screen};
use napoletane::game::GameKind;
use napoletane::session::Need;
use napoletane::view;
use napoletane::{MoveList, Rules};

fn shot(a: &App, dir: &str, name: &str, w: i32, h: i32) {
    let mut r = raster::Raster::new(w, h);
    view::draw(&mut r, a, w, h);
    r.save_ppm(&format!("{dir}/{name}.ppm"));
    println!("{dir}/{name}.ppm");
}

/// Avanza finché tocca all'umano (o la mano finisce).
fn until_human(a: &mut App, t: &mut u32) {
    for _ in 0..4000 {
        *t += 40;
        a.tick(*t);
        let s = a.session.as_ref().unwrap();
        if a.screen != Screen::Play || matches!(s.need(), Need::Human(_)) && !a.animating() {
            return;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).cloned().unwrap_or(".".into());
    let w: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(720);

    let mut a = App::new(2026);
    shot(&a, &dir, "menu", w, h);
    a.screen = Screen::Rules;
    shot(&a, &dir, "regole", w, h);
    a.screen = Screen::Scores;
    a.records.played = [3, 1, 2, 0];
    a.records.won = [2, 0, 1, 0];
    a.records.hands = [9, 4, 5, 0];
    a.records.best = [6, 8, 1, 0];
    shot(&a, &dir, "punteggi", w, h);

    // Scopa a 2: distribuzione a metà, poi una mossa con più prese possibili.
    a.screen = Screen::Menu;
    a.sel = 0;
    a.new_match();
    let mut t = 0;
    a.tick(t);
    t += 500;
    a.tick(t);
    shot(&a, &dir, "scopa-distribuzione", w, h);
    let mut chose = false;
    for _ in 0..200 {
        until_human(&mut a, &mut t);
        if a.screen != Screen::Play {
            a.key(Key::Ok);
            continue;
        }
        // Cerca una carta con più prese; altrimenti gioca la prima.
        let g = &a.session.as_ref().unwrap().m.game;
        let mut l = MoveList::new();
        g.legal(&mut l);
        let hand = g.hand(g.current());
        let pick = hand.iter().position(|c| l.with_card(c).count() > 1);
        if let Some(i) = pick {
            a.hand_sel = i;
            a.key(Key::Ok);
            chose = a.choosing;
        } else {
            a.hand_sel = 0;
            a.key(Key::Ok);
        }
        if chose {
            break;
        }
    }
    if chose {
        shot(&a, &dir, "scopa-scelta-presa", w, h);
        a.key(Key::Ok);
        a.tick(t + 450);
        shot(&a, &dir, "scopa-presa-in-volo", w, h);
    }
    // Fino al riepilogo.
    for _ in 0..400 {
        if a.screen == Screen::Summary {
            break;
        }
        until_human(&mut a, &mut t);
        if a.screen == Screen::Play {
            a.key(Key::Ok);
            if a.choosing {
                a.key(Key::Ok);
            }
        }
    }
    t += 3000;
    a.tick(t);
    shot(&a, &dir, "scopa-riepilogo", w, h);

    // Briscola a 4: presa in corso.
    let mut b = App::new(77);
    b.kind = GameKind::Briscola;
    b.players = 4;
    b.level = napoletane::ai::Level::Difficile;
    b.new_match();
    let mut t = 0;
    until_human(&mut b, &mut t);
    b.key(Key::Right);
    shot(&b, &dir, "briscola4", w, h);

    // Scopone a 4 con due umani: schermata coperta.
    let mut c = App::new(5);
    c.kind = GameKind::Scopone;
    c.players = 4;
    c.humans = 2;
    c.new_match();
    c.tick(10_000);
    shot(&c, &dir, "scopone-coperto", w, h);
    c.key(Key::Ok);
    shot(&c, &dir, "scopone-turno", w, h);
}
