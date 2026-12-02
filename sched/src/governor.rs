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
}
