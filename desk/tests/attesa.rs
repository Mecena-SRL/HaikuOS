//! Un'app isolata che non legge più i suoi tasti: dopo 2 s il puntatore sul suo foglio prende l'anello.
use haiku_desk::app::{AppKind, Cursor};
use haiku_desk::apps::iso::{set_hooks, Hooks};
use haiku_desk::Desk;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static FERMA: AtomicBool = AtomicBool::new(false);

#[test]
fn l_app_che_non_risponde_ha_l_anello() {
    set_hooks(Hooks { seq: |_| None, surf: |_, _| false, big: || true, load: |_| Err("no"), frame: |_, _, _, _| true, wants: |_| 0, key: |_, _| true, close: |_| {}, req: |_| None, answer: |_, _| {}, sorda: |_| FERMA.load(Relaxed) });
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.event(haiku_desk::input::Event::Key(haiku_desk::input::Key::Enter, haiku_desk::input::Mods::NONE));
    let id = d.open(AppKind::Calculator, None);
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    let f = d.frame_of(id).unwrap();
    let mut passa = |d: &mut Desk, ms: u32| {
        for _ in 0..ms / 50 {
            d.tick(d.now + 50);
            d.frame(&mut buf, 1280);
        }
        matches!(d.cursor, Cursor::Attesa(_))
    };
    d.pointer(f.cx(), f.cy());
    assert!(!passa(&mut d, 3000), "finché risponde c'è la freccia");
    FERMA.store(true, Relaxed);
    assert!(!passa(&mut d, 1500));
    assert!(passa(&mut d, 1000), "2 s senza leggere un tasto");
    d.pointer(4, 400);
    assert!(!passa(&mut d, 100), "fuori dal suo foglio torna la freccia");
    d.pointer(f.cx(), f.cy());
    assert!(passa(&mut d, 100));
    FERMA.store(false, Relaxed);
    assert!(!passa(&mut d, 100), "appena risponde l'anello sparisce");
}
