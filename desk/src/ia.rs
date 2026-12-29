//! L'IA locale vista dalla scrivania: il motore gira in un processo suo (`x86/kernel/src/ia.rs`, `apps/ia`);
//! qui solo la domanda (o l'immagine da leggere) e la risposta un pezzo alla volta (docs/ia-locale.md).
use alloc::{string::String, vec::Vec};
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
    /// La trascrizione di un suono (un canale, campioni al secondo): il testo arriva coi passi.
    pub ascolta: fn(&[i16], u32) -> Result<(), &'static str>,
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

pub fn ascolta(campioni: &[i16], hz: u32) -> Result<(), &'static str> {
    hooks().map_or(Err("qui l'IA non c'è"), |h| (h.ascolta)(campioni, hz))
}

/// Il suono di un file WAV a 16 bit, i canali fusi in uno, e i campioni al secondo.
pub fn wav(file: &[u8]) -> Option<(Vec<i16>, u32)> {
    let mut b = file.get(12..).filter(|_| file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WAVE"))?;
    let le = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let (mut canali, mut hz) = (0, 0);
    loop {
        let len = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
        let data = b.get(8..(8 + len).min(b.len()))?;
        if b.starts_with(b"fmt ") {
            // 1 = PCM, 0xFFFE = esteso (PCM anche lui nei file a 16 bit).
            if !matches!(le(data, 0)?, 1 | 0xFFFE) || le(data, 14)? != 16 {
                return None;
            }
            canali = le(data, 2)? as usize;
            hz = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
        } else if b.starts_with(b"data") {
            if canali == 0 || hz == 0 {
                return None;
            }
            let mono = data.chunks_exact(2 * canali).map(|f| {
                let somma: i32 = f.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).sum();
                (somma / canali as i32) as i16
            });
            return Some((mono.collect(), hz));
        }
        b = b.get(8 + len + len % 2..)?;
    }
}

pub fn passo(out: &mut String) -> Passo {
    hooks().map_or(Passo::Finito, |h| (h.passo)(out))
}

pub fn ferma() {
    if let Some(h) = hooks() {
        (h.ferma)()
    }
}
