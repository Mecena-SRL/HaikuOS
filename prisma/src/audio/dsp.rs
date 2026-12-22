//! Elaborazione del segnale per il DAW e il lettore, a blocchi stereo f32:
//! filtri biquad (RBJ) ed equalizzatori parametrico e grafico a 10 bande con
//! preset; dinamica (compressore, limitatore con lookahead, gate); ritardo e
//! ping-pong; riverbero Freeverb; chorus, flanger, phaser, tremolo; saturazione
//! con antialiasing (ADAA) e simulazione di amplificatore e cassa; bitcrusher;
//! pitch shift in tempo reale; time stretch WSOLA; misura della loudness
//! (ITU BS.1770 / EBU R128, guadagno ReplayGain 2). Tutta la memoria nasce nei
//! costruttori: `process` non alloca.
use super::math::*;
use alloc::{vec, vec::Vec};
use core::f32::consts::{LN_2, PI, TAU};

/// Un effetto in serie su un canale stereo (sinistro, destro), in place.
pub trait Effect: Send {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Svuota code e stati (dopo un salto di posizione).
    fn reset(&mut self) {}
}

/// Coefficiente di un inseguitore esponenziale con costante di tempo `ms`.
fn follow(rate: f32, ms: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { exp(-1000.0 / (ms * rate)) }
}

// ------------------------------------------------------------------ biquad

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
    AllPass,
}

/// Coefficienti normalizzati (a0 = 1), in f64 per le frequenze basse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b: [f64; 3],
    pub a: [f64; 2],
}

impl Default for Coefs {
    fn default() -> Self {
        Coefs { b: [1.0, 0.0, 0.0], a: [0.0; 2] }
    }
}

impl Coefs {
    /// Ricette di R. Bristow-Johnson. `q` per gli shelf: 0.707 = pendenza piena.
    pub fn new(kind: Filter, rate: f32, freq: f32, q: f32, gain_db: f32) -> Coefs {
        use Filter::*;
        let w = TAU * freq.clamp(1.0, rate * 0.49) / rate;
        let h = sin(w * 0.5) as f64;
        let cm1 = -2.0 * h * h; // cos(w) - 1 senza cancellazione
        let c = 1.0 + cm1;
        let al = sin(w) as f64 / (2.0 * q.max(0.05) as f64);
        let a = db(gain_db * 0.5) as f64;
        let sq = 2.0 * db(gain_db * 0.25) as f64 * al;
        let (b, d) = match kind {
            LowPass => ([-cm1 / 2.0, -cm1, -cm1 / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]),
            HighPass => ([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]),
            BandPass => ([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al]),
            Notch => ([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al]),
            AllPass => ([1.0 - al, -2.0 * c, 1.0 + al], [1.0 + al, -2.0 * c, 1.0 - al]),
            Peak => ([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a]),
            LowShelf => (
                [a * ((a + 1.0) - (a - 1.0) * c + sq), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - sq)],
                [(a + 1.0) + (a - 1.0) * c + sq, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - sq],
            ),
            HighShelf => (
                [a * ((a + 1.0) + (a - 1.0) * c + sq), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) + (a - 1.0) * c - sq)],
                [(a + 1.0) - (a - 1.0) * c + sq, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - sq],
            ),
        };
        Coefs { b: [b[0] / d[0], b[1] / d[0], b[2] / d[0]], a: [d[1] / d[0], d[2] / d[0]] }
    }

    /// Come `new`, ma la curva resta quella analogica fino in cima, dove `new` la schiaccia: i poli sono
    /// quelli analogici e l'ampiezza è giusta in tre punti, la continua, il centro e metà frequenza di
    /// campionamento (M. Vicanek, «Matched Second Order Digital Filters», 2016).
    pub fn matched(kind: Filter, rate: f32, freq: f32, q: f32, gain_db: f32) -> Coefs {
        use Filter::*;
        const PI: f64 = core::f64::consts::PI;
        let w = 2.0 * PI * (freq.clamp(1.0, rate * 0.49) / rate) as f64;
        let (q, a) = (q.max(0.05) as f64, exp64(gain_db as f64 * core::f64::consts::LN_10 / 40.0));
        let r = sqrt64(a) / q;
        // (n2·s² + n1·s + n0) / (s² + p1·s + p0), con s in unità del centro.
        let ([n2, n1, n0], [p1, p0]) = match kind {
            AllPass => return Coefs::new(kind, rate, freq, q as f32, gain_db),
            LowPass => ([0.0, 0.0, 1.0], [1.0 / q, 1.0]),
            HighPass => ([1.0, 0.0, 0.0], [1.0 / q, 1.0]),
            BandPass => ([0.0, 1.0 / q, 0.0], [1.0 / q, 1.0]),
            Notch => ([1.0, 0.0, 1.0], [1.0 / q, 1.0]),
            Peak => ([1.0, a / q, 1.0], [1.0 / (a * q), 1.0]),
            LowShelf => ([1.0, r, a], [r / a, 1.0 / a]),
            HighShelf => ([a * a, a * r, a], [r, a]),
        };
        let sq = |x: f64| x * x;
        let power = |x: f64| (sq(n0 - n2 * x * x) + sq(n1 * x)) / (sq(p0 - x * x) + sq(p1 * x));
        let z = p1 * w / 2.0;
        let d = p0 * w * w - z * z;
        let y = sqrt64(d.abs());
        let a1 = if d >= 0.0 { -2.0 * exp64(-z) * cos64(y.min(PI)) } else { -exp64(y - z) - exp64(-y - z) };
        let a2 = exp64(-2.0 * z);
        let f1 = (1.0 - cos64(w)) / 2.0;
        let (f0, f2) = (1.0 - f1, 4.0 * f1 * (1.0 - f1));
        let (a00, a11) = (sq(1.0 + a1 + a2), sq(1.0 - a1 + a2));
        let mid = power(1.0) * (a00 * f0 + a11 * f1 - 4.0 * a2 * f2);
        if kind == HighPass {
            // Due zeri alla continua: 12 dB per ottava fino in fondo.
            let b = sqrt64(mid) / (4.0 * f1);
            return Coefs { b: [b, -2.0 * b, b], a: [a1, a2] };
        }
        let (b00, b11) = (a00 * power(0.0), a11 * power(PI / w));
        let b22 = (mid - b00 * f0 - b11 * f1) / f2;
        let (s, t) = (sqrt64(b00), sqrt64(b11));
        let v = (s + t) / 2.0;
        let b0 = (v + sqrt64((v * v + b22).max(0.0))) / 2.0;
        Coefs { b: [b0, (s - t) / 2.0, -b22 / (4.0 * b0)], a: [a1, a2] }
    }

    /// Risposta in ampiezza (dB) alla frequenza `f`.
    pub fn response(&self, rate: f32, f: f32) -> f32 {
        let w = TAU * f / rate;
        let h = sin(0.5 * w) as f64;
        let (s1, c1) = (sin(w) as f64, 1.0 - 2.0 * h * h);
        let (s2, c2) = (2.0 * s1 * c1, 1.0 - 2.0 * s1 * s1);
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        let sq = |x: f64| x * x;
        let n = sq(b0 + b1 * c1 + b2 * c2) + sq(b1 * s1 + b2 * s2);
        let d = sq(1.0 + a1 * c1 + a2 * c2) + sq(a1 * s1 + a2 * s2);
        10.0 * log10((n / d) as f32)
    }
}

/// Biquad stereo in forma diretta trasposta II.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    pub c: Coefs,
    s: [[f64; 2]; 2],
}

impl Biquad {
    pub fn new(c: Coefs) -> Self {
        Biquad { c, s: [[0.0; 2]; 2] }
    }

    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let (c, s, x) = (&self.c, &mut self.s[ch], x as f64);
        let y = c.b[0] * x + s[0];
        s[0] = c.b[1] * x - c.a[0] * y + s[1];
        s[1] = c.b[2] * x - c.a[1] * y;
        y as f32
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        for x in l.iter_mut() {
            *x = self.tick(0, *x);
        }
        for x in r.iter_mut() {
            *x = self.tick(1, *x);
        }
        for v in self.s.iter_mut().flatten() {
            if v.abs() < 1e-25 {
                *v = 0.0; // niente denormali nelle code
            }
        }
    }

}

impl Effect for Biquad {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.run(l, r)
    }
    fn reset(&mut self) {
        self.s = [[0.0; 2]; 2];
    }
}

// ---------------------------------------------------------------- equalizzatori

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub kind: Filter,
    pub freq: f32,
    pub q: f32,
    pub db: f32,
    pub on: bool,
}

impl Band {
    pub fn new(kind: Filter, freq: f32, q: f32, db: f32) -> Band {
        Band { kind, freq, q, db, on: true }
    }
}

