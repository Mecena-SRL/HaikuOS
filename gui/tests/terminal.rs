// Terminale: comandi sul file system, cronologia, completamento, scrollback, titolo.
mod common;
use haiku_gui::console::{Console, CW, HIST, SB};
use haiku_gui::input::ch;
use haiku_gui::{Icon, Key, Shell};
use sysapps::vfs::{Vfs, ROOT};

static ICONS: [Icon; 2] = [
    Icon { label: "FILE", app: 1, title: "FILE", w: 200, h: 140 },
    Icon { label: "TERM", app: 2, title: "TERMINALE", w: 200, h: 120 },
];

fn term() -> Shell {
    let mut s = Shell::new(&ICONS, 320, 240);
    s.key(Key::Right);
    s.key(Key::A);
    assert_eq!(s.wm.top().unwrap().app, 2);
    s
}

fn type_line(s: &mut Shell, t: &str) {
    for b in t.bytes() {
        s.text(b);
    }
}

#[test]
fn title_follows_working_directory() {
    let mut s = term();
    let mut b = [0u8; 48];
    assert_eq!(s.title(0, &mut b), "TERMINALE - /home");
    type_line(&mut s, "cd documenti\r");
    assert_eq!(s.title(0, &mut b), "TERMINALE - /home/documenti");
    type_line(&mut s, "cd ..\r");
    type_line(&mut s, "pwd\r");
    assert_eq!(s.con.line(s.con.len() - 1), "/home");
}

#[test]
fn history_with_up_and_down() {
    let mut s = term();
    type_line(&mut s, "echo uno\r");
    type_line(&mut s, "echo due\r");
    s.key(Key::Up);
    assert_eq!(s.con.input(), "echo due");
    s.key(Key::Up);
    assert_eq!(s.con.input(), "echo uno");
    s.key(Key::Up);
    assert_eq!(s.con.input(), "echo uno", "resta sul più vecchio");
    s.key(Key::Down);
    assert_eq!(s.con.input(), "echo due");
    s.key(Key::Down);
    assert_eq!(s.con.input(), "", "oltre l'ultimo: riga vuota");
}

#[test]
fn cursor_editing_inside_the_line() {
    let mut s = term();
    type_line(&mut s, "eco");
    s.key(Key::Left);
    s.key(Key::Left);
    s.text(b'c');
    s.text(b'h');
    assert_eq!(s.con.input(), "echco");
    s.key(Key::Home);
    s.text(ch::DEL);
    assert_eq!(s.con.input(), "chco");
    s.key(Key::End);
    s.text(ch::BS);
    assert_eq!(s.con.input(), "chc");
}

#[test]
fn tab_completes_and_does_not_switch_window() {
    let mut s = Shell::new(&ICONS, 320, 240);
    s.key(Key::A); // FILE
    s.key(Key::Start);
    s.key(Key::Right);
    s.key(Key::A); // TERM in cima
    type_line(&mut s, "cd doc\t");
    assert_eq!(s.wm.top().unwrap().app, 2, "Tab resta al terminale");
    assert_eq!(s.con.input(), "cd documenti/");
    s.text(ch::CR);
    let mut b = [0u8; 48];
    assert!(s.title(1, &mut b).ends_with("/home/documenti"));
}

#[test]
fn tab_lists_ambiguous_candidates() {
    let mut s = term();
    type_line(&mut s, "cat \t"); // tutti i file di /home
    let last = s.con.line(s.con.len() - 1);
    assert!(last.contains("documenti/") && last.contains("leggimi.txt"), "{last}");
    assert_eq!(s.con.input(), "cat ");
}

#[test]
fn errors_ctrl_c_and_clear() {
    let mut s = term();
    type_line(&mut s, "boh\r");
    assert_eq!(s.con.line(s.con.len() - 1), "comando sconosciuto: scrivi help");
    type_line(&mut s, "abc");
    s.text(ch::ctrl(b'c'));
    assert_eq!(s.con.input(), "");
    assert!(s.con.line(s.con.len() - 1).ends_with("abc^C"));
    s.text(ch::ctrl(b'l'));
    assert!(s.con.is_empty());
    type_line(&mut s, "clear\r");
    assert!(s.con.is_empty());
}

