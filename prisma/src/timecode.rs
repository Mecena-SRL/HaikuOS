//! Timecode SMPTE: il numero che un filmato, un WAV e una sequenza di fotogrammi portano per ritrovarsi fra programmi.

/// Il timecode del primo fotogramma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timecode {
    /// Fotogrammi da mezzanotte, contati davvero (con `drop` i numeri saltati non contano).
    pub frame: u32,
    /// Fotogrammi al secondo = `rate.0 / rate.1`.
    pub rate: (u32, u32),
    /// Drop frame: a 29,97 e 59,94 si saltano dei numeri per stare al passo con l'orologio.
    pub drop: bool,
}

impl Timecode {
    /// Fotogrammi in un secondo di timecode: 30 per 29,97.
    pub fn base(&self) -> u32 {
        self.rate.0.div_ceil(self.rate.1.max(1)).max(1)
    }

    /// Ore, minuti, secondi e fotogrammi come li si legge.
    pub fn parts(&self) -> [u8; 4] {
        let base = self.base();
        let mut f = self.frame;
        if self.drop {
            let skip = base / 15;
            let (minute, ten) = (base * 60 - skip, base * 600 - skip * 9);
            f += 9 * skip * (f / ten) + skip * ((f % ten).saturating_sub(skip) / minute);
        }
        [(f / (base * 3600) % 24) as u8, (f / (base * 60) % 60) as u8, (f / base % 60) as u8, (f % base) as u8]
    }

    /// "10:00:00:00"; col punto e virgola prima dei fotogrammi se drop.
    pub fn text(&self) -> alloc::string::String {
        let [h, m, s, f] = self.parts();
        alloc::format!("{h:02}:{m:02}:{s:02}{}{f:02}", if self.drop { ';' } else { ':' })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_frame_skips_numbers() {
        let at = |frame, drop| Timecode { frame, rate: (30000, 1001), drop }.text();
        assert_eq!(at(1799, true), "00:00:59;29");
        assert_eq!(at(1800, true), "00:01:00;02");
        assert_eq!(at(17982, true), "00:10:00;00");
        assert_eq!(at(107892, true), "01:00:00;00");
        assert_eq!(at(1800, false), "00:01:00:00");
    }
}
