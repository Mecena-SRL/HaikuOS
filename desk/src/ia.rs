//! L'IA locale vista dalla scrivania: il motore gira in un processo suo (`x86/kernel/src/ia.rs`, `apps/ia`);
//! qui solo la domanda (o l'immagine da leggere) e la risposta un pezzo alla volta (docs/ia-locale.md).
use alloc::string::String;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

pub enum Passo {
    /// Sta aprendo il modello: percentuale.
    Carica(u64),
    /// Sta rispondendo.
    Scrive,
    Finito,
    Errore(&'static str),
}

pub struct Hooks {
    pub chiedi: fn(&str) -> Result<(), &'static str>,
    /// Il testo di un'immagine (0xAARRGGBB, larghezza): le righe arrivano coi passi, come una risposta.
    pub leggi: fn(&[u32], usize) -> Result<(), &'static str>,
    /// Un passo breve; aggiunge a `out` il pezzo di risposta.
    pub passo: fn(&mut String) -> Passo,
    pub ferma: fn(),
}

static HOOKS: AtomicPtr<Hooks> = AtomicPtr::new(null_mut());

pub fn set_hooks(h: &'static Hooks) {
    HOOKS.store(h as *const Hooks as *mut Hooks, Ordering::Relaxed);
}

fn hooks() -> Option<&'static Hooks> {
    // SAFETY: arriva solo da `set_hooks`, con un riferimento `'static`.
    unsafe { HOOKS.load(Ordering::Relaxed).as_ref() }
}

pub fn chiedi(domanda: &str) -> Result<(), &'static str> {
    hooks().map_or(Err("qui l'IA non c'è"), |h| (h.chiedi)(domanda))
}

pub fn leggi(px: &[u32], larga: usize) -> Result<(), &'static str> {
    hooks().map_or(Err("qui l'IA non c'è"), |h| (h.leggi)(px, larga))
}

pub fn passo(out: &mut String) -> Passo {
    hooks().map_or(Passo::Finito, |h| (h.passo)(out))
}

pub fn ferma() {
    if let Some(h) = hooks() {
        (h.ferma)()
    }
}