/// Equalizzatore parametrico a N bande in serie.
pub struct Eq {
    rate: f32,
    bands: Vec<Band>,
    f: Vec<Biquad>,
}

impl Eq {
    pub fn new(rate: f32, bands: &[Band]) -> Eq {
        let f = bands.iter().map(|b| Biquad::new(Coefs::new(b.kind, rate, b.freq, b.q, b.db))).collect();
        Eq { rate, bands: bands.to_vec(), f }
    }

    pub fn bands(&self) -> &[Band] {
        &self.bands
    }

    /// Cambia una banda senza azzerarne lo stato (niente clic).
    pub fn set(&mut self, i: usize, b: Band) {
        self.bands[i] = b;
        self.f[i].c = Coefs::new(b.kind, self.rate, b.freq, b.q, b.db);
    }

    /// Risposta complessiva (dB) a `f`, per disegnare la curva.
    pub fn response(&self, f: f32) -> f32 {
        self.bands.iter().zip(&self.f).filter(|(b, _)| b.on).map(|(_, q)| q.c.response(self.rate, f)).sum()
    }
}

impl Effect for Eq {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (b, f) in self.bands.iter().zip(self.f.iter_mut()) {
            if b.on {
                f.run(l, r);
            }
        }
    }
    fn reset(&mut self) {
        self.f.iter_mut().for_each(Biquad::reset);
    }
}

/// Centri delle 10 bande del grafico (ottave ISO).
pub const GRAPHIC_HZ: [f32; 10] = [31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

/// Preset del grafico: nome e guadagni in dB.
pub const PRESETS: [(&str, [i8; 10]); 10] = [
    ("Piatto", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("Rock", [5, 4, 3, 1, -1, -1, 1, 3, 4, 5]),
    ("Pop", [-1, 1, 3, 4, 3, 0, -1, -1, 0, 1]),
    ("Jazz", [3, 2, 1, 2, -1, -1, 0, 1, 2, 3]),
    ("Classica", [4, 3, 2, 1, -1, -1, 0, 2, 3, 4]),
    ("Dance", [6, 5, 2, 0, 0, -2, -1, 0, 3, 4]),
    ("Più bassi", [6, 5, 4, 2, 0, 0, 0, 0, 0, 0]),
    ("Più acuti", [0, 0, 0, 0, 0, 1, 2, 4, 5, 6]),
    ("Voce", [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1]),
    ("Loudness", [5, 3, 0, 0, -1, 0, -1, 0, 3, 4]),
];

/// Equalizzatore grafico a 10 bande (picchi a Q costante di un'ottava).
pub struct GraphicEq(pub Eq);

impl GraphicEq {
    pub fn new(rate: f32) -> Self {
        GraphicEq(Eq::new(rate, &GRAPHIC_HZ.map(|f| Band::new(Filter::Peak, f, 1.41, 0.0))))
    }

    pub fn set_gain(&mut self, i: usize, db: f32) {
        let b = self.0.bands[i];
        self.0.set(i, Band { db: db.clamp(-24.0, 24.0), ..b });
    }

    pub fn gains(&self) -> [f32; 10] {
        core::array::from_fn(|i| self.0.bands[i].db)
    }

    /// Applica un preset per nome; falso se non esiste.
    pub fn preset(&mut self, name: &str) -> bool {
        let Some((_, g)) = PRESETS.iter().find(|p| p.0 == name) else { return false };
        for (i, &d) in g.iter().enumerate() {
            self.set_gain(i, d as f32);
        }
        true
    }
}

impl Effect for GraphicEq {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.0.process(l, r)
    }
    fn reset(&mut self) {
        self.0.reset()
    }
}

// ------------------------------------------------------------------ dinamica

/// Compressore stereo collegato, rilevatore di picco, ginocchio morbido.
pub struct Compressor {
    pub threshold: f32,
    pub ratio: f32,
    pub knee: f32,
    pub makeup: f32,
    att: f32,
    rel: f32,
    rate: f32,
    env: f32,
    /// Riduzione di guadagno attuale (dB, ≤ 0), per lo strumento.
    pub reduction: f32,
}

impl Compressor {
    pub fn new(rate: f32) -> Self {
        let mut c = Compressor { threshold: -18.0, ratio: 4.0, knee: 6.0, makeup: 0.0, att: 0.0, rel: 0.0, rate, env: 0.0, reduction: 0.0 };
        c.times(10.0, 120.0);
        c
    }

    pub fn times(&mut self, attack_ms: f32, release_ms: f32) {
        self.att = follow(self.rate, attack_ms);
        self.rel = follow(self.rate, release_ms);
    }

    /// Curva statica: riduzione (dB) per un livello d'ingresso `x` dB.
    pub fn curve(&self, x: f32) -> f32 {
        let (o, k, s) = (x - self.threshold, self.knee.max(0.0), 1.0 / self.ratio.max(1.0) - 1.0);
        if 2.0 * o <= -k {
            0.0
        } else if 2.0 * o < k {
            s * (o + k / 2.0) * (o + k / 2.0) / (2.0 * k)
        } else {
            s * o
        }
    }
}

impl Effect for Compressor {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let quiet = db(self.threshold - self.knee * 0.5);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = a.abs().max(b.abs());
            let t = if x <= quiet { 0.0 } else { self.curve(to_db(x)) };
            let k = if t < self.env { self.att } else { self.rel };
            self.env = t + (self.env - t) * k;
            let g = db(self.env + self.makeup);
            *a *= g;
            *b *= g;
        }
        self.reduction = self.env;
    }
    fn reset(&mut self) {
        self.env = 0.0;
    }
}

/// Limitatore brickwall con lookahead: l'uscita non supera mai `ceiling`.
/// Il guadagno è il minimo su una finestra futura, rilasciato piano e
/// smussato con una media mobile lunga quanto il lookahead (niente clic).
pub struct Limiter {
    pub ceiling: f32,
    la: usize,
    rel: f32,
    dl: Vec<[f32; 2]>,
    di: usize,
    /// Coda monotona (istante, guadagno) per il minimo a finestra scorrevole.
    q: Vec<(u64, f32)>,
    qh: usize,
    qn: usize,
    bx: Vec<f32>,
    bi: usize,
    sum: f64,
    t: u64,
    env: f32,
    pub reduction: f32,
}

impl Limiter {
    /// `ceiling_db` tetto, `lookahead_ms` (latenza), `release_ms`.
    pub fn new(rate: f32, ceiling_db: f32, lookahead_ms: f32, release_ms: f32) -> Self {
        let la = ((rate * lookahead_ms / 1000.0) as usize).max(1);
        Limiter {
            ceiling: db(ceiling_db),
            la,
            rel: follow(rate, release_ms),
            dl: vec![[0.0; 2]; la],
            di: 0,
            q: vec![(0, 1.0); la + 2],
            qh: 0,
            qn: 0,
            bx: vec![1.0; la + 1],
            bi: 0,
            sum: (la + 1) as f64,
            t: 0,
            env: 1.0,
            reduction: 0.0,
        }
    }

    /// Latenza in campioni.
    pub fn latency(&self) -> usize {
        self.la
    }
}

impl Effect for Limiter {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (cap, la) = (self.q.len(), self.la as u64);
        let mut low: f32 = 1.0;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = a.abs().max(b.abs());
            let g = if x > self.ceiling { self.ceiling / x } else { 1.0 };
            while self.qn > 0 && self.q[(self.qh + self.qn - 1) % cap].1 >= g {
                self.qn -= 1;
            }
            self.q[(self.qh + self.qn) % cap] = (self.t, g);
            self.qn += 1;
            while self.q[self.qh].0 + la < self.t {
                self.qh = (self.qh + 1) % cap;
                self.qn -= 1;
            }
            let held = self.q[self.qh].1;
            self.env = if held < self.env { held } else { held + (self.env - held) * self.rel };
            self.sum += (self.env - self.bx[self.bi]) as f64;
            self.bx[self.bi] = self.env;
            self.bi += 1;
            if self.bi == self.bx.len() {
                self.bi = 0;
                self.sum = self.bx.iter().map(|&v| v as f64).sum(); // niente deriva
            }
            let gain = (self.sum / self.bx.len() as f64) as f32;
            low = low.min(gain);
            let d = core::mem::replace(&mut self.dl[self.di], [*a, *b]);
            self.di = (self.di + 1) % self.dl.len();
            *a = d[0] * gain;
            *b = d[1] * gain;
            self.t += 1;
        }
        self.reduction = to_db(low);
    }
    fn reset(&mut self) {
        self.dl.fill([0.0; 2]);
        self.bx.fill(1.0);
        (self.qn, self.env, self.sum) = (0, 1.0, self.bx.len() as f64);
    }
}

/// Noise gate con isteresi di tempo (hold) e attenuazione massima `range`.
pub struct Gate {
    pub threshold: f32,
    pub range: f32,
    hold: usize,
    att: f32,
    rel: f32,
    det: f32,
    det_rel: f32,
    gain: f32,
    count: usize,
}

