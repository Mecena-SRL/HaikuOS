//! Salute di un disco (SMART) detta in una frase. I dati vengono dal driver (`haiku_blk::health`);
//! qui si decide solo quanto preoccuparsi, uguale per ogni marca.

pub use haiku_blk::health::Health as Smart;
use haiku_blk::health::{W_FAILING, W_READ_ONLY, W_RELIABILITY, W_SPARE, W_TEMPERATURE};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Good,
    /// Funziona, ma conviene pensare a un disco nuovo.
    Watch,
    /// Il disco stesso annuncia il guasto.
    Bad,
}

/// Usura oltre cui avvisare: la vita dichiarata dal produttore sta finendo.
const WORN: u8 = 90;

/// Giudizio e frase (italiano, inglese).
pub fn verdict(s: &Smart) -> (Level, &'static str, &'static str) {
    let w = s.warnings;
    if w & (W_FAILING | W_RELIABILITY | W_READ_ONLY) != 0 {
        return (Level::Bad, "Il disco annuncia un guasto: copia i dati e sostituiscilo", "The disk reports it is failing: copy your data and replace it");
    }
    if w & W_SPARE != 0 {
        return (Level::Bad, "Le celle di riserva sono quasi finite: sostituisci il disco", "Spare cells are nearly used up: replace the disk");
    }
    if w & W_TEMPERATURE != 0 {
        return (Level::Watch, "Troppo caldo: controlla l'aria intorno al disco", "Too hot: check the airflow around the disk");
    }
    if !s.ok {
        return (Level::Watch, "Il disco segnala un problema", "The disk reports a problem");
    }
    if s.media_errors.is_some_and(|e| e > 0) {
        return (Level::Watch, "Ha già avuto errori di lettura: tieni una copia dei dati", "It has already had read errors: keep a copy of your data");
    }
    if s.percent_used.is_some_and(|p| p >= WORN) {
        return (Level::Watch, "Vicino alla fine della vita prevista: pensa a sostituirlo", "Close to the end of its rated life: plan a replacement");
    }
    (Level::Good, "In buona salute", "In good health")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn giudizio() {
        let ok = Smart { ok: true, temperature_c: Some(40), power_on_hours: Some(9000), percent_used: Some(12), media_errors: Some(0), warnings: 0 };
        let v = |f: &dyn Fn(&mut Smart)| {
            let mut s = ok;
            f(&mut s);
            verdict(&s).0
        };
        assert_eq!(v(&|_| {}), Level::Good);
        assert_eq!(v(&|s| s.media_errors = Some(3)), Level::Watch);
        assert_eq!(v(&|s| s.percent_used = Some(104)), Level::Watch);
        assert_eq!(v(&|s| (s.ok, s.warnings) = (false, W_TEMPERATURE)), Level::Watch);
        for w in [W_FAILING, W_RELIABILITY, W_READ_ONLY, W_SPARE, W_FAILING | W_TEMPERATURE] {
            assert_eq!(v(&|s| (s.ok, s.warnings) = (false, w)), Level::Bad);
        }
        assert_eq!(verdict(&Smart { ok: true, ..Smart::default() }).0, Level::Good);
    }
}
