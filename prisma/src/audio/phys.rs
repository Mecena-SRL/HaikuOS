//! Strumenti a modello fisico e ibridi: suoni naturali in pochi KB di codice.
//! - Corde (`Guitar`): Karplus-Strong esteso con posizione del plettro, dispersione
//!   (corde rigide), filtro di perdita, smorzamento della mano e risonanze della cassa.
//!   Chitarre acustica, classica ed elettrica, basso con le dita, slap e plettro, arpa.
//! - Fiati a guida d'onda (`Wind`): flauto (getto e canna) e clarinetto (ancia).
//! - Ibridi (`Brass`, `Bowed`, `Choir`): ottoni con la brillantezza che segue il fiato
//!   e lo "scoop" delle labbra, sezioni d'archi con vibrato per esecutore e cassa,
//!   coro con sorgente glottale e formanti delle vocali.
//! - Campioni generati alla prima richiesta (`piano_bank`, `kit_bank`): pianoforte a
//!   modi (parziali inarmoniche, coppie di corde che battono, doppio decadimento,
//!   martelletto) e cinque batterie (studio, spazzole, elettronica, 808, 909) con giri
//!   di variazione e strati d'intensità, suonati dal campionatore.
//! Tutte le voci allocano nel costruttore: suonare non alloca.
use super::math::*;
use super::synth::{blep, vel, Adsr, Env, Instrument, Poly, Sample, SamplerVoice, Svf, Voice};
use crate::Pcm;
use alloc::{sync::Arc, vec, vec::Vec};
use core::f32::consts::{FRAC_PI_2, PI, TAU};