impl Gate {
    pub fn new(rate: f32, threshold_db: f32, range_db: f32, attack_ms: f32, hold_ms: f32, release_ms: f32) -> Self {
        Gate {
            threshold: threshold_db,
            range: range_db,
            hold: (rate * hold_ms / 1000.0) as usize,
            att: follow(rate, attack_ms),
            rel: follow(rate, release_ms),
            det: 0.0,
            det_rel: follow(rate, 20.0),
            gain: 0.0,
            count: 0,
        }
    }
}

impl Effect for Gate {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (thr, floor) = (db(self.threshold), db(self.range.min(0.0)));
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.det = a.abs().max(b.abs()).max(self.det * self.det_rel);
            if self.det > thr {
                self.count = self.hold + 1;
            } else {
                self.count = self.count.saturating_sub(1);
            }
            let t = if self.count > 0 { 1.0 } else { floor };
            let k = if t > self.gain { self.att } else { self.rel };
            self.gain = t + (self.gain - t) * k;
            *a *= self.gain;
            *b *= self.gain;
        }
    }
    fn reset(&mut self) {
        (self.det, self.gain, self.count) = (0.0, 0.0, 0);
    }
}

// ------------------------------------------------------------- linee di ritardo

/// Linea di ritardo circolare (lunghezza potenza di due).
#[derive(Clone)]
pub struct Line {
    b: Vec<f32>,
    w: usize,
}

impl Line {
    /// Ritardo massimo `max` campioni.
    pub fn new(max: usize) -> Self {
        Line { b: vec![0.0; (max + 3).next_power_of_two()], w: 0 }
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        let m = self.b.len() - 1;
        self.b[self.w] = x;
        self.w = (self.w + 1) & m;
    }

    /// Valore di `d` campioni fa (1 = l'ultimo spinto), interpolato se frazionario.
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let m = self.b.len() - 1;
        let d = d.clamp(1.0, (m - 1) as f32);
        let i = d as usize;
        let a = d - i as f32;
        let x0 = self.b[self.w.wrapping_sub(i) & m];
        let x1 = self.b[self.w.wrapping_sub(i + 1) & m];
        x0 + (x1 - x0) * a
    }

    /// Valore di `d` campioni fa, senza interpolare.
    #[inline]
    pub fn at(&self, d: usize) -> f32 {
        self.b[self.w.wrapping_sub(d) & (self.b.len() - 1)]
    }

    pub fn clear(&mut self) {
        self.b.fill(0.0);
    }
}

/// Eco stereo o ping-pong, con smorzamento degli acuti nella retroazione.
pub struct Delay {
    l: Line,
    r: Line,
    rate: f32,
    /// Tempo di ritardo in secondi (cambia con una rampa morbida).
    pub time: f32,
    pub feedback: f32,
    pub mix: f32,
    pub ping_pong: bool,
    damp: f32,
    lp: [f32; 2],
    cur: f32,
}

impl Delay {
    /// `max_s`: ritardo massimo in secondi.
    pub fn new(rate: f32, max_s: f32, time: f32, feedback: f32, mix: f32) -> Self {
        let n = (rate * max_s) as usize + 2;
        let mut d = Delay { l: Line::new(n), r: Line::new(n), rate, time, feedback, mix, ping_pong: false, damp: 1.0, lp: [0.0; 2], cur: time * rate };
        d.set_damp(6000.0);
        d
    }

    /// Frequenza di taglio dello smorzamento nelle ripetizioni.
    pub fn set_damp(&mut self, hz: f32) {
        self.damp = 1.0 - exp(-TAU * hz / self.rate);
    }

    /// Secondi di `beats` battute a `bpm`, per il ritardo a tempo.
    pub fn beats(bpm: f32, beats: f32) -> f32 {
        60.0 / bpm.max(1.0) * beats
    }
}

impl Effect for Delay {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let target = (self.time * self.rate).max(1.0);
        let fb = self.feedback.clamp(0.0, 0.98);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.cur += (target - self.cur) * 0.0005;
            let (dl, dr) = (self.l.read(self.cur), self.r.read(self.cur));
            self.lp[0] += (dl - self.lp[0]) * self.damp;
            self.lp[1] += (dr - self.lp[1]) * self.damp;
            if self.ping_pong {
                self.l.push(0.5 * (*a + *b) + fb * self.lp[1]);
                self.r.push(fb * self.lp[0]);
            } else {
                self.l.push(*a + fb * self.lp[0]);
                self.r.push(*b + fb * self.lp[1]);
            }
            *a += (dl - *a) * self.mix;
            *b += (dr - *b) * self.mix;
        }
    }
    fn reset(&mut self) {
        self.l.clear();
        self.r.clear();
        self.lp = [0.0; 2];
    }
}

// ------------------------------------------------------------------- Freeverb

struct Comb {
    b: Vec<f32>,
    i: usize,
    store: f32,
}

impl Comb {
    #[inline]
    fn tick(&mut self, x: f32, fb: f32, damp: f32) -> f32 {
        let y = self.b[self.i];
        self.store = y * (1.0 - damp) + self.store * damp;
        if self.store.abs() < 1e-20 {
            self.store = 0.0;
        }
        self.b[self.i] = x + self.store * fb;
        self.i = if self.i + 1 == self.b.len() { 0 } else { self.i + 1 };
        y
    }
}

struct AllPass {
    b: Vec<f32>,
    i: usize,
}

impl AllPass {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let bo = self.b[self.i];
        self.b[self.i] = x + bo * 0.5;
        self.i = if self.i + 1 == self.b.len() { 0 } else { self.i + 1 };
        bo - x
    }
}

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS: [usize; 4] = [556, 441, 341, 225];

/// Riverbero Freeverb (Jezar): 8 comb smorzati e 4 allpass per lato.
pub struct Reverb {
    comb: [[Comb; 8]; 2],
    ap: [[AllPass; 4]; 2],
    /// Dimensione della stanza, 0..1.
    pub room: f32,
    /// Smorzamento degli acuti, 0..1.
    pub damp: f32,
    /// Livelli lineari: `wet` 1/3 è il valore classico, `dry` 1 lascia il segnale.
    pub wet: f32,
    pub dry: f32,
    /// Apertura stereo, 0..1.
    pub width: f32,
    /// Coda infinita.
    pub freeze: bool,
}

impl Reverb {
    pub fn new(rate: f32) -> Self {
        let k = rate / 44100.0;
        let len = |n: usize, s: usize| (((n + s) as f32 * k) as usize).max(1);
        Reverb {
            comb: core::array::from_fn(|c| core::array::from_fn(|i| Comb { b: vec![0.0; len(COMBS[i], 23 * c)], i: 0, store: 0.0 })),
            ap: core::array::from_fn(|c| core::array::from_fn(|i| AllPass { b: vec![0.0; len(ALLPASS[i], 23 * c)], i: 0 })),
            room: 0.5,
            damp: 0.5,
            wet: 1.0 / 3.0,
            dry: 1.0,
            width: 1.0,
            freeze: false,
        }
    }
}

impl Effect for Reverb {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (gain, fb, damp) = if self.freeze { (0.0, 1.0, 0.0) } else { (0.015, self.room.clamp(0.0, 1.0) * 0.28 + 0.7, self.damp.clamp(0.0, 1.0) * 0.4) };
        let w1 = self.wet * 3.0 * (self.width / 2.0 + 0.5);
        let w2 = self.wet * 3.0 * ((1.0 - self.width) / 2.0);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = (*a + *b) * gain;
            let mut o = [0.0f32; 2];
            for (c, o) in o.iter_mut().enumerate() {
                *o = self.comb[c].iter_mut().map(|k| k.tick(x, fb, damp)).sum();
                for p in self.ap[c].iter_mut() {
                    *o = p.tick(*o);
                }
            }
            *a = o[0] * w1 + o[1] * w2 + *a * self.dry;
            *b = o[1] * w1 + o[0] * w2 + *b * self.dry;
        }
    }
    fn reset(&mut self) {
        for c in self.comb.iter_mut().flatten() {
            c.b.fill(0.0);
            c.store = 0.0;
        }
        for p in self.ap.iter_mut().flatten() {
            p.b.fill(0.0);
        }
    }
}

// ------------------------------------------------------------- modulazione

