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
    assert_eq!(a.notes[i].1, "# 20 dicembre 2026\n\n- [ ] chiamare Marta\n\n");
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
    assert_eq!(a.slash_items()[0].1, "Lavagna");
    a.key(K_MENU | SUGG as u32);
    assert!(a.slash.is_none());
    assert!(a.notes[1].1.contains("```view\nfrom: \ngroup: stato: da fare, in corso, fatto\nas: board\n```"), "{}", a.notes[1].1);
    // Il cursore resta dopo «from: ».
    assert_eq!(a.t.lines[a.t.cur.row], "from: ");
    // Una / in mezzo a una parola non apre niente; Esc lascia il testo.
    typ(&mut a, "e/o");
    assert!(a.slash.is_none());
    // «[[» elenca le altre note, prima quelle che cominciano così; un collegamento già chiuso non si chiude due volte.
    typ(&mut a, " [[al]]");
    a.key(haiku_testo::K_LEFT);
    a.key(haiku_testo::K_LEFT);
    typ(&mut a, "b");
    assert!(a.slash.is_none());
    typ(&mut a, "]] [[al");
    assert_eq!(a.slash_items()[0].1, "Progetto Alba");
    a.key(K_MENU | SUGG as u32);
    assert!(a.t.lines[a.t.cur.row].contains(" [[Progetto Alba]]") && a.slash.is_none());
    // La vista disegna le carte: un clic apre la nota.
    a.t.go(at(0, 0), false);
    let mut o = Vec::new();
    a.paint(&mut o);
    assert!(a.hits.iter().any(|h| h.1 == Hit::Note(0)));
    // Focus: niente elenco.
    a.key(K_CTRL | '.' as u32);
    assert!(a.focus);
    a.paint(&mut o);
    assert!(!a.hits.iter().any(|h| matches!(h.1, Hit::Today)));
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