/// Passa-banda a guadagno unitario sul picco (risonanze di cassa e formanti).
#[derive(Clone, Copy, Default)]
struct Bp {
    b: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Bp {
    fn new(f: f32, q: f32, rate: f32) -> Bp {
        let (s, c) = sincos(TAU * f.clamp(20.0, rate * 0.45) / rate);
        let al = s / (2.0 * q.max(0.3));
        let a0 = 1.0 + al;
        Bp { b: al / a0, a1: -2.0 * c / a0, a2: (1.0 - al) / a0, ..Bp::default() }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2;
        (self.x2, self.x1, self.y2, self.y1) = (self.x1, x, self.y1, y);
        y
    }
}

/// Guadagni stereo a potenza costante per `p` in -1..1.
fn pan(p: f32) -> [f32; 2] {
    let p = p.clamp(-1.0, 1.0);
    [cos(p.max(0.0) * FRAC_PI_2), cos((-p).max(0.0) * FRAC_PI_2)]
}

/// Panorama naturale per altezza: gravi a sinistra, acuti a destra (come sul palco).
fn spread(pitch: u8, w: f32) -> [f32; 2] {
    pan((pitch as f32 - 64.0) / 40.0 * w)
}

/// Linea di ritardo con lettura frazionaria (interpolazione lineare).
struct Dl {
    b: Vec<f32>,
    w: usize,
}

impl Dl {
    fn new(n: usize) -> Dl {
        Dl { b: vec![0.0; n.max(4)], w: 0 }
    }
    /// Valore entrato `d` passi fa (d >= 1), poi scrive `x`.
    #[inline]
    fn tick(&mut self, x: f32, d: f32) -> f32 {
        let n = self.b.len();
        let d = d.clamp(1.0, (n - 2) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.b[(self.w + n - i) % n];
        let b = self.b[(self.w + n - i - 1) % n];
        self.b[self.w] = x;
        self.w = (self.w + 1) % n;
        a + (b - a) * f
    }
    fn clear(&mut self) {
        self.b.fill(0.0);
    }
}

// ------------------------------------------------------------ corde

/// Modello di corda: posizione del plettro (0..0.5 dalla ponticello), brillantezza
/// dell'eccitazione, decadimento a -60 dB del La4 (s), perdita degli acuti nel giro
/// (0..1), cassa (0 nessuna, 1 chitarra, 2 basso, 3 arpa), slap (0..1), livello,
/// rigidità (dispersione, 0..0.5) e smorzamento al rilascio (s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guitar {
    pub pick: f32,
    pub bright: f32,
    pub decay: f32,
    pub damp: f32,
    pub body: u8,
    pub slap: f32,
    pub level: f32,
    pub stiff: f32,
    pub mute: f32,
}

impl Guitar {
    pub fn acoustic() -> Self {
        Guitar { pick: 0.14, bright: 0.8, decay: 5.0, damp: 0.18, body: 1, slap: 0.0, level: 0.32, stiff: 0.12, mute: 0.12 }
    }
    pub fn nylon() -> Self {
        Guitar { pick: 0.2, bright: 0.5, decay: 4.0, damp: 0.32, body: 1, slap: 0.0, level: 0.34, stiff: 0.05, mute: 0.15 }
    }
    pub fn electric() -> Self {
        Guitar { pick: 0.1, bright: 0.85, decay: 7.0, damp: 0.12, body: 0, slap: 0.0, level: 0.3, stiff: 0.08, mute: 0.1 }
    }
    pub fn bass() -> Self {
        Guitar { pick: 0.18, bright: 0.45, decay: 8.0, damp: 0.38, body: 2, slap: 0.0, level: 0.5, stiff: 0.15, mute: 0.08 }
    }
    pub fn slap() -> Self {
        Guitar { pick: 0.06, bright: 1.0, decay: 5.0, damp: 0.16, body: 2, slap: 1.0, level: 0.38, stiff: 0.25, mute: 0.06 }
    }
    pub fn picked_bass() -> Self {
        Guitar { pick: 0.09, bright: 0.75, decay: 7.0, damp: 0.24, body: 2, slap: 0.0, level: 0.5, stiff: 0.18, mute: 0.07 }
    }
    pub fn harp() -> Self {
        Guitar { pick: 0.3, bright: 0.45, decay: 7.0, damp: 0.3, body: 3, slap: 0.0, level: 0.3, stiff: 0.03, mute: 1.5 }
    }
    pub fn pizzicato() -> Self {
        Guitar { pick: 0.25, bright: 0.35, decay: 0.9, damp: 0.45, body: 3, slap: 0.0, level: 0.36, stiff: 0.02, mute: 0.2 }
    }
}

/// Risonanze della cassa: (frequenza, Q, peso).
const BODIES: [[(f32, f32, f32); 3]; 4] = [
    [(0.0, 1.0, 0.0); 3],
    [(98.0, 10.0, 0.9), (204.0, 12.0, 0.6), (410.0, 8.0, 0.35)],
    [(58.0, 6.0, 0.4), (118.0, 8.0, 0.3), (800.0, 2.0, 0.15)],
    [(150.0, 5.0, 0.3), (320.0, 6.0, 0.25), (1100.0, 3.0, 0.12)],
];

pub struct StringVoice {
    pub m: Guitar,
    rate: f32,
    buf: Vec<f32>,
    n: usize,
    i: usize,
    /// Allpass di accordatura e di dispersione, filtro di perdita, continua.
    tc: f32,
    tap: (f32, f32),
    dc: f32,
    dap: (f32, f32),
    s: f32,
    lp: f32,
    g: f32,
    gr: f32,
    body: [Bp; 3],
    /// Colpo del pollice sullo slap: rumore breve.
    pop: f32,
    hp: (f32, f32),
    rel: bool,
    quiet: usize,
    lr: [f32; 2],
    rng: Rng,
}

impl StringVoice {
    pub fn new(rate: f32, m: Guitar) -> Self {
        StringVoice { m, rate, buf: vec![0.0; (rate / 25.0) as usize + 4], n: 2, i: 0, tc: 0.0, tap: (0.0, 0.0), dc: 0.0, dap: (0.0, 0.0), s: 0.0, lp: 0.0, g: 0.0, gr: 0.0, body: [Bp::default(); 3], pop: 0.0, hp: (0.0, 0.0), rel: false, quiet: usize::MAX, lr: [0.7; 2], rng: Rng(0x5EED_0001) }
    }
}

impl Voice for StringVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let f = midi_hz(pitch as f32).min(self.rate * 0.3);
        let v = vel(v);
        // filtro di perdita: più scuro con meno brillantezza e con le dita (non lo slap)
        self.s = (self.m.damp * (1.0 - 0.35 * v)).clamp(0.0, 0.9);
        self.dc = -self.m.stiff.clamp(0.0, 0.6);
        // ritardi di fase alla fondamentale: passa-basso s/(1-s), allpass di dispersione
        let w = TAU * f / self.rate;
        let (sw, cw) = sincos(w);
        let d_lp = (self.s * sw).atan2_approx(1.0 - self.s * cw) / w;
        let a = self.dc;
        // ritardo di fase dell'allpass di dispersione alla fondamentale
        let d_ap = (-(((-sw).atan2_approx(a + cw)) - (-a * sw).atan2_approx(1.0 + a * cw)) / w).clamp(0.0, 4.0);
        let period = self.rate / f - d_lp - d_ap;
        let mut n = floor(period - 0.1) as usize;
        let mut frac = period - n as f32;
        if frac < 0.15 && n > 2 {
            n -= 1;
            frac += 1.0;
        }
        self.n = n.clamp(2, self.buf.len());
        self.tc = (1.0 - frac) / (1.0 + frac);
        // eccitazione: forma del pizzico (triangolo) più rumore filtrato, poi il pettine
        // della posizione del plettro (le armoniche con un nodo lì spariscono)
        let n = self.n;
        let peak_at = ((self.m.pick.clamp(0.02, 0.5) * n as f32) as usize).max(1);
        let k = 0.04 + 0.96 * self.m.bright * (0.35 + 0.65 * v);
        let mut y = 0.0;
        let noise = 0.35 + 0.3 * (1.0 - self.m.slap);
        for (j, s) in self.buf[..n].iter_mut().enumerate() {
            let tri = if j < peak_at { j as f32 / peak_at as f32 } else { (n - j) as f32 / (n - peak_at).max(1) as f32 };
            y += (self.rng.f() - y) * k;
            *s = tri * (1.0 - noise) + y * noise;
        }
        // lisciatura secondo la brillantezza (dita morbide = meno acuti)
        let sm = 1.0 - k;
        let mut prev = 0.0;
        for s in self.buf[..n].iter_mut() {
            prev = prev * sm + *s * (1.0 - sm);
            *s = prev;
        }
        for j in (peak_at..n).rev() {
            self.buf[j] -= self.buf[j - peak_at] * 0.6;
        }
        let mean = self.buf[..n].iter().sum::<f32>() / n as f32;
        let peak = self.buf[..n].iter().fold(1e-6f32, |m, s| m.max((s - mean).abs()));
        let amp = self.m.level * (0.25 + 0.75 * v) / peak;
        self.buf[..n].iter_mut().for_each(|s| *s = (*s - mean) * amp);
        self.buf[n..].iter_mut().for_each(|s| *s = 0.0);
        let t60 = self.m.decay * sqrt((440.0 / f).clamp(0.2, 5.0));
        self.g = db(-60.0 / (t60 * f));
        self.gr = db(-60.0 / (self.m.mute.max(0.02) * f));
        for (b, &(bf, q, _)) in self.body.iter_mut().zip(&BODIES[self.m.body as usize % 4]) {
            *b = Bp::new(bf.max(30.0), q, self.rate);
        }
        self.pop = self.m.slap * v * 0.6;
        self.lr = spread(pitch, 0.5);
        (self.i, self.tap, self.dap, self.lp, self.hp, self.rel, self.quiet) = (0, (0.0, 0.0), (0.0, 0.0), 0.0, (0.0, 0.0), false, 0);
    }
    fn release(&mut self) {
        self.rel = true;
    }
    fn active(&self) -> bool {
        self.quiet < 2 * self.n
    }
    fn level(&self) -> f32 {
        if self.active() { 1.0 / (1 + self.quiet) as f32 } else { 0.0 }
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let g = if self.rel { self.gr } else { self.g };
        let (s, a, c) = (self.s, self.dc, self.tc);
        let bw = BODIES[self.m.body as usize % 4];
        for (ol, or) in l.iter_mut().zip(r.iter_mut()) {
            let x = self.buf[self.i];
            self.lp = x * (1.0 - s) + self.lp * s;
            let d = a * self.lp + self.dap.0 - a * self.dap.1;
            self.dap = (self.lp, d);
            let y = c * d + self.tap.0 - c * self.tap.1;
            self.tap = (d, y);
            self.buf[self.i] = y * g;
            self.i = if self.i + 1 >= self.n { 0 } else { self.i + 1 };
            let mut o = x;
            for (b, w) in self.body.iter_mut().zip(&bw) {
                o += b.tick(x) * w.2;
            }
            if self.pop > 1e-4 {
                o += self.rng.f() * self.pop;
                self.pop *= 0.992;
            }
            // via la continua (il filtro di perdita non la toglie)
            let hp = o - self.hp.0 + 0.995 * self.hp.1;
            self.hp = (o, hp);
            self.quiet = if x.abs() < 2e-5 { self.quiet + 1 } else { 0 };
            *ol += hp * self.lr[0];
            *or += hp * self.lr[1];
        }
    }
}

/// `atan2` approssimato per i ritardi di fase (errore < 0,01 rad).
trait Atan2 {
    fn atan2_approx(self, x: f32) -> f32;
}

impl Atan2 for f32 {
    fn atan2_approx(self, x: f32) -> f32 {
        let y = self;
        if x == 0.0 && y == 0.0 {
            return 0.0;
        }
        let (ax, ay) = (x.abs(), y.abs());
        let t = ax.min(ay) / ax.max(ay);
        let s = t * t;
        let mut r = ((-0.046_496_473 * s + 0.159_314_22) * s - 0.327_622_76) * s * t + t;
        if ay > ax {
            r = FRAC_PI_2 - r;
        }
        if x < 0.0 {
            r = PI - r;
        }
        if y < 0.0 { -r } else { r }
    }
}

// ------------------------------------------------------------ fiati a guida d'onda

/// Tipo di fiato: flauto (getto) o clarinetto (ancia, canna chiusa).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wind {
    Flute,
    Clarinet,
}

