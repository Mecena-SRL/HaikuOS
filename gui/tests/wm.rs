// Finestre: ridimensionamento dalla maniglia, menu dell'app, Ctrl+W, apertura animata.
mod common;
use haiku_gui::appmenu::{self, Act};
use haiku_gui::input::ch;
use haiku_gui::layout::*;
use haiku_gui::shell::{OPEN_DY, OPEN_MS};
use haiku_gui::wm::MAX_WIN;
use haiku_gui::{Event, Icon, Key, Shell};

static ICONS: [Icon; 3] = [
    Icon { label: "FILE", app: 1, title: "FILE", w: 280, h: 170 },
    Icon { label: "TERM", app: 2, title: "TERMINALE", w: 200, h: 120 },
    Icon { label: "CALC", app: 3, title: "CALC", w: 80, h: 80 },
];

fn open(s: &mut Shell, right: usize) {
    s.key(Key::Start);
    for _ in 0..right {
        s.key(Key::Right);
    }
    s.key(Key::A);
}

#[test]
fn drag_grip_resizes_within_limits() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 1);
    let f = s.wm.top().unwrap().frame;
    let g = resize_grip(f);
    s.press(g.x + 2, g.y + 2);
    s.drag(g.x + 42, g.y + 22);
    let f2 = s.wm.top().unwrap().frame;
    assert_eq!((f2.x, f2.y, f2.w, f2.h), (f.x, f.y, f.w + 40, f.h + 20));
    s.drag(f.x - 100, f.y - 100); // troppo piccola: si ferma al minimo
    let f3 = s.wm.top().unwrap().frame;
    assert_eq!((f3.w, f3.h), (MIN_W, MIN_H));
    s.drag(5000, 5000); // non esce dallo schermo
    let f4 = s.wm.top().unwrap().frame;
    assert_eq!((f4.x + f4.w, f4.y + f4.h), (640, 360));
    s.release();
}

#[test]
fn resize_also_changes_file_manager_layout() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 0);
    let before = s.area_of(1);
    let g = resize_grip(s.wm.top().unwrap().frame);
    s.press(g.x + 1, g.y + 1);
    s.drag(g.x - 99, g.y + 1);
    s.release();
    assert_eq!(s.area_of(1).w, before.w - 100);
    assert!(haiku_gui::files::layout(s.area_of(1)).preview.is_none(), "stretta: niente anteprima");
}

#[test]
fn f10_menu_runs_file_actions() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 0);
    assert_eq!(s.key(Key::Menu), Event::None);
    assert_eq!(s.amenu, Some(0));
    s.key(Key::Up); // gira in fondo: Chiudi
    assert_eq!(appmenu::items(1)[s.amenu.unwrap()].2, Act::Close);
    s.key(Key::Down); // di nuovo in cima: Nuova cartella
    s.text(ch::CR);
    assert!(s.amenu.is_none());
    assert!(matches!(s.fm.mode, haiku_gui::files::Mode::Rename { .. }), "nuova cartella in rinomina");
}

#[test]
fn menu_keys_do_not_reach_the_app() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 0);
    let sel = s.fm.sel;
    s.key(Key::Menu);
    s.key(Key::Down);
    assert_eq!(s.fm.sel, sel);
    s.text(ch::ESC);
    assert!(s.amenu.is_none());
    assert!(!s.desk, "Esc chiude il menu, non la finestra");
}

#[test]
fn click_title_icon_opens_menu_and_item_runs() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 1); // TERM
    let f = s.wm.top().unwrap().frame;
    let b = app_menu_button(f);
    s.click(b.x + 2, b.y + 2);
    assert_eq!(s.amenu, Some(0));
    let r = app_menu_rect(f, appmenu::items(2).len());
    // Terza voce: Massimizza.
    s.click(r.x + 4, r.y + 1 + 2 * MENU_ROW + 3);
    assert!(s.wm.top().unwrap().max);
    s.click(b.x + 2, b.y + 2);
    s.click(10, 300); // fuori: chiude il menu senza agire
    assert!(s.amenu.is_none());
}

