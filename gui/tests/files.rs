// File manager: navigazione, selezione, copia/sposta/rinomina/elimina, conferma, mouse.
mod common;
use haiku_gui::files::{self, Mode};
use haiku_gui::input::ch;
use haiku_gui::layout::content;
use haiku_gui::{Event, Icon, Key, Shell};
use sysapps::vfs::ROOT;

static ICONS: [Icon; 2] = [
    Icon { label: "FILE", app: 1, title: "FILE", w: 280, h: 170 },
    Icon { label: "TERM", app: 2, title: "TERMINALE", w: 200, h: 120 },
];

fn fm() -> Shell {
    let mut s = Shell::new(&ICONS, 640, 360);
    assert_eq!(s.key(Key::A), Event::Launch(1));
    s
}

fn names(s: &Shell) -> Vec<String> {
    let mut ids = [ROOT; files::N];
    let n = s.fm.entries(&s.fs, &mut ids);
    ids[..n].iter().map(|&i| s.fs.name(i).to_string()).collect()
}

fn cur(s: &Shell) -> String {
    s.fs.name(s.fm.current(&s.fs).unwrap()).to_string()
}

/// Porta il cursore sull'elemento `name`.
fn select(s: &mut Shell, name: &str) {
    s.key(Key::Home);
    while cur(s) != name {
        s.key(Key::Down);
    }
}

fn typ(s: &mut Shell, t: &str) {
    for b in t.bytes() {
        s.text(b);
    }
}

/// Punto (assoluto) al centro di un rettangolo relativo al contenuto della finestra FILE.
fn abs(s: &Shell, r: haiku_gui::layout::Rect) -> (i32, i32) {
    let c = content(s.wm.top().unwrap().frame);
    (c.x + r.x + r.w / 2, c.y + r.y + r.h / 2)
}

#[test]
fn starts_in_home_with_folders_first() {
    let s = fm();
    assert_eq!(s.fs.name(s.fm.dir), "home");
    assert_eq!(names(&s), ["documenti", "immagini", "home.txt", "leggimi.txt", "note.txt", "script.txt"]);
}

#[test]
fn enter_backspace_and_arrows_navigate() {
    let mut s = fm();
    s.text(ch::CR); // documenti
    assert_eq!(s.fs.name(s.fm.dir), "documenti");
    s.text(ch::BS);
    assert_eq!(s.fs.name(s.fm.dir), "home");
    assert_eq!(cur(&s), "documenti", "risalendo il cursore torna sulla cartella");
    s.key(Key::Left);
    assert_eq!(s.fm.dir, ROOT);
    s.key(Key::Right); // entra in /disco? no: in /home (primo elemento)
    assert_eq!(s.fs.name(s.fm.dir), "home");
}

#[test]
fn letter_jumps_to_name() {
    let mut s = fm();
    s.text(b's');
    assert_eq!(cur(&s), "script.txt");
    s.text(b'L');
    assert_eq!(cur(&s), "leggimi.txt");
}

#[test]
fn copy_paste_into_folder_and_cut_moves() {
    let mut s = fm();
    select(&mut s, "note.txt");
    s.text(ch::ctrl(b'c'));
    assert_eq!(s.fm.message(), "copiato: incolla con Ctrl+V");
    select(&mut s, "documenti");
    s.text(ch::CR);
    s.text(ch::ctrl(b'v'));
    assert_eq!(names(&s), ["note.txt"]);
    s.text(ch::ctrl(b'v')); // di nuovo: nome libero
    assert_eq!(names(&s), ["note-1.txt", "note.txt"]);
    s.text(ch::BS);
    select(&mut s, "leggimi.txt");
    s.text(ch::ctrl(b'x'));
    select(&mut s, "immagini");
    s.text(ch::CR);
    s.text(ch::ctrl(b'v'));
    assert_eq!(names(&s), ["leggimi.txt"]);
    assert_eq!(s.fm.message(), "1 spostati");
    s.text(ch::BS);
    assert!(!names(&s).contains(&"leggimi.txt".to_string()));
}

#[test]
fn space_marks_several_and_delete_asks_first() {
    let mut s = fm();
    select(&mut s, "home.txt");
    s.text(b' '); // segna e scende su leggimi.txt
    s.text(b' ');
    assert_eq!(s.fm.marked_count(), 2);
    s.text(ch::DEL);
    assert!(matches!(s.fm.mode, Mode::Confirm { yes: false, .. }));
    s.text(ch::ESC); // annulla: non torna al desktop
    assert!(!s.desk);
    assert_eq!(s.fm.mode, Mode::Browse);
    assert_eq!(names(&s).len(), 6);
    s.text(ch::DEL);
    s.key(Key::Right); // pulsante Elimina
    s.text(ch::CR);
    assert_eq!(names(&s), ["documenti", "immagini", "note.txt", "script.txt"]);
    assert_eq!(s.fm.message(), "2 eliminati");
}