pub struct WindVoice {
    kind: Wind,
    rate: f32,
    bore: Dl,
    jet: Dl,
    d: f32,
    jd: f32,
    lp: f32,
    dc: (f32, f32),
    last: f32,
    env: Env,
    vel: f32,
    t: f32,
    vib: f32,
    lr: [f32; 2],
    rng: Rng,
}

impl WindVoice {
    pub fn new(rate: f32, kind: Wind) -> Self {
        let n = (rate / 40.0) as usize + 8;
        WindVoice { kind, rate, bore: Dl::new(n), jet: Dl::new(n), d: 10.0, jd: 3.0, lp: 0.0, dc: (0.0, 0.0), last: 0.0, env: Env::default(), vel: 0.0, t: 0.0, vib: 0.0, lr: [0.7; 2], rng: Rng(0x0F1A_7E01) }
    }
}

impl Voice for WindVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let f = midi_hz(pitch as f32);
        let fresh = self.env.st == 0;
        match self.kind {
            // canna aperta-aperta: il giro è un periodo intero (meno il filtro di bocca)
            Wind::Flute => {
                // come nei flauti veri si soffia "sopra": la canna è lunga 3/2 del periodo
                self.d = self.rate / (f * 2.0 / 3.0) - 1.9;
                self.jd = self.d * 0.32;
            }
            // canna chiusa: mezzo periodo, solo armoniche dispari
            Wind::Clarinet => self.d = self.rate / f * 0.5 - 1.5,
        }
        if fresh {
            self.bore.clear();
            self.jet.clear();
            (self.lp, self.dc, self.last, self.vib) = (0.0, (0.0, 0.0), 0.0, 0.0);
        }
        let a = if self.kind == Wind::Flute { 0.05 } else { 0.02 };
        self.env = Env::new(Adsr { a, d: 0.2, s: 0.92, r: 0.09 }, self.rate);
        self.env.on();
        (self.vel, self.t) = (vel(v), 0.0);
        self.lr = spread(pitch, 0.3);
    }
    fn release(&mut self) {
        self.env.off();
    }
    fn active(&self) -> bool {
        self.env.st != 0
    }
    fn level(&self) -> f32 {
        self.env.v
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let dt = 1.0 / self.rate;
        for (ol, or) in l.iter_mut().zip(r.iter_mut()) {
            let e = self.env.next();
            self.t += dt;
            // vibrato che entra dopo un attimo, come un fiato vero
            self.vib = fract(self.vib + 5.2 * dt);
            let vib = sin(TAU * self.vib) * 0.03 * (self.t * 2.0 - 0.4).clamp(0.0, 1.0);
            let y = match self.kind {
                Wind::Flute => {
                    let breath = e * (0.75 + 0.35 * self.vel) * (1.0 + vib + self.rng.f() * 0.04);
                    self.lp = 0.3 * self.last + 0.7 * self.lp;
                    let temp = -self.lp;
                    let hp = temp - self.dc.0 + 0.995 * self.dc.1;
                    self.dc = (temp, hp);
                    let pd = breath - 0.5 * hp;
                    let pd = self.jet.tick(pd, self.jd);
                    let jt = (pd * (pd * pd - 1.0)).clamp(-1.0, 1.0);
                    self.last = self.bore.tick(jt + 0.5 * hp, self.d);
                    self.last * 0.35
                }
                Wind::Clarinet => {
                    let breath = e * (0.62 + 0.38 * self.vel) * (1.0 + vib * 0.5 + self.rng.f() * 0.02);
                    // campana: passa-basso a uno zero
                    let f = 0.5 * (self.last + self.lp);
                    self.lp = self.last;
                    let pd = -0.95 * f - breath;
                    let reed = (0.7 - 0.3 * pd).clamp(-1.0, 1.0);
                    self.last = self.bore.tick(breath + pd * reed, self.d);
                    let hp = self.last - self.dc.0 + 0.995 * self.dc.1;
                    self.dc = (self.last, hp);
                    hp * 0.3
                }
            };
            *ol += y * self.lr[0];
            *or += y * self.lr[1];
        }
    }
}

// ------------------------------------------------------------ ottoni e sax

/// Ottoni ibridi: 0 tromba (sezione), 1 trombone, 2 corno, 3 sax contralto.
pub struct BrassVoice {
    kind: u8,
    rate: f32,
    ph: [f32; 3],
    det: [f32; 3],
    f0: f32,
    env: Env,
    vel: f32,
    lp: Svf,
    fm: [Bp; 2],
    t: f32,
    vib: f32,
    k: u32,
    lr: [f32; 2],
    rng: Rng,
}

impl BrassVoice {
    pub fn new(rate: f32, kind: u8) -> Self {
        BrassVoice { kind, rate, ph: [0.0, 0.33, 0.71], det: [-0.004, 0.0, 0.005], f0: 440.0, env: Env::default(), vel: 0.0, lp: Svf::default(), fm: [Bp::default(); 2], t: 0.0, vib: 0.0, k: 0, lr: [0.7; 2], rng: Rng(0xB4A5_5001) }
    }
}

impl Voice for BrassVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        self.f0 = midi_hz(pitch as f32);
        let a = [0.035, 0.05, 0.08, 0.03][self.kind as usize % 4];
        self.env = Env::new(Adsr { a, d: 0.35, s: 0.8, r: 0.12 }, self.rate);
        self.env.on();
        (self.vel, self.t) = (vel(v), 0.0);
        self.fm = [Bp::new(520.0, 2.5, self.rate), Bp::new(1600.0, 3.0, self.rate)];
        self.lr = spread(pitch, 0.4);
    }
    fn release(&mut self) {
        self.env.off();
    }
    fn active(&self) -> bool {
        self.env.st != 0
    }
    fn level(&self) -> f32 {
        self.env.v
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let dt = 1.0 / self.rate;
        let (players, bright, gain) = match self.kind {
            0 => (3, 16.0, 0.18),
            1 => (2, 9.0, 0.22),
            2 => (2, 4.5, 0.3),
            _ => (1, 11.0, 0.3),
        };
        for (ol, or) in l.iter_mut().zip(r.iter_mut()) {
            let e = self.env.next();
            self.t += dt;
            // "scoop": l'intonazione sale nei primi 40 ms; vibrato ritardato
            self.vib = fract(self.vib + 5.5 * dt);
            let bend = -0.5 * exp(-self.t / 0.04) + sin(TAU * self.vib) * 0.12 * (self.t * 1.5 - 0.6).clamp(0.0, 1.0);
            let f = self.f0 * exp2(bend / 12.0);
            let mut x = 0.0;
            for p in 0..players {
                let df = f * (1.0 + self.det[p]) * dt;
                self.ph[p] = fract(self.ph[p] + df);
                let t = self.ph[p];
                x += if self.kind == 3 { 2.0 * t - 1.0 - blep(t, df) + 0.4 * ((if t < 0.4 { 1.0 } else { -1.0 }) + blep(t, df) - blep(fract(t + 0.6), df)) } else { 2.0 * t - 1.0 - blep(t, df) };
            }
            // la brillantezza segue il fiato: piano è scuro, forte squilla
            if self.k % 16 == 0 {
                let cut = self.f0 * (1.3 + bright * e * e * (0.35 + 0.65 * self.vel));
                self.lp.set(cut.min(self.rate * 0.42), 0.8, self.rate);
            }
            self.k = self.k.wrapping_add(1);
            let (mut y, _, _) = self.lp.tick(x / players as f32);
            if self.kind == 3 {
                y = y * 0.5 + self.fm[0].tick(y) * 1.2 + self.fm[1].tick(y) * 0.8;
            }
            y += self.rng.f() * 0.015 * e;
            let y = y * e * gain * (0.5 + 0.5 * self.vel);
            *ol += y * self.lr[0];
            *or += y * self.lr[1];
        }
    }
}

