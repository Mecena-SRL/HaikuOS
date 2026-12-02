//! Politica CPU multicore: prima più core a clock basso, poi clock più alto (solo se la coda cresce).
//! Puro, senza I/O e senza heap. Solo interi.
//!
//! - Percentuale di uso di un core = tempo occupato / finestra (`utilization_pct`). Non dipende dal
//!   clock: a clock alto lo stesso lavoro occupa meno tempo.
//! - Lavoro in cicli: `busy_us(cicli, MHz)`. Esempio: 10.000 cicli a 1000 MHz = 10 µs.
//! - Ogni core tiene il 10% di margine: sopra `CEILING_PCT` non riceve altro lavoro.
//! Valori di livelli e soglie: **da verificare** su hardware (QEMU non misura potenza).

/// Frequenze disponibili per core, in MHz, dal più basso. **da verificare** per ogni CPU.
pub const LEVELS_MHZ: [u32; 4] = [800, 1200, 2000, 3000];
/// Margine per core: un core oltre questa occupazione non riceve lavoro.
pub const CEILING_PCT: u32 = 90;
/// Coda oltre cui il clock di un core sale di un livello.
pub const QUEUE_UP: u32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Core {
    /// Lavori in attesa su questo core.
    pub queue: u32,
    /// Indice in `LEVELS_MHZ`.
    pub level: usize,
    /// Occupazione nell'ultima finestra, 0..=100.
    pub busy_pct: u32,
}

/// Occupazione = tempo occupato / finestra, in percento, tetto 100.
pub fn utilization_pct(busy_us: u32, window_us: u32) -> u32 {
    if window_us == 0 {
        return 0;
    }
    (busy_us as u64 * 100 / window_us as u64).min(100) as u32
}

/// Microsecondi per eseguire `cycles` a `mhz`. Arrotonda per eccesso.
pub fn busy_us(cycles: u32, mhz: u32) -> u32 {
    if mhz == 0 {
        return u32::MAX;
    }
    (cycles as u64).div_ceil(mhz as u64) as u32
}

/// Sceglie il core dove mettere il lavoro: il meno carico sotto il tetto. A parità, indice più basso.
/// `None` se tutti i core sono oltre il tetto.
pub fn place(cores: &[Core]) -> Option<usize> {
    cores
        .iter()
        .enumerate()
        .filter(|(_, c)| c.busy_pct < CEILING_PCT)
        .min_by_key(|(i, c)| (c.queue, c.busy_pct, *i))
        .map(|(i, _)| i)
}

/// Livello di clock del core per il prossimo intervallo.
/// Coda vuota → livello più basso. Coda oltre `QUEUE_UP` → un livello più alto. Altrimenti invariato.
pub fn next_level(c: &Core) -> usize {
    if c.queue == 0 {
        0
    } else if c.queue > QUEUE_UP && c.level + 1 < LEVELS_MHZ.len() {
        c.level + 1
    } else {
        c.level
    }
}

/// Classe di carico. Le app di sistema non salgono mai di clock oltre il loro dominio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Shell, desktop, servizi di sistema: pochi core dedicati, clock limitato.
    System,
    /// Multimedia, giochi, calcolo pesante: gruppo di core a clock di base più alto.
    Heavy,
}

/// Dominio di clock: insieme di core (bitmask) e livelli minimo e massimo consentiti.
/// Il massimo è il tetto: il carico non lo supera, neanche con coda enorme (autolimitante).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Domain {
    pub mask: u32,
    pub min: usize,
    pub max: usize,
}

/// Core 0-1 per il sistema, clock fino a 1200 MHz (livello 1).
pub const SYSTEM: Domain = Domain { mask: 0b0000_0011, min: 0, max: 1 };
/// Core 2-7 per il carico pesante, clock di base 2000 MHz (livello 2), fino a 3000 MHz.
pub const HEAVY: Domain = Domain { mask: 0b1111_1100, min: 2, max: 3 };

pub fn domain_of(c: Class) -> Domain {
    match c {
        Class::System => SYSTEM,
        Class::Heavy => HEAVY,
    }
}

