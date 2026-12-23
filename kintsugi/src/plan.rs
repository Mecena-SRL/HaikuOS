//! Snapshot automatici: quando farne uno e quali tenere, diradandoli man mano che invecchiano.

use crate::enc::{R, W};
use crate::Error;
use alloc::string::String;
use alloc::vec::Vec;

/// Quanti tenerne per ogni passo di tempo (0: quel passo non si usa).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Plan {
    pub hourly: u8,
    pub daily: u8,
    pub weekly: u8,
    pub monthly: u8,
    /// Giorni in cui ogni snapshot nuovo non si può cancellare (`Pool::hold`).
    pub hold_days: u16,
}

/// Che cosa ha fatto un passo del programma.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Planned {
    Made(String),
    Dropped(String),
}

impl Plan {
    /// Durata del passo e quanti tenerne, dal più corto.
    fn rules(&self) -> impl Iterator<Item = (i64, u8)> {
        [(3600, self.hourly), (86_400, self.daily), (7 * 86_400, self.weekly), (30 * 86_400, self.monthly)].into_iter().filter(|r| r.1 > 0)
    }
    pub fn any(&self) -> bool {
        self.rules().next().is_some()
    }
    /// È ora di farne uno nuovo, se l'ultimo è di `last`.
    pub fn due(&self, last: Option<i64>, now: i64) -> bool {
        let Some((step, _)) = self.rules().next() else { return false };
        // Un orologio tornato indietro aspetta, non riempie il pool.
        last.map_or(true, |l| now.div_euclid(step) > l.div_euclid(step))
    }
    /// Quali tenere, dati i momenti in cui sono nati dal più recente: per ogni passo l'ultimo di ogni ora,
    /// giorno, settimana o mese. Quello più recente resta sempre.
    pub fn keep(&self, made: &[i64]) -> Vec<bool> {
        let mut out: Vec<bool> = (0..made.len()).map(|i| i == 0).collect();
        for (step, n) in self.rules() {
            let (mut last, mut left) = (None, n);
            for (i, t) in made.iter().enumerate() {
                let b = t.div_euclid(step);
                if left > 0 && last != Some(b) {
                    (last, left, out[i]) = (Some(b), left - 1, true);
                }
            }
        }
        out
    }

    pub(crate) fn enc(&self, w: &mut W) {
        w.u8(self.hourly).u8(self.daily).u8(self.weekly).u8(self.monthly).u16(self.hold_days);
    }
    pub(crate) fn dec(r: &mut R) -> Result<Plan, Error> {
        Ok(Plan { hourly: r.u8()?, daily: r.u8()?, weekly: r.u8()?, monthly: r.u8()?, hold_days: r.u16()? })
    }
}
