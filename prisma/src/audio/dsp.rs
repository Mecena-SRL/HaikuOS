//! Elaborazione del segnale per il DAW e il lettore, a blocchi stereo f32:
//! filtri biquad (RBJ) ed equalizzatori parametrico e grafico a 10 bande con
//! preset; linea di ritardo; bitcrusher; pitch shift in tempo reale; time
//! stretch WSOLA; misura della loudness (ITU BS.1770 / EBU R128, guadagno
//! ReplayGain 2). Compressore, riverbero, eco e gli altri effetti stanno in
//! `fx`. Tutta la memoria nasce nei costruttori: `process` non alloca.
use super::math::*;
use alloc::{vec, vec::Vec};
use core::f32::consts::{PI, TAU};

/// Un effetto in serie su un canale stereo (sinistro, destro), in place.
pub trait Effect: Send {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Svuota code e stati (dopo un salto di posizione).
    fn reset(&mut self) {}
    /// Di quanti campioni arriva tardi: il mixer mette in pari le altre tracce.
    fn delay(&self) -> usize {
        0
    }
    /// Dal vivo: rinuncia a guardare avanti e al calcolo più fine, se così arriva prima. Va detto appena fatto.
    fn hurry(&mut self) {}
    /// A che campione del brano comincia il prossimo blocco: serve a chi va a tempo.
    fn at(&mut self, _frame: u64) {}
    /// Chi è e coi suoi valori: serve a chi li cambia mentre suona. `None`: va cambiato tutto l'effetto.
    fn knobs(&self) -> Option<Knobs<'_>> {
        None
    }
    /// Porta dolcemente i valori a quelli di un altro con lo stesso nome e la stessa forma, senza chiedere memoria.
    fn turn(&mut self, _to: &Knobs) {}
    /// Che cosa è passato nell'ultimo blocco, per chi disegna la sua finestra.
    fn probe(&self) -> Option<Probe> {
        None
    }
    /// Mentre lo si guarda: che cosa far sentire (dopo, prima, solo la differenza) e se a volume pari.
    fn listen(&mut self, _hear: u8, _even: bool) {}
}

/// Picchi di un effetto (sinistra e destra), e di quanto sta cambiando il volume, in dB.
#[derive(Clone, Copy, Debug, Default)]
pub struct Probe {
    pub input: [f32; 2],
    pub output: [f32; 2],
    pub gain: f32,
}

/// I valori di un effetto. `shape` cambia quando non basta girarli: altro ritardo, altra memoria, altro giro.
#[derive(Clone, Copy, Debug)]
pub struct Knobs<'a> {
    pub id: &'static str,
    pub shape: usize,
    pub values: &'a [f32],
    /// Quanto effetto e volume d'uscita.
    pub mix: [f32; 2],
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

/// Riduzione di bit e di frequenza di campionamento.
pub struct Crusher {
    /// Bit di risoluzione (1..24) e fattore di sottocampionamento (≥ 1), anche frazionari.
    v: [f32; 2],
    ph: f32,
    hold: [f32; 2],
}

impl Crusher {
    pub fn new(bits: f32, down: f32) -> Self {
        Crusher { v: [bits, down], ph: f32::MAX, hold: [0.0; 2] }
    }
}

impl Effect for Crusher {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let step = exp2(1.0 - self.v[0].clamp(1.0, 24.0));
        let down = self.v[1].max(1.0);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph += 1.0;
            if self.ph >= down {
                self.ph = (self.ph - down).min(down);
                self.hold = [*a, *b].map(|x| floor(x / step + 0.5) * step);
            }
            [*a, *b] = self.hold;
        }
    }
    fn knobs(&self) -> Option<Knobs<'_>> {
        Some(Knobs { id: "crusher", shape: 0, values: &self.v, mix: [1.0; 2] })
    }
    fn turn(&mut self, to: &Knobs) {
        self.v.copy_from_slice(to.values);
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
    fn knobs(&self) -> Option<Knobs<'_>> {
        Some(Knobs { id: "pitch", shape: 0, values: core::slice::from_ref(&self.semis), mix: [self.mix, 1.0] })
    }
    fn turn(&mut self, to: &Knobs) {
        (self.semis, self.mix) = (to.values[0], to.mix[0]);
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
    fn denormals() {
        // Dopo un colpo e tanto silenzio gli stati vanno a zero, non in denormali.
        let mut imp = vec![0.0f32; 480000];
        imp[0] = 1.0;
        let mut b = Biquad::new(Coefs::new(Filter::LowPass, FS, 100.0, 0.7, 0.0));
        let y = mono(&mut b, &imp);
        assert!(y[470000..].iter().all(|v| *v == 0.0 || v.is_normal()));
    }
}
