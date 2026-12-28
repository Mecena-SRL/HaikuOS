//! Svuotare il Cestino non torna: il sistema chiede, e solo la conferma cancella.
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::Desk;

#[test]
fn il_cestino_chiede_prima_di_svuotarsi() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.event(Event::Key(Key::Enter, Mods::NONE));
    let f = d.fs.add(d.fs.docs, "via.txt", haiku_desk::fs::Kind::Text("x".into()), 1, 0);
    d.fs.trash_it(f).unwrap();
    d.open(haiku_desk::app::AppKind::Files, Some(d.fs.trash));
    d.settle();
    let svuota = |d: &mut Desk| {
        d.event(Event::Key(Key::Backspace, Mods { ctrl: true, shift: true, ..Mods::NONE }));
        d.tick(d.now + 100);
    };
    svuota(&mut d);
    assert!(!d.fs.trash_items().is_empty(), "la prima volta chiede soltanto");
    d.tick(d.now + 9000);
    svuota(&mut d);
    assert!(!d.fs.trash_items().is_empty(), "passati 8 s la domanda è caduta");
    svuota(&mut d);
    assert!(d.fs.trash_items().is_empty(), "confermato");
}
