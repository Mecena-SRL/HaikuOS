//! Fusione delle reti: più schede (cavo, due Wi-Fi, modem, tunnel) viste dal sistema come una rete
//! sola. Ogni scheda è un microkernel hardware; questo è il pezzo del monolite che decide, per ogni
//! nuova connessione, su quale scheda farla uscire. Sans-io: il kernel passa misure e ore.
//!
//! Regole:
//! - **Per flusso, non per pacchetto.** Una connessione resta sulla scheda scelta all'apertura
//!   (riordino e indirizzo sorgente non cambiano). La banda si somma sulle connessioni: un browser,
//!   un download a pezzi (richieste Range) e un aggiornamento usano tutte le schede insieme.
//!   Una sola connessione TCP non supera la sua scheda: per quello serve un server nostro
//!   all'altro capo (tunnel di aggregazione), vedi docs/rete-fusione.md.
//! - **Classe del traffico.** Interattivo (chiamate, giochi, DNS, SSH) va sulla scheda con meno
//!   ritardo; massa (download, aggiornamenti, copie) sulla capacità libera e mai su una scheda a
//!   consumo se c'è altro; normale in proporzione alla capacità.
//! - **Preferenze per app.** Un'app o un servizio può chiedere un tipo di scheda (es. «solo cavo»,
//!   «evita il modem»), o un tunnel; le preferenze vengono dalle Impostazioni.
//! - **Salute.** Una scheda non sana non riceve flussi nuovi; quando torna, li riceve di nuovo.

/// Tipo di scheda, come lo mostrano le Impostazioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    Cable,
    Wifi,
    Cellular,
    Usb,
    /// Tunnel (WireGuard, rete HaikuNet): pacchetti IP nudi.
    Tunnel,
}

/// Classe di una connessione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Interactive,
    Normal,
    Bulk,
}

/// Preferenza di un'app o servizio. I tunnel portano a reti precise, non a internet: si usano solo
/// con `Only(Tunnel)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefer {
    Any,
    /// Solo schede di questo tipo (se nessuna è sana: nessuna rete).
    Only(Medium),
    /// Evita questo tipo se c'è un'altra scheda sana.
    Avoid(Medium),
    /// Evita modem e USB (può essere un telefono che divide la sua rete) se c'è un'altra scheda sana.
    NoModem,
}

/// Stato di una scheda, aggiornato dal kernel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub medium: Medium,
    /// Ha un indirizzo e un gateway (o è un tunnel acceso).
    pub up: bool,
    /// Il gateway risponde (sonda ARP recente).
    pub healthy: bool,
    /// A consumo (traffico del cellulare, hotspot del telefono).
    pub metered: bool,
    /// Ritardo misurato verso il gateway (ms), 0 = non ancora misurato.
    pub rtt_ms: u32,
    /// Capacità stimata (byte/s): la più alta velocità vista, che decade piano. 0 = non nota.
    pub cap_bps: u64,
    /// Byte/s nell'ultimo intervallo.
    pub rate_bps: u64,
    /// Flussi aperti ora su questa scheda.
    pub flows: u32,
    /// Byte visti dall'ultima misura (entrata + uscita).
    pending: u64,
}

impl Link {
    pub const fn new(medium: Medium) -> Self {
        Link { medium, up: false, healthy: false, metered: false, rtt_ms: 0, cap_bps: 0, rate_bps: 0, flows: 0, pending: 0 }
    }
}

/// Capacità presunta di una scheda non ancora misurata (byte/s), per tipo.
fn guess(m: Medium) -> u64 {
    match m {
        Medium::Cable => 100_000_000 / 8,
        Medium::Wifi => 50_000_000 / 8,
        Medium::Usb => 50_000_000 / 8,
        Medium::Cellular => 10_000_000 / 8,
        Medium::Tunnel => 20_000_000 / 8,
    }
}

/// Ritardo presunto (ms) di una scheda non ancora misurata.
fn guess_rtt(m: Medium) -> u32 {
    match m {
        Medium::Cable => 1,
        Medium::Wifi | Medium::Usb => 4,
        Medium::Tunnel => 20,
        Medium::Cellular => 40,
    }
}

pub const MAX_LINKS: usize = 8;

/// Il pezzo di fusione: schede note, misure, scelta per flusso.
pub struct Fuse {
    links: [Option<Link>; MAX_LINKS],
    last_ms: i64,
}

impl Default for Fuse {
    fn default() -> Self {
        Self::new()
    }
}

impl Fuse {
    pub const fn new() -> Self {
        Fuse { links: [None; MAX_LINKS], last_ms: 0 }
    }

    /// Registra la scheda `i` (indice del registro delle schede del kernel).
    pub fn add(&mut self, i: usize, medium: Medium) {
        if i < MAX_LINKS {
            self.links[i] = Some(Link::new(medium));
        }
    }

