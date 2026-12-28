//! Ricampionamento a rapporto qualsiasi: sinc con finestra di Kaiser, 96 prese (di più scendendo, dove taglia ciò che
//! non ci sta). Le frequenze vere sono frazioni piccole (da 44,1 a 48 kHz: 160/147): ogni punto fra due campioni ha la
//! sua riga di coefficienti, preparata all'apertura, e il giro fa solo prodotti e somme, quattro per volta.
#![allow(long_running_const_eval)]

use alloc::{boxed::Box, vec};

/// Prese per lato, e punti del filtro in tabella per ogni presa.
const TAPS: usize = 48;
const STEPS: usize = 256;
/// Finestra: ciò che va tagliato scende di 130 dB, e fino a 20 kHz a 44,1 kHz non si perde niente.
const BETA: f64 = 13.5;
/// Righe al massimo. Una frazione più fitta (frequenze strane) sta fra due righe.
const ROWS: u64 = 640;
/// Fotogrammi nuovi prima di riportare la storia all'inizio.
const SPAN: usize = 256;

/// Metà destra del filtro, con un punto in più da ogni lato per la curva fra i punti.
static WING: [f32; TAPS * STEPS + 3] = wing();

const fn wing() -> [f32; TAPS * STEPS + 3] {
    let mut t = [0.0; TAPS * STEPS + 3];
    let mut i = 0;
    while i < TAPS * STEPS {
        let x = i as f64 / STEPS as f64;
        let w = x / TAPS as f64;
        // Radice dentro I0: la serie usa solo il quadrato dell'argomento.
        t[i + 1] = (sinc(x) * bessel(BETA * BETA * (1.0 - w * w)) / bessel(BETA * BETA)) as f32;
        i += 1;
    }
    t[0] = t[2];
    t
}

/// I0(√q): serie di potenze.
const fn bessel(q: f64) -> f64 {
    let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
    while t > s * 1e-12 {
        t *= q / (4.0 * k * k);
        s += t;
        k += 1.0;
    }
    s
}

/// sin(πx) / πx.
const fn sinc(x: f64) -> f64 {
    if x < 1e-9 {
        return 1.0;
    }
    const PI: f64 = core::f64::consts::PI;
    // sin(πx) = ±sin(πr), con r tra -1/2 e 1/2.
    let n = (x + 0.5) as i64;
    let r = PI * (x - n as f64);
    let (mut s, mut t, mut k) = (r, r, 1.0);
    while k < 12.0 {
        t *= -r * r / ((2.0 * k) * (2.0 * k + 1.0));
        s += t;
        k += 1.0;
    }
    (if n % 2 == 0 { s } else { -s }) / (PI * x)
}

/// Il filtro a `x` campioni dal centro: la cubica per i quattro punti vicini.
fn at(x: f64) -> f32 {
    let x = x * STEPS as f64;
    let i = x as usize;
    let Some(p) = WING.get(i..i + 4) else { return 0.0 };
    let (t, [a, b, c, d]) = ((x - i as f64) as f32, [p[0], p[1], p[2], p[3]]);
    b + t * ((c - a / 3.0 - b / 2.0 - d / 6.0) + t * ((a + c) / 2.0 - b + t * ((d - a) / 6.0 + (b - c) / 2.0)))
}

/// Rapporto massimo in discesa (768 kHz → 48 kHz).
pub const MAX_DOWN: u64 = 16;

pub struct Rate {
    ch: usize,
    /// Ingresso e uscita ridotti ai minimi termini: ogni uscita avanza di `from / to` campioni.
    from: u64,
    to: u64,
    /// Punto della prossima uscita dopo la presa `half - 1`, in `to`-esimi: da `to` in su serve un altro fotogramma.
    pos: u64,
    /// Prese per lato (zero: si copia), e una riga di `2 * half` coefficienti per ogni punto.
    half: usize,
    rows: u64,
    bank: Box<[f32]>,
    /// Un canale dopo l'altro: gli ultimi `2 * half` fotogrammi finiscono a `end`.
    hist: Box<[f32]>,
    end: usize,
}