#[test]
fn ctrl_w_closes_active_window() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 0);
    open(&mut s, 1);
    assert_eq!(s.text(ch::CLOSE), Event::Closed(2));
    assert_eq!(s.wm.top().unwrap().app, 1);
    assert_eq!(s.text(ch::CLOSE), Event::Closed(1));
    assert!(s.desk);
}

#[test]
fn window_opens_in_five_steps_then_stops() {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.tick(1000);
    open(&mut s, 2);
    assert!(s.animating());
    let mut dy = [0; MAX_WIN];
    let mut seen = Vec::new();
    for t in (0..=OPEN_MS).step_by(10) {
        s.tick(1000 + t);
        s.motion(&mut dy);
        if seen.last() != Some(&dy[0]) {
            seen.push(dy[0]);
        }
    }
    assert_eq!(seen.first(), Some(&OPEN_DY));
    assert_eq!(seen.last(), Some(&0));
    assert!(seen.windows(2).all(|w| w[1] < w[0]), "scende sempre: {seen:?}");
    assert!(seen.len() <= 6, "al massimo 5 passi dopo la posizione iniziale: {seen:?}");
    assert!(!s.animating());
}

#[test]
fn no_animation_when_disabled() {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.prefs.anim = false;
    open(&mut s, 2);
    assert!(!s.animating());
}

#[test]
fn render_menu_and_grip() {
    let mut s = Shell::new(&ICONS, 640, 360);
    open(&mut s, 0);
    s.tick(OPEN_MS + 1); // apertura finita: finestra al suo posto
    s.key(Key::Menu);
    let mut b = common::Buf::new(640, 360);
    haiku_gui::render::draw_live(&mut b, &s);
    for t in ["Nuova cartella", "Ctrl+N", "Chiudi", "Ctrl+W"] {
        assert!(b.texts.iter().any(|x| x == t), "manca {t:?}");
    }
    let g = resize_grip(s.wm.top().unwrap().frame);
    assert_eq!(b.at(g.x + g.w - 2, g.y + g.h - 2), haiku_gui::Tok::T3);
}

#[test]
fn system_apps_fit_the_minimum_screen() {
    // Misure delle finestre del kernel x86 su 480×272 logici (scala 1).
    static SYS: [Icon; 3] = [
        Icon { label: "FILE", app: 1, title: "FILE", w: 300, h: 180 },
        Icon { label: "TERM", app: 2, title: "TERMINALE", w: 240, h: 150 },
        Icon { label: "SET", app: 6, title: "IMPOSTAZIONI", w: 280, h: 170 },
    ];
    let mut s = Shell::new(&SYS, SCREEN_MIN_W, SCREEN_MIN_H);
    for k in 0..3 {
        open(&mut s, k);
        let f = s.wm.top().unwrap().frame;
        assert!(f.x >= 0 && f.y >= BAR_H && f.x + f.w <= SCREEN_MIN_W && f.y + f.h <= SCREEN_MIN_H, "{f:?}");
    }
    assert!(haiku_gui::files::layout(s.area_of(1)).preview.is_some(), "FILE con anteprima a 480x272");
    let mut b = common::Buf::new(SCREEN_MIN_W, SCREEN_MIN_H);
    haiku_gui::render::draw(&mut b, &s);
}

#[test]
fn oversized_window_is_clamped_to_screen() {
    static BIG: [Icon; 1] = [Icon { label: "FILE", app: 1, title: "FILE", w: 900, h: 900 }];
    let mut s = Shell::new(&BIG, SCREEN_MIN_W, SCREEN_MIN_H);
    s.key(Key::A);
    let f = s.wm.top().unwrap().frame;
    assert_eq!((f.x, f.y, f.w, f.h), (0, BAR_H, SCREEN_MIN_W, SCREEN_MIN_H - BAR_H));
}
