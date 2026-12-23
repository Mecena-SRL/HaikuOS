//! Da sola: la radio finta vale per tutto il programma, e ogni scrivania ne prende i tasti.
use haiku_desk::app::AppKind;
use haiku_desk::bluetooth::{self, Radio, Tasto};
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;
use std::sync::Mutex;

static TASTI: Mutex<Vec<Tasto>> = Mutex::new(vec![]);
static RADIO: Radio = Radio {
    stato: || None,
    accendi: |_| {},
    cerca: || {},
    abbina: |_| {},
    rispondi: |_| {},
    dimentica: |_| {},
    collega: |_, _| {},
    carica: |_, _| false,
    tasto: || TASTI.lock().unwrap().pop(),
    chiavi: || vec![],
    cambiate: || false,
    ricorda: |_| {},
};

#[test]
fn i_tasti_delle_cuffie_comandano_chi_suona() {
    bluetooth::set(&RADIO);
    let mut d = Desk::new(1280, 800, 256);
    let mut preme = |d: &mut Desk, t| {
        TASTI.lock().unwrap().push(t);
        d.tick(d.now + 50);
        d.tick(d.now + 50);
    };
    d.tick(1000);
    d.open(AppKind::Music, None);
    d.key(Key::Char(' '), Mods::NONE);
    d.tick(100);
    d.frame(&mut vec![0; 1280 * 800], 1280);
    assert!(d.media.playing);
    let primo = d.media.track;
    preme(&mut d, Tasto::Avanti);
    assert!(d.media.playing && d.media.track != primo, "Avanti cambia brano");
    preme(&mut d, Tasto::Suona);
    assert!(!d.media.playing, "Suona fa anche pausa");
    preme(&mut d, Tasto::Ferma);
    assert!(!d.media.playing, "Ferma non fa ripartire");
    preme(&mut d, Tasto::Volume(300));
    preme(&mut d, Tasto::Muto);
    assert_eq!(d.media.volume, 0);
    preme(&mut d, Tasto::Muto);
    assert_eq!(d.media.volume, 300, "il volume è quello delle cuffie");
}
