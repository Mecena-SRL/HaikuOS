//! Da sola: il motore finto vale per tutto il programma.
use haiku_desk::app::AppKind;
use haiku_desk::apps::settings::{open_pane, Pane, Settings};
use haiku_desk::input::{Key, Mods};
use haiku_desk::porte::{self, Cosa, Motore, Porta, Scelta};
use haiku_desk::Desk;
use std::sync::Mutex;

static DETTE: Mutex<[Option<Scelta>; 2]> = Mutex::new([None, None]);
static MOTORE: Motore = Motore {
    porte: || {
        let p = |scheda: &str, numero, cosa, ingresso| Porta { scheda: scheda.into(), numero, cosa, ingresso, collegata: true, usata: false };
        vec![p("HDA", 0, Cosa::Altoparlanti, false), p("HDA", 1, Cosa::Microfono, true), p("Sony", 0, Cosa::Bluetooth, false), p("Sony", 1, Cosa::Bluetooth, true)]
    },
    scegli: |i, p| DETTE.lock().unwrap()[i as usize] = p.cloned(),
};

#[test]
fn si_sceglie_da_impostazioni_suono() {
    porte::set(&MOTORE);
    haiku_desk::setup::finish();
    let mut d = Desk::new(1280, 800, 256);
    let id = d.open(AppKind::Settings, None);
    let st = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Settings) };
    open_pane(st, Pane::Sound);
    let mut premi = |d: &mut Desk, k, n| {
        for _ in 0..n {
            d.key(k, Mods::NONE);
            d.tick(d.now + 50);
            d.frame(&mut vec![0; 1280 * 800], 1280);
        }
    };
    d.tick(1000);
    d.frame(&mut vec![0; 1280 * 800], 1280);
    let dette = || DETTE.lock().unwrap().clone();
    // Le righe: volume, automatica, altoparlanti, cuffie; automatico, microfono, quello delle cuffie.
    premi(&mut d, Key::Down, 4);
    premi(&mut d, Key::Enter, 1);
    assert_eq!(dette(), [Some(("Sony".into(), 0)), None]);
    premi(&mut d, Key::Down, 3);
    premi(&mut d, Key::Enter, 1);
    assert_eq!(dette()[1], Some(("Sony".into(), 1)));
    premi(&mut d, Key::Up, 5);
    premi(&mut d, Key::Enter, 1);
    assert_eq!((dette()[0].clone(), porte::take_change().as_deref()), (None, Some("haikusuono1\n1\t1\tSony\n")));
    // Il volume è quello del computer.
    let v = d.media.volume;
    premi(&mut d, Key::Up, 1);
    premi(&mut d, Key::Left, 1);
    assert_eq!(d.media.volume, v - 100);
}
