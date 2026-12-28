//! I tasti di tutti i giorni in File: intervallo con Maiusc, Inizio e Fine, rinomina, eliminare per sempre.
use haiku_desk::app::AppKind;
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::Desk;

fn tasto(d: &mut Desk, k: Key, m: Mods) {
    d.event(Event::Key(k, m));
    d.tick(d.now + 100);
    d.settle();
}

#[test]
fn intervallo_rinomina_ed_elimina() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    tasto(&mut d, Key::Enter, Mods::NONE);
    let dir = d.fs.mkdir(d.fs.docs, "Prova", 0);
    let f: Vec<_> = ["a.txt", "b.txt", "c.txt"].iter().map(|n| d.fs.add(dir, n, haiku_desk::fs::Kind::Text("x".into()), 1, 0)).collect();
    d.open(AppKind::Files, Some(dir));
    d.settle();
    let (no, su) = (Mods::NONE, Mods { shift: true, ..Mods::NONE });
    // Inizio, Fine, poi Maiusc+freccia allarga e restringe.
    tasto(&mut d, Key::End, no);
    tasto(&mut d, Key::Home, no);
    tasto(&mut d, Key::End, su);
    tasto(&mut d, Key::Left, su);
    tasto(&mut d, Key::F(2), no);
    // Due scelti: rinomina multipla «a #».
    tasto(&mut d, Key::Enter, no);
    assert_eq!([&d.fs.node(f[0]).name, &d.fs.node(f[1]).name, &d.fs.node(f[2]).name], ["a 1.txt", "a 2.txt", "c.txt"]);
    // Rinomina di uno: il nome è già scelto, scrivendo si cambia e l'estensione resta.
    tasto(&mut d, Key::End, no);
    tasto(&mut d, Key::F(2), no);
    d.type_text("zeta");
    tasto(&mut d, Key::Enter, no);
    assert_eq!(d.fs.node(f[2]).name, "zeta.txt");
    // Maiusc+Canc chiede, la seconda volta elimina senza passare dal Cestino.
    tasto(&mut d, Key::Delete, su);
    assert!(d.fs.exists(f[2]), "la prima volta chiede soltanto");
    tasto(&mut d, Key::Delete, su);
    assert!(!d.fs.exists(f[2]));
    assert!(d.fs.trash_items().iter().all(|&i| i != f[2]));
}

#[test]
fn stesso_nome_si_tengono_entrambi_o_si_sostituisce() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    tasto(&mut d, Key::Enter, Mods::NONE);
    let (da, a) = (d.fs.mkdir(d.fs.docs, "Da", 0), d.fs.mkdir(d.fs.docs, "A", 0));
    let nuovo = d.fs.add(da, "n.txt", haiku_desk::fs::Kind::Text("nuovo".into()), 1, 0);
    let vecchio = d.fs.add(a, "n.txt", haiku_desk::fs::Kind::Text("vecchio".into()), 1, 0);
    let id = d.open(AppKind::Files, Some(da));
    d.zoom(id);
    d.settle();
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    tasto(&mut d, Key::Home, Mods::NONE);
    tasto(&mut d, Key::Char('c'), ctrl);
    tasto(&mut d, Key::Up, Mods { alt: true, ..Mods::NONE });
    d.type_text("A");
    tasto(&mut d, Key::Enter, Mods::NONE);
    tasto(&mut d, Key::Char('v'), ctrl);
    let copia = d.fs.lookup(a, "n 2.txt").expect("tenuti entrambi");
    assert!(d.fs.exists(nuovo) && d.fs.exists(vecchio));
    // L'immagine per la prova a occhio, se la si chiede.
    let mut buf = vec![0u32; (d.dw * d.dh) as usize];
    d.frame(&mut buf, d.dw as usize);
    if let Ok(f) = std::env::var("HAIKU_FOTO") {
        std::fs::write(f, buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect::<Vec<_>>()).unwrap();
    }
    d.drag_mouse(862, 668, 862, 668);
    d.settle();
    assert_eq!(d.fs.node(copia).name, "n.txt", "Sostituisci");
    assert!(d.fs.nel_cestino(vecchio));
    tasto(&mut d, Key::Char('z'), ctrl);
    tasto(&mut d, Key::Char('z'), ctrl);
    assert_eq!((d.fs.node(copia).name.as_str(), d.fs.node(vecchio).parent), ("n 2.txt", a));
}

#[test]
fn il_biglietto_sostituisci_se_ne_va_col_file() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    tasto(&mut d, Key::Enter, Mods::NONE);
    let dir = d.fs.mkdir(d.fs.docs, "Qui", 0);
    let altro = d.fs.mkdir(d.fs.docs, "Altro", 0);
    d.fs.add(dir, "n.txt", haiku_desk::fs::Kind::Text("a".into()), 1, 0);
    d.fs.add(altro, "n.txt", haiku_desk::fs::Kind::Text("b".into()), 1, 0);
    d.open(AppKind::Files, Some(altro));
    d.settle();
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    tasto(&mut d, Key::Home, Mods::NONE);
    tasto(&mut d, Key::Char('c'), ctrl);
    d.open(AppKind::Files, Some(dir));
    d.settle();
    tasto(&mut d, Key::Char('v'), ctrl);
    let copia = d.fs.lookup(dir, "n 2.txt").expect("tenuti entrambi");
    tasto(&mut d, Key::Delete, Mods::NONE);
    assert!(d.fs.nel_cestino(copia));
}

#[test]
fn cartelle_prima_e_mostra_nella_cartella() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    tasto(&mut d, Key::Enter, Mods::NONE);
    let dir = d.fs.mkdir(d.fs.docs, "Ordine", 0);
    let grande = d.fs.add(dir, "a.txt", haiku_desk::fs::Kind::Text("x".into()), 900, 0);
    let sotto = d.fs.mkdir(dir, "z", 0);
    d.open(AppKind::Files, Some(dir));
    d.settle();
    // Ordinando per dimensione la cartella resta prima: Inizio la sceglie, Canc la butta.
    d.menu_action(128);
    d.settle();
    tasto(&mut d, Key::Home, Mods::NONE);
    tasto(&mut d, Key::Delete, Mods::NONE);
    assert!(d.fs.nel_cestino(sotto) && !d.fs.nel_cestino(grande));
}
