//! Multi-tocco: pizzico, rotazione, scorrimento a più dita, dita con id, tocco e pressione lunga.

use haiku_alloc_sim::multitouch::{Contact::*, Gesture, MultiTouch};

fn close(a: i32, b: i32, tol: i32) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn tocco_singolo_e_pressione_lunga() {
    let mut m = MultiTouch::new();
    assert_eq!(m.feed(Down { id: 1, x: 10, y: 10, at: 0 }), None);
    assert_eq!(m.tick(600), Some(Gesture::LongPress { x: 10, y: 10 }));
    assert_eq!(m.feed(Up { id: 1, at: 700 }), None);
    let mut m = MultiTouch::new();
    m.feed(Down { id: 1, x: 10, y: 10, at: 0 });
    assert_eq!(m.feed(Up { id: 1, at: 50 }), Some(Gesture::Tap { x: 10, y: 10 }));
}

#[test]
fn pizzico_allarga_le_dita() {
    let mut m = MultiTouch::new();
    m.feed(Down { id: 1, x: 100, y: 400, at: 0 });
    m.feed(Down { id: 2, x: 200, y: 400, at: 0 });
    match m.feed(Move { id: 2, x: 300, y: 400, at: 10 }) {
        Some(Gesture::Transform { fingers, scale_permille, .. }) => {
            assert_eq!(fingers, 2);
            assert!(close(scale_permille, 2000, 5), "scala {scale_permille}");
        }
        g => panic!("atteso Transform, ottenuto {g:?}"),
    }
}

#[test]
fn rotazione_a_due_dita_di_novanta_gradi() {
    let mut m = MultiTouch::new();
    m.feed(Down { id: 1, x: 0, y: 0, at: 0 });
    m.feed(Down { id: 2, x: 100, y: 0, at: 0 });
    match m.feed(Move { id: 2, x: 0, y: 100, at: 10 }) {
        Some(Gesture::Transform { rotation_mdeg, .. }) => {
            assert!(close(rotation_mdeg, 90_000, 1_000), "rotazione {rotation_mdeg}");
        }
        g => panic!("atteso Transform, ottenuto {g:?}"),
    }
}

#[test]
fn scorrimento_a_tre_dita_alla_fine() {
    let mut m = MultiTouch::new();
    m.feed(Down { id: 1, x: 0, y: 0, at: 0 });
    m.feed(Down { id: 2, x: 100, y: 0, at: 0 });
    m.feed(Down { id: 3, x: 50, y: 50, at: 0 });
    m.feed(Move { id: 1, x: 50, y: 0, at: 5 });
    m.feed(Move { id: 2, x: 150, y: 0, at: 5 });
    m.feed(Move { id: 3, x: 100, y: 0, at: 5 });
    assert_eq!(m.feed(Up { id: 1, at: 20 }), None);
    assert_eq!(m.feed(Up { id: 2, at: 21 }), None);
    match m.feed(Up { id: 3, at: 22 }) {
        Some(Gesture::Swipe { fingers, dx, dy }) => {
            assert_eq!(fingers, 3);
            assert!(close(dx, 50, 2), "dx {dx}");
            assert!(close(dy, 0, 2), "dy {dy}");
        }
        g => panic!("atteso Swipe, ottenuto {g:?}"),
    }
}

#[test]
fn togliere_un_dito_non_genera_un_tocco_fantasma() {
    let mut m = MultiTouch::new();
    m.feed(Down { id: 1, x: 0, y: 0, at: 0 });
    m.feed(Down { id: 2, x: 100, y: 0, at: 0 });
    assert_eq!(m.feed(Up { id: 2, at: 10 }), None);
    assert_eq!(m.feed(Up { id: 1, at: 20 }), None);
}

#[test]
fn id_sconosciuti_e_fuori_ordine_ignorati() {
    let mut m = MultiTouch::new();
    assert_eq!(m.feed(Move { id: 9, x: 1, y: 1, at: 0 }), None);
    assert_eq!(m.feed(Up { id: 9, at: 5 }), None);
    assert_eq!(m.tick(1000), None);
}
