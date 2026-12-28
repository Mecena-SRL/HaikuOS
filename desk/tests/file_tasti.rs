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
