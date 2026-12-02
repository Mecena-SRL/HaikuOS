//! Input virtio (QEMU ARM64 virt): decodifica di eventi Linux in contatti di tocco.

use haiku_alloc_sim::multitouch::{Contact, Gesture, MultiTouch};
use haiku_alloc_sim::virtio_input::{
    decode, Decoder, RawEvent, ScreenMap, ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TRACKING_ID,
    ABS_X, ABS_Y, BTN_TOUCH, EV_ABS, EV_KEY, FRAME_OUT, SYN_REPORT, EV_SYN,
};

const MAP: ScreenMap = ScreenMap { width: 1000, height: 1000, max_x: 1000, max_y: 1000 };

fn ev(ty: u16, code: u16, value: i32) -> RawEvent {
    RawEvent { ty, code, value }
}

fn frame(d: &mut Decoder, evs: &[RawEvent], at: u64) -> Vec<Contact> {
    for e in evs {
        d.push(*e);
    }
    let mut out = [Contact::Up { id: 0, at: 0 }; FRAME_OUT];
    let n = d.sync(at, &mut out);
    out[..n].to_vec()
}

fn syn() -> RawEvent {
    ev(EV_SYN, SYN_REPORT, 0)
}

#[test]
fn byte_little_endian() {
    let b = [0x03, 0x00, 0x39, 0x00, 0xff, 0xff, 0xff, 0xff];
    assert_eq!(decode(&b), ev(EV_ABS, ABS_MT_TRACKING_ID, -1));
}

#[test]
fn multitocco_giu_muovi_su() {
    let mut d = Decoder::new(MAP);
    let down = frame(&mut d, &[ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_TRACKING_ID, 7), ev(EV_ABS, ABS_MT_POSITION_X, 100), ev(EV_ABS, ABS_MT_POSITION_Y, 200), syn()], 1);
    assert_eq!(down, vec![Contact::Down { id: 7, x: 100, y: 200, at: 1 }]);
    let mv = frame(&mut d, &[ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_POSITION_X, 150), syn()], 2);
    assert_eq!(mv, vec![Contact::Move { id: 7, x: 150, y: 200, at: 2 }]);
    let up = frame(&mut d, &[ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_TRACKING_ID, -1), syn()], 3);
    assert_eq!(up, vec![Contact::Up { id: 7, at: 3 }]);
}

#[test]
fn due_dita_nello_stesso_frame() {
    let mut d = Decoder::new(MAP);
    let f = frame(
        &mut d,
        &[
            ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_TRACKING_ID, 1), ev(EV_ABS, ABS_MT_POSITION_X, 100), ev(EV_ABS, ABS_MT_POSITION_Y, 400),
            ev(EV_ABS, ABS_MT_SLOT, 1), ev(EV_ABS, ABS_MT_TRACKING_ID, 2), ev(EV_ABS, ABS_MT_POSITION_X, 200), ev(EV_ABS, ABS_MT_POSITION_Y, 400),
            syn(),
        ],
        5,
    );
    assert_eq!(f.len(), 2);
}

#[test]
fn tocco_singolo_con_btn_touch() {
    let mut d = Decoder::new(MAP);
    let down = frame(&mut d, &[ev(EV_KEY, BTN_TOUCH, 1), ev(EV_ABS, ABS_X, 500), ev(EV_ABS, ABS_Y, 300), syn()], 1);
    assert_eq!(down, vec![Contact::Down { id: 0, x: 500, y: 300, at: 1 }]);
    let up = frame(&mut d, &[ev(EV_KEY, BTN_TOUCH, 0), syn()], 2);
    assert_eq!(up, vec![Contact::Up { id: 0, at: 2 }]);
}

#[test]
fn scala_del_dispositivo_sullo_schermo() {
    let mut d = Decoder::new(ScreenMap { width: 480, height: 800, max_x: 0x7fff, max_y: 0x7fff });
    let f = frame(&mut d, &[ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_TRACKING_ID, 3), ev(EV_ABS, ABS_MT_POSITION_X, 0x7fff), ev(EV_ABS, ABS_MT_POSITION_Y, 0x4000), syn()], 0);
    assert_eq!(f, vec![Contact::Down { id: 3, x: 480, y: 400, at: 0 }]);
}

#[test]
fn pizzico_dagli_eventi_grezzi_va_al_multitocco() {
    let mut d = Decoder::new(MAP);
    let mut mt = MultiTouch::new();
    let mut feed = |d: &mut Decoder, mt: &mut MultiTouch, evs: &[RawEvent], at: u64| -> Option<Gesture> {
        let mut last = None;
        for c in frame(d, evs, at) {
            last = mt.feed(c).or(last);
        }
        last
    };
    feed(&mut d, &mut mt, &[ev(EV_ABS, ABS_MT_SLOT, 0), ev(EV_ABS, ABS_MT_TRACKING_ID, 1), ev(EV_ABS, ABS_MT_POSITION_X, 100), ev(EV_ABS, ABS_MT_POSITION_Y, 400), ev(EV_ABS, ABS_MT_SLOT, 1), ev(EV_ABS, ABS_MT_TRACKING_ID, 2), ev(EV_ABS, ABS_MT_POSITION_X, 200), ev(EV_ABS, ABS_MT_POSITION_Y, 400), syn()], 0);
    let g = feed(&mut d, &mut mt, &[ev(EV_ABS, ABS_MT_SLOT, 1), ev(EV_ABS, ABS_MT_POSITION_X, 300), syn()], 10);
    match g {
        Some(Gesture::Transform { fingers: 2, scale_permille, .. }) => assert!((scale_permille - 2000).abs() <= 5, "scala {scale_permille}"),
        g => panic!("atteso pizzico, ottenuto {g:?}"),
    }
}

#[test]
fn pulsante_sinistro_di_qemu_e_tocco() {
    use haiku_alloc_sim::virtio_input::BTN_LEFT;
    let mut d = Decoder::new(MAP);
    let down = frame(&mut d, &[ev(EV_KEY, BTN_LEFT, 1), ev(EV_ABS, ABS_X, 300), ev(EV_ABS, ABS_Y, 200), syn()], 1);
    assert_eq!(down, vec![Contact::Down { id: 0, x: 300, y: 200, at: 1 }]);
}
