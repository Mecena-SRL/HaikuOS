//! Politica CPU multicore: prima più core a clock basso, poi clock più alto (solo se la coda cresce).
//! Puro, senza I/O e senza heap. Solo interi.
//!
//! - Percentuale di uso di un core = tempo occupato / finestra (`utilization_pct`). Non dipende dal
//!   clock: a clock alto lo stesso lavoro occupa meno tempo.
//! - Lavoro in cicli: `busy_us(cicli, MHz)`. Esempio: 10.000 cicli a 1000 MHz = 10 µs.
//! - Ogni core tiene il 10% di margine: sopra `CEILING_PCT` non riceve altro lavoro.
//! Valori di livelli e soglie: **da verificare** su hardware (QEMU non misura potenza).

use crate::cores::{first, Mask, MASK_BITS};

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
    pub mask: Mask,
    pub min: usize,
    pub max: usize,
}

/// Divisione dei core tra i due domini, in base al numero di core online.
/// Il sistema prende circa un quarto dei core (da 1 a `SYSTEM_MAX`); il pesante il resto.
/// Con 1 solo core i due domini condividono il core 0. Con 0 core, nessun dominio.
pub fn split(online: usize) -> (Domain, Domain) {
    let n = online.min(MASK_BITS);
    let all = first(n);
    match n {
        0 => (Domain { mask: 0, ..SYSTEM_LIMITS }, Domain { mask: 0, ..HEAVY_LIMITS }),
        1 => (Domain { mask: 1, ..SYSTEM_LIMITS }, Domain { mask: 1, ..HEAVY_LIMITS }),
        _ => {
            let sys = first((n / 4).clamp(1, SYSTEM_MAX));
            (Domain { mask: sys, ..SYSTEM_LIMITS }, Domain { mask: all & !sys, ..HEAVY_LIMITS })
        }
    }
}

/// Core di sistema al massimo: rete e servizi del kernel non ne riempiono di più, anche su un server.
pub const SYSTEM_MAX: usize = 4;

/// Limiti di clock del dominio di sistema: non sale oltre il livello 1 (1200 MHz).
const SYSTEM_LIMITS: Domain = Domain { mask: 0, min: 0, max: 1 };
/// Limiti di clock del dominio pesante: base livello 2 (2000 MHz), fino al livello 3.
const HEAVY_LIMITS: Domain = Domain { mask: 0, min: 2, max: 3 };

pub fn domain_of(c: Class, online: usize) -> Domain {
    let (sys, heavy) = split(online);
    match c {
        Class::System => sys,
        Class::Heavy => heavy,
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
        assert_eq!(place(&[c(0, 95), c(2, 30)]), Some(1));
        assert_eq!(place(&[c(0, 90), c(0, 91)]), None);
    }

    #[test]
    fn sale_di_clock_solo_con_coda_lunga() {
        let lento = Core { queue: QUEUE_UP, level: 0, busy_pct: 50 };
        assert_eq!(next_level(&lento), 0);
        let coda = Core { queue: QUEUE_UP + 1, level: 0, busy_pct: 80 };
        assert_eq!(next_level(&coda), 1);
        let max = Core { queue: 100, level: LEVELS_MHZ.len() - 1, busy_pct: 90 };
        assert_eq!(next_level(&max), LEVELS_MHZ.len() - 1);
    }

    #[test]
    fn coda_vuota_torna_al_livello_basso() {
        assert_eq!(next_level(&Core { queue: 0, level: 3, busy_pct: 0 }), 0);
    }

    #[test]
    fn divisione_proporzionale_ai_core() {
        let (s8, h8) = split(8);
        assert_eq!(s8.mask, 0b11);
        assert_eq!(h8.mask, 0b1111_1100);
        let (s4, h4) = split(4);
        assert_eq!(s4.mask, 0b1);
        assert_eq!(h4.mask, 0b1110);
    }

    #[test]
    fn due_core_non_restano_senza_pesante() {
        let (s, h) = split(2);
        assert_eq!(s.mask, 0b01);
        assert_eq!(h.mask, 0b10);
        assert_eq!(place_in(&[c(0, 0), c(0, 0)], &h), Some(1));
    }

    #[test]
    fn un_core_condivide_i_domini() {
        let (s, h) = split(1);
        assert_eq!(s.mask, 1);
        assert_eq!(h.mask, 1);
        assert_eq!(split(0).0.mask, 0);
    }

    #[test]
    fn domini_disgiunti_con_piu_core() {
        for n in 2..=MASK_BITS {
            let (s, h) = split(n);
            assert_eq!(s.mask & h.mask, 0, "n={n}");
            assert_eq!(s.mask | h.mask, first(n), "n={n}");
            assert!((1..=SYSTEM_MAX as u32).contains(&s.mask.count_ones()), "n={n}");
        }
    }

    #[test]
    fn sistema_non_sale_oltre_il_suo_tetto() {
        let coda = Core { queue: 1000, level: 0, busy_pct: 100 };
        assert_eq!(next_level_in(&coda, &domain_of(Class::System, 8)), 1);
    }

    #[test]
    fn pesante_parte_dal_clock_di_base() {
        let h = domain_of(Class::Heavy, 8);
        assert_eq!(next_level_in(&Core { queue: 0, level: 3, busy_pct: 0 }, &h), 2);
        assert_eq!(next_level_in(&Core { queue: 1, level: 0, busy_pct: 30 }, &h), 2);
        assert_eq!(next_level_in(&Core { queue: 50, level: 3, busy_pct: 99 }, &h), 3);
    }
}