/// Chorus e flanger: ritardo modulato da un LFO sinusoidale (destro a 90°).
pub struct Chorus {
    l: Line,
    r: Line,
    rate: f32,
    ph: f32,
    /// Velocità dell'LFO (Hz).
    pub speed: f32,
    /// Ritardo minimo e profondità (secondi).
    pub base: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Chorus {
    fn with(rate: f32, speed: f32, base: f32, depth: f32, feedback: f32) -> Self {
        let n = (rate * 0.05) as usize;
        Chorus { l: Line::new(n), r: Line::new(n), rate, ph: 0.0, speed, base, depth, feedback, mix: 0.5 }
    }
    pub fn new(rate: f32) -> Self {
        Self::with(rate, 0.8, 0.012, 0.006, 0.0)
    }
    pub fn flanger(rate: f32) -> Self {
        Self::with(rate, 0.25, 0.0005, 0.003, 0.7)
    }
}

impl Effect for Chorus {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let fb = self.feedback.clamp(-0.95, 0.95);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph = fract(self.ph + self.speed / self.rate);
            let (s, c) = sincos(TAU * self.ph);
            let dl = (self.base + self.depth * (0.5 + 0.5 * s)) * self.rate;
            let dr = (self.base + self.depth * (0.5 + 0.5 * c)) * self.rate;
            let (yl, yr) = (self.l.read(dl), self.r.read(dr));
            self.l.push(*a + fb * yl);
            self.r.push(*b + fb * yr);
            *a += (yl - *a) * self.mix;
            *b += (yr - *b) * self.mix;
        }
    }
    fn reset(&mut self) {
        self.l.clear();
        self.r.clear();
    }
}

/// Phaser a `stages` allpass del primo ordine (massimo 12), spazzati in modo esponenziale.
pub struct Phaser {
    rate: f32,
    ph: f32,
    pub speed: f32,
    pub lo: f32,
    pub hi: f32,
    pub feedback: f32,
    pub mix: f32,
    pub stages: usize,
    ap: [[(f32, f32); 12]; 2],
    last: [f32; 2],
}

impl Phaser {
    pub fn new(rate: f32) -> Self {
        Phaser { rate, ph: 0.0, speed: 0.5, lo: 200.0, hi: 1600.0, feedback: 0.5, mix: 0.5, stages: 6, ap: [[(0.0, 0.0); 12]; 2], last: [0.0; 2] }
    }
}

impl Effect for Phaser {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let span = log2(self.hi.max(self.lo + 1.0) / self.lo.max(1.0));
        let n = self.stages.min(12);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph = fract(self.ph + self.speed / self.rate);
            let (s, c) = sincos(TAU * self.ph);
            for (ch, (x, m)) in [(a, s), (b, c)].into_iter().enumerate() {
                let t = tan(PI * (self.lo * exp2(span * (0.5 + 0.5 * m))).min(self.rate * 0.45) / self.rate);
                let k = (t - 1.0) / (t + 1.0);
                let mut v = *x + self.feedback.clamp(-0.95, 0.95) * self.last[ch];
                for st in self.ap[ch][..n].iter_mut() {
                    let y = k * v + st.0 - k * st.1;
                    *st = (v, y);
                    v = y;
                }
                self.last[ch] = v;
                *x += (v - *x) * self.mix;
            }
        }
    }
    fn reset(&mut self) {
        self.ap = [[(0.0, 0.0); 12]; 2];
        self.last = [0.0; 2];
    }
}

/// Tremolo (o autopan se `pan`).
pub struct Tremolo {
    rate: f32,
    ph: f32,
    pub speed: f32,
    pub depth: f32,
    pub pan: bool,
}

impl Tremolo {
    pub fn new(rate: f32, speed: f32, depth: f32) -> Self {
        Tremolo { rate, ph: 0.0, speed, depth, pan: false }
    }
}

impl Effect for Tremolo {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph = fract(self.ph + self.speed / self.rate);
            let m = 0.5 + 0.5 * sin(TAU * self.ph);
            *a *= 1.0 - self.depth * m;
            *b *= 1.0 - self.depth * if self.pan { 1.0 - m } else { m };
        }
    }
}

// -------------------------------------------------------------- saturazione

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// tanh: overdrive morbido.
    Soft,
    /// Taglio netto: distorsione.
    Hard,
    /// Asimmetrica: armoniche pari, fuzz.
    Fuzz,
}

/// ln cosh x, con la serie vicino allo zero (dove la formula cancella).
fn lncosh(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.5 {
        let x2 = x * x;
        x2 * (0.5 - x2 * (1.0 / 12.0 - x2 * (1.0 / 45.0 - x2 * (17.0 / 2520.0))))
    } else {
        a + ln(1.0 + exp(-2.0 * a)) - LN_2
    }
}

fn shape(s: Shape, x: f32) -> f32 {
    match s {
        Shape::Soft => tanh(x),
        Shape::Hard => x.clamp(-1.0, 1.0),
        Shape::Fuzz => if x >= 0.0 { tanh(x) } else { 0.6 * tanh(x / 0.6) },
    }
}

/// Primitiva di `shape`, per l'antialiasing ADAA del primo ordine.
fn anti(s: Shape, x: f32) -> f32 {
    match s {
        Shape::Soft => lncosh(x),
        Shape::Hard => if x.abs() <= 1.0 { 0.5 * x * x } else { x.abs() - 0.5 },
        Shape::Fuzz => if x >= 0.0 { lncosh(x) } else { 0.36 * lncosh(x / 0.6) },
    }
}

/// Saturatore: filtro d'ingresso, guadagno, curva con ADAA, tono, blocco DC, livello.
pub struct Drive {
    pub shape: Shape,
    /// Guadagno lineare prima della curva e livello d'uscita.
    pub gain: f32,
    pub level: f32,
    pre: Biquad,
    tone: Biquad,
    dc: Biquad,
    st: [(f32, f32); 2],
    rate: f32,
}

impl Drive {
    pub fn new(rate: f32, shape: Shape, drive_db: f32, tone_hz: f32, level_db: f32) -> Self {
        Drive {
            shape,
            gain: db(drive_db),
            level: db(level_db),
            pre: Biquad::new(Coefs::new(Filter::HighPass, rate, 60.0, 0.7, 0.0)),
            tone: Biquad::new(Coefs::new(Filter::LowPass, rate, tone_hz, 0.7, 0.0)),
            dc: Biquad::new(Coefs::new(Filter::HighPass, rate, 10.0, 0.7, 0.0)),
            st: [(0.0, 0.0); 2],
            rate,
        }
    }

    pub fn set_tone(&mut self, hz: f32) {
        self.tone.c = Coefs::new(Filter::LowPass, self.rate, hz, 0.7, 0.0);
    }
}

impl Effect for Drive {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.pre.run(l, r);
        for (ch, buf) in [l.iter_mut(), r.iter_mut()].into_iter().enumerate() {
            let st = &mut self.st[ch];
            for x in buf {
                let v = *x * self.gain;
                let f = anti(self.shape, v);
                let d = v - st.0;
                *x = if d.abs() > 1e-3 { (f - st.1) / d } else { shape(self.shape, 0.5 * (v + st.0)) };
                *st = (v, f);
            }
        }
        self.tone.run(l, r);
        self.dc.run(l, r);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= self.level;
        }
    }
    fn reset(&mut self) {
        self.st = [(0.0, 0.0); 2];
        for b in [&mut self.pre, &mut self.tone, &mut self.dc] {
            b.reset();
        }
    }
}

/// Casse simulate (risposte tipiche fatte di biquad).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cab {
    Off,
    /// Combo 1×12".
    Combo,
    /// Testata con cassa 4×12".
    Stack,
    /// Cassa per basso 8×10".
    Bass,
}

fn cab(c: Cab) -> Vec<Band> {
    use Filter::*;
    let b = Band::new;
    match c {
        Cab::Off => Vec::new(),
        Cab::Combo => vec![b(HighPass, 90.0, 0.7, 0.0), b(Peak, 120.0, 1.0, 3.0), b(Peak, 1200.0, 1.2, 2.0), b(Peak, 2600.0, 1.5, -4.0), b(LowPass, 5000.0, 0.7, 0.0), b(LowPass, 5500.0, 0.6, 0.0)],
        Cab::Stack => vec![b(HighPass, 70.0, 0.7, 0.0), b(Peak, 100.0, 1.0, 4.0), b(Peak, 400.0, 1.0, -3.0), b(Peak, 1800.0, 1.2, 3.0), b(LowPass, 4000.0, 0.7, 0.0), b(LowPass, 4500.0, 0.6, 0.0)],
        Cab::Bass => vec![b(HighPass, 40.0, 0.7, 0.0), b(Peak, 80.0, 1.0, 3.0), b(Peak, 800.0, 1.0, -2.0), b(LowPass, 3000.0, 0.7, 0.0), b(LowPass, 3500.0, 0.6, 0.0)],
    }
}

/// Amplificatore: saturazione, toni (bassi, medi, alti, presenza) e cassa.
pub struct Amp {
    pub drive: Drive,
    tone: Eq,
    cab: Eq,
    pub master: f32,
}

