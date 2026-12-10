//! Orologio da scacchi: tempo base più incremento (Fischer). Tempo in millisecondi forniti dal chiamante.

use crate::types::Color;

/// Cadenze proposte: (base ms, incremento ms, nome). La prima è "senza orologio".
pub const TIME_CONTROLS: [(u64, u64, &str); 6] = [
    (0, 0, "senza orologio"),
    (60_000, 1_000, "1+1"),
    (180_000, 2_000, "3+2"),
    (300_000, 3_000, "5+3"),
    (600_000, 5_000, "10+5"),
    (1_800_000, 0, "30+0"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub base: u64,
    pub inc: u64,
    /// Tempo rimasto per bianco e nero (può scendere sotto zero: bandierina).
    pub left: [i64; 2],
    /// Chi sta consumando tempo; `None` = fermo (prima mossa del bianco o partita finita).
    pub running: Option<Color>,
    last: u64,
}

impl Clock {
    pub fn new(tc: usize) -> Clock {
        let (base, inc, _) = TIME_CONTROLS[tc.min(TIME_CONTROLS.len() - 1)];
        Clock { base, inc, left: [base as i64; 2], running: None, last: 0 }
    }

    pub fn enabled(&self) -> bool {
        self.base > 0
    }

    /// Aggiorna il tempo di chi muove. Ritorna il colore la cui bandierina è caduta.
    pub fn tick(&mut self, now: u64) -> Option<Color> {
        if !self.enabled() {
            return None;
        }
        let c = self.running?;
        self.left[c as usize] -= now.saturating_sub(self.last) as i64;
        self.last = now;
        (self.left[c as usize] <= 0).then_some(c)
    }

    /// `mover` ha appena mosso: riceve l'incremento e il tempo passa all'avversario.
    pub fn press(&mut self, now: u64, mover: Color) {
        if !self.enabled() {
            return;
        }
        if self.running == Some(mover) {
            self.tick(now);
            self.left[mover as usize] += self.inc as i64;
        }
        self.running = Some(mover ^ 1);
        self.last = now;
    }

    pub fn stop(&mut self, now: u64) {
        self.tick(now);
        self.running = None;
    }

    /// Riprende per `side` (dopo annulla o caricamento), se l'orologio era già partito.
    pub fn resume(&mut self, now: u64, side: Color) {
        self.last = now;
        self.running = Some(side);
    }

    /// Testo "m:ss" (sotto i 10 s anche i decimi: "9.4").
    pub fn format(ms: i64) -> crate::text::Text<12> {
        use core::fmt::Write;
        let mut t = crate::text::Text::new();
        let ms = ms.max(0);
        if ms < 10_000 {
            let _ = write!(t, "{}.{}", ms / 1000, (ms % 1000) / 100);
        } else {
            let s = (ms + 999) / 1000;
            if s >= 3600 {
                let _ = write!(t, "{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60);
            } else {
                let _ = write!(t, "{}:{:02}", s / 60, s % 60);
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BLACK, WHITE};

    #[test]
    fn increments_and_flag() {
        let mut c = Clock::new(1); // 1+1
        assert_eq!(c.tick(5_000), None); // fermo prima della prima mossa
        c.press(5_000, WHITE);
        assert_eq!(c.running, Some(BLACK));
        assert_eq!(c.left[0], 60_000); // la prima mossa non riceve incremento
        c.tick(15_000);
        assert_eq!(c.left[1], 50_000);
        c.press(20_000, BLACK);
        assert_eq!(c.left[1], 46_000);
        assert_eq!(c.tick(80_000), Some(WHITE));
    }

    #[test]
    fn disabled_and_format() {
        let mut c = Clock::new(0);
        c.press(0, WHITE);
        assert_eq!(c.tick(1_000_000), None);
        assert_eq!(Clock::format(65_000), "1:05");
        assert_eq!(Clock::format(9_450), "9.4");
        assert_eq!(Clock::format(-3), "0.0");
        assert_eq!(Clock::format(3_600_000), "1:00:00");
    }
}
