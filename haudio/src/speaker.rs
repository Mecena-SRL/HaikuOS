//! Filtro per gli altoparlanti del MacBook Pro da 16" col T2 (16,1 e 16,4). Il T2 dà i sei
//! altoparlanti nudi: due woofer e un tweeter per lato. Qui lo stereo si divide a 2 kHz, si toglie sotto
//! i 60 Hz ciò che muoverebbe i coni senza suonare, si corregge la risposta e si mette un tetto.
//!
//! La correzione viene dalla risposta dei filtri di lemmyg/t2-apple-audio-dsp (MIT, Linux T2 Kernel Team),
//! misurati con un microfono sulla macchina vera: noi la rifacciamo con pochi filtri. **Mai sentita**.

use alloc::vec::Vec;

/// Campioni in lavorazione: Q27, sedici volte il pieno prima di tagliare. Coefficienti Q29.
const IN: u32 = 4;
const CO: u32 = 29;
/// Tetto (-6 dB) e livello generale (-5 dB): prudenti, da alzare dopo averli sentiti.
const TOP: i64 = 1 << 26;
const LEVEL: f64 = 0.56;

/// Un filtro del secondo ordine. Ciò che si perde arrotondando torna nel campione dopo: i 60 Hz a
/// 96 kHz restano puliti.
struct Biquad {
    c: [i32; 5],
    x: [i32; 2],
    y: [i32; 2],
    rest: i64,
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Biquad {
        let q = |v: f64| (v / a[0] * (1i64 << CO) as f64) as i32;
        Biquad { c: [q(b[0]), q(b[1]), q(b[2]), q(-a[1]), q(-a[2])], x: [0; 2], y: [0; 2], rest: 0 }
    }

    fn run(&mut self, v: i32) -> i32 {
        let sum = [v, self.x[0], self.x[1], self.y[0], self.y[1]].iter().zip(&self.c).fold(self.rest, |s, (v, c)| s.wrapping_add(*v as i64 * *c as i64));
        let o = (sum >> CO).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.rest = sum & ((1 << CO) - 1);
        (self.x, self.y) = ([v, self.x[0]], [o, self.y[0]]);
        o
    }
}

/// Seno e coseno di `w` fra 0 e π, con la serie: solo le quattro operazioni, uguali su ogni macchina.
fn sin_cos(w: f64) -> (f64, f64) {
    let (mut s, mut c, mut t) = (0.0, 0.0, 1.0);
    for n in 0..30 {
        match n % 4 {
            0 => c += t,
            1 => s += t,
            2 => c -= t,
            _ => s -= t,
        }
        t *= w / (n + 1) as f64;
    }
    (s, c)
}

/// Le due metà di un Butterworth del quarto ordine; due volte di fila fanno un Linkwitz-Riley dell'ottavo.
const HALVES: [f64; 2] = [0.541_196_1, 1.306_563];

struct Way(Vec<Biquad>);

impl Way {
    fn cut(mut self, hz: f64, rate: f64, high: bool) -> Way {
        let (s, c) = sin_cos(2.0 * core::f64::consts::PI * hz / rate);
        for q in [HALVES[0], HALVES[1], HALVES[0], HALVES[1]] {
            let k = s / 2.0 / q;
            let m = if high { 1.0 + c } else { 1.0 - c };
            self.0.push(Biquad::new([m / 2.0, if high { -m } else { m }, m / 2.0], [1.0 + k, -2.0 * c, 1.0 - k]));
        }
        self
    }

    /// Campana: `a` è la radice dell'ampiezza al centro.
    fn bell(mut self, (hz, q, a): (f64, f64, f64), rate: f64) -> Way {
        let (s, c) = sin_cos(2.0 * core::f64::consts::PI * hz / rate);
        let k = s / 2.0 / q;
        self.0.push(Biquad::new([1.0 + k * a, -2.0 * c, 1.0 - k * a], [1.0 + k / a, -2.0 * c, 1.0 - k / a]));
        self
    }

    fn gain(mut self, g: f64) -> Way {
        self.0.push(Biquad::new([g, 0.0, 0.0], [1.0, 0.0, 0.0]));
        self
    }

    fn woofer(rate: f64) -> Way {
        // 563 Hz -15,1 dB; 1377 Hz -11,1 dB.
        Way(Vec::new()).gain(LEVEL * 1.02).cut(60.0, rate, true).bell((563.0, 1.13, 0.4193), rate).bell((1377.0, 0.46, 0.5278), rate).cut(2000.0, rate, false)
    }

    fn tweeter(rate: f64) -> Way {
        // 2176 Hz -22,1 dB; 9517 Hz +8 dB; 15526 Hz -13,8 dB.
        Way(Vec::new()).gain(LEVEL * 1.466).cut(2000.0, rate, true).bell((2176.0, 0.3, 0.2802), rate).bell((9517.0, 1.17, 1.585), rate).bell((15526.0, 0.68, 0.4519), rate)
    }

    fn run(&mut self, v: i32) -> i32 {
        self.0.iter_mut().fold(v, |v, b| b.run(v))
    }
}

/// Tetto per una coppia: scende subito, risale in un decimo di secondo. Q30.
struct Roof(i64);