// ------------------------------------------------------------ archi ad arco

/// Sezione d'archi (o solista): esecutori con intonazione, vibrato e arcata propri,
/// filtrati dalle risonanze della cassa. `players` 1..=4.
pub struct BowedVoice {
    rate: f32,
    players: usize,
    ph: [f32; 4],
    vph: [f32; 4],
    det: [f32; 4],
    f0: f32,
    env: Env,
    vel: f32,
    body: [Bp; 3],
    lp: Svf,
    t: f32,
    lr: [f32; 2],
    rng: Rng,
}

impl BowedVoice {
    pub fn new(rate: f32, players: usize) -> Self {
        BowedVoice { rate, players: players.clamp(1, 4), ph: [0.0, 0.25, 0.5, 0.75], vph: [0.0, 0.3, 0.6, 0.9], det: [-0.006, 0.0, 0.0045, -0.0025], f0: 440.0, env: Env::default(), vel: 0.0, body: [Bp::default(); 3], lp: Svf::default(), t: 0.0, lr: [0.7; 2], rng: Rng(0xB0E0_0001) }
    }
}

impl Voice for BowedVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        self.f0 = midi_hz(pitch as f32);
        let x = vel(v);
        let v0 = self.env.v;
        self.env = Env::new(Adsr { a: 0.32 - 0.24 * x, d: 0.6, s: 0.88, r: 0.45 }, self.rate);
        self.env.v = v0;
        self.env.on();
        (self.vel, self.t) = (x, 0.0);
        // violino/viola sopra il Do4, violoncello sotto: formanti diverse
        let lowf = if pitch < 55 { 0.6 } else { 1.0 };
        self.body = [Bp::new(280.0 * lowf, 3.0, self.rate), Bp::new(520.0 * lowf, 2.5, self.rate), Bp::new(2900.0 * lowf, 1.5, self.rate)];
        self.lp.set((2200.0 + 6000.0 * x).min(self.rate * 0.42), 0.6, self.rate);
        self.lr = spread(pitch, 0.7);
    }
    fn release(&mut self) {
        self.env.off();
    }
    fn active(&self) -> bool {
        self.env.st != 0
    }
    fn level(&self) -> f32 {
        self.env.v
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let dt = 1.0 / self.rate;
        let n = self.players;
        for (ol, or) in l.iter_mut().zip(r.iter_mut()) {
            let e = self.env.next();
            self.t += dt;
            let depth = 0.0025 * (self.t * 1.6 - 0.3).clamp(0.0, 1.0);
            let mut x = 0.0;
            for p in 0..n {
                self.vph[p] = fract(self.vph[p] + (5.1 + p as f32 * 0.37) * dt);
                let df = self.f0 * (1.0 + self.det[p] * (n > 1) as u8 as f32 + sin(TAU * self.vph[p]) * depth) * dt;
                self.ph[p] = fract(self.ph[p] + df);
                x += 2.0 * self.ph[p] - 1.0 - blep(self.ph[p], df);
            }
            // rumore dell'arco, più presente nell'attacco
            x = x / n as f32 + self.rng.f() * (0.03 + 0.1 * exp(-self.t / 0.08));
            let (y, _, _) = self.lp.tick(x);
            let mut o = y * 0.35;
            o += self.body[0].tick(y) * 0.8 + self.body[1].tick(y) * 0.6 + self.body[2].tick(y) * 0.5;
            let o = o * e * 0.2 * (0.45 + 0.55 * self.vel);
            *ol += o * self.lr[0];
            *or += o * self.lr[1];
        }
    }
}

// ------------------------------------------------------------ coro

/// Formanti delle vocali (Hz, guadagno lineare): voci femminili e maschili, "aah" e "ooh".
const VOWELS: [[(f32, f32); 4]; 4] = [
    [(800.0, 1.0), (1150.0, 0.5), (2900.0, 0.03), (3900.0, 0.1)],
    [(325.0, 1.0), (700.0, 0.25), (2530.0, 0.03), (3500.0, 0.01)],
    [(600.0, 1.0), (1040.0, 0.45), (2250.0, 0.35), (2450.0, 0.35)],
    [(350.0, 1.0), (600.0, 0.1), (2400.0, 0.025), (2675.0, 0.04)],
];

/// Coro: tre cantori con sorgente glottale, formanti della vocale (0 "aah", 1 "ooh").
pub struct ChoirVoice {
    rate: f32,
    vowel: u8,
    ph: [f32; 3],
    vph: [f32; 3],
    f0: f32,
    env: Env,
    vel: f32,
    form: [Bp; 4],
    gains: [f32; 4],
    glot: f32,
    t: f32,
    lr: [f32; 2],
    rng: Rng,
}

impl ChoirVoice {
    pub fn new(rate: f32, vowel: u8) -> Self {
        ChoirVoice { rate, vowel, ph: [0.0, 0.4, 0.8], vph: [0.1, 0.5, 0.8], f0: 220.0, env: Env::default(), vel: 0.0, form: [Bp::default(); 4], gains: [0.0; 4], glot: 0.0, t: 0.0, lr: [0.7; 2], rng: Rng(0xC401_0001) }
    }
}

impl Voice for ChoirVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        self.f0 = midi_hz(pitch as f32);
        let v0 = self.env.v;
        self.env = Env::new(Adsr { a: 0.22, d: 0.5, s: 0.9, r: 0.5 }, self.rate);
        self.env.v = v0;
        self.env.on();
        (self.vel, self.t) = (vel(v), 0.0);
        let set = VOWELS[(self.vowel as usize % 2) + if pitch < 57 { 2 } else { 0 }];
        for (i, &(f, g)) in set.iter().enumerate() {
            self.form[i] = Bp::new(f, f / (60.0 + f * 0.04), self.rate);
            self.gains[i] = g;
        }
        self.lr = spread(pitch, 0.6);
    }
    fn release(&mut self) {
        self.env.off();
    }
    fn active(&self) -> bool {
        self.env.st != 0
    }
    fn level(&self) -> f32 {
        self.env.v
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let dt = 1.0 / self.rate;
        let det = [-0.005, 0.0, 0.006];
        for (ol, or) in l.iter_mut().zip(r.iter_mut()) {
            let e = self.env.next();
            self.t += dt;
            let depth = 0.004 * (self.t * 1.2 - 0.2).clamp(0.0, 1.0);
            let mut x = 0.0;
            for p in 0..3 {
                self.vph[p] = fract(self.vph[p] + (4.8 + p as f32 * 0.41) * dt);
                let df = self.f0 * (1.0 + det[p] + sin(TAU * self.vph[p]) * depth) * dt;
                self.ph[p] = fract(self.ph[p] + df);
                x += 2.0 * self.ph[p] - 1.0 - blep(self.ph[p], df);
            }
            // glottide: dente di sega ammorbidito (-6 dB/ott in più) e un filo di fiato
            self.glot += (x / 3.0 - self.glot) * 0.25;
            let src = self.glot + self.rng.f() * 0.04;
            let mut y = 0.0;
            for (f, g) in self.form.iter_mut().zip(self.gains) {
                y += f.tick(src) * g;
            }
            let y = y * e * 0.5 * (0.5 + 0.5 * self.vel);
            *ol += y * self.lr[0];
            *or += y * self.lr[1];
        }
    }
}

