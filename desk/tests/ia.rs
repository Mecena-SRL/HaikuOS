//! `ia` nel Terminale, con un motore finto al posto di quello del kernel.
use haiku_desk::apps::terminal::Terminal;
use haiku_desk::ia::{set_hooks, Hooks, Passo};
use haiku_desk::suono::{set_apri, Voce};
use std::sync::atomic::{AtomicUsize, Ordering};

static PASSI: AtomicUsize = AtomicUsize::new(0);
static SENTITI: AtomicUsize = AtomicUsize::new(0);
static FINTO: Hooks = Hooks {
    chiedi: |_| Ok(()),
    ascolta: |s, hz| {
        SENTITI.store(s.len() * 16000 / hz as usize, Ordering::Relaxed);
        Ok(())
    },
    leggi: |_, _| Ok(()),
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

/// I due test usano lo stesso motore finto: uno alla volta.
static UNO: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn la_finestra_di_chat() {
    let _uno = UNO.lock().unwrap();
    PASSI.store(0, Ordering::Relaxed);
    set_hooks(&FINTO);
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    d.tick(1000);
    let a = d.open(haiku_desk::app::AppKind::Assistente, None);
    d.type_text("Ciao");
    d.key(haiku_desk::input::Key::Enter, haiku_desk::input::Mods::NONE);
    for ms in 11..30 {
        d.tick(ms * 100);
    }
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    d.frame(&mut buf, 1280);
    if let Ok(f) = std::env::var("IA_FOTO") {
        std::fs::write(f, buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect::<Vec<_>>()).unwrap();
    }
    // SAFETY: la finestra è un Assistente.
    let t = unsafe { &*(d.app_of(a).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::assistente::Assistente) };
    assert_eq!(t.detti, [(true, "Ciao".into()), (false, "Roma\ne basta.".into())]);
}

#[test]
fn la_risposta_arriva_a_pezzi() {
    let _uno = UNO.lock().unwrap();
    PASSI.store(0, Ordering::Relaxed);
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

/// Un microfono finto: mezzo secondo a ogni giro, un secondo di voce e poi silenzio.
struct Mic(usize);

impl Voce for Mic {
    fn posto(&self) -> usize {
        0
    }
    fn scrivi(&mut self, _: &[i32]) {}
    fn ms(&mut self) -> u32 {
        0
    }
    fn vai(&mut self, _: u32) {}
    fn suona(&mut self, _: bool) {}
    fn vuota(&self) -> bool {
        true
    }
    fn raccogli(&mut self, q31: &mut Vec<i32>) -> Option<(u64, u32)> {
        q31.extend((self.0..self.0 + 8000).flat_map(|n| [if n < 16000 { 1 << 28 } else { 0 }; 2]));
        self.0 += 8000;
        Some((self.0 as u64, 0))
    }
}

#[test]
fn la_dettatura_finisce_alla_pausa() {
    let _uno = UNO.lock().unwrap();
    PASSI.store(0, Ordering::Relaxed);
    set_hooks(&FINTO);
    set_apri(|_| Some(Box::new(Mic(0))));
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    d.tick(1000);
    d.open(haiku_desk::app::AppKind::Terminal, None);
    d.type_text("ia detta");
    d.key(haiku_desk::input::Key::Enter, haiku_desk::input::Mods::NONE);
    for ms in 11..40 {
        d.tick(ms * 100);
    }
    // Un secondo di voce e due di pausa.
    assert_eq!(SENTITI.load(Ordering::Relaxed), 3 * 16000);
}
