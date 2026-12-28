//! `ia` nel Terminale, con un motore finto al posto di quello del kernel.
use haiku_desk::apps::terminal::Terminal;
use haiku_desk::ia::{set_hooks, Hooks, Passo};
use std::sync::atomic::{AtomicUsize, Ordering};

static PASSI: AtomicUsize = AtomicUsize::new(0);
static FINTO: Hooks = Hooks {
    chiedi: |_| Ok(()),
    passo: |out| match PASSI.fetch_add(1, Ordering::Relaxed) {
        0 => Passo::Carica(50),
        1 => {
            out.push_str("Roma\ne");
            Passo::Scrive
        }
        _ => {
            out.push_str(" basta.");
            Passo::Finito
        }
    },
    ferma: || {},
};

#[test]
fn la_risposta_arriva_a_pezzi() {
    set_hooks(&FINTO);
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    d.tick(1000);
    let a = d.open(haiku_desk::app::AppKind::Terminal, None);
    d.type_text("ia Qual e' la capitale d'Italia?");
    d.key(haiku_desk::input::Key::Enter, haiku_desk::input::Mods::NONE);
    for ms in 11..30 {
        d.tick(ms * 100);
    }
    // SAFETY: la finestra è un Terminale.
    let t = unsafe { &mut *(d.app_of(a).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
    let righe: Vec<&str> = t.views[0].lines.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(&righe[righe.len() - 2..], ["Roma", "e basta."], "{righe:?}");
    assert!(t.views[0].sh.ia.is_none());
}
