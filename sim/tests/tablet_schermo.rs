//! Tablet: profilo orizzontale 1280x800, memoria del framebuffer, bersagli touch.

use haiku_alloc_sim::display::{check_target, Display, DisplayError, Orientation, Target, TABLET_LANDSCAPE};

#[test]
fn tablet_orizzontale_e_memoria() {
    assert_eq!(TABLET_LANDSCAPE.fb_bytes(), 1280 * 800 * 2);
    assert_eq!(Display::new(TABLET_LANDSCAPE, 2_000_000).err(), Some(DisplayError::NoMemory));
    assert!(Display::new(TABLET_LANDSCAPE, 2_100_000).is_ok());
}

#[test]
fn tablet_ruotato_diventa_verticale() {
    let mut d = Display::new(TABLET_LANDSCAPE, 2_100_000).unwrap();
    d.rotate();
    assert_eq!(d.mode().orientation, Orientation::Portrait);
    assert_eq!((d.mode().width, d.mode().height), (800, 1280));
}

#[test]
fn bersagli_sul_tablet() {
    let t = |x, y, w, h| Target { x, y, w, h };
    assert_eq!(check_target(&TABLET_LANDSCAPE, t(1232, 0, 48, 48)), Ok(()));
    assert_eq!(check_target(&TABLET_LANDSCAPE, t(1240, 0, 48, 48)), Err(DisplayError::OutOfScreen));
    assert_eq!(check_target(&TABLET_LANDSCAPE, t(0, 0, 40, 48)), Err(DisplayError::TargetTooSmall));
}
