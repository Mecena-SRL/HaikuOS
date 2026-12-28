//! La sveglia che suona (docs/orologio.md): suoni calcolati, senza file. Suona un minuto, e se nessuno
//! risponde di nuovo dopo cinque, per tre volte.

/// I suoni fra cui scegliere.
pub const SUONI: [&str; 3] = ["Bip", "Campana", "Scala"];
/// Quanto dura se nessuno risponde (ms).
pub const TUTTO: u32 = 15 * 60_000;

pub struct Squillo {
    da: u32,
    per: u32,
    /// Campioni usciti, a 48 kHz.
    n: u32,
}

impl Squillo {
    pub fn new(ora: u32, per: u32) -> Self {
        Squillo { da: ora, per, n: 0 }
    }

    /// C'è da far sentire adesso.
    pub fn suona(&self, ora: u32) -> bool {
        let t = ora.wrapping_sub(self.da);
        t < self.per && t % 300_000 < 60_000
    }

    /// Un tasto lo zittisce (non nel primo secondo e mezzo).
    pub fn zittibile(&self, ora: u32) -> bool {
        ora.wrapping_sub(self.da) > 1500
    }

    /// Il prossimo campione del suono `k`; il giro dura un secondo e mezzo.
    pub fn campione(&mut self, k: u32) -> i16 {
        let t = self.n % 72_000;
        self.n = self.n.wrapping_add(1);
        // Onda triangolare a `f` Hz, ampia al più `a`.
        let tri = |f: u32, a: u32| (((t * f % 48_000) as i32 - 24_000).abs() - 12_000) as i64 * a as i64 / 12_000;
        let v = match k {
            // Due rintocchi che si spengono.
            1 => tri(660, 12_000u32.saturating_sub(t % 33_600 * 12_000 / 28_800) * (t < 67_200) as u32),
            // Tre note che salgono.
            2 => tri([523, 659, 784][(t / 12_000).min(2) as usize], 12_000u32.saturating_sub(t % 12_000) * (t < 36_000) as u32),
            // Quattro bip.
            _ => tri(880, 12_000 * (t < 38_400 && t % 9600 < 4800) as u32),
        };
        v as i16
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use alloc::vec::Vec;
    #[test]
    fn ripete_tre_volte_e_ogni_suono_si_sente() {
        let s = Squillo::new(1000, TUTTO);
        let su = |min: u32| s.suona(1000 + min * 60_000);
        assert!(su(0) && !su(1) && !su(4) && su(5) && su(10) && !su(15));
        for k in 0..SUONI.len() as u32 {
            let mut s = Squillo::new(0, TUTTO);
            let v: Vec<i16> = (0..72_000).map(|_| s.campione(k)).collect();
            assert!(v.iter().any(|&x| x > 8000) && v[70_000..].iter().all(|&x| x == 0));
        }
    }
}