#[test]
fn rename_with_f2_inline_and_errors() {
    let mut s = fm();
    select(&mut s, "note.txt");
    s.f2();
    let Mode::Rename { cur, .. } = s.fm.mode else { panic!("rinomina") };
    assert_eq!(cur, 4, "cursore prima dell'estensione");
    typ(&mut s, "-vecchie");
    s.text(ch::CR);
    assert_eq!(cur_name(&s), "note-vecchie.txt");
    s.f2();
    s.key(Key::Home);
    for _ in 0..20 {
        s.text(ch::DEL);
    }
    typ(&mut s, "script.txt");
    s.text(ch::CR);
    assert_eq!(s.fm.message(), "esiste gia'");
    assert!(matches!(s.fm.mode, Mode::Rename { .. }), "resta in rinomina");
    s.text(ch::ESC);
    assert_eq!(s.fm.mode, Mode::Browse);
    assert!(!s.desk);
}

fn cur_name(s: &Shell) -> String {
    cur(s)
}

#[test]
fn f2_outside_file_manager_changes_theme() {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.f2();
    assert_eq!(s.theme, 1);
}

#[test]
fn new_folder_goes_to_rename() {
    let mut s = fm();
    s.text(ch::ctrl(b'n'));
    assert!(matches!(s.fm.mode, Mode::Rename { .. }));
    typ(&mut s, "-progetti");
    s.text(ch::CR);
    assert!(names(&s).contains(&"nuova-progetti".to_string()));
    assert_eq!(cur(&s), "nuova-progetti");
}

#[test]
fn enter_on_file_opens_viewer_and_esc_returns() {
    let mut s = fm();
    select(&mut s, "home.txt");
    s.text(ch::CR);
    assert!(matches!(s.fm.mode, Mode::View { .. }));
    s.key(Key::Down);
    assert!(matches!(s.fm.mode, Mode::View { scroll: 1, .. }));
    s.text(ch::ESC);
    assert_eq!(s.fm.mode, Mode::Browse);
    assert!(!s.desk);
    s.text(ch::ESC); // senza nulla da annullare: Esc torna al desktop
    assert!(s.desk);
}

#[test]
fn grid_moves_by_columns() {
    let mut s = fm();
    s.text(ch::ctrl(b'g'));
    assert!(s.fm.grid);
    s.key(Key::Right);
    assert_eq!(s.fm.sel, 1);
    let a = s.area_of(1);
    let cols = files::grid_cols(files::layout(a).list);
    s.key(Key::Down);
    assert_eq!(s.fm.sel, (1 + cols).min(5));
}

#[test]
fn mouse_click_selects_then_opens_and_breadcrumb_goes_up() {
    let mut s = fm();
    let a = s.area_of(1);
    let lay = files::layout(a);
    let r1 = files::item_rect(lay.list, false, 0, 1).unwrap(); // immagini
    let (x, y) = abs(&s, r1);
    s.click(x, y);
    assert_eq!(cur(&s), "immagini");
    s.click(x, y); // secondo clic: apre
    assert_eq!(s.fs.name(s.fm.dir), "immagini");
    // Percorso: "/" è il primo pezzo.
    let mut root = None;
    files::crumbs(&s.fs, s.fm.dir, lay.bar, |r, id, _| {
        if id == ROOT {
            root = Some(r);
        }
    });
    let (x, y) = abs(&s, root.unwrap());
    s.click(x, y);
    assert_eq!(s.fm.dir, ROOT);
    // Pulsante lista/griglia.
    let (x, y) = abs(&s, lay.view);
    s.click(x, y);
    assert!(s.fm.grid);
}

#[test]
fn mouse_confirm_buttons() {
    let mut s = fm();
    select(&mut s, "script.txt");
    s.text(ch::DEL);
    let (_, no, yes) = files::confirm_rects(s.area_of(1));
    let (x, y) = abs(&s, no);
    s.click(x, y);
    assert_eq!(names(&s).len(), 6);
    s.text(ch::DEL);
    let (x, y) = abs(&s, yes);
    s.click(x, y);
    assert_eq!(names(&s).len(), 5);
}

#[test]
fn terminal_and_file_manager_share_the_file_system() {
    let mut s = Shell::new(&ICONS, 640, 360);
    s.key(Key::Right);
    s.key(Key::A); // TERM
    typ(&mut s, "mkdir condivisa\r");
    s.key(Key::Start);
    s.key(Key::Left);
    s.key(Key::A); // FILE
    assert!(names(&s).contains(&"condivisa".to_string()));
}

#[test]
fn render_lists_names_preview_and_status() {
    let mut s = fm();
    select(&mut s, "note.txt");
    s.text(b' ');
    let mut b = common::Buf::new(640, 360);
    haiku_gui::render::draw(&mut b, &s);
    for t in ["/", "home", "documenti", "note.txt", "6 elementi, 1 segnati", "echo ciao"] {
        assert!(b.texts.iter().any(|x| x == t), "manca {t:?} in {:?}", b.texts);
    }
    s.text(ch::DEL);
    let mut b = common::Buf::new(640, 360);
    haiku_gui::render::draw(&mut b, &s);
    assert!(b.texts.iter().any(|x| x == "Eliminare 1 elemento?"));
}
