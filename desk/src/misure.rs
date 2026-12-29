//! Le misure del sistema per il Monitor attività (docs/monitor.md): una riga per cosa, come le legge
//! `haiku_monitor::foto`. Il kernel scrive le sue righe, la scrivania quelle delle finestre. Una lettura al secondo, e
//! solo finché qualcuno la chiede. I conti del tempo invece sono sempre aperti: ogni finestra ha il suo, e chi lavora
//! per lei lo dice con `conto`.
use crate::pacchetti::Chiuso;
use alloc::string::String;
use alloc::sync::Arc;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};
pub use haiku_monitor::foto::{luogo, riga, Tipo, LUOGHI, LUOGO, MANCA, RICHIESTE, SISTEMA};

/// Di chi è un conto: 0 il sistema, poi i posti delle app isolate nel kernel, da `PRIMO` a `FINE` le finestre.
pub const PRIMO: u8 = 12;
pub const FINE: u8 = 64;
/// Chi c'è già.
pub const STESSO: u8 = u8::MAX;

/// Quel che dà il kernel.
pub struct Ganci {
    /// Le righe del sistema: core, memoria, grafica, dischi, rete, kernel, microkernel, servizi.
    pub righe: fn(&mut String),
    /// Apre il conto di `chi` in un luogo e dà quello di prima, che `rendi` riapre.
    pub apri: fn(u8, usize) -> u16,
    pub rendi: fn(u16),
    /// Di chi è il conto aperto adesso.
    pub chi: fn() -> u8,
    /// µs di ogni luogo, poi le volte; dà i µs di scheda grafica.
    pub tempi: fn(u8, &mut [u64; 2 * LUOGHI]) -> u64,
    /// Il conto passa a qualcun altro.
    pub azzera: fn(u8),
    /// Un'app isolata, dal suo numero di programma.
    pub isolata: fn(u8) -> Option<Isolata>,
    /// Scrive anche fuori dal computer: le prove in emulatore leggono di lì (`monitor -s`).
    pub seriale: fn(&str),
}

pub struct Isolata {
    /// Il suo posto nel kernel: anche lì ha un conto.
    pub posto: u8,
    pub kb: u64,
    pub fili: u64,
    /// Che cosa ha chiesto al sistema (`RICHIESTE`), e le quote che ha: fili, % di grafica, KB, KB di scheda grafica.
    pub chiede: [u64; RICHIESTE.len()],
    pub quote: [u64; 4],
}

static GANCI: AtomicPtr<Ganci> = AtomicPtr::new(null_mut());

pub fn set(g: &'static Ganci) {
    GANCI.store(g as *const Ganci as *mut Ganci, Relaxed);
}

pub fn ganci() -> Option<&'static Ganci> {
    // SAFETY: arriva solo da `set`, con un riferimento `'static`.
    unsafe { GANCI.load(Relaxed).as_ref() }
}

/// Finché vive, il lavoro va sul conto di `chi` in un luogo (`luogo::…`).
#[must_use]
pub struct Conto(Option<(&'static Ganci, u16)>);

pub fn conto(chi: u8, luogo: usize) -> Conto {
    Conto(ganci().map(|g| (g, (g.apri)(chi, luogo))))
}

/// Per chi si sta lavorando.
pub fn chi() -> u8 {
    ganci().map_or(0, |g| (g.chi)())
}

/// Il conto di chi c'è già, in un altro luogo.
pub fn qui(luogo: usize) -> Conto {
    conto(STESSO, luogo)
}

impl Drop for Conto {
    fn drop(&mut self) {
        if let Some((g, prima)) = self.0 {
            (g.rendi)(prima);
        }
    }
}

/// Il conto di una finestra, finché c'è. Oltre `FINE` finestre, il lavoro va al sistema (0).
pub struct Posto(pub u8);

static POSTI: AtomicU64 = AtomicU64::new((1 << PRIMO) - 1);

impl Posto {
    pub fn nuovo() -> Posto {
        let p = POSTI.load(Relaxed).trailing_ones() as u8;
        if p >= FINE {
            return Posto(0);
        }
        POSTI.fetch_or(1 << p, Relaxed);
        if let Some(g) = ganci() {
            (g.azzera)(p);
        }
        Posto(p)
    }
}

impl Drop for Posto {
    fn drop(&mut self) {
        if self.0 != 0 {
            POSTI.fetch_and(!(1 << self.0), Relaxed);
        }
    }
}

#[derive(Default)]
struct Stato {
    foto: Option<Arc<str>>,
    /// Quando (ms), e se da allora qualcuno l'ha chiesta.
    presa: u64,
    chiesta: bool,
}

static STATO: Chiuso<Stato> = Chiuso::new(Stato { foto: None, presa: 0, chiesta: false });

/// L'ultima lettura (la prima volta non c'è ancora: arriva al giro dopo). Chiederla tiene vive le misure.
pub fn testo() -> Option<Arc<str>> {
    STATO.con(|s| {
        s.chiesta = true;
        s.foto.clone()
    })
}

/// Una lettura nuova, se è passato un secondo e qualcuno la aspetta: `finestre` aggiunge le righe delle app.
pub fn passo(ora: u64, finestre: impl FnOnce(&Ganci, &mut String)) {
    let Some(g) = ganci().filter(|_| STATO.con(|s| s.chiesta && (s.foto.is_none() || ora >= s.presa + 1000))) else { return };
    let mut t = String::with_capacity(16 << 10);
    (g.righe)(&mut t);
    finestre(g, &mut t);
    STATO.con(|s| (s.foto, s.presa, s.chiesta) = (Some(t.into()), ora, false));
}
