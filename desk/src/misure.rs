//! Le misure del sistema per il Monitor attività (docs/monitor.md): una riga per cosa, come le legge
//! `haiku_monitor::foto`. Il kernel scrive le sue righe, la scrivania quelle delle finestre. Una lettura al secondo, e
//! solo finché qualcuno la chiede: se nessuno guarda non si misura niente.
use crate::pacchetti::Chiuso;
use alloc::string::String;
use alloc::sync::Arc;

/// Quel che dà il kernel.
#[derive(Clone, Copy)]
pub struct Ganci {
    /// µs dall'accensione.
    pub ora: fn() -> u64,
    /// Le righe del sistema: core, memoria, grafica, dischi, rete, microkernel, servizi.
    pub righe: fn(&mut String),
}

#[derive(Default)]
struct Stato {
    ganci: Option<Ganci>,
    foto: Option<Arc<str>>,
    /// µs dell'ultima lettura, e se da allora qualcuno l'ha chiesta.
    presa: u64,
    chiesta: bool,
}

static STATO: Chiuso<Stato> = Chiuso::new(Stato { ganci: None, foto: None, presa: 0, chiesta: false });

/// Fra una lettura e l'altra.
const OGNI: u64 = 1_000_000;

pub fn set(g: Ganci) {
    STATO.con(|s| s.ganci = Some(g));
}

/// L'ultima lettura (la prima volta non c'è ancora: arriva al giro dopo). Chiederla tiene vive le misure.
pub fn testo() -> Option<Arc<str>> {
    STATO.con(|s| {
        s.chiesta = true;
        s.foto.clone()
    })
}

/// µs dall'accensione, per cronometrare il lavoro delle finestre; 0 senza kernel.
pub fn ora() -> u64 {
    STATO.con(|s| s.ganci).map_or(0, |g| (g.ora)())
}

/// Una lettura nuova, se è ora e se qualcuno la aspetta: `finestre` aggiunge le righe delle app.
pub fn passo(finestre: impl FnOnce(&mut String)) {
    let Some(g) = STATO.con(|s| s.ganci.filter(|_| s.chiesta)) else { return };
    let ora = (g.ora)();
    if STATO.con(|s| s.foto.is_some() && ora < s.presa + OGNI) {
        return;
    }
    let mut t = String::with_capacity(8192);
    (g.righe)(&mut t);
    finestre(&mut t);
    STATO.con(|s| (s.foto, s.presa, s.chiesta) = (Some(t.into()), ora, false));
}