// ------------------------------------------------------------ costruttori

pub fn guitar(rate: f32, m: Guitar) -> Poly<StringVoice> {
    Poly::new(10, || StringVoice::new(rate, m))
}

pub fn wind(rate: f32, kind: Wind) -> Poly<WindVoice> {
    Poly::new(6, || WindVoice::new(rate, kind))
}

pub fn brass(rate: f32, kind: u8) -> Poly<BrassVoice> {
    Poly::new(8, || BrassVoice::new(rate, kind))
}

pub fn bowed(rate: f32, players: usize) -> Poly<BowedVoice> {
    Poly::new(12, || BowedVoice::new(rate, players))
}

pub fn choir(rate: f32, vowel: u8) -> Poly<ChoirVoice> {
    Poly::new(10, || ChoirVoice::new(rate, vowel))
}

// ------------------------------------------------------------ campioni generati

/// Somma in `o` (Q24) un'oscillazione smorzata, per rotazione e a interi: veloce anche su un
/// processore senza virgola mobile. Smette a -100 dB.
fn ring(o: &mut [i32], f: f32, t60: f32, phase: f32, a: f32, rate: f32) {
    let t60 = t60.max(0.001) * rate;
    let k = exp(-6.9 / t60) * (1u32 << 30) as f32;
    let (ws, wc) = sincos(TAU * f / rate);
    let (s, c) = sincos(phase);
    let (ws, wc) = ((ws * k) as i64, (wc * k) as i64);
    let q = a * (1u32 << 28) as f32;
    let (mut c, mut s) = ((c * q) as i64, (s * q) as i64);
    let n = (t60 * (ln(a.max(1e-5)) + 11.5) / 6.9) as usize;
    for y in o.iter_mut().take(n) {
        (c, s) = ((c * wc - s * ws + (1 << 29)) >> 30, (c * ws + s * wc + (1 << 29)) >> 30);
        *y += (s >> 4) as i32;
    }
}

fn unq(o: &[i32]) -> Vec<f32> {
    o.iter().map(|&v| v as f32 * (1.0 / (1u32 << 24) as f32)).collect()
}

/// Un corpo che risuona dopo un colpo (barre, campane, lamelle): per ogni modo il rapporto con `f0`,
/// il livello e il decadimento a -60 dB in secondi.
pub fn modes(rate: f32, f0: f32, partials: &[(f32, f32, f32)], len: f32) -> Vec<f32> {
    let mut o = vec![0; (len * rate) as usize];
    for &(ratio, a, t60) in partials.iter().filter(|p| p.0 * f0 < rate * 0.45) {
        ring(&mut o, f0 * ratio, t60, 0.0, a, rate);
    }
    unq(&o)
}

fn to_pcm(x: &[f32], rate: u32, peak: f32) -> Arc<Pcm> {
    let m = x.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    let g = peak / m * 32767.0;
    Arc::new(Pcm { rate, channels: 1, data: x.iter().map(|v| (v * g).clamp(-32767.0, 32767.0) as i16).collect() })
}

/// Una nota di pianoforte a modi: parziali inarmoniche (corda rigida), due corde per
/// parziale leggermente scordate (battimenti e doppio decadimento), spettro del
/// martelletto che si apre con l'intensità, colpo sordo sulla tavola armonica.
pub fn piano_note(rate: f32, pitch: u8, v: f32, seed: u32) -> Vec<f32> {
    let p = pitch as f32;
    let f0 = midi_hz(p);
    let b = 0.0001 * exp2((p - 21.0) / 16.0);
    let t60 = 14.0 * exp2(-(p - 21.0) / 24.0);
    let len = ((t60 * 0.45).clamp(1.0, 4.0) * rate) as usize;
    let mut o = vec![0; len];
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9) | 1);
    let strike = 0.12 + 0.02 * ((p - 60.0) / 40.0);
    let fc = (700.0 + 5600.0 * v * v) * (0.7 + f0 / 900.0);
    let nyq = (rate * 0.45).min(12000.0);
    for n in 1..=48 {
        let nf = n as f32;
        let f = nf * f0 * sqrt(1.0 + b * nf * nf);
        if f > nyq {
            break;
        }
        let a = sin(PI * nf * strike).abs() / nf / (1.0 + (f / fc) * (f / fc));
        if a < 1e-4 {
            continue;
        }
        let tn = t60 / (1.0 + 0.0012 * f + 0.05 * (nf - 1.0));
        let cents = 0.3 + 0.6 * (rng.f() * 0.5 + 0.5);
        let d = exp2(cents / 1200.0);
        ring(&mut o, f * d, tn * 0.55, rng.f() * PI, a * 0.62, rate);
        ring(&mut o, f / d, tn * 1.6, rng.f() * PI, a * 0.38, rate);
    }
    // martelletto e tavola: rumore sordo breve e una risonanza bassa
    let mut lp = 0.0;
    let thump = 0.05 * (0.3 + v);
    ring(&mut o, 110.0 + p, 0.25, 0.0, 0.3 * thump, rate);
    let mut o = unq(&o);
    for (i, y) in o.iter_mut().enumerate().take((rate * 0.25) as usize) {
        let t = i as f32 / rate;
        lp += (rng.f() - lp) * 0.08;
        *y += lp * exp(-t / 0.012) * thump;
    }
    // coda: dissolvenza dolce negli ultimi 25%
    let fade = len / 4;
    for (k, y) in o[len - fade..].iter_mut().enumerate() {
        let g = 1.0 - k as f32 / fade as f32;
        *y *= g * g;
    }
    o
}

/// Zone del pianoforte a `rate`: una radice ogni 5 semitoni, due strati d'intensità.
pub fn piano_bank(rate: u32) -> Vec<Sample> {
    let mut v = Vec::new();
    let mut root = 23u8;
    while root <= 106 {
        for (layer, (vel, lo, hi)) in [(0.45f32, 0u8, 84u8), (1.0, 85, 127)].iter().enumerate() {
            let x = piano_note(rate as f32, root, *vel, root as u32 * 2 + layer as u32);
            let mut s = Sample::new(to_pcm(&x, rate, if layer == 0 { 0.7 } else { 0.9 }), root);
            (s.lo, s.hi) = (if root == 23 { 0 } else { root - 2 }, if root + 5 > 106 { 127 } else { root + 2 });
            (s.vlo, s.vhi) = (*lo, *hi);
            s.adsr = Adsr { a: 0.001, d: 0.1, s: 1.0, r: 0.35 };
            v.push(s);
        }
        root += 5;
    }
    v
}

