//! L'IA locale vista dalla scrivania: il motore gira in un processo suo (`x86/kernel/src/ia.rs`, `apps/ia`);
//! qui solo la domanda (o l'immagine da leggere) e la risposta un pezzo alla volta (docs/ia-locale.md).
use crate::suono::{Cosa, Voce};
use alloc::{boxed::Box, string::String, vec::Vec};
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

/// La voce dal microfono: si raccoglie finché chi parla fa una pausa, poi si trascrive con [`ascolta`].
pub struct Dettatura {
    mic: Box<dyn Voce>,
    q31: Vec<i32>,
    pub suono: Vec<i16>,
    /// Dove finisce l'ultimo pezzo con della voce.
    voce: Option<usize>,
    visti: usize,
}

/// Campioni al secondo della dettatura (quelli che il modello vuole).
pub const HZ: usize = 16000;

impl Dettatura {
    pub fn new() -> Result<Dettatura, &'static str> {
        let mic = crate::suono::apri(Cosa::Ascolta(HZ as u32)).ok_or("Nessun microfono")?;
        Ok(Dettatura { mic, q31: Vec::new(), suono: Vec::new(), voce: None, visti: 0 })
    }

    /// Prende ciò che è entrato. Vero quando è finita: due secondi di pausa dopo la voce, dieci senza, o un minuto.
    pub fn passo(&mut self) -> Result<bool, &'static str> {
        self.q31.clear();
        self.mic.raccogli(&mut self.q31).ok_or("Il microfono non c'è più")?;
        self.suono.extend(self.q31.chunks_exact(2).map(|p| (((p[0] >> 1) + (p[1] >> 1)) >> 16) as i16));
        // ponytail: soglia fissa (3% del massimo); si adatta al rumore di fondo se nelle stanze vere non basta.
        while self.visti + HZ / 10 <= self.suono.len() {
            let fine = self.visti + HZ / 10;
            if self.suono[self.visti..fine].iter().any(|&v| v.unsigned_abs() > 1000) {
                self.voce = Some(fine);
            }
            self.visti = fine;
        }
        let n = self.suono.len();
        Ok(self.voce.map_or(n >= 10 * HZ, |v| n >= v + 2 * HZ) || n >= 60 * HZ)
    }

    /// Qualcuno ha parlato?
    pub fn sentito(&self) -> bool {
        self.voce.is_some()
    }
}

/// Il suono di un file WAV (16 bit, o μ-law a 8 bit come i vocali), i canali fusi in uno, e i campioni al secondo.
pub fn wav(file: &[u8]) -> Option<(Vec<i16>, u32)> {
    let mut b = file.get(12..).filter(|_| file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WAVE"))?;
    let le = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let (mut canali, mut hz, mut mulaw) = (0, 0, false);
    loop {
        let len = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
        let data = b.get(8..(8 + len).min(b.len()))?;
        if b.starts_with(b"fmt ") {
            // 1 = PCM, 0xFFFE = esteso (PCM anche lui nei file a 16 bit), 7 = μ-law.
            mulaw = match (le(data, 0)?, le(data, 14)?) {
                (1 | 0xFFFE, 16) => false,
                (7, 8) => true,
                _ => return None,
            };
            canali = le(data, 2)? as usize;
            hz = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
        } else if b.starts_with(b"data") {
            if canali == 0 || hz == 0 {
                return None;
            }
            let mono = data.chunks_exact(canali * if mulaw { 1 } else { 2 }).map(|f| {
                let somma: i32 = if mulaw {
                    f.iter().map(|&c| da_mulaw(c) as i32).sum()
                } else {
                    f.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).sum()
                };
                (somma / canali as i32) as i16
            });
            return Some((mono.collect(), hz));
        }
        b = b.get(8 + len + len % 2..)?;
    }
}

fn da_mulaw(c: u8) -> i16 {
    let c = !c;
    let m = (((c as i16 & 15) << 3) + 132) << ((c >> 4) & 7);
    if c & 0x80 != 0 { 132 - m } else { m - 132 }
}

pub fn passo(out: &mut String) -> Passo {
    hooks().map_or(Passo::Finito, |h| (h.passo)(out))
}

pub fn ferma() {
    if let Some(h) = hooks() {
        (h.ferma)()
    }
}
