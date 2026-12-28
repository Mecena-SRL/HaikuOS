//! Il tempo del film: tacche intere, senza resto per ogni cadenza e ogni campionamento.
use alloc::{format, string::String};

/// Una posizione o una durata, in tacche.
pub type Tempo = i64;
/// Tacche in un secondo: divise per 23,976, 24, 25, 29,97, 30, 50, 59,94, 60, 120, 44100, 48000 e 96000 danno un intero.
/// In 64 bit ci stanno 420 giorni.
pub const SECONDO: Tempo = 254_016_000_000;

/// Fotogrammi al secondo, come frazione (30000/1001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cadenza {
    pub n: u32,
    pub d: u32,
}

impl Default for Cadenza {
    fn default() -> Self {
        Cadenza { n: 25, d: 1 }
    }
}

impl Cadenza {
    /// Tacche di un fotogramma.
    pub fn fot(self) -> Tempo {
        SECONDO * self.d.max(1) as i64 / self.n.max(1) as i64
    }
    /// Il fotogramma che si vede a `t`.
    pub fn a(self, t: Tempo) -> i64 {
        t.div_euclid(self.fot())
    }
    /// Dove comincia il fotogramma `f`.
    pub fn da(self, f: i64) -> Tempo {
        f * self.fot()
    }
    /// L'inizio di fotogramma più vicino.
    pub fn posa(self, t: Tempo) -> Tempo {
        self.da(self.a(t + self.fot() / 2))
    }
    /// Fotogrammi in un secondo di timecode: 30 per 29,97.
    pub fn base(self) -> i64 {
        (self.n as i64 + self.d as i64 / 2) / self.d.max(1) as i64
    }
    /// 29,97 e 59,94: il timecode può saltare dei numeri per restare con l'orologio.
    pub fn salta(self) -> bool {
        self.d == 1001 && self.base() % 30 == 0
    }

    /// `01:00:00:00`; con `df` i numeri saltati e il punto e virgola.
    pub fn timecode(self, t: Tempo, df: bool) -> String {
        let (b, mut f, df) = (self.base(), self.a(t), df && self.salta());
        let segno = if f < 0 { "-" } else { "" };
        f = f.abs();
        if df {
            // Ogni minuto si saltano `s` numeri, tranne ogni dieci.
            let s = b / 15;
            let (m1, m10) = (60 * b - s, 600 * b - 9 * s);
            let (d, r) = (f / m10, f % m10);
            f += 9 * s * d + if r >= s { s * ((r - s) / m1) } else { 0 };
        }
        format!("{segno}{:02}:{:02}:{:02}{}{:02}", f / (3600 * b), f / (60 * b) % 60, f / b % 60, if df { ';' } else { ':' }, f % b)
    }

    /// Da `hh:mm:ss:ff` (con `;` se salta i numeri); bastano anche solo gli ultimi campi.
    pub fn leggi(self, s: &str) -> Option<Tempo> {
        let (meno, s) = s.trim().strip_prefix('-').map_or((false, s.trim()), |r| (true, r));
        let df = s.contains([';', ',']) && self.salta();
        let mut v = [0i64; 4];
        let campi = s.split([':', ';', ',', '.']);
        let n = campi.clone().count();
        if n > 4 {
            return None;
        }
        for (i, c) in campi.enumerate() {
            v[4 - n + i] = c.parse().ok().filter(|x| (0..100_000).contains(x))?;
        }
        let b = self.base();
        let mut f = ((v[0] * 60 + v[1]) * 60 + v[2]) * b + v[3];
        if df {
            let m = v[0] * 60 + v[1];
            f -= b / 15 * (m - m / 10);
        }
        // Oltre le 2500 ore (un file rovinato) i conti del film traboccherebbero.
        f.checked_mul(self.fot()).filter(|t| *t < Tempo::MAX / 4).map(|t| if meno { -t } else { t })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: [(u32, u32); 10] = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (48, 1), (50, 1), (60000, 1001), (60, 1), (120000, 1001)];

    #[test]
    fn niente_resto() {
        for (n, d) in C {
            assert_eq!(SECONDO * d as i64 % n as i64, 0, "{n}/{d}");
        }
        for hz in [32_000, 44_100, 48_000, 88_200, 96_000, 192_000] {
            assert_eq!(SECONDO % hz, 0, "{hz}");
        }
    }

    #[test]
    fn timecode_impossibile() {
        for (n, d) in C {
            assert_eq!(Cadenza { n, d }.leggi("99999:00:00:00"), None);
            assert!(Cadenza { n, d }.leggi("-999:59:59:00").unwrap() < 0);
        }
    }

    #[test]
    fn timecode_avanti_e_indietro() {
        for (n, d) in C {
            let c = Cadenza { n, d };
            for df in [false, true] {
                for f in (0..400_000).step_by(37).chain(0..4000) {
                    let s = c.timecode(c.da(f), df);
                    assert_eq!(c.leggi(&s), Some(c.da(f)), "{n}/{d} {f} {s}");
                }
            }
        }
        let c = Cadenza { n: 30000, d: 1001 };
        assert_eq!(c.timecode(c.da(1800), true), "00:01:00;02");
        assert_eq!(c.timecode(c.da(17982), true), "00:10:00;00");
        assert_eq!(c.timecode(c.da(107_892), true), "01:00:00;00");
        assert_eq!(Cadenza::default().timecode(-SECONDO, false), "-00:00:01:00");
        assert_eq!(Cadenza::default().leggi("1:12"), Some(37 * SECONDO / 25));
    }
}