/// Batterie generate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitKind {
    Studio,
    Brush,
    Electronic,
    Tr808,
    Tr909,
}

pub const KITS: [(KitKind, &str); 5] = [(KitKind::Studio, "Studio"), (KitKind::Brush, "Spazzole"), (KitKind::Electronic, "Elettronica"), (KitKind::Tr808, "808"), (KitKind::Tr909, "909")];

/// Pezzi della batteria: nota GM di riferimento, note coperte, lunghezza (s),
/// giri di variazione, strati d'intensità.
const PIECES: [(u8, u8, u8, f32, u8, u8); 19] = [
    (36, 35, 36, 0.9, 3, 2),
    (37, 37, 37, 0.2, 2, 1),
    (38, 38, 38, 0.55, 3, 2),
    (39, 39, 39, 0.45, 2, 1),
    (40, 40, 40, 0.55, 2, 1),
    (42, 42, 42, 0.22, 3, 2),
    (44, 44, 44, 0.16, 2, 1),
    (46, 46, 46, 1.1, 2, 1),
    (41, 41, 41, 1.0, 2, 1),
    (43, 43, 43, 1.0, 2, 1),
    (45, 45, 45, 0.9, 2, 1),
    (47, 47, 47, 0.9, 2, 1),
    (48, 48, 48, 0.8, 2, 1),
    (50, 50, 50, 0.8, 2, 1),
    (49, 49, 49, 2.2, 2, 1),
    (51, 51, 51, 2.4, 2, 1),
    (53, 52, 53, 2.0, 1, 1),
    (56, 54, 57, 0.4, 1, 1),
    (70, 69, 70, 0.16, 2, 1),
];

/// Modi di una membrana circolare (rapporti di Bessel) con calo d'altezza iniziale.
pub fn membrane(o: &mut [f32], rate: f32, f: f32, drop: f32, drop_t: f32, modes: &[(f32, f32, f32)], g: f32) {
    for &(ratio, amp, t60) in modes {
        let mut ph = 0.0f32;
        let k = exp(-6.9 / (t60 * rate));
        let kd = exp(-1.0 / (drop_t * rate));
        let (mut a, mut d) = (amp * g, drop);
        for y in o.iter_mut() {
            ph = fract(ph + f * ratio * (1.0 + d) / rate);
            *y += sin(TAU * ph) * a;
            a *= k;
            d *= kd;
            if a < 1e-5 {
                break;
            }
        }
    }
}

/// Rumore filtrato (0 passa-basso, 1 passa-banda, 2 passa-alto) con attacco e coda.
pub fn noise(o: &mut [f32], rate: f32, rng: &mut Rng, kind: u8, fc: f32, q: f32, att: f32, t60: f32, g: f32) {
    let mut f = Svf::default();
    f.set(fc, q, rate);
    let k = exp(-6.9 / (t60 * rate));
    let ai = 1.0 / (att * rate).max(1.0);
    let (mut a, mut up) = (g, 0.0f32);
    for y in o.iter_mut() {
        up = (up + ai).min(1.0);
        let (lp, bp, hp) = f.tick(rng.f());
        *y += [lp, bp, hp][kind as usize % 3] * a * up;
        a *= k;
        if a < 1e-5 {
            break;
        }
    }
}

/// Metallo: tante parziali inarmoniche sparse fra `lo` e `hi` (piatti, charleston, campanaccio).
fn metal(o: &mut [f32], rate: f32, rng: &mut Rng, lo: f32, hi: f32, n: usize, t60: f32, g: f32) {
    let hi = hi.min(rate * 0.45);
    let mut q = vec![0; o.len()];
    for i in 0..n {
        let f = lo * pow(hi / lo, (i as f32 + 0.5 + rng.f() * 0.45) / n as f32);
        let t = t60 * (0.6 + 0.4 * (rng.f() * 0.5 + 0.5)) * pow(lo / f, 0.3);
        ring(&mut q, f, t, rng.f() * PI, g / sqrt(n as f32), rate);
    }
    o.iter_mut().zip(unq(&q)).for_each(|(y, v)| *y += v);
}