/// Come `place`, ma solo tra i core del dominio. `None` se il dominio è pieno o fuori dai core.
pub fn place_in(cores: &[Core], d: &Domain) -> Option<usize> {
    cores
        .iter()
        .enumerate()
        .filter(|(i, c)| d.mask & (1 << i) != 0 && c.busy_pct < CEILING_PCT)
        .min_by_key(|(i, c)| (c.queue, c.busy_pct, *i))
        .map(|(i, _)| i)
}

/// Livello di clock dentro il dominio: coda vuota → `min`, altrimenti `next_level` limitato a [min, max].
pub fn next_level_in(c: &Core, d: &Domain) -> usize {
    if c.queue == 0 {
        return d.min;
    }
    next_level(c).clamp(d.min, d.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(queue: u32, busy_pct: u32) -> Core {
        Core { queue, level: 0, busy_pct }
    }

    #[test]
    fn occupazione_non_dipende_dal_clock() {
        // 10.000 cicli in una finestra di 10 µs: a 1 GHz il core è al 100%, a 2 GHz al 50%.
        assert_eq!(utilization_pct(busy_us(10_000, 1000), 10), 100);
        assert_eq!(utilization_pct(busy_us(10_000, 2000), 10), 50);
        assert_eq!(utilization_pct(0, 100), 0);
        assert_eq!(utilization_pct(500, 100), 100);
    }

    #[test]
    fn a_riposo_occupazione_zero() {
        assert_eq!(utilization_pct(0, 100_000), 0);
    }

    #[test]
    fn distribuisce_sul_core_meno_carico() {
        let cores = [c(3, 40), c(1, 20), c(1, 10), c(0, 50)];
        assert_eq!(place(&cores), Some(3));
    }

    #[test]
    fn salta_i_core_oltre_il_margine() {
        let cores = [c(0, 95), c(2, 30)];
        assert_eq!(place(&cores), Some(1));
        assert_eq!(place(&[c(0, 90), c(0, 91)]), None);
    }

    #[test]
    fn sale_di_clock_solo_con_coda_lunga() {
        let lento = Core { queue: QUEUE_UP, level: 0, busy_pct: 50 };
        assert_eq!(next_level(&lento), 0);
        let coda = Core { queue: QUEUE_UP + 1, level: 0, busy_pct: 80 };
        assert_eq!(next_level(&coda), 1);
        let al_massimo = Core { queue: 100, level: LEVELS_MHZ.len() - 1, busy_pct: 90 };
        assert_eq!(next_level(&al_massimo), LEVELS_MHZ.len() - 1);
    }

    #[test]
    fn coda_vuota_torna_al_livello_basso() {
        let c = Core { queue: 0, level: 3, busy_pct: 0 };
        assert_eq!(next_level(&c), 0);
    }

    #[test]
    fn sistema_resta_sui_suoi_core() {
        let cores = [c(0, 0), c(0, 0), c(0, 0), c(0, 0)];
        let i = place_in(&cores, &domain_of(Class::System)).unwrap();
        assert!(i < 2);
        // Tutti i core di sistema pieni: il lavoro di sistema non scappa sui core pesanti.
        let pieni = [c(0, 95), c(0, 95), c(0, 0), c(0, 0)];
        assert_eq!(place_in(&pieni, &domain_of(Class::System)), None);
    }

    #[test]
    fn domini_disgiunti() {
        assert_eq!(SYSTEM.mask & HEAVY.mask, 0);
        assert_eq!(SYSTEM.mask | HEAVY.mask, 0xFF);
    }

    #[test]
    fn sistema_non_sale_oltre_il_suo_tetto() {
        let coda = Core { queue: 1000, level: 0, busy_pct: 100 };
        assert_eq!(next_level_in(&coda, &SYSTEM), SYSTEM.max);
        assert_eq!(next_level_in(&coda, &SYSTEM), 1);
    }

    #[test]
    fn pesante_parte_dal_clock_di_base() {
        let vuoto = Core { queue: 0, level: 3, busy_pct: 0 };
        assert_eq!(next_level_in(&vuoto, &HEAVY), HEAVY.min);
        let poco = Core { queue: 1, level: 0, busy_pct: 30 };
        assert_eq!(next_level_in(&poco, &HEAVY), HEAVY.min);
        let coda = Core { queue: 50, level: 3, busy_pct: 99 };
        assert_eq!(next_level_in(&coda, &HEAVY), HEAVY.max);
    }
}
