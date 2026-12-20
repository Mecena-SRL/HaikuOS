use super::*;
use alloc::string::ToString;
use alloc::vec;

fn notes() -> Vec<(String, String)> {
    vec![
        ("Progetto Alba".to_string(), "---\nstato: in corso\ntags: [lavoro]\n---\n# Progetto Alba\n\nDipende dal [[Mercato]].\n\n- [ ] prova\n- [x] prezzi\n".to_string()),
        ("Lavoro/Mercato".to_string(), "# Mercato\n\nPer [[Progetto Alba]] #lavoro\n".to_string()),
        ("Diario 2026-12-19".to_string(), "# 2026-12-19\n\n- [ ] chiamare Marta\n- [x] fatto\n".to_string()),
    ]
}

fn app(w: i32) -> Appunti {
    let mut a = Appunti::new(notes(), "2026-12-20");
    a.give(0, &[2048; SLOTS]);
    a.give(1, &[2048; SLOTS]);
    a.key(K_SYS | (w as u32) << 12 | 700);
    a
}

fn typ(a: &mut Appunti, s: &str) {
    for c in s.chars() {
        a.key(if c == '\n' { 13 } else { c as u32 });
    }
}

#[test]
fn apre_scrive_e_salva() {
    let mut a = app(1000);
    // Il Diario sta in cima, poi le altre per nome.
    assert_eq!(a.list(), [2, 1, 0]);
    assert_eq!(a.cur, Some(2));
    a.open(0);
    assert_eq!(a.t.cur.row, 4);
    typ(&mut a, " bis");
    assert_eq!(a.changed, [0]);
    assert!(a.notes[0].1.contains("# Progetto Alba bis\n"));
    let mut o = Vec::new();
    a.paint(&mut o);
    a.declare(&mut o);
    assert!(a.status().contains("task 1 di 2"));
}

#[test]
fn elenchi_task_e_diario() {
    let mut a = app(1000);
    a.open(0);
    a.t.go(at(8, a.t.lines[8].chars().count()), false);
    typ(&mut a, "\naltro\n\n");
    assert!(a.notes[0].1.ends_with("- [ ] prova\n- [ ] altro\n\n- [x] prezzi\n"), "{}", a.notes[0].1);
    assert!(a.toggle_row(8));
    assert!(a.notes[0].1.contains("- [x] prova"));
    a.key(K_CTRL | 'd' as u32);
    let i = a.cur.unwrap();
    assert_eq!(a.notes[i].0, "Diario 2026-12-20");
    assert_eq!(a.notes[i].1, "# 2026-12-20\n\n- [ ] chiamare Marta\n\n");
}

#[test]
fn collegamenti_ricerca_e_filtri() {
    let mut a = app(1000);
    a.open(0);
    a.follow("Mercato");
    assert_eq!(a.notes[a.cur.unwrap()].0, "Lavoro/Mercato");
    assert_eq!(a.backlinks().iter().map(|b| b.0).collect::<Vec<_>>(), [0]);
    a.follow("Idea nuova");
    assert_eq!(a.notes.len(), 4);
    assert_eq!(a.notes[3].1, "# Idea nuova\n\n");
    a.key(K_CTRL | 'k' as u32);
    typ(&mut a, "marta");
    assert_eq!(a.list(), [2]);
    a.key(13);
    assert_eq!(a.cur, Some(2));
    a.filter = Filter::Tag("lavoro".into());
    assert_eq!(a.list(), [1, 0]);
    a.filter = Filter::Folder("Lavoro".into());
    assert_eq!(a.list(), [1]);
    a.filter = Filter::Tasks;
    assert_eq!(a.list(), [2, 0]);
}

#[test]
fn clic_sulla_nota_e_telefono() {
    let mut a = app(1000);
    a.open(0);
    let mut o = Vec::new();
    a.paint(&mut o);
    // Il cerchio del task si spunta col clic.
    let (r, _) = a.hits.iter().find(|h| h.1 == Hit::Task(8)).cloned().unwrap();
    a.key(K_CLICK | ((r[0] + 4) as u32) << 12 | (r[1] + 4) as u32);
    assert!(a.notes[0].1.contains("- [x] prova"));
    // Il collegamento apre la nota.
    a.paint(&mut o);
    let (r, _) = a.hits.iter().find(|h| h.1 == Hit::Link("Mercato".into())).cloned().unwrap();
    a.key(K_CLICK | ((r[0] + 2) as u32) << 12 | (r[1] + 2) as u32);
    assert_eq!(a.cur, Some(1));
    // Telefono: elenco, Conferma apre, Esc torna.
    let mut a = app(400);
    a.page_note = false;
    a.key(K_DOWN);
    a.key(13);
    assert_eq!(a.cur, Some(1));
    a.paint(&mut o);
    a.key(27);
    assert!(!a.page_note);
}