/// Un colpo di batteria: pezzo GM, intensità 0..1, variazione (seme).
pub fn drum_hit(kit: KitKind, piece: u8, v: f32, seed: u32, rate: f32, len: f32) -> Vec<f32> {
    use KitKind::*;
    // Lo shaker è il charleston a pedale, senza il pedale: non zittisce quello aperto.
    let piece = if piece == 70 { 44 } else { piece };
    let mut o = vec![0.0f32; (len * rate) as usize];
    let mut rng = Rng(seed.wrapping_mul(0x2545_F491).wrapping_add(piece as u32 * 7919) | 1);
    let j = |r: &mut Rng, a: f32| 1.0 + r.f() * a;
    let brush = kit == Brush;
    let analog = matches!(kit, Tr808 | Tr909 | Electronic);
    let vv = 0.4 + 0.6 * v;
    match piece {
        36 => match kit {
            Tr808 => {
                membrane(&mut o, rate, 49.0 * j(&mut rng, 0.01), 0.6, 0.01, &[(1.0, 1.0, 0.9)], 1.0);
                noise(&mut o, rate, &mut rng, 0, 1500.0, 0.7, 0.0005, 0.006, 0.2 * v);
            }
            Tr909 | Electronic => {
                membrane(&mut o, rate, 52.0 * j(&mut rng, 0.01), 2.8, 0.008, &[(1.0, 1.0, if kit == Electronic { 0.7 } else { 0.45 })], 1.0);
                noise(&mut o, rate, &mut rng, 1, 3500.0, 0.8, 0.0003, 0.006, 0.5 * v);
                o.iter_mut().for_each(|y| *y = tanh(*y * 1.6));
            }
            _ => {
                let f = if brush { 62.0 } else { 54.0 } * j(&mut rng, 0.015);
                membrane(&mut o, rate, f, 1.1, 0.012, &[(1.0, 1.0, 0.42), (1.59, 0.22, 0.16), (2.14, 0.1, 0.1), (2.3, 0.06, 0.08)], 1.0);
                noise(&mut o, rate, &mut rng, 0, if brush { 1200.0 } else { 3200.0 }, 0.7, 0.0005, 0.014, (if brush { 0.15 } else { 0.55 }) * v * v);
            }
        },
        37 => {
            membrane(&mut o, rate, 1650.0 * j(&mut rng, 0.02), 0.0, 1.0, &[(1.0, 0.6, 0.03), (0.27, 0.5, 0.05)], 1.0);
            noise(&mut o, rate, &mut rng, 2, 2500.0, 0.7, 0.0002, 0.01, 0.3);
        }
        38 | 40 => {
            let f = if analog { 230.0 } else { 188.0 } * j(&mut rng, 0.015);
            let rim = piece == 40;
            if brush {
                // spazzola: strisciata di rumore con attacco morbido, poca pelle
                membrane(&mut o, rate, f, 0.0, 1.0, &[(1.0, 0.25, 0.15), (1.59, 0.1, 0.1)], 0.5 * vv);
                let fc = 3800.0 * j(&mut rng, 0.1);
                noise(&mut o, rate, &mut rng, 1, fc, 0.5, 0.012, 0.32, 0.7);
            } else if analog {
                membrane(&mut o, rate, f, 0.3, 0.01, &[(1.0, 1.0, 0.12), (1.86, 0.6, 0.08)], 0.7);
                noise(&mut o, rate, &mut rng, 2, if kit == Tr808 { 1800.0 } else { 3000.0 }, 0.7, 0.0005, if kit == Tr808 { 0.2 } else { 0.28 }, 0.6);
                if kit == Electronic {
                    for k in 0..3 {
                        let at = (k as f32 * 0.009 * rate) as usize;
                        noise(&mut o[at..], rate, &mut rng, 1, 1200.0, 2.0, 0.0005, if k == 2 { 0.16 } else { 0.01 }, 0.6);
                    }
                }
            } else {
                membrane(&mut o, rate, f, 0.15, 0.008, &[(1.0, 1.0, 0.22), (1.59, 0.55, 0.14), (2.14, 0.4, 0.11), (2.3, 0.3, 0.09), (2.65, 0.22, 0.07)], 0.7);
                let fc = 5200.0 * j(&mut rng, 0.08);
                noise(&mut o, rate, &mut rng, 1, fc, 0.6, 0.001, 0.24 * (0.7 + 0.3 * v), 0.75);
                noise(&mut o, rate, &mut rng, 2, 2200.0, 0.7, 0.0002, 0.008, 0.5 * v);
                if rim {
                    membrane(&mut o, rate, 920.0, 0.0, 1.0, &[(1.0, 0.5, 0.06)], 1.0);
                }
            }
        }
        39 => {
            for k in 0..4 {
                let at = (k as f32 * 0.0095 * j(&mut rng, 0.1) * rate) as usize;
                noise(&mut o[at..], rate, &mut rng, 1, 1150.0, 2.2, 0.0004, if k == 3 { 0.18 } else { 0.012 }, 0.8);
            }
        }
        42 | 44 | 46 => {
            let t = match piece {
                42 => 0.07,
                44 => 0.045,
                _ => 0.8,
            } * j(&mut rng, 0.1);
            let t = if brush { t * 0.8 } else { t };
            if kit == Tr808 {
                for (i, f) in [205.3f32, 304.4, 369.6, 522.7, 540.0, 800.0].iter().enumerate() {
                    let mut ph = i as f32 * 0.17;
                    let k = exp(-6.9 / (t * rate));
                    let mut a = 0.25;
                    for y in o.iter_mut() {
                        ph = fract(ph + f * 1.7 / rate);
                        *y += if ph < 0.5 { a } else { -a };
                        a *= k;
                    }
                }
                let mut hp = Svf::default();
                hp.set(7500.0, 0.7, rate);
                o.iter_mut().for_each(|y| *y = hp.tick(*y).2);
            } else {
                metal(&mut o, rate, &mut rng, 3200.0, 15000.0, 28, t, if brush { 0.5 } else { 0.9 });
                noise(&mut o, rate, &mut rng, 2, 7000.0, 0.7, if brush { 0.004 } else { 0.0003 }, t * 0.8, 0.35);
            }
            if piece == 44 {
                noise(&mut o, rate, &mut rng, 1, 600.0, 1.0, 0.001, 0.02, 0.3);
            }
        }
        41 | 43 | 45 | 47 | 48 | 50 => {
            let i = [41u8, 43, 45, 47, 48, 50].iter().position(|&x| x == piece).unwrap_or(0);
            let f = [82.0, 98.0, 116.0, 138.0, 164.0, 195.0][i] * j(&mut rng, 0.015);
            if analog {
                membrane(&mut o, rate, f * 1.2, 0.5, 0.03, &[(1.0, 1.0, 0.5)], 1.0);
            } else {
                membrane(&mut o, rate, f, 0.22, 0.05, &[(1.0, 1.0, 0.65), (1.5, 0.35, 0.3), (2.0, 0.18, 0.18), (2.44, 0.08, 0.12)], 1.0);
                noise(&mut o, rate, &mut rng, 0, if brush { 1500.0 } else { 3000.0 }, 0.7, 0.0005, 0.02, 0.3 * v);
            }
        }
        49 => {
            let a = if brush { 0.01 } else { 0.002 };
            let t = 1.9 * j(&mut rng, 0.1);
            metal(&mut o, rate, &mut rng, 1100.0, 13000.0, 44, t, 0.8);
            noise(&mut o, rate, &mut rng, 2, 4000.0, 0.6, a, 1.3, 0.35);
        }
        51 => {
            // Fitto e in gran parte fruscio: con pochi modi lunghi, colpi vicini diventano un accordo fisso.
            metal(&mut o, rate, &mut rng, 2600.0, 13000.0, 72, 0.9, 0.4);
            metal(&mut o, rate, &mut rng, 480.0, 1500.0, 9, 0.7, 0.07);
            noise(&mut o, rate, &mut rng, 1, 5200.0, 0.5, 0.004, 1.1, 0.1);
            noise(&mut o, rate, &mut rng, 2, 6000.0, 0.7, if brush { 0.01 } else { 0.0003 }, if brush { 0.3 } else { 0.03 }, 0.5);
        }
        53 => {
            metal(&mut o, rate, &mut rng, 700.0, 2400.0, 7, 2.0, 0.8);
            metal(&mut o, rate, &mut rng, 3000.0, 9000.0, 14, 1.2, 0.3);
        }
        _ => {
            // campanaccio: due toni quadri nel passa-banda
            for (f, a) in [(562.0f32, 0.5f32), (845.0, 0.35)] {
                let mut ph = 0.0f32;
                let k = exp(-6.9 / (0.32 * rate));
                let mut g = a;
                for y in o.iter_mut() {
                    ph = fract(ph + f / rate);
                    *y += if ph < 0.5 { g } else { -g };
                    g *= k;
                }
            }
            let mut bp = Bp::new(700.0, 1.2, rate);
            o.iter_mut().for_each(|y| *y = bp.tick(*y));
        }
    }
    o
}

/// Zone di una batteria a `rate`: ogni pezzo con i suoi giri e strati.
pub fn kit_bank(kit: KitKind, rate: u32) -> Vec<Sample> {
    let mut out = Vec::new();
    for &(root, lo, hi, len, rr, layers) in &PIECES {
        for layer in 0..layers {
            for k in 0..rr {
                let v = if layers == 1 { 0.85 } else { [0.5, 1.0][layer as usize] };
                let x = drum_hit(kit, root, v, k as u32 * 31 + layer as u32 * 7 + kit as u32 * 101, rate as f32, len);
                // Il ride batte sempre e sta sotto agli altri.
                let peak = 0.85 * if layers > 1 && layer == 0 { 0.7 } else { 1.0 } * if root == 51 { 0.5 } else { 1.0 };
                let mut s = Sample::new(to_pcm(&x, rate, peak), root);
                (s.lo, s.hi) = (lo, hi);
                if layers > 1 {
                    (s.vlo, s.vhi) = if layer == 0 { (0, 79) } else { (80, 127) };
                }
                if rr > 1 {
                    s.seq = (k + 1, rr);
                }
                // le pelli suonano fino in fondo anche dopo il rilascio del tasto
                s.adsr = Adsr { a: 0.0005, d: 0.1, s: 1.0, r: len * 1.5 };
                out.push(s);
            }
        }
    }
    out
}