#[test]
fn lavagna_libera() {
    let mut n = notes();
    n.push(("Idee.canvas".to_string(), r#"{"nodes":[{"id":"a","type":"text","text":"Uno","x":0,"y":0,"width":200,"height":100},{"id":"b","type":"text","text":"Due","x":400,"y":0,"width":200,"height":100},{"id":"c","type":"file","file":"Progetto Alba.md","x":0,"y":300,"width":260,"height":150}],"edges":[]}"#.to_string()));
    let mut a = Appunti::new(n, "2026-12-20");
    a.give(0, &[2048; SLOTS]);
    a.give(1, &[2048; SLOTS]);
    a.key(K_SYS | 1000 << 12 | 700);
    a.open(3);
    assert!(a.status().starts_with("3 schede"));
    let mut o = Vec::new();
    let k = |x: i32, y: i32| (x as u32) << 12 | y as u32;
    let at_node = |a: &mut Appunti, o: &mut Vec<u8>, i: usize| {
        a.paint(o);
        let r = a.hits.iter().find(|h| h.1 == Hit::BNode(i)).unwrap().0;
        (r[0] + 20, r[1] + 20)
    };
    // Clic sceglie, secondo clic scrive; Esc chiude e il file cambia.
    let (x, y) = at_node(&mut a, &mut o, 0);
    for _ in 0..2 {
        a.key(K_CLICK | k(x, y));
        a.key(K_RELEASE | k(x, y));
    }
    typ(&mut a, " e mezzo");
    a.key(27);
    assert!(a.notes[3].1.contains("\"text\":\"Uno e mezzo\""), "{}", a.notes[3].1);
    // Trascinata più in là.
    let (x, y) = at_node(&mut a, &mut o, 1);
    a.key(K_CLICK | k(x, y));
    a.key(K_CLICK | K_SHIFT | k(x + 50, y + 10));
    a.key(K_RELEASE | k(x + 50, y + 10));
    let c = haiku_md::canvas::Canvas::parse(&a.notes[3].1);
    assert!(c.nodes[1].x > 400 && c.nodes[1].y > 0, "{}", a.notes[3].1);
    // Dal pallino della scelta alla terza: freccia.
    a.paint(&mut o);
    let h = a.hits.iter().find(|h| h.1 == Hit::BHandle(1)).unwrap().0;
    let (tx, ty) = at_node(&mut a, &mut o, 2);
    a.key(K_CLICK | k(h[0] + 12, h[1] + 12));
    a.key(K_CLICK | K_SHIFT | k(tx, ty));
    a.paint(&mut o);
    a.key(K_RELEASE | k(tx, ty));
    assert!(a.notes[3].1.contains("\"fromNode\":\"b\",\"toNode\":\"c\""), "{}", a.notes[3].1);
    // Canc la toglie con la freccia; la nota sulla lavagna si apre col secondo clic.
    a.key(haiku_testo::K_DEL);
    assert!(!a.notes[3].1.contains("\"b\""));
    let (x, y) = at_node(&mut a, &mut o, 1);
    for _ in 0..2 {
        a.key(K_CLICK | k(x, y));
        a.key(K_RELEASE | k(x, y));
    }
    assert_eq!(a.cur, Some(0));
    assert!(a.board.is_none());
    // Nuova lavagna dal ☰.
    a.menu(8);
    assert!(a.notes[a.cur.unwrap()].0 == "Lavagna.canvas" && a.is_board());
}

#[test]
fn grafo_delle_note() {
    let mut a = app(1000);
    a.open(0);
    a.key(K_CTRL | 'g' as u32);
    assert!(a.show_graph);
    let mut o = Vec::new();
    a.paint(&mut o);
    assert!(o.contains(&8), "niente fili");
    // Clic sul pallino del Mercato: si apre e il grafo si chiude.
    let r = a.hits.iter().find(|h| h.1 == Hit::GNode(1)).unwrap().0;
    a.key(K_CLICK | ((r[0] + r[2] / 2) as u32) << 12 | (r[1] + 8) as u32);
    assert_eq!((a.cur, a.show_graph), (Some(1), false));
    a.menu(9);
    a.key(27);
    assert!(!a.show_graph);
}

#[test]
fn numeri_all_italiana() {
    use haiku_md::Val;
    let n = |x: f64| crate::draw::numero(&Val::Num(x));
    assert_eq!([n(1234.5), n(-2.0), n(0.125), n(1_000_000.0)], ["1.234,5", "-2", "0,13", "1.000.000"]);
}

#[test]
fn modelli() {
    let mut a = app(1000);
    a.notes.push(("Modelli/Viaggio".to_string(), "# {{titolo}}\n\nPartenza: {{data}}\n".to_string()));
    a.reindex();
    a.menu(28);
    assert_eq!(a.pick.as_ref().unwrap().last().unwrap(), "Modelli/Viaggio");
    a.from_model("Riunione");
    assert_eq!(a.notes.last().unwrap().0, "Riunione 2026-12-20");
    assert!(a.notes.last().unwrap().1.contains("# Riunione del 20 dicembre 2026"));
    a.from_model("Riunione");
    assert_eq!(a.notes.last().unwrap().0, "Riunione 2026-12-20 2");
    a.from_model("Modelli/Viaggio");
    assert_eq!(a.notes.last().unwrap(), &("Viaggio nuovo".to_string(), "# Viaggio nuovo\n\nPartenza: 2026-12-20\n".to_string()));
}

#[test]
#[ignore]
fn tante_note() {
    extern crate std;
    let v: Vec<(String, String)> = (0..5000).map(|i| (format!("Cartella {}/Nota {i}", i % 20), format!("---\nstato: fatto\ntags: [t{}]\n---\n# Nota {i}\n\nTesto numero {i} con [[Nota {}]] e #lavoro/x, parole qualunque.\n\n- [ ] cosa {i}\n\nAltro paragrafo lorem ipsum {i}.\n", i % 50, i / 2))).collect();
    let t = std::time::Instant::now();
    let mut a = Appunti::new(v, "2026-12-20");
    a.give(0, &[2048; SLOTS]);
    a.give(1, &[2048; SLOTS]);
    a.key(K_SYS | 1280 << 12 | 800);
    std::println!("carica {:?}", t.elapsed());
    let t = std::time::Instant::now();
    a.paint(&mut Vec::new());
    std::println!("disegna {:?}", t.elapsed());
    a.key(K_CTRL | 'k' as u32);
    typ(&mut a, "numero 4321");
    let t = std::time::Instant::now();
    a.paint(&mut Vec::new());
    std::println!("cerca+disegna {:?} {}", t.elapsed(), a.list().len());
}

#[test]
fn guide_e_colore_della_lavagna() {
    use crate::board::guide;
    // Quasi in fila a sinistra, 60 sotto: si allinea e dice quanto spazio c'è.
    let (d, g) = guide([103, 260, 200, 80], &[[100, 100, 200, 100], [900, 700, 50, 50]], 6);
    assert_eq!(d, (-3, 0));
    assert_eq!((g.len(), g[0].ritta, g[0].dove, g[0].tratto, g[0].vuoto), (1, true, 100, (100, 340), Some((200, 260))));
    // In tutti e due i versi le misure seguono lo spostamento.
    let (d, g) = guide([403, 102, 200, 100], &[[0, 100, 200, 100], [400, 500, 200, 100]], 6);
    assert_eq!((d, g.len()), ((-3, -2), 2));
    assert_eq!((g[1].dove, g[1].tratto, g[1].vuoto), (100, (0, 600), Some((200, 400))));
    // Con una scheda in mezzo lo spazio non è vuoto.
    let (_, g) = guide([700, 102, 200, 80], &[[0, 100, 200, 100], [400, 60, 200, 150]], 6);
    assert_eq!((g[0].dove, g[0].vuoto), (100, None));
    assert_eq!(guide([50, 50, 10, 10], &[[500, 500, 10, 10]], 6), ((0, 0), Vec::new()));

    let mut a = app(1000);
    a.new_board();
    a.board.as_mut().unwrap().sel = Some(0);
    a.dai_colore(Some(0x2B6FD8));
    assert!(a.notes[a.cur.unwrap()].1.contains("\"color\":\"5\""));
    a.dai_colore(Some(0x123456));
    assert!(a.notes[a.cur.unwrap()].1.contains("\"color\":\"#123456\""));
    assert_eq!(a.colore(), (Some(0x123456), vec![0x123456]));
    // Con le frecce un punto alla volta, con Maiusc venti.
    a.key(haiku_testo::K_LEFT + 1);
    a.key(K_SHIFT | haiku_testo::K_LEFT + 1);
    assert_eq!(a.board.as_ref().unwrap().c.nodes[0].x, 21);
    a.dai_colore(None);
    assert!(!a.notes[a.cur.unwrap()].1.contains("color"));
}

#[test]
fn rinomina_sposta_e_nome_dal_titolo() {
    let n = |p: &str, s: &str| (String::from(p), String::from(s));
    let mut a = Appunti::new(vec![n("Idee", "# Idee\n\n![[Piano.png]] [[Piano|il piano]]\n```\n[[Piano]]\n```\n"), n("Lavoro/Piano", "Vedi [[idee]] e [[Lavoro/Piano#Due]].\n"), n("T.canvas", r#"{"nodes":[{"id":"a","type":"file","file":"Lavoro/Piano.md","x":0,"y":0,"width":90,"height":90}],"edges":[]}"#)], "2026-12-29");
    a.open(1);
    assert!(!a.rename("Idee") && !a.rename("a/../b") && !a.rename("x[y]"));
    assert!(a.rename("Archivio/Programma"));
    assert_eq!(a.notes[0].1, "# Idee\n\n![[Piano.png]] [[Programma|il piano]]\n```\n[[Piano]]\n```\n");
    assert_eq!(a.notes[1], n("Archivio/Programma", "Vedi [[idee]] e [[Archivio/Programma#Due]].\n"));
    assert!(a.notes[2].1.contains("Archivio/Programma.md"), "{}", a.notes[2].1);
    assert_eq!(a.want_move, [1]);
    // Nota nuova in una cartella: nasce lì e, lasciata, prende il nome dal titolo.
    a.filter = Filter::Folder("Archivio".into());
    a.new_note();
    a.t.type_str("Spesa: sabato");
    a.key(K_SHIFT);
    a.open(0);
    assert!(a.notes.iter().any(|x| x.0 == "Archivio/Spesa  sabato"), "{:?}", a.notes.iter().map(|x| &x.0).collect::<Vec<_>>());
}

#[test]
fn ordine_fissate_e_trova() {
    let n = |p: &str, s: &str| (String::from(p), String::from(s));
    let mut a = Appunti::new(vec![n("Alfa", "Pane e pane, PANE.\n"), n("Beta", "---\ntags: [x]\n---\nb\n"), n("Gamma", "g\n")], "2026-12-29");
    a.dated(vec![10, 30, 20]);
    assert_eq!((a.list(), a.cur), (vec![1, 2, 0], Some(1)));
    a.menu(17);
    assert_eq!(a.list(), [0, 1, 2]);
    a.menu(17);
    // Fissare e togliere lascia il file com'era, con o senza testata.
    for i in [0, 1] {
        a.open(i);
        let before = a.notes[i].1.clone();
        a.menu(15);
        assert!(a.pinned(i) && a.list()[0] == i, "{:?}", a.notes[i].1);
        a.menu(15);
        assert_eq!(a.notes[i].1, before);
    }
    a.open(0);
    a.key(K_CTRL | 'f' as u32);
    for c in "pane".chars() {
        a.key(c as u32);
    }
    let sel = |a: &Appunti| a.t.sel().map(|s| s.0.col);
    assert_eq!((a.found().len(), sel(&a)), (3, Some(0)));
    a.key(13);
    assert_eq!(sel(&a), Some(7));
    a.key(K_SHIFT | 13);
    a.key(K_SHIFT | 13);
    assert_eq!(sel(&a), Some(13));
    a.key(27);
    assert!(a.find.is_none());
    assert_eq!(a.notes[0].1, "Pane e pane, PANE.\n");
}