impl Roof {
    fn run(&mut self, v: [i32; 2], back: i64) -> [i32; 2] {
        self.0 += ((1 << 30) - self.0) / back;
        let peak = v[0].unsigned_abs().max(v[1].unsigned_abs()) as i64;
        if peak * self.0 >> 30 > TOP {
            self.0 = (TOP << 30) / peak;
        }
        v.map(|v| (v as i64 * self.0 >> (30 - IN)).clamp(i32::MIN as i64, i32::MAX as i64) as i32)
    }
}

/// Da stereo ai sei altoparlanti, nell'ordine del T2: woofer, woofer e tweeter di sinistra, poi di destra.
pub struct Speaker {
    low: [Way; 2],
    high: [Way; 2],
    roof: [Roof; 2],
    back: i64,
}

impl Speaker {
    pub const CH: usize = 6;

    pub fn new(rate: u32) -> Speaker {
        let r = rate as f64;
        Speaker { low: [Way::woofer(r), Way::woofer(r)], high: [Way::tweeter(r), Way::tweeter(r)], roof: [Roof(1 << 30), Roof(1 << 30)], back: rate as i64 / 10 }
    }

    pub fn run(&mut self, input: &[i32], out: &mut [i32]) {
        for (i, o) in input.chunks_exact(2).zip(out.chunks_exact_mut(Self::CH)) {
            let two = |w: &mut [Way; 2]| [w[0].run(i[0] >> IN), w[1].run(i[1] >> IN)];
            let [l, r] = self.roof[0].run(two(&mut self.low), self.back);
            let [a, b] = self.roof[1].run(two(&mut self.high), self.back);
            o.copy_from_slice(&[l, l, a, r, r, b]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Livello in dB di ogni altoparlante di sinistra, e il picco, con una nota a `hz`.
    fn level(rate: u32, hz: f64, amp: f64) -> ([f64; 6], i32) {
        let n = rate as usize;
        let x: Vec<i32> = (0..n).flat_map(|i| [((i as f64 * hz * std::f64::consts::TAU / rate as f64).sin() * amp * i32::MAX as f64) as i32, 0]).collect();
        let mut y = vec![0; n * 6];
        Speaker::new(rate).run(&x, &mut y);
        let peak = y.iter().map(|v| v.saturating_abs()).max().unwrap();
        let rms = |c: usize| (y[n * 3..].iter().skip(c).step_by(6).map(|v| (*v as f64 / i32::MAX as f64).powi(2)).sum::<f64>() / (n / 2) as f64 * 2.0).sqrt();
        (core::array::from_fn(|c| 20.0 * (rms(c) / amp).max(1e-9).log10()), peak)
    }

    #[test]
    fn segue_la_misura_a_ogni_frequenza() {
        // Woofer e tweeter nella misura di riferimento, un sesto d'ottava, più il nostro livello.
        let near = |a: f64, b: f64, tol: f64, what: &str| assert!((a - b).abs() < tol, "{what}: {a:.1} invece di {b:.1}");
        for rate in [44_100, 48_000, 96_000] {
            for (hz, w) in [(60.0, -6.2), (80.0, -1.4), (125.0, -1.3), (250.0, -5.0), (400.0, -12.6), (630.0, -19.7), (1000.0, -15.9), (1600.0, -14.1)] {
                near(level(rate, hz, 0.1).0[0], w - 5.0, 1.8, &format!("woofer {hz} Hz a {rate}"));
            }
            for (hz, t) in [(2500.0, -19.5), (4000.0, -15.9), (6300.0, -9.2), (8000.0, -4.0), (10_000.0, -3.5), (12_500.0, -7.4)] {
                near(level(rate, hz, 0.1).0[2], t - 5.0, 3.5, &format!("tweeter {hz} Hz a {rate}"));
            }
            // Ciò che rovina: i bassi nei tweeter, sotto i 40 Hz nei woofer. E la destra resta muta.
            let low = level(rate, 100.0, 0.5).0;
            assert!(low[2] < -90.0 && low[3] < -90.0 && low[5] < -90.0, "{low:?}");
            assert_eq!(low[0], low[1]);
            assert!(level(rate, 25.0, 0.5).0[0] < -50.0);
        }
    }

    #[test]
    fn il_tetto_tiene_anche_con_un_suono_impossibile() {
        let mut x = 1u32;
        let noise: Vec<i32> = (0..96_000)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Rumore pieno, onde quadre basse e silenzi.
                match i / 8000 % 3 {
                    0 => x as i32,
                    1 => if i / 700 % 2 == 0 { i32::MAX } else { i32::MIN },
                    _ => 0,
                }
            })
            .collect();
        let mut y = vec![0; noise.len() * 3];
        Speaker::new(48_000).run(&noise, &mut y);
        assert!(y.iter().all(|v| v.unsigned_abs() <= (1 << 30) + 16), "{}", y.iter().map(|v| v.unsigned_abs()).max().unwrap());
        // Dopo un suono forte torna il silenzio, e una nota piano è al suo livello.
        let (a, _) = level(48_000, 125.0, 1.0);
        assert!(a[0] > -7.5, "{a:?}");
    }
}