#[test]
fn file_commands_change_the_shared_file_system() {
    let mut s = term();
    type_line(&mut s, "mkdir prova\r");
    type_line(&mut s, "cp note.txt prova\r");
    let home = s.fs.resolve(ROOT, "/home").unwrap();
    let p = s.fs.lookup(home, "prova").unwrap();
    assert!(s.fs.lookup(p, "note.txt").is_some());
    type_line(&mut s, "history\r");
    assert!(s.con.line(s.con.len() - 1).ends_with("history"));
}

#[test]
fn scrollback_wraps_long_lines_and_keeps_last_rows() {
    let mut c = Console::new();
    let long = "x".repeat(CW + 5);
    c.print(&long);
    assert_eq!(c.len(), 2);
    assert_eq!(c.line(1), "xxxxx");
    for i in 0..SB + 3 {
        c.print(&format!("riga {i}"));
    }
    assert_eq!(c.len(), SB);
    assert_eq!(c.line(SB - 1), format!("riga {}", SB + 2));
    c.key(Key::PgUp, 5);
    assert_eq!(c.scroll, 4);
    c.key(Key::PgDn, 5);
    assert_eq!(c.scroll, 0);
}

#[test]
fn history_keeps_last_entries_without_duplicates() {
    let mut c = Console::new();
    let mut fs = Vfs::<8>::new();
    for i in 0..HIST + 2 {
        for b in format!("echo {i}\r").bytes() {
            c.text(b, &mut fs);
        }
        for b in format!("echo {i}\r").bytes() {
            c.text(b, &mut fs);
        }
    }
    assert_eq!(c.history_len(), HIST);
    assert_eq!(c.history(HIST - 1), format!("echo {}", HIST + 1));
}

#[test]
fn render_shows_prompt_and_output() {
    let mut s = term();
    type_line(&mut s, "echo ciao\r");
    let mut b = common::Buf::new(320, 240);
    haiku_gui::render::draw(&mut b, &s);
    assert!(b.texts.iter().any(|t| t == "home> echo ciao"), "{:?}", b.texts);
    assert!(b.texts.iter().any(|t| t == "ciao"));
    assert!(b.texts.iter().any(|t| t == "TERMINALE - /home"));
}

#[test]
fn wrap_cut_breaks_on_spaces_and_always_advances() {
    use haiku_gui::render::wrap_cut;
    // Backend bitmap: 6 px per carattere (5×8 + 1) o 4 px (3×5 + 1).
    let cw = haiku_gui::layout::FONT_W + 1;
    let s = "uno due tre quattro";
    let n = wrap_cut(false, s, 9 * cw);
    assert_eq!(&s[..n], "uno due ", "a capo dopo l'ultimo spazio che entra");
    assert_eq!(wrap_cut(false, "abcdefgh", 3 * cw), 3);
    assert_eq!(wrap_cut(false, "abc", 1), 1, "almeno un carattere");
    assert_eq!(wrap_cut(false, "ab", 100), 2);
}

#[test]
fn long_output_wraps_to_window_width() {
    let mut s = term();
    type_line(&mut s, "echo ");
    type_line(&mut s, &"parola ".repeat(8));
    s.text(haiku_gui::input::ch::CR);
    let mut b = common::Buf::new(320, 240);
    haiku_gui::render::draw(&mut b, &s);
    let cw = haiku_gui::layout::FONT_W + 1;
    let w = haiku_gui::layout::content(s.wm.top().unwrap().frame).w - 3;
    let pieces: Vec<&String> = b.texts.iter().filter(|t| t.starts_with("parola")).collect();
    assert!(pieces.len() >= 2, "l'uscita va a capo: {pieces:?}");
    assert!(pieces.iter().all(|p| p.trim_end().len() as i32 * cw <= w));
}

#[test]
fn stored_lines_break_on_spaces() {
    let mut c = Console::new();
    let words = "parola ".repeat(12);
    c.print(words.trim_end());
    assert!(c.len() >= 2);
    for k in 0..c.len() {
        assert!(c.line(k).split(' ').all(|w| w.is_empty() || w == "parola"), "{:?}", c.line(k));
    }
}
