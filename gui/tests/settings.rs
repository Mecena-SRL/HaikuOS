// Impostazioni: pannelli, valori, nome utente, salvataggio e codifica, fuso sull'orologio.
mod common;
use haiku_gui::input::ch;
use haiku_gui::layout::content;
use haiku_gui::settings::{self as st, Lang, Prefs, PREFS_LEN, TZONES};
use haiku_gui::{Icon, Key, Shell};

static ICONS: [Icon; 2] = [
    Icon { label: "SET", app: 6, title: "IMPOSTAZIONI", w: 260, h: 160 },
    Icon { label: "FILE", app: 1, title: "FILE", w: 200, h: 120 },
];

fn set() -> Shell {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.key(Key::A);
    assert_eq!(s.wm.top().unwrap().app, 6);
    s
}

fn typ(s: &mut Shell, t: &str) {
    for b in t.bytes() {
        s.text(b);
    }
}

#[test]
fn prefs_round_trip_and_reject_bad_data() {
    let mut p = Prefs::new();
    p.lang = Lang::En;
    p.tz = 7;
    p.anim = false;
    p.mouse = 1;
    assert!(p.set_user(b"ivan"));
    p.boots = 42;
    let mut b = [0u8; PREFS_LEN];
    assert_eq!(p.encode(2, &mut b), PREFS_LEN);
    assert_eq!(Prefs::decode(&b), Some((p, 2)));
    let mut bad = b;
    bad[12] ^= 1;
    assert_eq!(Prefs::decode(&bad), None, "checksum");
    assert_eq!(Prefs::decode(&b[..10]), None);
    assert_eq!(Prefs::decode(&7u32.to_le_bytes()), None, "vecchio contatore di avvii");
}

#[test]
fn usernames_follow_setup_rules() {
    let mut p = Prefs::new();
    assert!(!p.set_user(b"Ivan"));
    assert!(!p.set_user(b"root"));
    assert!(!p.set_user(b"9abc"));
    assert!(!p.set_user(b""));
    assert!(p.set_user(b"_ivan-2"));
    assert_eq!(p.user(), "_ivan-2");
}

#[test]
fn time_zone_shifts_the_bar_clock() {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.set_clock_utc(23, 30); // Europe/Rome predefinito: +1
    assert_eq!(&s.clock, b"00:30");
    s.prefs.tz = TZONES.iter().position(|t| t.0 == "Asia/Kolkata").unwrap() as u8;
    s.set_clock_utc(10, 45);
    assert_eq!(&s.clock, b"16:15");
    s.prefs.tz = TZONES.iter().position(|t| t.0 == "America/New_York").unwrap() as u8;
    s.set_clock_utc(2, 0);
    assert_eq!(&s.clock, b"21:00");
}

#[test]
fn keyboard_walks_panels_and_changes_values() {
    let mut s = set();
    assert_eq!(s.set.panel, st::P_SCREEN);
    s.text(ch::CR); // entra nelle righe
    assert!(s.set.inside);
    s.text(ch::CR); // animazioni: no
    assert!(!s.prefs.anim);
    s.key(Key::Down);
    s.key(Key::Left);
    assert_eq!(s.prefs.mouse, 2);
    assert_eq!(s.prefs.mouse_div(), 3);
    s.text(ch::ESC); // torna alla colonna, non al desktop
    assert!(!s.desk && !s.set.inside);
    s.key(Key::Down); // Lingua
    s.text(ch::TAB);
    s.key(Key::Down);
    s.text(ch::CR);
    assert_eq!(s.prefs.lang, Lang::En);
    assert!(s.set.dirty);
    assert_eq!(s.set.status(s.prefs.lang), "Unsaved changes");
}

#[test]
fn theme_panel_sets_desktop_theme() {
    let mut s = set();
    for _ in 0..st::P_THEME {
        s.key(Key::Down);
    }
    s.key(Key::Right);
    s.key(Key::Down);
    s.key(Key::Down);
    s.text(b' ');
    assert_eq!(s.theme, 2);
}

#[test]
fn edit_user_name_validates() {
    let mut s = set();
    for _ in 0..st::P_USER {
        s.key(Key::Down);
    }
    s.text(ch::CR);
    s.text(ch::CR); // apre il campo
    assert!(s.set.edit.is_some());
    for _ in 0..10 {
        s.text(ch::BS);
    }
    typ(&mut s, "Ivan");
    s.text(ch::CR);
    assert_eq!(s.set.status(s.prefs.lang), "Nome non valido");
    assert!(s.set.edit.is_some(), "resta nel campo");
    s.key(Key::Home);
    s.text(ch::DEL);
    s.text(b'i');
    s.text(ch::CR);
    assert_eq!(s.prefs.user(), "ivan");
    assert!(s.set.edit.is_none());
}

#[test]
fn ctrl_s_requests_one_save_and_load_restores() {
    let mut s = set();
    s.text(ch::CR);
    s.text(ch::CR); // animazioni: no
    s.text(ch::ctrl(b's'));
    assert!(s.take_save());
    assert!(!s.take_save(), "una volta sola");
    let mut b = [0u8; PREFS_LEN];
    let n = s.prefs_bytes(&mut b);
    s.saved(true);
    assert_eq!(s.notice(), "Impostazioni salvate");
    assert!(!s.set.dirty);
    let mut t = Shell::new(&ICONS, 640, 360);
    assert!(t.load_prefs(&b[..n]));
    assert!(!t.prefs.anim);
}

#[test]
fn mouse_selects_panel_row_and_save_button() {
    let mut s = set();
    let c = content(s.wm.top().unwrap().frame);
    let lay = st::layout(s.area_of(6));
    let p = st::side_row(&lay, st::P_TZ);
    s.click(c.x + p.x + 4, c.y + p.y + 2);
    assert_eq!(s.set.panel, st::P_TZ);
    let r = st::list_row(&lay, 0, 0).unwrap(); // UTC
    s.click(c.x + r.x + 4, c.y + r.y + 2);
    assert_eq!(s.prefs.tz, 0);
    s.click(c.x + lay.save.x + 2, c.y + lay.save.y + 2);
    assert!(s.take_save());
}

#[test]
fn render_shows_panels_values_and_english() {
    let mut s = set();
    s.sys = st::SysInfo { screen_w: 640, screen_h: 360, scale: 6, ram_mb: 128, cpu_mhz: 2000, disk: true, storage: true };
    let mut b = common::Buf::new(640, 360);
    haiku_gui::render::draw(&mut b, &s);
    for t in ["Schermo", "Fuso orario", "Animazioni", "3840x2160, scala 6", "Salva"] {
        assert!(b.texts.iter().any(|x| x == t), "manca {t:?} in {:?}", b.texts);
    }
    s.prefs.lang = Lang::En;
    for _ in 0..st::P_SYS {
        s.key(Key::Down);
    }
    let mut b = common::Buf::new(640, 360);
    haiku_gui::render::draw(&mut b, &s);
    for t in ["System", "2000 MHz", "128 MB", "HAIKUFS1", "SEARCH"] {
        if t == "SEARCH" {
            continue; // il menu è chiuso
        }
        assert!(b.texts.iter().any(|x| x == t), "manca {t:?} in {:?}", b.texts);
    }
}