    pub fn link(&self, i: usize) -> Option<&Link> {
        self.links.get(i)?.as_ref()
    }
    pub fn link_mut(&mut self, i: usize) -> Option<&mut Link> {
        self.links.get_mut(i)?.as_mut()
    }

    /// Byte passati dalla scheda (da chiamare a ogni frame o a gruppi).
    pub fn bytes(&mut self, i: usize, n: usize) {
        if let Some(l) = self.link_mut(i) {
            l.pending += n as u64;
        }
    }

    /// Chiude il periodo di misura: velocità, capacità (massimo visto, decade del 1% a periodo).
    pub fn tick(&mut self, now_ms: i64) {
        let dt = now_ms - self.last_ms;
        if dt < 250 {
            return;
        }
        self.last_ms = now_ms;
        for l in self.links.iter_mut().flatten() {
            l.rate_bps = l.pending * 1000 / dt as u64;
            l.pending = 0;
            l.cap_bps = (l.cap_bps - l.cap_bps / 100).max(l.rate_bps);
        }
    }

    /// Capacità usata per scegliere: la presunta per tipo, alzata da quello che si è misurato.
    /// Una scheda senza traffico non è lenta: la misura può solo alzare la stima.
    pub fn capacity(&self, i: usize) -> u64 {
        self.link(i).map_or(0, |l| l.cap_bps.max(guess(l.medium)))
    }

    fn rtt(l: &Link) -> u32 {
        if l.rtt_ms > 0 {
            l.rtt_ms
        } else {
            guess_rtt(l.medium)
        }
    }

    /// Schede che possono ricevere un flusso nuovo, con la preferenza applicata.
    fn usable(&self, prefer: Prefer) -> impl Iterator<Item = (usize, &Link)> + '_ {
        let ok = |l: &Link| l.up && l.healthy;
        let shunned = move |m: Medium| match prefer {
            Prefer::Avoid(a) => m == a,
            Prefer::NoModem => matches!(m, Medium::Cellular | Medium::Usb),
            _ => false,
        };
        // «Evita» cede se di sano non c'è altro.
        let other = self.links.iter().flatten().any(|l| ok(l) && l.medium != Medium::Tunnel && !shunned(l.medium));
        self.links.iter().enumerate().filter_map(move |(i, l)| {
            let l = l.as_ref()?;
            let pass = ok(l)
                && match prefer {
                    Prefer::Only(m) => l.medium == m,
                    _ => l.medium != Medium::Tunnel && !(other && shunned(l.medium)),
                };
            pass.then_some((i, l))
        })
    }

    /// Scheda per una connessione nuova. `None` se nessuna è sana: allora il kernel prova la
    /// prima con un indirizzo (come prima della fusione).
    pub fn pick(&self, class: Class, prefer: Prefer) -> Option<usize> {
        // Massa: fuori dalle schede a consumo se ce n'è un'altra.
        let unmetered = self.usable(prefer).any(|(_, l)| !l.metered);
        let cands = || self.usable(prefer).filter(move |(_, l)| class != Class::Bulk || !unmetered || !l.metered);
        match class {
            // Meno ritardo; a parità (entro 2 ms), meno carica.
            Class::Interactive => cands().min_by_key(|&(i, l)| (Self::rtt(l) / 2, l.flows as u64 * 1_000_000_000 / self.capacity(i).max(1))).map(|(i, _)| i),
            // Più capacità libera per flusso.
            Class::Bulk => cands().max_by_key(|&(i, l)| self.capacity(i).saturating_sub(l.rate_bps) / (l.flows as u64 + 1)).map(|(i, _)| i),
            // In proporzione alla capacità: la scheda con meno flussi per byte/s.
            Class::Normal => cands().min_by_key(|&(i, l)| (l.flows as u64 + 1) * 1_000_000_000 / self.capacity(i).max(1)).map(|(i, _)| i),
        }
    }

    /// Un flusso si apre o si chiude sulla scheda `i`.
    pub fn open(&mut self, i: usize) {
        if let Some(l) = self.link_mut(i) {
            l.flows += 1;
        }
    }
    pub fn close(&mut self, i: usize) {
        if let Some(l) = self.link_mut(i) {
            l.flows = l.flows.saturating_sub(1);
        }
    }

    /// Riepilogo della rete unica: schede sane e capacità totale stimata (byte/s).
    pub fn total(&self) -> (usize, u64) {
        let mut n = 0;
        let mut cap = 0;
        for (i, l) in self.links.iter().enumerate() {
            if l.is_some_and(|l| l.up && l.healthy) {
                n += 1;
                cap += self.capacity(i);
            }
        }
        (n, cap)
    }
}