impl Rate {
    /// Da `from` a `to` Hz. Se sono uguali copia.
    pub fn new(ch: usize, from: u32, to: u32) -> Option<Rate> {
        if ch == 0 || from == 0 || to == 0 || from as u64 > to as u64 * MAX_DOWN {
            return None;
        }
        let (mut a, mut b) = (from as u64, to as u64);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (from, to) = (from as u64 / a, to as u64 / a);
        if from == to {
            return Some(Rate { ch, from, to, pos: to, half: 0, rows: 1, bank: [].into(), hist: [].into(), end: 0 });
        }
        // In discesa il filtro si allarga quanto il rapporto.
        let cut = (to as f64 / from as f64).min(1.0);
        let half = (TAPS as u64 * from.max(to)).div_ceil(to) as usize;
        let rows = to.min(ROWS);
        let row = |r: u64| {
            let mid = half as f64 - 1.0 + r as f64 / rows as f64;
            (0..2 * half).map(move |i| {
                let x = i as f64 - mid;
                at(if x < 0.0 { -x } else { x } * cut) * cut as f32
            })
        };
        let bank = (0..=rows).flat_map(row).collect();
        Some(Rate { ch, from, to, pos: to, half, rows, bank, hist: vec![0.0; (2 * half + SPAN) * ch].into(), end: 2 * half })
    }

    /// Dimentica ciò che è passato.
    pub fn clear(&mut self) {
        self.hist.fill(0.0);
    }

    /// Ritardo del filtro, in fotogrammi d'ingresso.
    pub fn delay(&self) -> usize {
        self.half
    }

    /// Vero se i campioni sono solo copiati: `run` e `feed` non servono.
    pub fn copies(&self) -> bool {
        self.half == 0
    }

    /// Fotogrammi d'ingresso che servono per farne `out`.
    pub fn need(&self, out: usize) -> usize {
        if self.half == 0 || out == 0 { out } else { ((self.pos + self.from * (out as u64 - 1)) / self.to) as usize }
    }

    /// Quanti al massimo ne servono, o ne escono, per ogni gruppo di `n`.
    pub fn most(&self, n: usize) -> (usize, usize) {
        let of = |a: u64, b: u64| (n as u64 * a).div_ceil(b) as usize + 1;
        (of(self.from, self.to), of(self.to, self.from))
    }

    /// Riempie `out` prendendo da `input` (almeno `need` fotogrammi). Ritorna quelli consumati. I campioni escono
    /// **dimezzati**: fra due campioni al massimo l'onda può salire più in alto, e così non si taglia.
    pub fn run(&mut self, input: &[i32], out: &mut [i32]) -> usize {
        let mut used = 0;
        for o in out.chunks_exact_mut(self.ch) {
            while self.pos >= self.to {
                self.push(&input[used * self.ch..][..self.ch]);
                used += 1;
            }
            self.emit(o);
        }
        used
    }

    /// Il verso opposto, per chi registra: consuma tutto `input` e ritorna i fotogrammi scritti in `out`.
    pub fn feed(&mut self, input: &[i32], out: &mut [i32]) -> usize {
        let mut n = 0;
        for f in input.chunks_exact(self.ch) {
            self.push(f);
            while self.pos < self.to {
                self.emit(&mut out[n * self.ch..][..self.ch]);
                n += 1;
            }
        }
        n
    }

    fn push(&mut self, f: &[i32]) {
        self.pos -= self.to;
        let (keep, size) = (2 * self.half, 2 * self.half + SPAN);
        if self.end == size {
            self.hist.chunks_exact_mut(size).for_each(|h| h.copy_within(size - keep.., 0));
            self.end = keep;
        }
        for (h, v) in self.hist.chunks_exact_mut(size).zip(f) {
            h[self.end] = *v as f32;
        }
        self.end += 1;
    }

    fn emit(&mut self, out: &mut [i32]) {
        let (n, r) = (2 * self.half, self.pos * self.rows);
        let (row, rest) = ((r / self.to) as usize, r % self.to);
        let (a, b) = self.bank[row * n..][..2 * n].split_at(n);
        for (h, o) in self.hist.chunks_exact(n + SPAN).zip(out) {
            let h = &h[self.end - n..self.end];
            let mut v = dot(h, a);
            if rest != 0 {
                v += (dot(h, b) - v) * (rest as f32 / self.to as f32);
            }
            *o = (v * 0.5) as i32;
        }
        self.pos += self.from;
    }
}