impl Amp {
    pub fn new(rate: f32, gain_db: f32, shape: Shape, c: Cab) -> Self {
        use Filter::*;
        let tone = Eq::new(rate, &[Band::new(LowShelf, 120.0, 0.7, 0.0), Band::new(Peak, 700.0, 0.7, 0.0), Band::new(HighShelf, 2500.0, 0.7, 0.0), Band::new(HighShelf, 5000.0, 0.7, 0.0)]);
        Amp { drive: Drive::new(rate, shape, gain_db, 9000.0, -gain_db * 0.4), tone, cab: Eq::new(rate, &cab(c)), master: 1.0 }
    }
    pub fn clean(rate: f32) -> Self {
        Self::new(rate, 3.0, Shape::Soft, Cab::Combo)
    }
    pub fn crunch(rate: f32) -> Self {
        Self::new(rate, 18.0, Shape::Soft, Cab::Combo)
    }
    pub fn lead(rate: f32) -> Self {
        Self::new(rate, 32.0, Shape::Hard, Cab::Stack)
    }
    pub fn bass(rate: f32) -> Self {
        Self::new(rate, 8.0, Shape::Fuzz, Cab::Bass)
    }

    /// Controlli di tono in dB.
    pub fn tone(&mut self, bass: f32, mid: f32, treble: f32, presence: f32) {
        for (i, g) in [bass, mid, treble, presence].into_iter().enumerate() {
            let b = self.tone.bands[i];
            self.tone.set(i, Band { db: g.clamp(-15.0, 15.0), ..b });
        }
    }
}

impl Effect for Amp {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.drive.process(l, r);
        self.tone.process(l, r);
        self.cab.process(l, r);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= self.master;
        }
    }
    fn reset(&mut self) {
        self.drive.reset();
        self.tone.reset();
        self.cab.reset();
    }
}

/// Riduzione di bit e di frequenza di campionamento.
pub struct Crusher {
    /// Bit di risoluzione (1..24, anche frazionari).
    pub bits: f32,
    /// Fattore di sottocampionamento (≥ 1, anche frazionario).
    pub down: f32,
    pub mix: f32,
    ph: f32,
    hold: [f32; 2],
}

impl Crusher {
    pub fn new(bits: f32, down: f32) -> Self {
        Crusher { bits, down, mix: 1.0, ph: f32::MAX, hold: [0.0; 2] }
    }
}

impl Effect for Crusher {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let step = exp2(1.0 - self.bits.clamp(1.0, 24.0));
        let down = self.down.max(1.0);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph += 1.0;
            if self.ph >= down {
                self.ph = (self.ph - down).min(down);
                self.hold = [*a, *b].map(|x| floor(x / step + 0.5) * step);
            }
            *a += (self.hold[0] - *a) * self.mix;
            *b += (self.hold[1] - *b) * self.mix;
        }
    }
}

/// Pitch shift in tempo reale: due letture di una linea di ritardo che
/// scorrono a velocità diversa, incrociate con finestra di Hann.
pub struct PitchShift {
    l: Line,
    r: Line,
    win: f32,
    ph: f32,
    /// Semitoni (±24).
    pub semis: f32,
    pub mix: f32,
}

impl PitchShift {
    pub fn new(rate: f32, semis: f32) -> Self {
        let win = (rate * 0.05) as usize;
        PitchShift { l: Line::new(win + 4), r: Line::new(win + 4), win: win as f32, ph: 0.0, semis, mix: 1.0 }
    }
}

impl Effect for PitchShift {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let step = (1.0 - exp2(self.semis.clamp(-24.0, 24.0) / 12.0)) / self.win;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.l.push(*a);
            self.r.push(*b);
            self.ph = fract(self.ph + step);
            let p2 = fract(self.ph + 0.5);
            let (d1, d2) = (1.0 + self.ph * self.win, 1.0 + p2 * self.win);
            let g1 = 0.5 - 0.5 * cos(TAU * self.ph);
            let g2 = 1.0 - g1;
            let yl = self.l.read(d1) * g1 + self.l.read(d2) * g2;
            let yr = self.r.read(d1) * g1 + self.r.read(d2) * g2;
            *a += (yl - *a) * self.mix;
            *b += (yr - *b) * self.mix;
        }
    }
    fn reset(&mut self) {
        self.l.clear();
        self.r.clear();
    }
}

// ------------------------------------------------------------- time stretch

/// Arrotondamento all'intero più vicino (f64 non ha `round` senza std).
fn rnd(x: f64) -> i64 {
    let y = x + 0.5;
    let i = y as i64;
    if (i as f64) > y { i - 1 } else { i }
}

/// Time stretch WSOLA in streaming: cambia la durata senza cambiare
/// l'intonazione. `speed` 2 = metà durata, 0.5 = doppia (0.25..4).
/// Fotogrammi interleaved; finestre di 40 ms con sovrapposizione al 50% e
/// ricerca ±12 ms del punto più somigliante alla continuazione naturale.
pub struct Stretch {
    ch: usize,
    n: usize,
    hs: usize,
    tol: usize,
    speed: f64,
    win: Vec<f32>,
    inb: Vec<f32>,
    len: usize,
    base: i64,
    pos: f64,
    prev: Option<i64>,
    acc: Vec<f32>,
    ready: Vec<f32>,
    pend: usize,
    off: usize,
    skip: usize,
    fin: bool,
    due: f64,
    made: u64,
}

impl Stretch {
    pub fn new(channels: usize, rate: u32, speed: f32) -> Self {
        let ch = channels.max(1);
        let n = ((rate as usize * 4 / 100) & !1).max(64);
        let (hs, tol) = (n / 2, (rate as usize * 12 / 1000).max(8));
        let win = (0..n).map(|j| 0.5 - 0.5 * cos(TAU * j as f32 / n as f32)).collect();
        let cap = 4 * n + 2 * tol + 64;
        Stretch {
            ch,
            n,
            hs,
            tol,
            speed: (speed as f64).clamp(0.25, 4.0),
            win,
            inb: vec![0.0; cap * ch],
            len: 0,
            base: 0,
            pos: -(hs as f64),
            prev: None,
            acc: vec![0.0; n * ch],
            ready: vec![0.0; hs * ch],
            pend: 0,
            off: 0,
            skip: hs,
            fin: false,
            due: 0.0,
            made: 0,
        }
    }

    pub fn set_speed(&mut self, s: f32) {
        self.speed = (s as f64).clamp(0.25, 4.0);
    }

    pub fn reset(&mut self) {
        self.len = 0;
        self.base = 0;
        self.pos = -(self.hs as f64);
        self.prev = None;
        self.acc.fill(0.0);
        (self.pend, self.off, self.skip, self.fin, self.due, self.made) = (0, 0, self.hs, false, 0.0, 0);
    }

    fn mono(&self, at: i64) -> f32 {
        let k = at - self.base;
        if k < 0 || k >= self.len as i64 {
            return 0.0;
        }
        self.inb[k as usize * self.ch..][..self.ch].iter().sum()
    }

    /// Somiglianza (correlazione normalizzata) fra la continuazione naturale e il candidato.
    fn score(&self, t0: i64, c0: i64, step: usize) -> f32 {
        let (mut xy, mut yy) = (0.0, 1e-9);
        for j in (0..self.hs as i64).step_by(step) {
            let (t, c) = (self.mono(t0 + j), self.mono(c0 + j));
            xy += t * c;
            yy += c * c;
        }
        xy / sqrt(yy)
    }

    fn synth(&mut self) {
        let p = rnd(self.pos);
        let q = match self.prev {
            None => p,
            Some(prev) => {
                let t0 = prev + self.hs as i64;
                let tol = (self.tol / 4 * 4) as i64;
                let mut best = (self.score(t0, p, 4), 0);
                for d in (-tol..=tol).step_by(4) {
                    let s = self.score(t0, p + d, 4);
                    if s > best.0 {
                        best = (s, d);
                    }
                }
                let c = best.1;
                let mut fine = (self.score(t0, p + c, 1), c);
                for d in c - 3..=c + 3 {
                    let s = self.score(t0, p + d, 1);
                    if s > fine.0 {
                        fine = (s, d);
                    }
                }
                p + fine.1
            }
        };
        let ch = self.ch;
        for j in 0..self.n {
            let k = q + j as i64 - self.base;
            if k >= 0 && (k as usize) < self.len {
                let w = self.win[j];
                for c in 0..ch {
                    self.acc[j * ch + c] += w * self.inb[k as usize * ch + c];
                }
            }
        }
        let h = self.hs * ch;
        self.ready.copy_from_slice(&self.acc[..h]);
        self.acc.copy_within(h.., 0);
        self.acc[self.n * ch - h..].fill(0.0);
        (self.pend, self.off) = (self.hs, 0);
        self.prev = Some(q);
        self.pos += self.hs as f64 * self.speed;
    }