#[test]
fn ogni_nota_si_disegna() {
    let src = "# T\n\n> [!tip] Bene\n> corpo\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\n```rs\nfn x() {}\n```\n\n$$\nx^2\n$$\n---\n1. uno\n   * due\n";
    let mut a = Appunti::new(vec![("N".to_string(), src.to_string())], "2026-12-20");
    a.give(0, &[2048; SLOTS]);
    a.give(1, &[2048; SLOTS]);
    let mut o = Vec::new();
    for w in [320, 600, 1200] {
        a.key(K_SYS | (w as u32) << 12 | 400);
        for r in 0..a.t.lines.len() {
            a.t.go(at(r, 0), false);
            a.paint(&mut o);
            assert!(!o.is_empty());
        }
        a.raw = !a.raw;
        a.paint(&mut o);
    }
}

#[test]
fn menu_slash_viste_e_focus() {
    let mut a = app(1000);
    a.open(1);
    a.t.go(a.t_end(), false);
    typ(&mut a, "\n/la");
    assert!(a.slash.is_some());
    let items = a.slash_items();
    assert_eq!(SLASH[items[0]].0, "Lavagna");
    a.key(13);
    assert!(a.slash.is_none());
    assert!(a.notes[1].1.contains("```view\nfrom: \ngroup: stato: da fare, in corso, fatto\nas: board\n```"), "{}", a.notes[1].1);
    // Il cursore resta dopo «from: ».
    assert_eq!(a.t.lines[a.t.cur.row], "from: ");
    // Una / in mezzo a una parola non apre niente; Esc lascia il testo.
    typ(&mut a, "e/o");
    assert!(a.slash.is_none());
    // La vista disegna le carte: un clic apre la nota.
    a.t.go(at(0, 0), false);
    let mut o = Vec::new();
    a.paint(&mut o);
    assert!(a.hits.iter().any(|h| h.1 == Hit::Note(0)));
    // Focus: niente elenco.
    a.key(K_CTRL | '.' as u32);
    assert!(a.focus);
    a.paint(&mut o);
    assert!(!a.hits.iter().any(|h| matches!(h.1, Hit::Today | Hit::NewNote)));
    a.key(27);
    assert!(!a.focus);
}

#[test]
fn carte_trascinate_cambiano_il_campo() {
    let mut a = app(1000);
    a.create("Mostra", "---\nstato: fatto\n---\n# Mostra\n");
    a.create("Bacheca", "# Bacheca\n\n```view\ngroup: stato\nas: board\n```\n");
    a.t.go(at(0, 0), false);
    let mut o = Vec::new();
    a.paint(&mut o);
    let card = a.hits.iter().find(|h| h.1 == Hit::Card(0)).unwrap().0;
    let col = a.hits.iter().find(|h| h.1 == Hit::Column("stato".into(), "fatto".into())).unwrap().0;
    let (x, y) = (card[0] + 10, card[1] + 10);
    let k = |x: i32, y: i32| (x as u32) << 12 | y as u32;
    a.key(K_CLICK | k(x, y));
    a.key(K_CLICK | K_SHIFT | k(col[0] + 20, col[1] + 20));
    a.paint(&mut o);
    a.key(K_RELEASE | k(col[0] + 20, col[1] + 20));
    assert!(a.notes[0].1.starts_with("---\nstato: fatto\n"), "{}", a.notes[0].1);
    assert!(a.changed.contains(&0));
    assert_eq!(a.notes[a.cur.unwrap()].0, "Bacheca");
    // Un clic senza muoversi apre la nota.
    a.paint(&mut o);
    let card = a.hits.iter().find(|h| h.1 == Hit::Card(0)).unwrap().0;
    a.key(K_CLICK | k(card[0] + 10, card[1] + 10));
    a.key(K_RELEASE | k(card[0] + 10, card[1] + 10));
    assert_eq!(a.cur, Some(0));
}