/// Batteria a campioni: i charleston chiusi zittiscono quello aperto.
pub struct DrumKit {
    pub poly: Poly<SamplerVoice>,
}

impl DrumKit {
    pub fn new(rate: f32, zones: Arc<[Sample]>) -> DrumKit {
        DrumKit { poly: super::synth::shared_sampler(rate, zones, 24) }
    }
}

impl Instrument for DrumKit {
    fn note_on(&mut self, pitch: u8, vel: u8) {
        if matches!(pitch, 42 | 44) {
            self.poly.voices.iter_mut().filter(|v| v.key() == 46).for_each(SamplerVoice::choke);
        }
        self.poly.note_on(pitch, vel);
    }
    fn note_off(&mut self, pitch: u8) {
        self.poly.note_off(pitch)
    }
    fn all_off(&mut self) {
        self.poly.all_off()
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.poly.render(l, r)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::audio::mix::tests::allocs;
    use alloc::boxed::Box;

    const FS: f32 = 44100.0;

    fn play(inst: &mut dyn Instrument, pitch: u8, v: u8, on: usize, total: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; total], vec![0.0; total]);
        inst.note_on(pitch, v);
        for i in (0..total).step_by(256) {
            if i == on {
                inst.note_off(pitch);
            }
            let e = (i + 256).min(total);
            inst.render(&mut l[i..e], &mut r[i..e]);
        }
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "NaN");
        l.iter().zip(&r).map(|(a, b)| a + b).collect()
    }

    /// Altezza per autocorrelazione normalizzata (40..1500 Hz).
    fn pitch(x: &[f32]) -> f32 {
        let x = &x[..x.len().min(8192)];
        let (lo, hi) = ((FS / 1500.0) as usize, (FS / 40.0) as usize);
        let ac = |k: usize| x.iter().zip(&x[k..]).map(|(a, b)| a * b).sum::<f32>() / (x.len() - k) as f32;
        let e0 = ac(0);
        let mut best = (lo, f32::MIN);
        let mut k = lo;
        while k < hi && ac(k + 1) < ac(k) {
            k += 1;
        }
        for k in k..hi {
            let v = ac(k);
            if v > best.1 + 1e-9 && v > 0.5 * e0 {
                best = (k, v);
                if ac(k + 1) < v {
                    break;
                }
            }
        }
        FS / best.0 as f32
    }

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * log2(a / b)
    }

    #[test]
    fn models_are_in_tune_and_finite() {
        let cases: [(&str, Box<dyn Instrument>, u8, f32); 9] = [
            ("acustica", Box::new(guitar(FS, Guitar::acoustic())), 57, 25.0),
            ("elettrica", Box::new(guitar(FS, Guitar::electric())), 64, 25.0),
            ("basso", Box::new(guitar(FS, Guitar::bass())), 40, 30.0),
            ("slap", Box::new(guitar(FS, Guitar::slap())), 40, 35.0),
            ("flauto", Box::new(wind(FS, Wind::Flute)), 72, 50.0),
            ("clarinetto", Box::new(wind(FS, Wind::Clarinet)), 60, 50.0),
            ("tromba", Box::new(brass(FS, 0)), 64, 30.0),
            ("archi", Box::new(bowed(FS, 3)), 62, 30.0),
            ("coro", Box::new(choir(FS, 1)), 60, 30.0),
        ];
        for (name, mut inst, p, tol) in cases {
            let x = play(inst.as_mut(), p, 100, 30000, 36000);
            let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.05 && peak < 2.0, "{name}: picco {peak}");
            let f = pitch(&x[6000..]);
            let c = cents(f, midi_hz(p as f32));
            std::println!("{name}: {f} Hz ({c} cent) picco {peak}");
            assert!(c.abs() < tol, "{name}: {f} Hz invece di {} ({c} cent)", midi_hz(p as f32));
        }
    }

    #[test]
    fn models_render_without_alloc() {
        let mut insts: Vec<Box<dyn Instrument>> = vec![Box::new(guitar(FS, Guitar::slap())), Box::new(wind(FS, Wind::Flute)), Box::new(brass(FS, 3)), Box::new(bowed(FS, 4)), Box::new(choir(FS, 1))];
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        let (_, n) = allocs(|| {
            for i in insts.iter_mut() {
                i.note_on(60, 100);
                i.note_on(64, 90);
                for _ in 0..20 {
                    i.render(&mut l, &mut r);
                }
                i.all_off();
            }
        });
        assert_eq!(n, 0, "suonare non alloca");
    }

    #[test]
    fn piano_has_inharmonic_partials_and_layers() {
        let soft = piano_note(16000.0, 60, 0.4, 1);
        let hard = piano_note(16000.0, 60, 1.0, 1);
        assert!(soft.len() > 16000 && soft.iter().all(|x| x.is_finite()));
        // il forte è più brillante: più energia nella differenza prima (acuti)
        let hf = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / x.iter().map(|v| v * v).sum::<f32>();
        assert!(hf(&hard[..4000]) > hf(&soft[..4000]) * 1.3);
        let bank = piano_bank(8000);
        assert!(bank.len() >= 30 && bank.iter().all(|s| s.vlo <= s.vhi && s.lo <= s.root && s.root <= s.hi));
        // ogni tasto ha una zona per strato
        for k in 0..128u8 {
            for v in [30u8, 120] {
                assert!(bank.iter().any(|s| (s.lo..=s.hi).contains(&k) && (s.vlo..=s.vhi).contains(&v)), "tasto {k} vel {v}");
            }
        }
    }

    #[test]
    fn kits_round_robin_and_choke() {
        for (k, name) in KITS {
            let bank = kit_bank(k, 8000);
            for p in [36u8, 38, 42, 46, 49, 51] {
                assert!(bank.iter().any(|s| (s.lo..=s.hi).contains(&p)), "{name}: {p}");
            }
            assert!(bank.iter().all(|s| s.pcm.data.iter().any(|&x| x.unsigned_abs() > 10000)), "{name}: muto");
        }
        // due colpi di rullante consecutivi suonano diversi (giro di variazione)
        let zones: Arc<[Sample]> = kit_bank(KitKind::Studio, 16000).into();
        let mut kit = DrumKit::new(16000.0, zones);
        let a = play(&mut kit, 38, 110, 100, 4000);
        let b = play(&mut kit, 38, 110, 100, 4000);
        assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1e-3), "variazione");
        // il charleston chiuso zittisce quello aperto
        let mut kit2 = DrumKit::new(16000.0, kit_bank(KitKind::Studio, 16000).into());
        let open = play(&mut kit2, 46, 110, 100, 4000);
        let mut l = vec![0.0; 8000];
        let mut r = vec![0.0; 8000];
        kit2.note_on(42, 1);
        kit2.render(&mut l, &mut r);
        let tail: f32 = l[6000..].iter().map(|x| x.abs()).sum();
        assert!(open.iter().any(|x| x.abs() > 0.01) && tail < 1.0, "choke {tail}");
    }
}