/// Somma dei prodotti, sedici corsie per volta: il compilatore ne fa istruzioni vettoriali.
fn dot(x: &[f32], y: &[f32]) -> f32 {
    let mut s = [0.0; 16];
    let (a, b) = (x.chunks_exact(16), y.chunks_exact(16));
    let rest: f32 = a.remainder().iter().zip(b.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in a.zip(b) {
        for i in 0..16 {
            s[i] += a[i] * b[i];
        }
    }
    s.iter().sum::<f32>() + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn tone(hz: f64, rate: u32, n: usize) -> Vec<i32> {
        (0..n).map(|i| ((2.0 * PI * hz * i as f64 / rate as f64).sin() * 1.0e9) as i32).collect()
    }

    /// Quanto il segnale supera tutto il resto (dB), togliendo la sinusoide a `hz` coi minimi quadrati.
    fn snr(x: &[i32], hz: f64, rate: u32) -> (f64, f64) {
        let w = 2.0 * PI * hz / rate as f64;
        let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let (s, c) = (w * i as f64).sin_cos();
            (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + v as f64 * s, xc + v as f64 * c);
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
        let e: f64 = x.iter().enumerate().map(|(i, &v)| (v as f64 - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum();
        let amp = (a * a + b * b).sqrt();
        (10.0 * (amp * amp / 2.0 * x.len() as f64 / e).log10(), amp)
    }

    fn convert(x: &[i32], from: u32, to: u32) -> Vec<i32> {
        let mut r = Rate::new(1, from, to).unwrap();
        let (mut out, mut i) = (Vec::new(), 0);
        let mut b = [0; 48];
        while i + r.need(48) <= x.len() {
            i += r.run(&x[i..], &mut b);
            out.extend(b.map(|v| 2 * v));
        }
        out.split_off(100 * to.max(from) as usize / from as usize)
    }

    #[test]
    fn qualita_su_tutti_i_rapporti() {
        for (from, to) in [(44100, 48000), (48000, 44100), (96000, 48000), (192000, 44100), (8000, 48000), (11025, 96000), (44100, 192000), (22255, 48000)] {
            let hz = 0.4 * from.min(to) as f64 / 2.0;
            let y = convert(&tone(hz, from, from as usize / 4), from, to);
            let (db, amp) = snr(&y, hz, to);
            println!("{from:6} → {to:6}: {db:.0} dB, ampiezza {:.5}", amp / 1.0e9);
            assert!(db > 125.0 && (amp / 1.0e9 - 1.0).abs() < 0.0001, "{from} → {to}: {db:.1} dB, {amp}");
        }
    }

    #[test]
    fn taglia_cio_che_non_ci_sta() {
        // 30 kHz a 96 kHz non esiste a 48 kHz: deve sparire, non tornare come 18 kHz.
        let y = convert(&tone(30_000.0, 96_000, 24_000), 96_000, 48_000);
        let peak = y.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak < 600, "{peak}"); // -125 dB
    }

    #[test]
    fn nei_due_versi_esce_lo_stesso() {
        let x = tone(3000.0, 44_100, 9000);
        for (from, to) in [(44_100, 48_000), (96_000, 48_000), (48_000, 192_000)] {
            let (mut a, mut b) = (Rate::new(1, from, to).unwrap(), Rate::new(1, from, to).unwrap());
            let mut fed: Vec<i32> = vec![];
            for c in x.chunks(37) {
                let mut o = vec![0; a.most(c.len()).1];
                let n = a.feed(c, &mut o);
                fed.extend(&o[..n]);
            }
            let mut run = vec![0; fed.len()];
            assert!(b.need(run.len()) <= x.len());
            b.run(&x, &mut run);
            assert_eq!(fed, run);
        }
    }

    /// I posti riservati bastano sempre, a ogni rapporto e in ogni momento.
    #[test]
    fn most_basta() {
        for (from, to) in [(768_000, 48_000), (192_000, 48_000), (176_400, 48_000), (44_100, 48_000), (8_000, 768_000)] {
            let mut r = Rate::new(1, from, to).unwrap();
            let x = vec![0; r.most(64).0];
            (0..200).for_each(|k| {
                assert!(r.need(64 - k % 3) <= x.len(), "{from} {to}");
                r.run(&x, &mut vec![0; 64 - k % 3]);
            });
        }
    }
}