    /// Consuma ingresso e scrive uscita finché può: (fotogrammi letti, scritti).
    pub fn process(&mut self, input: &[f32], out: &mut [f32]) -> (usize, usize) {
        let ch = self.ch;
        let (mut i, mut o) = (0, 0);
        loop {
            if self.pend > 0 {
                if self.skip > 0 {
                    let k = self.skip.min(self.pend);
                    (self.skip, self.pend, self.off) = (self.skip - k, self.pend - k, self.off + k);
                    continue;
                }
                let mut k = self.pend.min((out.len() - o * ch) / ch);
                if self.fin {
                    k = k.min((rnd(self.due) as u64).saturating_sub(self.made) as usize);
                }
                if k == 0 {
                    break;
                }
                out[o * ch..(o + k) * ch].copy_from_slice(&self.ready[self.off * ch..(self.off + k) * ch]);
                (self.pend, self.off, self.made) = (self.pend - k, self.off + k, self.made + k as u64);
                o += k;
                continue;
            }
            let p = rnd(self.pos);
            if self.fin {
                if self.made >= rnd(self.due) as u64 {
                    break;
                }
                self.synth();
                continue;
            }
            if self.base + self.len as i64 >= p + (self.tol + self.n) as i64 {
                self.synth();
                continue;
            }
            if i * ch >= input.len() {
                break;
            }
            // Scarta ciò che non serve più e accoda l'ingresso.
            let keep = self.prev.map_or(p - self.tol as i64, |q| (q + self.hs as i64).min(p - self.tol as i64));
            let drop = (keep - self.base).clamp(0, self.len as i64) as usize;
            if drop > 0 {
                self.inb.copy_within(drop * ch..self.len * ch, 0);
                self.len -= drop;
                self.base += drop as i64;
            }
            let k = (self.inb.len() / ch - self.len).min(input.len() / ch - i);
            if k == 0 {
                break;
            }
            self.inb[self.len * ch..(self.len + k) * ch].copy_from_slice(&input[i * ch..(i + k) * ch]);
            self.len += k;
            i += k;
            self.due += k as f64 / self.speed;
        }
        (i, o)
    }

    /// Fine del flusso: produce la coda. Va richiamata finché scrive qualcosa.
    pub fn finish(&mut self, out: &mut [f32]) -> usize {
        self.fin = true;
        self.process(&[], out).1
    }
}

// ----------------------------------------------------------------- loudness

/// Misura di loudness ITU BS.1770-4 / EBU R128 (mono o stereo): momentanea
/// (400 ms), a breve termine (3 s), integrata con gate assoluto (-70 LUFS) e
/// relativo (-10 LU), picco campione. Il gate usa un istogramma da 0,1 LU:
/// memoria fissa per qualsiasi durata.
pub struct Loudness {
    ch: usize,
    k: [Biquad; 2],
    sub: usize,
    cnt: usize,
    acc: f64,
    ring: [f64; 30],
    ri: usize,
    filled: usize,
    hist: Vec<(u32, f64)>,
    peak: f32,
}

fn lufs(z: f64) -> f32 {
    if z <= 0.0 { -200.0 } else { -0.691 + 10.0 * log10(z as f32) }
}

/// I due filtri della BS.1770, per qualsiasi frequenza: mensola acuta e passa-alto.
pub(super) fn kweight(fs: f32) -> [Biquad; 2] {
    let (f0, g, q) = (1_681.974_5f32, 3.999_843_9f32, 0.707_175_25f32);
    let k = tan(PI * f0 / fs) as f64;
    let vh = db(g) as f64;
    let vb = pow(vh as f32, 0.499_666_77) as f64;
    let a0 = 1.0 + k / q as f64 + k * k;
    let pre = Coefs {
        b: [(vh + vb * k / q as f64 + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q as f64 + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q as f64 + k * k) / a0],
    };
    let (f0, q) = (38.135_47f32, 0.500_327f64);
    let k = tan(PI * f0 / fs) as f64;
    let d = 1.0 + k / q + k * k;
    let rlb = Coefs { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d] };
    [Biquad::new(pre), Biquad::new(rlb)]
}

impl Loudness {
    pub fn new(rate: u32, channels: usize) -> Self {
        Loudness {
            ch: channels.clamp(1, 2),
            k: kweight(rate as f32),
            sub: (rate as usize / 10).max(1),
            cnt: 0,
            acc: 0.0,
            ring: [0.0; 30],
            ri: 0,
            filled: 0,
            hist: vec![(0, 0.0); 800],
            peak: 0.0,
        }
    }

    /// Accoda campioni planari (`r` ignorato in mono).
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        for i in 0..l.len() {
            let mut z = 0.0;
            for c in 0..self.ch {
                let x = if c == 0 { l[i] } else { r.get(i).copied().unwrap_or(0.0) };
                self.peak = self.peak.max(x.abs());
                let v = self.k[0].tick(c, x);
                let y = self.k[1].tick(c, v) as f64;
                z += y * y;
            }
            self.acc += z;
            self.cnt += 1;
            if self.cnt == self.sub {
                self.ring[self.ri] = self.acc / self.sub as f64;
                self.ri = (self.ri + 1) % 30;
                self.filled += 1;
                (self.acc, self.cnt) = (0.0, 0);
                if self.filled >= 4 {
                    let z = self.mean(4);
                    let l = lufs(z);
                    if l >= -70.0 {
                        let b = &mut self.hist[(((l + 70.0) * 10.0) as usize).min(799)];
                        b.0 += 1;
                        b.1 += z;
                    }
                }
            }
        }
    }

    /// Accoda un `Pcm` intero (i primi due canali).
    pub fn push_pcm(&mut self, p: &crate::Pcm) {
        let ch = p.channels.max(1) as usize;
        let mut buf = [[0f32; 256]; 2];
        for f in p.data.chunks(ch * 256) {
            let n = f.len() / ch;
            for i in 0..n {
                buf[0][i] = f[i * ch] as f32 / 32768.0;
                buf[1][i] = f[i * ch + (ch > 1) as usize] as f32 / 32768.0;
            }
            let [l, r] = &buf;
            self.push(&l[..n], &r[..n]);
        }
    }

    fn mean(&self, n: usize) -> f64 {
        let n = n.min(self.filled).max(1);
        (0..n).map(|k| self.ring[(self.ri + 30 - 1 - k) % 30]).sum::<f64>() / n as f64
    }

    /// Ultimi 400 ms (LUFS).
    pub fn momentary(&self) -> f32 {
        lufs(self.mean(4))
    }

    /// Ultimi 3 s (LUFS).
    pub fn short_term(&self) -> f32 {
        lufs(self.mean(30))
    }

    /// Loudness integrata (LUFS; -200 se non c'è nulla sopra il gate).
    pub fn integrated(&self) -> f32 {
        let (n, e) = self.hist.iter().fold((0u64, 0.0), |s, b| (s.0 + b.0 as u64, s.1 + b.1));
        if n == 0 {
            return -200.0;
        }
        let thr = lufs(e / n as f64) - 10.0;
        let (n, e) = self.hist.iter().enumerate().filter(|(i, _)| -70.0 + (*i as f32 + 0.5) / 10.0 >= thr).fold((0u64, 0.0), |s, (_, b)| (s.0 + b.0 as u64, s.1 + b.1));
        if n == 0 { -200.0 } else { lufs(e / n as f64) }
    }

    /// Picco campione (dBFS).
    pub fn peak(&self) -> f32 {
        to_db(self.peak)
    }

    /// Guadagno ReplayGain 2.0 (riferimento -18 LUFS), in dB.
    pub fn replay_gain(&self) -> f32 {
        let l = self.integrated();
        if l <= -200.0 { 0.0 } else { -18.0 - l }
    }
}

impl Effect for Loudness {
    /// Misura senza toccare il segnale.
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.push(l, r);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const FS: f32 = 48000.0;

