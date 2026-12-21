//! Alimentazione del telefono: spegnimento schermo, sospensione, sveglia e blocco per chiamata.

use haiku_alloc_sim::phone_power::{PhonePower, PowerState, Wake, SCREEN_OFF_MS, SUSPEND_MS};

#[test]
fn inattivita_spegne_lo_schermo_poi_sospende() {
    let mut p = PhonePower::new(0);
    assert_eq!(p.tick(SCREEN_OFF_MS - 1), PowerState::Awake);
    assert_eq!(p.tick(SCREEN_OFF_MS), PowerState::ScreenOff);
    assert_eq!(p.tick(SCREEN_OFF_MS + SUSPEND_MS), PowerState::Suspended);
}

#[test]
fn un_evento_sveglia_e_riparte_il_conto() {
    let mut p = PhonePower::new(0);
    p.tick(SCREEN_OFF_MS + SUSPEND_MS);
    p.wake(100_000, Wake::Button);
    assert_eq!(p.state(), PowerState::Awake);
    assert_eq!(p.tick(100_000 + SCREEN_OFF_MS - 1), PowerState::Awake);
}

#[test]
fn chiamata_in_corso_impedisce_la_sospensione() {
    let mut p = PhonePower::new(0);
    p.take_lock();
    assert_eq!(p.tick(SCREEN_OFF_MS + SUSPEND_MS * 10), PowerState::Awake);
    p.release_lock();
    assert_eq!(p.tick(SCREEN_OFF_MS + SUSPEND_MS * 10), PowerState::Suspended);
}

#[test]
fn squillo_sveglia_il_telefono_sospeso() {
    let mut p = PhonePower::new(0);
    p.tick(SCREEN_OFF_MS + SUSPEND_MS);
    p.wake(200_000, Wake::IncomingCall);
    assert_eq!(p.state(), PowerState::Awake);
}
