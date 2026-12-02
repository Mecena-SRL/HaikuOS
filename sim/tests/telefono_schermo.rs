//! Schermo del telefono: profilo verticale, memoria, rotazione, bersagli touch.

use haiku_alloc_sim::display::{check_target, Display, DisplayError, Mode, Orientation, Target, DISPLAY_MANIFEST, PHONE_PORTRAIT};
use haiku_mk::{Kind, Microkernel, Status};

fn t(x: u32, y: u32, w: u32, h: u32) -> Target {
    Target { x, y, w, h }
}

#[test]
fn profilo_verticale_e_memoria() {
    assert_eq!(PHONE_PORTRAIT.fb_bytes(), 480 * 800 * 2);
    assert_eq!(Display::new(PHONE_PORTRAIT, 700_000).err(), Some(DisplayError::NoMemory));
    assert!(Display::new(PHONE_PORTRAIT, 800_000).is_ok());
}

#[test]
fn rotazione_scambia_lati_e_torna_indietro() {
    let mut d = Display::new(PHONE_PORTRAIT, 800_000).unwrap();
    d.rotate();
    assert_eq!(d.mode(), Mode { width: 800, height: 480, orientation: Orientation::Landscape });
    assert_eq!(d.mode().fb_bytes(), PHONE_PORTRAIT.fb_bytes());
    d.rotate();
    assert_eq!(d.mode(), PHONE_PORTRAIT);
}

#[test]
fn bersagli_touch_sotto_il_minimo_o_fuori() {
    assert_eq!(check_target(&PHONE_PORTRAIT, t(0, 0, 48, 48)), Ok(()));
    assert_eq!(check_target(&PHONE_PORTRAIT, t(0, 0, 47, 48)), Err(DisplayError::TargetTooSmall));
    assert_eq!(check_target(&PHONE_PORTRAIT, t(450, 0, 48, 48)), Err(DisplayError::OutOfScreen));
    assert_eq!(check_target(&PHONE_PORTRAIT, t(0, 760, 48, 48)), Err(DisplayError::OutOfScreen));
}

#[test]
fn manifest_schermo_dipende_dalla_memoria() {
    let d = Display::new(PHONE_PORTRAIT, 800_000).unwrap();
    assert_eq!(d.manifest().kind, Kind::Gpu);
    assert_eq!(d.manifest().deps, &[Kind::Memory]);
    assert_eq!(d.status(), Status::Ready);
    assert_eq!(DISPLAY_MANIFEST.name, "display-framebuffer-generic");
}