    fn sine(f: f32, a: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (a as f64 * (std::f64::consts::TAU * f as f64 * i as f64 / FS as f64).sin()) as f32).collect()
    }

    fn noise(seed: u32, a: f32, n: usize) -> Vec<f32> {
        let mut g = Rng(seed);
        (0..n).map(|_| g.f() * a).collect()
    }

    /// Ampiezza della componente a `f` (Goertzel).
    fn tone_at(x: &[f32], f: f32) -> f32 {
        let w = std::f64::consts::TAU * f as f64 / FS as f64;
        let (mut s1, mut s2) = (0f64, 0f64);
        for &v in x {
            let s = v as f64 + 2.0 * w.cos() * s1 - s2;
            (s2, s1) = (s1, s);
        }
        ((s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt() * 2.0 / x.len() as f64) as f32
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    fn run(fx: &mut dyn Effect, l: &[f32], r: &[f32], block: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            fx.process(a, b);
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        (l, r)
    }

    fn mono(fx: &mut dyn Effect, x: &[f32]) -> Vec<f32> {
        run(fx, x, x, 256).0
    }

    #[test]
    fn biquad_matches_response() {
        use Filter::*;
        for kind in [LowPass, HighPass, BandPass, Notch, Peak, LowShelf, HighShelf, AllPass] {
            let c = Coefs::new(kind, FS, 1000.0, 0.9, 6.0);
            for f in [50.0, 300.0, 1000.0, 2500.0, 12000.0] {
                if kind == Notch && f == 1000.0 {
                    continue;
                }
                let mut b = Biquad::new(c);
                let y = mono(&mut b, &sine(f, 0.5, 48000));
                let got = 20.0 * (tone_at(&y[24000..], f) / 0.5).log10();
                let want = c.response(FS, f);
                assert!((got - want).abs() < 0.05, "{kind:?} {f}: {got} {want}");
            }
        }
        let lp = Coefs::new(LowPass, FS, 1000.0, core::f32::consts::FRAC_1_SQRT_2, 0.0);
        assert!(lp.response(FS, 100.0).abs() < 0.01 && (lp.response(FS, 1000.0) + 3.01).abs() < 0.02 && lp.response(FS, 10000.0) < -39.0);
        let pk = Coefs::new(Peak, FS, 1000.0, 1.0, 6.0);
        assert!((pk.response(FS, 1000.0) - 6.0).abs() < 0.01 && pk.response(FS, 20.0).abs() < 0.05);
        let ls = Coefs::new(LowShelf, FS, 200.0, 0.707, -9.0);
        assert!((ls.response(FS, 10.0) + 9.0).abs() < 0.1 && ls.response(FS, 10000.0).abs() < 0.05);
        let hs = Coefs::new(HighShelf, FS, 5000.0, 0.707, 4.0);
        assert!((hs.response(FS, 20000.0) - 4.0).abs() < 0.2 && hs.response(FS, 100.0).abs() < 0.05);
        assert!(Coefs::new(AllPass, FS, 700.0, 2.0, 0.0).response(FS, 3000.0).abs() < 1e-3);
        // Basse frequenze: il passa-alto a 20 Hz resta preciso.
        let hp = Coefs::new(HighPass, FS, 20.0, 0.707, 0.0);
        assert!((hp.response(FS, 20.0) + 3.01).abs() < 0.05 && hp.response(FS, 1000.0).abs() < 0.01);
    }

    #[test]
    fn equalizers() {
        let mut eq = Eq::new(FS, &[Band::new(Filter::LowShelf, 100.0, 0.7, 6.0), Band::new(Filter::Peak, 3000.0, 2.0, -12.0)]);
        assert!((eq.response(20.0) - 6.0).abs() < 0.3 && (eq.response(3000.0) + 12.0).abs() < 0.2);
        eq.set(1, Band { on: false, ..eq.bands()[1] });
        assert!(eq.response(3000.0).abs() < 0.1);
        let y = mono(&mut eq, &sine(3000.0, 0.5, 9600));
        assert!((tone_at(&y[4800..], 3000.0) - 0.5).abs() < 0.01);

        let mut g = GraphicEq::new(FS);
        assert!((0..200).all(|i| g.0.response(20.0 * 1.035f32.powi(i)).abs() < 1e-3));
        assert!(g.preset("Rock") && !g.preset("Nessuno"));
        assert_eq!(g.gains()[0], 5.0);
        g.set_gain(5, 9.0);
        assert!((g.0.response(1000.0) - 9.0).abs() < 1.5);
        assert!(PRESETS.iter().all(|p| g.preset(p.0)));
        let mut g = GraphicEq::new(22050.0); // la banda dei 16 kHz oltre Nyquist non deve esplodere
        g.preset("Più acuti");
        let y = mono(&mut g, &noise(3, 0.5, 22050));
        assert!(peak(&y) < 4.0);
    }

    #[test]
    fn compressor() {
        let mut c = Compressor::new(FS);
        (c.threshold, c.ratio, c.knee) = (-18.0, 4.0, 0.0);
        c.times(0.05, 200.0); // attacco quasi istantaneo: si legge la curva statica
        let y = mono(&mut c, &sine(1000.0, 0.5, 48000)); // picco -6 dB: 12 dB sopra la soglia
        let out = 20.0 * peak(&y[40000..]).log10();
        assert!((out - (-18.0 + 12.0 / 4.0)).abs() < 0.5, "{out}");
        assert!((c.reduction + 9.0).abs() < 0.5, "{}", c.reduction);
        assert!((c.curve(-30.0)).abs() < 1e-6 && (c.curve(-10.0) + 6.0).abs() < 1e-5);
        c.knee = 6.0;
        assert!(c.curve(-18.0) < 0.0 && c.curve(-21.1) == 0.0);
        let q = sine(1000.0, 0.05, 4800); // sotto soglia: intatto
        let mut c = Compressor::new(FS);
        assert_eq!(mono(&mut c, &q), q);
    }

    #[test]
    fn limiter() {
        let mut lim = Limiter::new(FS, -1.0, 1.5, 50.0);
        let la = lim.latency();
        let x: Vec<f32> = noise(7, 1.0, 48000).iter().zip(sine(3.0, 1.0, 48000)).map(|(n, s)| n * 3.0 * s.abs()).collect();
        let (l, r) = run(&mut lim, &x, &x, 97);
        let ceil = db(-1.0);
        assert!(peak(&l) <= ceil * 1.000_01 && peak(&r) <= ceil * 1.000_01, "{}", peak(&l));
        assert!(lim.reduction <= 0.0);
        let q = sine(440.0, 0.3, 4800);
        let mut lim = Limiter::new(FS, -1.0, 1.5, 50.0);
        let y = mono(&mut lim, &q);
        assert!(y[la..].iter().zip(&q).all(|(a, b)| (a - b).abs() < 1e-6), "latenza {la}");
    }

    #[test]
    fn gate() {
        let mut g = Gate::new(FS, -40.0, -60.0, 1.0, 10.0, 50.0);
        let hiss = mono(&mut g, &noise(1, 0.001, 48000)); // -60 dB: chiuso
        assert!(peak(&hiss[24000..]) < 0.001 * 0.0011);
        let loud = mono(&mut g, &sine(500.0, 0.5, 9600));
        assert!((peak(&loud[4800..]) - 0.5).abs() < 0.01);
    }

    #[test]
    fn delays() {
        let mut imp = vec![0.0f32; 48000];
        imp[0] = 1.0;
        let mut d = Delay::new(FS, 1.0, 0.25, 0.5, 1.0);
        d.set_damp(20000.0);
        let (l, _) = run(&mut d, &imp, &imp, 128);
        let at = |x: &[f32], i: usize| x[i - 2..=i + 2].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(at(&l, 12000) > 0.9 && at(&l, 24000) > 0.4 && at(&l, 24000) < 0.55 && l[6000].abs() < 1e-6, "{} {}", at(&l, 12000), at(&l, 24000));
        let mut p = Delay::new(FS, 1.0, 0.1, 0.5, 1.0);
        p.set_damp(20000.0);
        p.ping_pong = true;
        let (l, r) = run(&mut p, &imp, &imp, 128);
        assert!(at(&l, 4800) > 0.9 && at(&r, 4800) < 1e-3 && at(&r, 9600) > 0.3 && at(&l, 9600) < 1e-3);
        assert!(Delay::beats(120.0, 1.0) == 0.5);
    }

    #[test]
    fn reverb() {
        let mut imp = vec![0.0f32; 96000];
        imp[0] = 1.0;
        let mut rv = Reverb::new(FS);
        rv.dry = 0.0;
        let (l, r) = run(&mut rv, &imp, &imp, 512);
        let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        assert!(e(&l[2000..24000]) > 1e-3 && e(&l[72000..]) < e(&l[2000..24000]) * 0.01);
        assert_ne!(l, r); // stereo vero
        let mut rv2 = Reverb::new(FS);
        rv2.dry = 0.0;
        assert_eq!(run(&mut rv2, &imp, &imp, 100).0, l); // deterministico, indipendente dal blocco
        let mut fz = Reverb::new(FS);
        let (l, _) = run(&mut fz, &noise(2, 0.5, 9600), &noise(3, 0.5, 9600), 256);
        fz.freeze = true;
        fz.dry = 0.0;
        let (z, _) = run(&mut fz, &vec![0.0; 48000], &vec![0.0; 48000], 256);
        assert!(e(&z[40000..]) > e(&z[0..8000]) * 0.3 && e(&l) > 0.0);
    }

    #[test]
    fn modulation() {
        let x = sine(440.0, 0.5, 48000);
        for fx in [&mut Chorus::new(FS) as &mut dyn Effect, &mut Chorus::flanger(FS), &mut Phaser::new(FS), &mut Tremolo::new(FS, 5.0, 0.5)] {
            let (l, r) = run(fx, &x, &x, 64);
            assert!(peak(&l) < 2.0 && peak(&l) > 0.1 && l != x && peak(&r) > 0.1);
        }
        let mut ph = Phaser::new(FS);
        ph.mix = 0.0;
        assert_eq!(mono(&mut ph, &x), x);
        let mut t = Tremolo::new(FS, 2.0, 1.0);
        let y = mono(&mut t, &vec![1.0; 48000]);
        assert!(y.iter().fold(1f32, |m, &v| m.min(v)) < 1e-3 && peak(&y) > 0.999);
        // Il chorus sposta l'intonazione di poco: resta vicino a 440 Hz.
        let y = mono(&mut Chorus::new(FS), &x);
        assert!(tone_at(&y[24000..], 440.0) > 0.2);
    }

    #[test]
    fn saturation() {
        let x = sine(1000.0, 1.0, 48000);
        let h = |s: Shape| {
            let y = mono(&mut Drive::new(FS, s, 20.0, 20000.0, 0.0), &x);
            (peak(&y[4800..]), tone_at(&y[4800..], 2000.0), tone_at(&y[4800..], 3000.0))
        };
        let (ps, s2, s3) = h(Shape::Soft);
        let (_, f2, f3) = h(Shape::Fuzz);
        let (ph, _, h3) = h(Shape::Hard);
        assert!(ps < 1.3 && ph < 1.3 && s3 > 0.1 && h3 > 0.1 && f3 > 0.05);
        assert!(s2 < 1e-4 && f2 > 0.01, "pari: soft {s2} fuzz {f2}");
        // ADAA: con un 7 kHz tagliato forte l'alias della 5ª armonica (35 kHz → 13 kHz) cala.
        let x = sine(7000.0, 1.0, 48000);
        let y = mono(&mut Drive::new(FS, Shape::Hard, 20.0, 23000.0, 0.0), &x);
        let naive: Vec<f32> = x.iter().map(|v| (v * 10.0).clamp(-1.0, 1.0)).collect();
        let (a, b) = (tone_at(&y[4800..], 13000.0) / tone_at(&y[4800..], 7000.0), tone_at(&naive[4800..], 13000.0) / tone_at(&naive[4800..], 7000.0));
        assert!(a < b * 0.5, "adaa {a} ingenuo {b}");
        for mut amp in [Amp::clean(FS), Amp::crunch(FS), Amp::lead(FS), Amp::bass(FS)] {
            amp.tone(3.0, -2.0, 4.0, 1.0);
            let y = mono(&mut amp, &sine(220.0, 0.8, 24000));
            assert!(peak(&y) < 3.0 && peak(&y) > 0.05, "{}", peak(&y));
        }
        assert!(lncosh(0.3) - (0.3f64.cosh().ln() as f32) < 1e-7 && (lncosh(5.0) - (5f64.cosh().ln() as f32)).abs() < 1e-5);
    }

    #[test]
    fn crusher() {
        let mut c = Crusher::new(2.0, 4.0);
        let x = sine(100.0, 0.9, 4800);
        let y = mono(&mut c, &x);
        assert!(y.iter().all(|v| (v * 2.0).fract() == 0.0));
        assert!(y.chunks(4).all(|k| k.iter().all(|v| *v == k[0])));
        let mut c = Crusher::new(24.0, 1.0);
        assert!(mono(&mut c, &x).iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn pitch_shift() {
        // 200 Hz: le due letture (sfasate di mezza finestra, 25 ms) sono in fase.
        let x = sine(200.0, 0.5, 48000);
        for (s, f) in [(12.0, 400.0), (-12.0, 100.0), (7.0, 299.66)] {
            let y = mono(&mut PitchShift::new(FS, s), &x);
            let (got, old) = (tone_at(&y[9600..], f), tone_at(&y[9600..], 200.0));
            assert!(got > 0.3 && old < 0.01, "{s}: {got} {old}");
        }
    }

    fn stretch(x: &[f32], ch: usize, speed: f32, chunk: usize) -> Vec<f32> {
        let mut s = Stretch::new(ch, FS as u32, speed);
        let mut out = Vec::new();
        let mut buf = vec![0.0; 333 * ch];
        for part in x.chunks(chunk * ch) {
            let mut p = part;
            while !p.is_empty() {
                let (i, o) = s.process(p, &mut buf);
                out.extend_from_slice(&buf[..o * ch]);
                p = &p[i * ch..];
            }
        }
        loop {
            let o = s.finish(&mut buf);
            if o == 0 {
                break;
            }
            out.extend_from_slice(&buf[..o * ch]);
        }
        out
    }

    #[test]
    fn time_stretch() {
        let n = noise(4, 0.5, 2 * 30000);
        let y = stretch(&n, 2, 1.0, 1000);
        assert_eq!(y.len(), n.len());
        assert!(y.iter().zip(&n).all(|(a, b)| (a - b).abs() < 1e-5));
        let x = sine(440.0, 0.5, 48000);
        for speed in [0.5f32, 0.8, 1.5, 2.0, 3.0] {
            let y = stretch(&x, 1, speed, 4096);
            assert!((y.len() as f32 - 48000.0 / speed).abs() <= 1.0, "{speed}: {}", y.len());
            let m = y.len() / 2;
            let seg = &y[m - 4000..m + 4000];
            assert!(tone_at(seg, 440.0) > 0.4 && tone_at(seg, 440.0 * speed) < 0.1, "{speed}: {}", tone_at(seg, 440.0));
        }
        assert_eq!(stretch(&x, 1, 0.7, 4096), stretch(&x, 1, 0.7, 77));
    }

    #[test]
    fn loudness() {
        for rate in [48000u32, 44100] {
            let s: Vec<f32> = (0..rate as usize * 5).map(|i| 0.1 * (std::f64::consts::TAU * 1000.0 * i as f64 / rate as f64).sin() as f32).collect();
            let mut m = Loudness::new(rate, 2);
            m.push(&s, &s);
            assert!((m.integrated() + 20.0).abs() < 0.05, "{rate}: {}", m.integrated());
            assert!((m.momentary() + 20.0).abs() < 0.05 && (m.short_term() + 20.0).abs() < 0.05);
            assert!((m.peak() + 20.0).abs() < 0.01 && (m.replay_gain() - 2.0).abs() < 0.05);
            // Il silenzio resta sotto il gate assoluto; contano solo i blocchi di transizione.
            m.push(&vec![0.0; rate as usize * 10], &vec![0.0; rate as usize * 10]);
            assert!((m.integrated() + 20.0).abs() < 0.2, "{}", m.integrated());
            let mut mono = Loudness::new(rate, 1);
            mono.push(&s, &[]);
            assert!((mono.integrated() + 23.01).abs() < 0.05);
        }
        // Rumore forte + rumore 30 dB sotto (escluso dal gate relativo): ffmpeg ebur128 dà -9.3.
        let mut g = Rng(1);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for i in 0..48000 * 6 {
            let a = if i < 48000 * 3 { 0.3 } else { 0.01 };
            l.push(g.f() * a);
            r.push(g.f() * a);
        }
        let mut m = Loudness::new(48000, 2);
        m.push(&l, &r);
        assert!((m.integrated() + 9.3).abs() < 0.06, "{}", m.integrated());
        let mut p = Loudness::new(44100, 2);
        p.push_pcm(&crate::audio::tone(44100, 2, 44100));
        assert!(p.integrated() > -30.0 && p.integrated() < 0.0);
        assert_eq!(Loudness::new(48000, 2).integrated(), -200.0);
    }

    #[test]
    fn denormals_and_reset() {
        // Dopo un colpo e tanto silenzio gli stati vanno a zero, non in denormali.
        let mut imp = vec![0.0f32; 480000];
        imp[0] = 1.0;
        let mut b = Biquad::new(Coefs::new(Filter::LowPass, FS, 100.0, 0.7, 0.0));
        let y = mono(&mut b, &imp);
        assert!(y[470000..].iter().all(|v| *v == 0.0 || v.is_normal()));
        let mut rv = Reverb::new(FS);
        let (l, _) = run(&mut rv, &imp, &imp, 512);
        assert!(l[470000..].iter().all(|v| *v == 0.0 || v.is_normal()));
        let mut fx: [&mut dyn Effect; 6] = [&mut Reverb::new(FS), &mut Delay::new(FS, 1.0, 0.3, 0.5, 0.5), &mut Chorus::flanger(FS), &mut Phaser::new(FS), &mut Limiter::new(FS, 0.0, 1.0, 50.0), &mut Drive::new(FS, Shape::Soft, 10.0, 5000.0, 0.0)];
        for f in fx.iter_mut() {
            run(*f, &noise(5, 0.9, 4800), &noise(6, 0.9, 4800), 128);
            f.reset();
            let (l, _) = run(*f, &vec![0.0; 4800], &vec![0.0; 4800], 128);
            assert!(peak(&l) == 0.0);
        }
    }
}
