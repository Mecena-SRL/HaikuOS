//! Tablet: alimentazione con tempi propri, sveglia da gesto multi-tocco, schermo e sospensione.

use haiku_alloc_sim::display::{Display, TABLET_LANDSCAPE};
use haiku_alloc_sim::multitouch::{Contact::*, Gesture, MultiTouch};
use haiku_alloc_sim::phone_power::{PhonePower, PowerState, Wake, TABLET_SCREEN_OFF_MS, TABLET_SUSPEND_MS};

#[test]
fn tablet_usa_tempi_propri() {
    let mut p = PhonePower::with_timeouts(0, TABLET_SCREEN_OFF_MS, TABLET_SUSPEND_MS);
    assert_eq!(p.tick(TABLET_SCREEN_OFF_MS - 1), PowerState::Awake);
    assert_eq!(p.tick(TABLET_SCREEN_OFF_MS), PowerState::ScreenOff);
    assert_eq!(p.tick(TABLET_SCREEN_OFF_MS + TABLET_SUSPEND_MS), PowerState::Suspended);
}

#[test]
fn gesto_a_due_dita_sveglia_il_tablet() {
    let mut p = PhonePower::with_timeouts(0, TABLET_SCREEN_OFF_MS, TABLET_SUSPEND_MS);
    p.tick(TABLET_SCREEN_OFF_MS + TABLET_SUSPEND_MS);
    assert_eq!(p.state(), PowerState::Suspended);

    // Un pizzico sullo schermo del tablet: il gesto sveglia il dispositivo.
    let mut mt = MultiTouch::new();
    mt.feed(Down { id: 1, x: 400, y: 300, at: 0 });
    mt.feed(Down { id: 2, x: 600, y: 300, at: 0 });
    let g = mt.feed(Move { id: 2, x: 700, y: 300, at: 10 });
    assert!(matches!(g, Some(Gesture::Transform { fingers: 2, .. })));
    p.wake(10, Wake::Touch);
    assert_eq!(p.state(), PowerState::Awake);
}

#[test]
fn schermo_del_tablet_dentro_il_budget_di_memoria() {
    assert!(Display::new(TABLET_LANDSCAPE, 2_100_000).is_ok());
}
