//! Host grafico (solo std): titolo e pausa come overlay ARGB disegnati con `haiku-gui::Canvas` (canvas `render::Fb`).

use haiku_gui::layout::Rect;

/// Altezza di una voce di menù (testo a 9 px con margine).
const ROW: i32 = 16;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use platformer::render::Fb;
use platformer::{VIEW_H, VIEW_W};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Intro,
    Levels,
    Play,
    Pause,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Go(Screen),
    Quit,
    Stay,
}

/// Voci del menù iniziale.
pub const TITLE_ITEMS: [&str; 3] = ["INIZIA", "LIVELLI", "ESCI"];
/// Pannelli dell'intro, uno per invio.
pub const INTRO: [&str; 3] = [
    "Ottone e' un fabbro d'ottone.",
    "Le sue monete di ingranaggio sono sparse ovunque.",
    "Raccogli le monete e arriva alla bandiera.",
];

/// Tasti del menù: `w`/`s` scelgono la voce, invio conferma, `q` esce.
/// `sel` è la voce selezionata nel menù iniziale.
pub fn on_menu_key(s: Screen, sel: &mut usize, key: &str) -> Next {
    match (s, key) {
        (Screen::Title, "s") => {
            *sel = (*sel + 1) % TITLE_ITEMS.len();
            Next::Stay
        }
        (Screen::Title, "w") => {
            *sel = (*sel + TITLE_ITEMS.len() - 1) % TITLE_ITEMS.len();
            Next::Stay
        }
        (Screen::Title, "q") => Next::Quit,
        (Screen::Title, "") => match *sel {
            0 => Next::Go(Screen::Intro),
            1 => Next::Go(Screen::Levels),
            _ => Next::Quit,
        },
        (Screen::Pause, "q") => Next::Quit,
        (Screen::Pause, "r" | "") => Next::Go(Screen::Play),
        (Screen::Levels, "q") => Next::Go(Screen::Title),
        (Screen::Levels, "") => Next::Go(Screen::Play),
        _ => Next::Stay,
    }
}

/// Stringa di larghezza approssimata in pixel logici per il testo a `size` px.
fn text_w(s: &str, size: i32) -> i32 {
    s.len() as i32 * size * 6 / 10
}

/// Sovrappone il menu: fondo attenuato, pannello con titolo e voci (la voce `sel` evidenziata).
pub fn overlay(c: &mut Fb, s: Screen, sel: usize, intro_step: usize) {
    if s == Screen::Play {
        return;
    }
    c.darken();
    if s == Screen::Intro {
        let line = INTRO[intro_step.min(INTRO.len() - 1)];
        c.rect_rounded(Rect::new(12, 84, VIEW_W - 24, 72), 6, Tok::T0);
        c.fill(Rect::new(12, 84, VIEW_W - 24, 3), Tok::A(1));
        c.vtext((VIEW_W - text_w(line, 8)) / 2, 108, 8, line, Tok::A(1));
        let foot = "INVIO per continuare";
        c.vtext((VIEW_W - text_w(foot, 8)) / 2, 132, 8, foot, Tok::T2);
        return;
    }
    let (title, rows): (&str, &[&str]) = match s {
        Screen::Title => ("OTTONE", &TITLE_ITEMS),
        Screen::Levels => ("LIVELLI", &["GIOCA", "INDIETRO"]),
        _ => ("PAUSA", &["RIPRENDI", "ESCI"]),
    };
    let r = Rect::new(VIEW_W / 8, VIEW_H / 4, VIEW_W * 3 / 4, 26 + ROW * rows.len() as i32 + 4);
    c.rect_rounded(r, 6, Tok::T0);
    c.fill(Rect::new(r.x, r.y, r.w, 3), Tok::A(1));
    c.vtext(r.x + (r.w - text_w(title, 11)) / 2, r.y + 5, 11, title, Tok::A(1));
    for (i, label) in rows.iter().enumerate() {
        let y = r.y + 22 + i as i32 * ROW;
        let on = i == sel;
        let (bg, fg) = if on { (Tok::T2, Tok::T0) } else { (Tok::T0, Tok::T2) };
        c.fill(Rect::new(r.x + 4, y, r.w - 8, ROW), bg);
        c.vtext(r.x + 8, y + 3, 9, label, fg);
    }
}

/// Testo dei menu per il terminale.
pub fn menu_text(s: Screen, sel: usize) {
    match s {
        Screen::Title => println!("OTTONE  [{}]\nw/s scegli, INVIO conferma, q esci", TITLE_ITEMS[sel]),
        Screen::Intro => println!("INTRO: INVIO per continuare"),
        Screen::Levels => println!("LIVELLI: INVIO gioca, q indietro"),
        Screen::Pause => println!("PAUSA: r riprendi, q esci"),
        Screen::Play => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titolo_pausa_e_tasti() {
        let mut sel = 0;
        assert_eq!(on_menu_key(Screen::Title, &mut sel, ""), Next::Go(Screen::Intro));
        assert_eq!(on_menu_key(Screen::Title, &mut sel, "q"), Next::Quit);
        assert_eq!(on_menu_key(Screen::Pause, &mut sel, "r"), Next::Go(Screen::Play));
        assert_eq!(on_menu_key(Screen::Pause, &mut sel, "x"), Next::Stay);
    }

    #[test]
    fn menu_scorre_e_conferma() {
        let mut sel = 0;
        assert_eq!(on_menu_key(Screen::Title, &mut sel, "s"), Next::Stay);
        assert_eq!(sel, 1);
        assert_eq!(on_menu_key(Screen::Title, &mut sel, ""), Next::Go(Screen::Levels));
        on_menu_key(Screen::Title, &mut sel, "w");
        on_menu_key(Screen::Title, &mut sel, "w");
        assert_eq!(on_menu_key(Screen::Title, &mut sel, ""), Next::Quit);
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// Misura il costo di un fotogramma (mondo + HUD + menu): `cargo test --release -- --ignored --nocapture bench`.
    #[test]
    #[ignore]
    fn bench_frame() {
        let g = platformer::Game::from_src(platformer::levels::LEVELS[0]);
                let mut fb = vec![0u32; 800 * 480];
        let mut scr = vec![0u32; platformer::render::scratch_len(800, 480)];
        let t = std::time::Instant::now();
        for _ in 0..2000 {
            platformer::render::draw(&g, &mut fb, &mut scr, 800, 480);
            overlay(&mut Fb::new(&mut fb, 800, 480), Screen::Pause, 0, 0);
            std::hint::black_box(&fb);
        }
        println!("BENCH platformer {:.1} us/frame", t.elapsed().as_secs_f64() * 1e6 / 2000.0);
    }
}
