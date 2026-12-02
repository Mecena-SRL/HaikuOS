//! Tocco del telefono: tocco, pressione lunga, scorrimento, bersagli.

use haiku_alloc_sim::touch::{hit, Contact::*, Gesture, Touch};

#[test]
fn tocco_breve_e_fermo() {
    let mut t = Touch::new();
    assert_eq!(t.feed(Down { x: 100, y: 200, at: 0 }), None);
    assert_eq!(t.feed(Up { at: 120 }), Some(Gesture::Tap { x: 100, y: 200 }));
}

#[test]
fn spostamento_sopra_soglia_e_scorrimento() {
    let mut t = Touch::new();
    t.feed(Down { x: 100, y: 200, at: 0 });
    assert_eq!(t.feed(Move { x: 104, y: 200, at: 10 }), None); // sotto soglia: resta tocco
    t.feed(Move { x: 60, y: 150, at: 20 });
    assert_eq!(t.feed(Up { at: 30 }), Some(Gesture::Swipe { dx: -40, dy: -50 }));
}

#[test]
fn pressione_lunga_una_sola_volta_e_niente_tap_dopo() {
    let mut t = Touch::new();
    t.feed(Down { x: 10, y: 10, at: 0 });
    assert_eq!(t.tick(300), None);
    assert_eq!(t.tick(500), Some(Gesture::LongPress { x: 10, y: 10 }));
    assert_eq!(t.tick(900), None);
    assert_eq!(t.feed(Up { at: 950 }), None);
}

#[test]
fn eventi_fuori_ordine_ignorati() {
    let mut t = Touch::new();
    assert_eq!(t.feed(Move { x: 1, y: 1, at: 0 }), None);
    assert_eq!(t.feed(Up { at: 5 }), None);
    assert_eq!(t.tick(1000), None);
}

#[test]
fn bersaglio_di_48_px() {
    assert!(hit(47, 47, 0, 0, 48, 48));
    assert!(!hit(48, 0, 0, 0, 48, 48));
}
