//! Ricampionamento a rapporto qualsiasi, anche variabile mentre suona (due schede non hanno mai lo
//! stesso orologio). Un solo filtro in tabella vale per tutti i rapporti (sinc con finestra di
//! Kaiser, metodo di Julius O. Smith): scendendo di frequenza si allarga e taglia ciò che non ci sta.
#![allow(long_running_const_eval)]

use alloc::{boxed::Box, vec};

/// Zeri del sinc per lato e punti della tabella per ogni zero.
const ZEROS: usize = 32;
const STEPS: usize = 256;
/// Banda che passa, sulla metà della frequenza più bassa: 20 kHz a 44,1 kHz.
const ROLL: f64 = 0.95;
const BETA: f64 = 8.8;

/// Bit frazionari dei coefficienti: 64 prodotti con campioni Q31 stanno in un `i64` senza scalare.
const Q: u32 = 24;

/// Metà destra del filtro: una riga per ogni posizione tra due campioni, una colonna per zero. Le
/// prese di un punto stanno vicine in memoria; la riga in più serve a interpolare.
static WING: [[i32; ZEROS + 1]; STEPS + 1] = wing();

const fn wing() -> [[i32; ZEROS + 1]; STEPS + 1] {
    let mut t = [[0; ZEROS + 1]; STEPS + 1];
    let mut i = 0;
    while i < (STEPS + 1) * ZEROS {
        let (row, col) = (i / ZEROS, i % ZEROS);
        let x = row as f64 / STEPS as f64 + col as f64;
        let w = x / ZEROS as f64;
        // Radice dentro I0: la serie usa solo il quadrato dell'argomento.
        let v = ROLL * sinc(x * ROLL) * bessel(BETA * BETA * (1.0 - w * w)) / bessel(BETA * BETA);
        t[row][col] = (v * (1u64 << Q) as f64 + if v < 0.0 { -0.5 } else { 0.5 }) as i32;
        i += 1;
    }
    t[STEPS][ZEROS - 1] = 0;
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

/// Bit della parte frazionaria della posizione.
const FRAC: u32 = 40;
const ONE: u64 = 1 << FRAC;
/// Rapporto massimo in discesa (768 kHz → 48 kHz).
pub const MAX_DOWN: u64 = 16;

pub struct Rate {
    ch: usize,
    /// Ingresso consumato per ogni uscita, e quello nominale.
    step: u64,
    base: u64,
    /// Punto della prossima uscita dopo l'ultimo fotogramma entrato meno `half`: da `ONE` in su ne serve un altro.
    pos: u64,
    /// Passo nella tabella tra due prese (Q16) e prese per lato.
    dx: u32,
    half: usize,
    /// Ultimi `2 * half` fotogrammi, scritti due volte: la finestra è sempre contigua.
    hist: Box<[i32]>,
    w: usize,
}

impl Rate {
    /// Da `from` a `to` Hz. Se sono uguali e non serve inseguire un orologio (`live`), copia.
    pub fn new(ch: usize, from: u32, to: u32, live: bool) -> Option<Rate> {
        if ch == 0 || from == 0 || to == 0 || from as u64 > to as u64 * MAX_DOWN {
            return None;
        }
        let base = ((from as u64) << FRAC) / to as u64;
        // In discesa il filtro si allarga quanto il rapporto; un filo in più copre le correzioni.
        let down = base.max(ONE);
        let dx = (((STEPS as u64) << (16 + 20)) / (down >> 20)) as u32;
        let half = if base == ONE && !live { 0 } else { (((ZEROS * STEPS) << 16) as u64).div_ceil(dx as u64) as usize };
        Some(Rate { ch, step: base, base, pos: ONE, dx, half, hist: vec![0; 4 * half * ch].into(), w: 0 })
    }

    /// Ritardo del filtro, in fotogrammi d'ingresso.
    pub fn delay(&self) -> usize {
        self.half
    }

    /// Corregge il passo di `ppm` milionesimi (positivo: consuma più in fretta).
    pub fn trim(&mut self, ppm: i32) {
        if self.half > 0 {
            self.step = (self.base as i64 + (self.base as i64 >> 20) * ppm as i64 * 1_048_576 / 1_000_000) as u64;
        }
    }

    /// Fotogrammi d'ingresso che servono per farne `out`.
    pub fn need(&self, out: usize) -> usize {
        if self.half == 0 || out == 0 { out } else { ((self.pos + self.step * (out as u64 - 1)) >> FRAC) as usize }
    }

    /// Riempie `out` prendendo da `input` (almeno `need` fotogrammi). Ritorna quelli consumati.
    pub fn run(&mut self, input: &[i32], out: &mut [i32]) -> usize {
        let ch = self.ch;
        if self.half == 0 {
            out.copy_from_slice(&input[..out.len()]);
            return out.len() / ch;
        }
        let mut used = 0;
        for o in out.chunks_exact_mut(ch) {
            while self.pos >= ONE {
                self.push(&input[used * ch..][..ch]);
                used += 1;
            }
            self.emit(o);
        }
        used
    }

    /// Il verso opposto, per chi registra: consuma tutto `input` e dà a `put` ogni fotogramma pronto.
    pub fn feed(&mut self, input: &[i32], mut put: impl FnMut(&[i32])) {
        let mut o = [0; crate::engine::CH];
        for f in input.chunks_exact(self.ch) {
            if self.half == 0 {
                put(f);
                continue;
            }
            self.push(f);
            while self.pos < ONE {
                self.emit(&mut o[..self.ch]);
                put(&o[..self.ch]);
            }
        }
    }

    fn push(&mut self, f: &[i32]) {
        self.pos -= ONE;
        let n = 2 * self.half;
        for k in [self.w, self.w + n] {
            self.hist[k * self.ch..][..self.ch].copy_from_slice(f);
        }
        self.w = (self.w + 1) % n;
    }

    /// Il punto cercato sta tra la presa `half - 1` e la `half`, a `pos` dalla prima. Poi avanza.
    fn emit(&mut self, out: &mut [i32]) {
        let p = (self.pos >> (FRAC - 16)) as u32;
        let (old, new) = self.hist[self.w * self.ch..][..2 * self.half * self.ch].split_at(self.half * self.ch);
        // Guadagno: il filtro largo `k` volte somma `k` volte tanto (Q16 / STEPS = Q8).
        let k = (self.dx >> 8) as i64;
        let end = |s: i64| ((s >> Q) * k + (1 << 15) >> 16).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        for (c, o) in out.chunks_mut(2).enumerate() {
            match o {
                [l, r] => {
                    let s = mac::<2>(old, new, self.ch, 2 * c, p, self.dx);
                    (*l, *r) = (end(s[0]), end(s[1]));
                }
                _ => o[0] = end(mac::<1>(old, new, self.ch, 2 * c, p, self.dx)[0]),
            }
        }
        self.pos += self.step;
    }
}

/// Somma pesata di `N` canali vicini, dal punto cercato verso i due lati.
fn mac<const N: usize>(old: &[i32], new: &[i32], ch: usize, c: usize, p: u32, dx: u32) -> [i64; N] {
    let mix = |a: i32, b: i32, f: u32| a as i64 + ((b - a) as i64 * f as i64 >> 16);
    let first = |p: u32| (p as u64 * dx as u64 >> 16) as u32;
    let (mut x, mut y, mut s) = (first(p), first(0x1_0000 - p), [0; N]);
    let mut add = |l: i64, r: i64, o: &[i32], n: &[i32]| {
        for (s, (o, n)) in s.iter_mut().zip(o[c..].iter().zip(&n[c..])) {
            *s += l * *o as i64 + r * *n as i64;
        }
    };
    let taps = old.rchunks_exact(ch).zip(new.chunks_exact(ch));
    if dx == (STEPS as u32) << 16 {
        // In salita le prese cadono tutte sulla stessa riga: prima i coefficienti, poi i prodotti.
        let row = |x: u32| {
            let (i, f) = ((x >> 16) as usize, x & 0xFFFF);
            let (a, b, k) = (&WING[i % STEPS], &WING[i % STEPS + 1], i / STEPS);
            let mut t = [0i32; ZEROS];
            for (t, (a, b)) in t.iter_mut().zip(a[k..].iter().zip(&b[k..])) {
                *t = a + ((b - a) * (f >> 8) as i32 >> 8);
            }
            t
        };
        let (l, r) = (row(x), row(y));
        for ((o, n), (l, r)) in taps.zip(l.iter().zip(&r)) {
            add(*l as i64, *r as i64, o, n);
        }
    } else {
        let at = |x: u32| {
            let i = (x >> 16) as usize;
            let (row, col) = (i % STEPS, i / STEPS);
            mix(WING[row][col], WING[row + 1][col], x & 0xFFFF)
        };
        for (o, n) in taps {
            add(at(x), at(y), o, n);
            (x, y) = (x + dx, y + dx);
        }
    }
    s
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
        let mut r = Rate::new(1, from, to, true).unwrap();
        let (mut out, mut i) = (Vec::new(), 0);
        let mut b = [0; 48];
        while i + r.need(48) <= x.len() {
            i += r.run(&x[i..], &mut b);
            out.extend(b);
        }
        out.split_off(70 * to.max(from) as usize / from as usize)
    }

    #[test]
    fn qualita_su_tutti_i_rapporti() {
        for (from, to) in [(44100, 48000), (48000, 44100), (96000, 48000), (192000, 44100), (8000, 48000), (11025, 96000), (48000, 48000), (44100, 192000)] {
            let hz = 0.4 * from.min(to) as f64 / 2.0;
            let y = convert(&tone(hz, from, from as usize / 4), from, to);
            let (db, amp) = snr(&y, hz, to);
            println!("{from:6} → {to:6}: {db:.0} dB, ampiezza {:.5}", amp / 1.0e9);
            assert!(db > 95.0 && (amp / 1.0e9 - 1.0).abs() < 0.001, "{from} → {to}: {db:.1} dB, {amp}");
        }
    }

    #[test]
    fn taglia_cio_che_non_ci_sta() {
        // 30 kHz a 96 kHz non esiste a 48 kHz: deve sparire, non tornare come 18 kHz.
        let y = convert(&tone(30_000.0, 96_000, 24_000), 96_000, 48_000);
        let peak = y.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak < 40_000, "{peak}"); // -88 dB
    }

    #[test]
    fn stessa_frequenza_stessi_campioni() {
        let x: Vec<i32> = (0..480i32).map(|i| i.wrapping_mul(7_654_321)).collect();
        let mut y = vec![0; 480];
        assert_eq!(Rate::new(2, 48_000, 48_000, false).unwrap().run(&x, &mut y), 240);
        assert_eq!(x, y);
    }

    #[test]
    fn nei_due_versi_esce_lo_stesso() {
        let x = tone(3000.0, 44_100, 9000);
        for (from, to) in [(44_100, 48_000), (96_000, 48_000)] {
            let (mut a, mut b) = (Rate::new(1, from, to, false).unwrap(), Rate::new(1, from, to, false).unwrap());
            let mut fed = Vec::new();
            x.chunks(37).for_each(|c| a.feed(c, |f| fed.extend_from_slice(f)));
            let mut run = vec![0; fed.len()];
            assert!(b.need(run.len()) <= x.len());
            b.run(&x, &mut run);
            assert_eq!(fed, run);
        }
    }

    #[test]
    fn la_correzione_cambia_il_consumo() {
        let used = |ppm| {
            let mut r = Rate::new(1, 48_000, 48_000, true).unwrap();
            r.trim(ppm);
            let (x, mut y) = ([0; 64], [0; 48]);
            (0..20_000).map(|_| r.run(&x, &mut y)).sum::<usize>() as i64
        };
        assert_eq!(used(0), 960_000);
        assert!((used(500) - 960_480).abs() <= 2 && (used(-500) - 959_520).abs() <= 2);
    }
}
