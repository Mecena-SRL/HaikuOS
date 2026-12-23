//! Strumenti virtuali per il DAW: sintetizzatore analogico sottrattivo
//! (2 oscillatori antialias PolyBLEP, sub, rumore, filtro SVF 12/24 dB con
//! inviluppo e LFO), piano elettrico FM, organo a 9 registri, corde pizzicate
//! Karplus-Strong (chitarra, basso, arpa), batteria sintetica General MIDI,
//! archi (pad), campionatore con zone e loop. Ogni strumento è un `Poly` di
//! voci con assegnazione e furto delle voci e pedale di risonanza; `Part`
//! suona una lista di `Note` al campione esatto e si collega al mixer.
//! Le voci nascono nel costruttore: suonare non alloca.
use super::math::*;
use super::mix::Source;
use crate::Pcm;
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::f32::consts::TAU;

/// Una nota della partitura, in fotogrammi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub pitch: u8,
    pub vel: u8,
    pub start: u64,
    pub len: u64,
}

/// Uno strumento polifonico pilotato a eventi.
pub trait Instrument: Send {
    fn note_on(&mut self, pitch: u8, vel: u8);
    fn note_off(&mut self, pitch: u8);
    /// Pedale di risonanza.
    fn pedal(&mut self, _down: bool) {}
    /// Rilascia tutto (stop, salto di posizione).
    fn all_off(&mut self);
    /// Somma il blocco in `l`, `r`.
    fn render(&mut self, l: &mut [f32], r: &mut [f32]);
}

/// Una voce: suona una nota alla volta.
pub trait Voice: Send {
    fn start(&mut self, pitch: u8, vel: u8);
    fn release(&mut self);
    fn active(&self) -> bool;
    /// Livello attuale, per scegliere quale voce rubare.
    fn level(&self) -> f32;
    fn render(&mut self, l: &mut [f32], r: &mut [f32]);
}

/// Allocatore di voci: stessa nota → stessa voce; poi una libera; poi la
/// rilasciata più silenziosa; infine la più vecchia.
pub struct Poly<V> {
    pub voices: Vec<V>,
    key: Vec<u8>,
    /// Tasto abbassato; nota non ancora rilasciata.
    down: Vec<bool>,
    held: Vec<bool>,
    age: Vec<u64>,
    clock: u64,
    sustain: bool,
}

impl<V: Voice> Poly<V> {
    pub fn new(n: usize, f: impl FnMut() -> V) -> Self {
        let voices: Vec<V> = core::iter::repeat_with(f).take(n.max(1)).collect();
        let n = voices.len();
        Poly { voices, key: vec![0; n], down: vec![false; n], held: vec![false; n], age: vec![0; n], clock: 0, sustain: false }
    }

    fn pick(&self, pitch: u8) -> usize {
        let n = self.voices.len();
        let on = |i: usize| self.voices[i].active();
        if let Some(i) = (0..n).find(|&i| on(i) && self.key[i] == pitch) {
            return i;
        }
        if let Some(i) = (0..n).find(|&i| !on(i)) {
            return i;
        }
        let rank = |i: usize| (self.held[i], if self.held[i] { 0.0 } else { self.voices[i].level() }, self.age[i]);
        (0..n).min_by(|&a, &b| rank(a).partial_cmp(&rank(b)).unwrap_or(core::cmp::Ordering::Equal)).unwrap_or(0)
    }

    /// Voci che stanno suonando.
    pub fn playing(&self) -> usize {
        self.voices.iter().filter(|v| v.active()).count()
    }
}

impl<V: Voice> Instrument for Poly<V> {
    fn note_on(&mut self, pitch: u8, vel: u8) {
        if vel == 0 {
            return self.note_off(pitch);
        }
        let i = self.pick(pitch);
        self.voices[i].start(pitch, vel);
        self.clock += 1;
        (self.key[i], self.down[i], self.held[i], self.age[i]) = (pitch, true, true, self.clock);
    }

    fn note_off(&mut self, pitch: u8) {
        for i in 0..self.voices.len() {
            if self.key[i] == pitch && self.down[i] {
                self.down[i] = false;
                if !self.sustain && self.held[i] {
                    self.held[i] = false;
                    self.voices[i].release();
                }
            }
        }
    }

    fn pedal(&mut self, down: bool) {
        self.sustain = down;
        if !down {
            for i in 0..self.voices.len() {
                if self.held[i] && !self.down[i] {
                    self.held[i] = false;
                    self.voices[i].release();
                }
            }
        }
    }

    fn all_off(&mut self) {
        self.sustain = false;
        for i in 0..self.voices.len() {
            if self.held[i] {
                self.voices[i].release();
            }
            (self.down[i], self.held[i]) = (false, false);
        }
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.render(l, r);
        }
    }
}

// ------------------------------------------------------------ mattoni comuni

/// Attacco, decadimento, sostegno (livello) e rilascio, in secondi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
}

/// Inviluppo: attacco lineare, decadimento e rilascio esponenziali (-60 dB nel tempo dato).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Env {
    pub(crate) st: u8,
    pub(crate) v: f32,
    ai: f32,
    dk: f32,
    s: f32,
    pub(crate) rk: f32,
}

impl Env {
    pub(crate) fn new(p: Adsr, rate: f32) -> Self {
        let k = |t: f32| exp(-6.9 / (t * rate).max(1.0));
        Env { st: 0, v: 0.0, ai: 1.0 / (p.a * rate).max(1.0), dk: k(p.d), s: p.s.clamp(0.0, 1.0), rk: k(p.r) }
    }
    pub(crate) fn on(&mut self) {
        self.st = 1;
    }
    pub(crate) fn off(&mut self) {
        if self.st != 0 {
            self.st = 4;
        }
    }
    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        match self.st {
            1 => {
                self.v += self.ai;
                if self.v >= 1.0 {
                    (self.v, self.st) = (1.0, 2);
                }
            }
            2 => {
                self.v = self.s + (self.v - self.s) * self.dk;
                if (self.v - self.s).abs() < 1e-4 {
                    self.v = self.s;
                    self.st = if self.s <= 0.0 { 0 } else { 3 };
                }
            }
            4 => {
                self.v *= self.rk;
                if self.v < 1e-4 {
                    (self.v, self.st) = (0.0, 0);
                }
            }
            _ => {}
        }
        self.v
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Saw,
    Square,
    Triangle,
    Noise,
}

/// Correzione PolyBLEP di un gradino in `t` (fase 0..1, passo `dt`).
#[inline]
pub(crate) fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

#[inline]
fn osc(w: Wave, t: f32, dt: f32, pw: f32, rng: &mut Rng) -> f32 {
    match w {
        Wave::Sine => sin(TAU * t),
        Wave::Saw => 2.0 * t - 1.0 - blep(t, dt),
        Wave::Square => (if t < pw { 1.0 } else { -1.0 }) + blep(t, dt) - blep(fract(t + 1.0 - pw), dt),
        Wave::Triangle => 4.0 * (t - 0.5).abs() - 1.0,
        Wave::Noise => rng.f(),
    }
}

/// Filtro a variabili di stato TPT (Simper): stabile anche modulato.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Svf {
    s1: f32,
    s2: f32,
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Svf {
    pub(crate) fn set(&mut self, fc: f32, q: f32, rate: f32) {
        let g = tan(core::f32::consts::PI * fc.clamp(10.0, rate * 0.45) / rate);
        self.k = 1.0 / q.max(0.1);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// (passa-basso, passa-banda, passa-alto)
    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.s2;
        let v1 = self.a1 * self.s1 + self.a2 * v3;
        let v2 = self.s2 + self.a2 * self.s1 + self.a3 * v3;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        (v2, v1, x - self.k * v1 - v2)
    }
}

pub(crate) fn vel(v: u8) -> f32 {
    v.min(127) as f32 / 127.0
}

// ------------------------------------------------------------ synth analogico

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Low12,
    Low24,
    Band,
    High,
}

/// Patch del sintetizzatore sottrattivo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Analog {
    /// Due oscillatori: forma, trasposizione in semitoni, livello.
    pub osc: [(Wave, f32, f32); 2],
    /// Larghezza d'impulso delle onde quadre (0.05..0.95).
    pub pw: f32,
    /// Sub-oscillatore quadro un'ottava sotto e rumore.
    pub sub: f32,
    pub noise: f32,
    pub mode: Mode,
    pub cutoff: f32,
    /// Risonanza 0..1.
    pub reso: f32,
    /// Inviluppo, velocity e tastiera sul taglio, in ottave (tastiera 1 = segue la nota).
    pub env_amt: f32,
    pub vel_amt: f32,
    pub keytrack: f32,
    pub amp: Adsr,
    pub fenv: Adsr,
    /// LFO sinusoidale: Hz, semitoni, ottave di taglio, profondità tremolo.
    pub lfo_hz: f32,
    pub lfo_pitch: f32,
    pub lfo_cut: f32,
    pub lfo_amp: f32,
    pub level: f32,
}

impl Analog {
    pub fn bass() -> Self {
        Analog {
            osc: [(Wave::Saw, 0.0, 0.6), (Wave::Square, -12.0, 0.4)],
            pw: 0.5,
            sub: 0.3,
            noise: 0.0,
            mode: Mode::Low24,
            cutoff: 180.0,
            reso: 0.3,
            env_amt: 3.0,
            vel_amt: 1.0,
            keytrack: 0.5,
            amp: Adsr { a: 0.002, d: 0.3, s: 0.8, r: 0.08 },
            fenv: Adsr { a: 0.001, d: 0.25, s: 0.1, r: 0.1 },
            lfo_hz: 5.0,
            lfo_pitch: 0.0,
            lfo_cut: 0.0,
            lfo_amp: 0.0,
            level: 0.3,
        }
    }
    pub fn lead() -> Self {
        Analog {
            osc: [(Wave::Saw, 0.0, 0.5), (Wave::Saw, 0.07, 0.5)],
            mode: Mode::Low12,
            cutoff: 1200.0,
            reso: 0.4,
            env_amt: 2.0,
            keytrack: 0.8,
            amp: Adsr { a: 0.005, d: 0.2, s: 0.9, r: 0.15 },
            fenv: Adsr { a: 0.01, d: 0.4, s: 0.4, r: 0.2 },
            lfo_pitch: 0.15,
            sub: 0.0,
            level: 0.22,
            ..Self::bass()
        }
    }
    pub fn pad() -> Self {
        Analog {
            osc: [(Wave::Saw, -0.08, 0.5), (Wave::Square, 0.08, 0.4)],
            pw: 0.3,
            sub: 0.0,
            noise: 0.02,
            mode: Mode::Low12,
            cutoff: 900.0,
            reso: 0.15,
            env_amt: 1.0,
            vel_amt: 0.5,
            amp: Adsr { a: 0.6, d: 1.0, s: 0.8, r: 1.2 },
            fenv: Adsr { a: 1.0, d: 2.0, s: 0.5, r: 1.0 },
            lfo_hz: 0.3,
            lfo_cut: 0.5,
            level: 0.2,
            ..Self::lead()
        }
    }
    pub fn brass() -> Self {
        Analog {
            osc: [(Wave::Saw, 0.0, 0.6), (Wave::Saw, 0.05, 0.4)],
            cutoff: 500.0,
            reso: 0.1,
            env_amt: 2.5,
            amp: Adsr { a: 0.03, d: 0.3, s: 0.85, r: 0.2 },
            fenv: Adsr { a: 0.06, d: 0.5, s: 0.5, r: 0.2 },
            lfo_pitch: 0.05,
            ..Self::lead()
        }
    }
    pub fn pluck() -> Self {
        Analog {
            osc: [(Wave::Square, 0.0, 0.6), (Wave::Saw, 12.0, 0.3)],
            pw: 0.4,
            cutoff: 400.0,
            env_amt: 4.0,
            amp: Adsr { a: 0.001, d: 0.6, s: 0.0, r: 0.3 },
            fenv: Adsr { a: 0.001, d: 0.2, s: 0.0, r: 0.2 },
            lfo_pitch: 0.0,
            ..Self::lead()
        }
    }
}

pub struct AnalogVoice {
    pub p: Analog,
    rate: f32,
    ph: [f32; 3],
    f: [Svf; 2],
    amp: Env,
    fenv: Env,
    lfo: f32,
    note: f32,
    vel: f32,
    rng: Rng,
}

impl AnalogVoice {
    pub fn new(rate: f32, p: Analog) -> Self {
        AnalogVoice { p, rate, ph: [0.0, 0.33, 0.0], f: [Svf::default(); 2], amp: Env::default(), fenv: Env::default(), lfo: 0.0, note: 60.0, vel: 0.0, rng: Rng::default() }
    }
}

impl Voice for AnalogVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        if self.amp.st == 0 {
            self.f = [Svf::default(); 2];
        }
        let v0 = self.amp.v;
        (self.amp, self.fenv) = (Env::new(self.p.amp, self.rate), Env::new(self.p.fenv, self.rate));
        self.amp.v = v0; // ripartenza senza clic se la voce suonava ancora
        self.amp.on();
        self.fenv.on();
        (self.note, self.vel) = (pitch as f32, vel(v));
    }
    fn release(&mut self) {
        self.amp.off();
        self.fenv.off();
    }
    fn active(&self) -> bool {
        self.amp.st != 0
    }
    fn level(&self) -> f32 {
        self.amp.v
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let p = self.p;
        let q = 0.5 + p.reso.clamp(0.0, 1.0) * 19.5;
        for (lc, rc) in l.chunks_mut(16).zip(r.chunks_mut(16)) {
            // Frequenza di controllo: altezza e taglio ogni 16 campioni.
            self.lfo = fract(self.lfo + p.lfo_hz * lc.len() as f32 / self.rate);
            let m = sin(TAU * self.lfo);
            let note = self.note + p.lfo_pitch * m;
            let dt = [midi_hz(note + p.osc[0].1) / self.rate, midi_hz(note + p.osc[1].1) / self.rate, midi_hz(note - 12.0) / self.rate];
            let oct = p.env_amt * self.fenv.v + p.vel_amt * (self.vel - 1.0) + p.keytrack * (self.note - 60.0) / 12.0 + p.lfo_cut * m;
            let fc = p.cutoff * exp2(oct.clamp(-10.0, 10.0));
            self.f[0].set(fc, if p.mode == Mode::Low24 { 0.54 + q * 0.5 } else { q }, self.rate);
            self.f[1].set(fc, 1.31, self.rate);
            let trem = 1.0 - p.lfo_amp * (0.5 + 0.5 * m);
            for (a, b) in lc.iter_mut().zip(rc.iter_mut()) {
                let mut x = 0.0;
                for ((ph, d), (w, _, lv)) in self.ph.iter_mut().zip(dt).zip(p.osc) {
                    x += lv * osc(w, *ph, d, p.pw, &mut self.rng);
                    *ph = fract(*ph + d);
                }
                x += p.sub * osc(Wave::Square, self.ph[2], dt[2], 0.5, &mut self.rng) + p.noise * self.rng.f();
                self.ph[2] = fract(self.ph[2] + dt[2]);
                let (lp, bp, hp) = self.f[0].tick(x);
                let y = match p.mode {
                    Mode::Low12 => lp,
                    Mode::Low24 => self.f[1].tick(lp).0,
                    Mode::Band => bp,
                    Mode::High => hp,
                };
                self.fenv.next();
                let g = self.amp.next() * p.level * (0.3 + 0.7 * self.vel) * trem;
                *a += y * g;
                *b += y * g;
            }
        }
    }
}

// ------------------------------------------------------------ piano elettrico FM

/// Piano elettrico FM a due coppie di operatori (corpo e "tine" metallico).
pub struct EPianoVoice {
    rate: f32,
    ph: [f32; 4],
    f: f32,
    amp: f32,
    att: u32,
    dk: f32,
    tine: f32,
    tk: f32,
    body: f32,
    bk: f32,
    rk: f32,
    rel: bool,
    vel: f32,
}

impl EPianoVoice {
    pub fn new(rate: f32) -> Self {
        EPianoVoice { rate, ph: [0.0; 4], f: 0.0, amp: 0.0, att: 0, dk: 0.0, tine: 0.0, tk: 0.0, body: 0.0, bk: 0.0, rk: exp(-6.9 / (0.25 * rate)), rel: false, vel: 0.0 }
    }
}

impl Voice for EPianoVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let k = |t: f32| exp(-1.0 / (t * self.rate));
        (self.f, self.vel, self.att, self.rel) = (midi_hz(pitch as f32), vel(v), (self.rate * 0.002) as u32, false);
        self.dk = k(2.2 * exp2(-(pitch as f32 - 60.0) / 24.0));
        (self.tine, self.tk) = (0.4 + 2.0 * self.vel, k(0.05));
        (self.body, self.bk) = (0.3 + 1.2 * self.vel * self.vel, k(0.8));
        if self.amp == 0.0 {
            self.ph = [0.0; 4];
        }
    }
    fn release(&mut self) {
        self.rel = true;
    }
    fn active(&self) -> bool {
        self.amp > 1e-4 || self.att > 0
    }
    fn level(&self) -> f32 {
        self.amp
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let inc = self.f / self.rate;
        let ratios = [1.0, 1.0, 1.0, 14.0];
        let peak = 0.25 * (0.25 + 0.75 * self.vel);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if self.att > 0 {
                self.amp += (peak - self.amp) / self.att as f32;
                self.att -= 1;
            } else {
                self.amp *= if self.rel { self.rk } else { self.dk };
            }
            self.tine *= self.tk;
            self.body *= self.bk;
            let m1 = sin(TAU * self.ph[1]) * self.body;
            let m2 = sin(TAU * self.ph[3]) * self.tine;
            let c1 = sin(TAU * self.ph[0] + m1);
            let c2 = sin(TAU * self.ph[2] + m2);
            for (p, k) in self.ph.iter_mut().zip(ratios) {
                *p = fract(*p + inc * k);
            }
            let y = (0.6 * c1 + 0.4 * c2) * self.amp;
            *a += y;
            *b += y;
        }
        if self.amp < 1e-4 && self.att == 0 {
            self.amp = 0.0;
        }
    }
}

// ------------------------------------------------------------ organo

/// Registri tipici (16', 5⅓', 8', 4', 2⅔', 2', 1⅗', 1⅓', 1'), livelli 0..8.
pub const DRAWBARS: [(&str, [u8; 9]); 4] = [("Jazz", [8, 8, 8, 0, 0, 0, 0, 0, 0]), ("Gospel", [8, 8, 8, 8, 8, 8, 8, 8, 8]), ("Rock", [8, 8, 8, 8, 0, 0, 0, 0, 8]), ("Flauto", [0, 0, 8, 4, 0, 0, 0, 0, 0])];

const BAR_RATIO: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];

pub struct OrganVoice {
    rate: f32,
    /// Livelli dei registri (0..8) e percussione sulla terza armonica.
    pub bars: [u8; 9],
    pub perc: bool,
    ph: [f32; 9],
    f: f32,
    env: Env,
    click: f32,
    pk: f32,
    pv: f32,
    rng: Rng,
}

impl OrganVoice {
    pub fn new(rate: f32, bars: [u8; 9]) -> Self {
        OrganVoice { rate, bars, perc: true, ph: [0.0; 9], f: 0.0, env: Env::default(), click: 0.0, pk: exp(-1.0 / (0.25 * rate)), pv: 0.0, rng: Rng::default() }
    }
}

impl Voice for OrganVoice {
    fn start(&mut self, pitch: u8, _v: u8) {
        self.f = midi_hz(pitch as f32);
        let v0 = self.env.v;
        self.env = Env::new(Adsr { a: 0.004, d: 0.01, s: 1.0, r: 0.04 }, self.rate);
        self.env.v = v0;
        self.env.on();
        (self.click, self.pv) = (1.0, if self.perc { 1.0 } else { 0.0 });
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
        let g: [f32; 9] = core::array::from_fn(|i| {
            let b = self.bars[i].min(8);
            // Ogni scatto vale ~3 dB; le armoniche oltre Nyquist si spengono.
            if b == 0 || self.f * BAR_RATIO[i] > self.rate * 0.45 { 0.0 } else { db(-3.0 * (8 - b) as f32) * 0.06 }
        });
        let inc: [f32; 9] = core::array::from_fn(|i| self.f * BAR_RATIO[i] / self.rate);
        let ck = exp(-1.0 / (0.002 * self.rate));
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let mut y = 0.0;
            for i in 0..9 {
                if g[i] != 0.0 {
                    y += g[i] * sin(TAU * self.ph[i]);
                }
                self.ph[i] = fract(self.ph[i] + inc[i]);
            }
            y += 0.12 * self.pv * sin(TAU * self.ph[4]) + 0.03 * self.click * self.rng.f();
            self.pv *= self.pk;
            self.click *= ck;
            let y = y * self.env.next();
            *a += y;
            *b += y;
        }
    }
}

// ------------------------------------------------------------ corde pizzicate

/// Corda Karplus-Strong: brillantezza dell'eccitazione (0..1) e tempo di
/// decadimento a -60 dB (s) del La sopra il Do centrale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pluck {
    pub bright: f32,
    pub decay: f32,
    pub level: f32,
}

impl Pluck {
    pub fn guitar() -> Self {
        Pluck { bright: 0.75, decay: 4.0, level: 0.3 }
    }
    pub fn bass() -> Self {
        Pluck { bright: 0.35, decay: 6.0, level: 0.5 }
    }
    pub fn harp() -> Self {
        Pluck { bright: 0.45, decay: 7.0, level: 0.3 }
    }
}

pub struct PluckVoice {
    pub p: Pluck,
    rate: f32,
    buf: Vec<f32>,
    n: usize,
    i: usize,
    c: f32,
    ap: (f32, f32),
    prev: f32,
    g: f32,
    gr: f32,
    rel: bool,
    quiet: usize,
    rng: Rng,
}

impl PluckVoice {
    pub fn new(rate: f32, p: Pluck) -> Self {
        // Corda più lunga: ~20 Hz.
        PluckVoice { p, rate, buf: vec![0.0; (rate / 20.0) as usize + 2], n: 2, i: 0, c: 0.0, ap: (0.0, 0.0), prev: 0.0, g: 0.0, gr: 0.0, rel: false, quiet: usize::MAX, rng: Rng(0x1234_5678) }
    }
}

impl Voice for PluckVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let f = midi_hz(pitch as f32);
        let period = self.rate / f - 0.5; // la media a due prese ritarda di mezzo campione
        let mut n = floor(period) as usize;
        let mut frac = period - n as f32;
        if frac < 0.1 && n > 2 {
            n -= 1;
            frac += 1.0;
        }
        self.n = n.clamp(2, self.buf.len());
        self.c = (1.0 - frac) / (1.0 + frac);
        // Eccitazione: rumore filtrato secondo brillantezza e velocity, senza continua.
        let v = vel(v);
        let k = 0.05 + 0.95 * self.p.bright * (0.4 + 0.6 * v);
        let mut y = 0.0;
        for s in self.buf[..self.n].iter_mut() {
            y += (self.rng.f() - y) * k;
            *s = y;
        }
        let mean = self.buf[..self.n].iter().sum::<f32>() / self.n as f32;
        let peak = self.buf[..self.n].iter().fold(1e-6f32, |m, s| m.max((s - mean).abs()));
        let a = self.p.level * (0.2 + 0.8 * v) / peak;
        self.buf[..self.n].iter_mut().for_each(|s| *s = (*s - mean) * a);
        // Il filtro a due prese smorza già gli acuti; g regola il decadimento della fondamentale.
        let t60 = self.p.decay * sqrt((440.0 / f).clamp(0.25, 4.0));
        self.g = db(-60.0 / (t60 * f));
        self.gr = db(-60.0 / (0.12 * f));
        (self.i, self.ap, self.prev, self.rel, self.quiet) = (0, (0.0, 0.0), 0.0, false, 0);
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
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = self.buf[self.i];
            let avg = 0.5 * (x + self.prev);
            self.prev = x;
            let y = self.c * avg + self.ap.0 - self.c * self.ap.1;
            self.ap = (avg, y);
            self.buf[self.i] = y * g;
            self.i = if self.i + 1 >= self.n { 0 } else { self.i + 1 };
            self.quiet = if x.abs() < 1e-4 { self.quiet + 1 } else { 0 };
            *a += x;
            *b += x;
        }
        if !self.active() {
            self.buf[..self.n].fill(0.0);
        }
    }
}

// ------------------------------------------------------------ batteria

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drum {
    Kick,
    Snare,
    Rim,
    Clap,
    ClosedHat,
    PedalHat,
    OpenHat,
    /// Tom dal più grave (0) al più acuto (5).
    Tom(u8),
    Crash,
    Ride,
}

/// Mappa General MIDI (canale 10).
pub fn drum(pitch: u8) -> Option<Drum> {
    use Drum::*;
    Some(match pitch {
        35 | 36 => Kick,
        37 => Rim,
        38 | 40 => Snare,
        39 => Clap,
        42 => ClosedHat,
        44 => PedalHat,
        46 => OpenHat,
        41 => Tom(0),
        43 => Tom(1),
        45 => Tom(2),
        47 => Tom(3),
        48 => Tom(4),
        50 => Tom(5),
        49 | 52 | 55 | 57 => Crash,
        51 | 53 | 59 => Ride,
        _ => return None,
    })
}

/// Frequenze dei sei oscillatori quadri "metallici" (TR-808).
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

pub struct DrumVoice {
    rate: f32,
    kind: Option<Drum>,
    t: u32,
    ph: f32,
    mph: [f32; 6],
    // altezza: da f1 a f0 con costante pk; tono, rumore, metallo: livello e decadimento
    f0: f32,
    f1: f32,
    pe: f32,
    pk: f32,
    tone: (f32, f32),
    noise: (f32, f32),
    metal: (f32, f32),
    mscale: f32,
    nf: Svf,
    mf: [Svf; 2],
    nhp: bool,
    vel: f32,
    rng: Rng,
}

impl DrumVoice {
    pub fn new(rate: f32) -> Self {
        DrumVoice {
            rate,
            kind: None,
            t: 0,
            ph: 0.0,
            mph: [0.0; 6],
            f0: 0.0,
            f1: 0.0,
            pe: 0.0,
            pk: 0.0,
            tone: (0.0, 0.0),
            noise: (0.0, 0.0),
            metal: (0.0, 0.0),
            mscale: 1.0,
            nf: Svf::default(),
            mf: [Svf::default(); 2],
            nhp: false,
            vel: 0.0,
            rng: Rng(0xD5A1_0001),
        }
    }

    /// Ferma in fretta (piatto aperto chiuso dal pedale).
    pub fn choke(&mut self) {
        let k = exp(-1.0 / (0.01 * self.rate));
        self.noise.1 = self.noise.1.min(k);
        self.metal.1 = self.metal.1.min(k);
        self.tone.1 = self.tone.1.min(k);
    }

    pub fn kind(&self) -> Option<Drum> {
        self.kind
    }
}

impl Voice for DrumVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        use Drum::*;
        let Some(d) = drum(pitch) else {
            self.kind = None;
            return;
        };
        let rate = self.rate;
        let k = |t: f32| exp(-1.0 / (t * rate));
        (self.kind, self.t, self.ph, self.vel) = (Some(d), 0, 0.0, vel(v) * vel(v) * 0.9 + 0.1 * vel(v));
        (self.tone, self.noise, self.metal, self.pe, self.nhp, self.mscale) = ((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), 1.0, false, 1.0);
        self.nf = Svf::default();
        self.mf = [Svf::default(); 2];
        let (nfc, mut nq): (f32, f32);
        nq = 0.7;
        let mut mfc = 9000.0;
        match d {
            Kick => {
                (self.f0, self.f1, self.pk) = (48.0, 170.0, k(0.035));
                (self.tone, self.noise) = ((1.0, k(0.32)), (0.25, k(0.004)));
                nfc = 3000.0;
            }
            Snare => {
                (self.f0, self.f1, self.pk) = (185.0, 260.0, k(0.01));
                (self.tone, self.noise) = ((0.45, k(0.07)), (0.6, k(0.16)));
                (nfc, nq) = (4500.0, 0.6);
            }
            Rim => {
                (self.f0, self.f1, self.pk) = (1700.0, 1700.0, k(0.01));
                (self.tone, self.noise) = ((0.4, k(0.012)), (0.4, k(0.008)));
                (nfc, nq) = (3000.0, 2.0);
            }
            Clap => {
                self.noise = (0.8, k(0.008));
                (nfc, nq) = (1100.0, 2.5);
            }
            ClosedHat | PedalHat | OpenHat => {
                let t = match d {
                    ClosedHat => 0.05,
                    PedalHat => 0.03,
                    _ => 0.45,
                };
                (self.metal, self.noise) = ((0.45, k(t)), (0.12, k(t)));
                self.nhp = true;
                nfc = 8000.0;
            }
            Tom(n) => {
                let f = [82.0, 98.0, 123.0, 147.0, 175.0, 220.0][n.min(5) as usize];
                (self.f0, self.f1, self.pk) = (f, f * 1.6, k(0.06));
                (self.tone, self.noise) = ((0.85, k(0.35 - n as f32 * 0.03)), (0.1, k(0.03)));
                nfc = 2000.0;
            }
            Crash => {
                (self.metal, self.noise) = ((0.35, k(0.6)), (0.25, k(0.5)));
                self.nhp = true;
                (nfc, mfc, self.mscale) = (6000.0, 6000.0, 1.45);
            }
            Ride => {
                (self.metal, self.noise) = ((0.3, k(0.8)), (0.06, k(1.0)));
                self.nhp = true;
                (nfc, mfc, self.mscale) = (7000.0, 5000.0, 2.1);
                self.tone = (0.0, 0.0);
            }
        }
        self.nf.set(nfc, nq, rate);
        self.mf[0].set(mfc, 1.2, rate);
        self.mf[1].set(mfc * 0.75, 0.7, rate);
    }
    fn release(&mut self) {}
    fn active(&self) -> bool {
        self.kind.is_some() && self.level() > 3e-4
    }
    fn level(&self) -> f32 {
        self.tone.0.max(self.noise.0).max(self.metal.0)
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let clap = self.kind == Some(Drum::Clap);
        let ms = (self.rate / 1000.0) as u32;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if clap && self.t > 0 && self.t <= 30 * ms && self.t.is_multiple_of(10 * ms) {
                // Battito di mani: tre colpi ravvicinati, poi la coda.
                self.noise.0 = 0.8;
                if self.t == 30 * ms {
                    self.noise.1 = exp(-1.0 / (0.12 * self.rate));
                }
            }
            let mut y = 0.0;
            if self.tone.0 > 1e-5 {
                let f = self.f0 + (self.f1 - self.f0) * self.pe;
                self.pe *= self.pk;
                self.ph = fract(self.ph + f / self.rate);
                y += sin(TAU * self.ph) * self.tone.0;
                self.tone.0 *= self.tone.1;
            }
            if self.noise.0 > 1e-5 {
                let (_, bp, hp) = self.nf.tick(self.rng.f());
                y += if self.nhp { hp } else { bp } * self.noise.0;
                self.noise.0 *= self.noise.1;
            }
            if self.metal.0 > 1e-5 {
                let mut m = 0.0;
                for (p, f) in self.mph.iter_mut().zip(METAL) {
                    *p = fract(*p + f * self.mscale / self.rate);
                    m += if *p < 0.5 { 1.0 } else { -1.0 };
                }
                let (_, bp, _) = self.mf[0].tick(m * 0.17);
                let (_, _, hp) = self.mf[1].tick(bp);
                y += hp * self.metal.0;
                self.metal.0 *= self.metal.1;
            }
            self.t += 1;
            let y = y * self.vel;
            *a += y;
            *b += y;
        }
    }
}

/// Batteria General MIDI: i charleston chiusi zittiscono quello aperto.
pub struct Kit(pub Poly<DrumVoice>);

impl Kit {
    pub fn new(rate: f32) -> Self {
        Kit(Poly::new(16, || DrumVoice::new(rate)))
    }
}

impl Instrument for Kit {
    fn note_on(&mut self, pitch: u8, vel: u8) {
        if matches!(drum(pitch), Some(Drum::ClosedHat | Drum::PedalHat)) {
            self.0.voices.iter_mut().filter(|v| v.kind == Some(Drum::OpenHat)).for_each(DrumVoice::choke);
        }
        if drum(pitch).is_some() {
            self.0.note_on(pitch, vel);
        }
    }
    fn note_off(&mut self, pitch: u8) {
        self.0.note_off(pitch)
    }
    fn all_off(&mut self) {
        self.0.all_off()
    }
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.0.render(l, r)
    }
}

// ------------------------------------------------------------ archi

const DETUNE: [f32; 7] = [-0.14, -0.09, -0.04, 0.0, 0.04, 0.09, 0.14];

/// Pad d'archi: sette dente di sega leggermente scordate e aperte in stereo,
/// passa-basso che segue la nota, vibrato che entra piano.
pub struct StringsVoice {
    rate: f32,
    pub adsr: Adsr,
    ph: [f32; 7],
    f: [Svf; 2],
    env: Env,
    note: f32,
    vel: f32,
    lfo: f32,
    t: f32,
}

impl StringsVoice {
    pub fn new(rate: f32) -> Self {
        let ph = core::array::from_fn(|i| fract(i as f32 * 0.379));
        StringsVoice { rate, adsr: Adsr { a: 0.35, d: 0.8, s: 0.85, r: 0.9 }, ph, f: [Svf::default(); 2], env: Env::default(), note: 60.0, vel: 0.0, lfo: 0.0, t: 0.0 }
    }
}

impl Voice for StringsVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let v0 = self.env.v;
        self.env = Env::new(self.adsr, self.rate);
        self.env.v = v0;
        self.env.on();
        (self.note, self.vel, self.t) = (pitch as f32, vel(v), 0.0);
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
        for (lc, rc) in l.chunks_mut(16).zip(r.chunks_mut(16)) {
            let n = lc.len() as f32;
            self.lfo = fract(self.lfo + 5.5 * n / self.rate);
            self.t += n / self.rate;
            let vib = 0.12 * (self.t / 0.6).min(1.0) * sin(TAU * self.lfo);
            let dt: [f32; 7] = core::array::from_fn(|i| midi_hz(self.note + vib + DETUNE[i]) / self.rate);
            let fc = midi_hz(self.note) * 4.0 + 2500.0 * self.vel;
            self.f[0].set(fc, 0.7, self.rate);
            self.f[1].set(fc, 0.7, self.rate);
            for (a, b) in lc.iter_mut().zip(rc.iter_mut()) {
                let (mut sl, mut sr) = (0.0, 0.0);
                // Sinistra, destra o centro (la voce non scordata).
                for ((ph, d), side) in self.ph.iter_mut().zip(dt).zip([0, 1, 0, 2, 1, 0, 1]) {
                    let s = 2.0 * *ph - 1.0 - blep(*ph, d);
                    *ph = fract(*ph + d);
                    match side {
                        0 => sl += s,
                        1 => sr += s,
                        _ => (sl, sr) = (sl + 0.7 * s, sr + 0.7 * s),
                    }
                }
                let g = self.env.next() * 0.07 * (0.15 + 0.85 * self.vel);
                *a += self.f[0].tick(sl).0 * g;
                *b += self.f[1].tick(sr).0 * g;
            }
        }
    }
}

// ------------------------------------------------------------ campionatore

/// Una zona del campionatore: il suono, la nota in cui suona intonato,
/// l'estensione di tastiera e di intensità, il giro (round robin: posizione da 1
/// su `seq.1` colpi; `(0, 0)` = sempre), accordatura fine (semitoni), guadagno,
/// panorama (-1..1), il loop opzionale (fotogrammi, fine esclusa) e l'inviluppo.
/// `random`: di quanto può cambiare da un colpo all'altro, in su o in giù (semitoni, dB, ottave del filtro).
/// `dark`: un filtro passa basso, la frequenza a forza zero (0: non c'è) e di quante ottave sale fino a 127.
#[derive(Clone)]
pub struct Sample {
    pub pcm: Arc<Pcm>,
    pub root: u8,
    pub lo: u8,
    pub hi: u8,
    pub vlo: u8,
    pub vhi: u8,
    pub seq: (u8, u8),
    pub tune: f32,
    pub gain: f32,
    pub pan: f32,
    pub looped: Option<(u64, u64)>,
    pub adsr: Adsr,
    pub random: [f32; 3],
    pub dark: (f32, f32),
}

impl Sample {
    pub fn new(pcm: Arc<Pcm>, root: u8) -> Self {
        Sample { pcm, root, lo: 0, hi: 127, vlo: 0, vhi: 127, seq: (0, 0), tune: 0.0, gain: 1.0, pan: 0.0, looped: None, adsr: Adsr { a: 0.002, d: 0.1, s: 1.0, r: 0.2 }, random: [0.0; 3], dark: (0.0, 0.0) }
    }
    /// Dà l'audio a una zona che ne era senza; un giro che esce dal campione non vale.
    pub fn fill(&mut self, pcm: Arc<Pcm>) {
        let frames = (pcm.data.len() / pcm.channels.max(1) as usize) as u64;
        self.looped = self.looped.map(|(a, b)| (a, if b == u64::MAX { frames } else { b })).filter(|&(a, b)| b > a + 1 && b <= frames);
        self.pcm = pcm;
    }
    pub fn empty(&self) -> bool {
        self.pcm.data.is_empty()
    }
    /// Risponde a questa nota con questa forza (in uno dei giri).
    pub fn covers(&self, pitch: u8, v: u8) -> bool {
        (self.lo..=self.hi).contains(&pitch) && (self.vlo..=self.vhi).contains(&v)
    }
    fn fits(&self, pitch: u8, v: u8, rr: u32) -> bool {
        !self.empty() && self.covers(pitch, v) && (self.seq.1 <= 1 || rr % self.seq.1 as u32 + 1 == self.seq.0 as u32)
    }
}

/// La zona più vicina a una nota che nessuna copre, fra quelle che vanno bene a `ok`.
pub fn nearest(zones: &[Sample], pitch: u8, v: u8, ok: impl Fn(&Sample) -> bool) -> Option<usize> {
    let far = |s: &Sample| (s.root as i32 - pitch as i32).abs() * 256 + (s.vlo as i32 - v as i32).abs().min(s.vhi as i32 - v as i32).abs();
    (0..zones.len()).filter(|&i| ok(&zones[i])).min_by_key(|&i| far(&zones[i]))
}

/// Una lettura di zona dentro la voce (due per le coppie stereo e gli strati).
#[derive(Clone, Copy, Default)]
struct Tap {
    z: usize,
    pos: f64,
    step: f64,
    g: [f32; 2],
    /// Quanto passa del filtro (1: tutto) e dov'è.
    a: f32,
    y: [f32; 2],
    on: bool,
}

pub struct SamplerVoice {
    rate: f32,
    zones: Arc<[Sample]>,
    /// Contatore comune del round robin (uno per strumento).
    rr: Arc<core::sync::atomic::AtomicU32>,
    taps: [Tap; 2],
    env: Env,
    vel: f32,
    key: u8,
}

impl SamplerVoice {
    /// Nota che sta suonando.
    pub fn key(&self) -> u8 {
        if self.env.st != 0 { self.key } else { 255 }
    }
    /// Zittisce in 10 ms (charleston aperto chiuso dal pedale).
    pub fn choke(&mut self) {
        self.env.rk = exp(-6.9 / (0.01 * self.rate));
        self.env.off();
    }
    pub fn new(rate: f32, zones: Arc<[Sample]>) -> Self {
        Self::shared(rate, zones, Arc::new(core::sync::atomic::AtomicU32::new(0)))
    }
    fn shared(rate: f32, zones: Arc<[Sample]>, rr: Arc<core::sync::atomic::AtomicU32>) -> Self {
        SamplerVoice { rate, zones, rr, taps: [Tap::default(); 2], env: Env::default(), vel: 0.0, key: 0 }
    }
}

/// Campione `i` del canale `c` della zona, con il loop e i bordi.
#[inline]
fn smp(s: &Sample, i: i64, c: usize) -> f32 {
    let ch = s.pcm.channels.max(1) as usize;
    let frames = (s.pcm.data.len() / ch) as i64;
    let mut i = i;
    if let Some((a, b)) = s.looped {
        if i >= b as i64 && b > a {
            i = a as i64 + (i - a as i64) % (b - a) as i64;
        }
    }
    if i < 0 || i >= frames {
        return 0.0;
    }
    s.pcm.data[i as usize * ch + c.min(ch - 1)] as f32 * (1.0 / 32768.0)
}

impl Voice for SamplerVoice {
    fn start(&mut self, pitch: u8, v: u8) {
        let rr = self.rr.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let n = self.zones.len();
        // zone che rispondono: fino a due (coppia stereo o strati); se nessuna, la più vicina
        let mut found = [usize::MAX; 2];
        let mut k = 0;
        for i in 0..n {
            if k < 2 && self.zones[i].fits(pitch, v, rr) {
                found[k] = i;
                k += 1;
            }
        }
        if k == 0 {
            let Some(z) = nearest(&self.zones, pitch, v, |s| !s.empty()) else { return };
            found[0] = z;
            k = 1;
        }
        for (t, &z) in self.taps.iter_mut().zip(&found) {
            t.on = z != usize::MAX;
            if !t.on {
                continue;
            }
            let s = &self.zones[z];
            let p = s.pan.clamp(-1.0, 1.0);
            let (l, r) = (cos(p.max(0.0) * core::f32::consts::FRAC_PI_2), cos((-p).max(0.0) * core::f32::consts::FRAC_PI_2));
            // Ogni colpo il suo, sempre gli stessi per lo stesso brano.
            let mut h = rr.wrapping_mul(0x9E37_79B9) ^ pitch as u32;
            let [tone, db, bright] = s.random.map(|m| {
                h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
                h ^= h >> 12;
                m * (h as f32 / 2147483648.0 - 1.0)
            });
            t.step = exp2((pitch as f32 - s.root as f32 + s.tune + tone) / 12.0) as f64 * s.pcm.rate as f64 / self.rate as f64;
            let g = s.gain * super::math::db(db);
            let cut = s.dark.0 * exp2(s.dark.1 * v as f32 / 127.0 + bright);
            t.a = if cut > 0.0 && cut < 0.45 * self.rate { 1.0 - exp(-core::f32::consts::TAU * cut / self.rate) } else { 1.0 };
            (t.z, t.pos, t.g, t.y) = (z, 0.0, [l * g, r * g], [0.0; 2]);
        }
        let s = &self.zones[found[0]];
        self.key = pitch;
        self.env = Env::new(s.adsr, self.rate);
        self.env.on();
        // curva d'intensità morbida (quasi quadratica) come un pianoforte vero
        let x = vel(v);
        self.vel = x * (0.35 + 0.65 * x) * if k == 2 { 0.75 } else { 1.0 };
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
        let zones = &self.zones;
        let n = l.len();
        // inviluppo una volta per blocco in un piccolo buffer sullo stack
        let mut env = [0f32; 256];
        let mut off = 0;
        while off < n {
            let m = (n - off).min(256);
            for e in env[..m].iter_mut() {
                *e = self.env.next() * self.vel;
            }
            let mut alive = false;
            for t in self.taps.iter_mut().filter(|t| t.on) {
                let s = &zones[t.z];
                let ch = s.pcm.channels.max(1) as usize;
                let frames = (s.pcm.data.len() / ch) as f64;
                let lp = s.looped.filter(|(a, b)| b > a && (*b as f64) <= frames);
                for j in 0..m {
                    if lp.is_none() && t.pos >= frames {
                        t.on = false;
                        break;
                    }
                    let i = t.pos as i64;
                    let x = (t.pos - i as f64) as f32;
                    let g = env[j];
                    for c in 0..2 {
                        // Hermite cubica su quattro punti.
                        let (y0, y1, y2, y3) = (smp(s, i - 1, c), smp(s, i, c), smp(s, i + 1, c), smp(s, i + 2, c));
                        let c1 = 0.5 * (y2 - y0);
                        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                        let mut y = ((c3 * x + c2) * x + c1) * x + y1;
                        if t.a < 1.0 {
                            t.y[c] += t.a * (y - t.y[c]);
                            y = t.y[c];
                        }
                        let y = y * g * t.g[c];
                        if c == 0 { l[off + j] += y } else { r[off + j] += y }
                    }
                    t.pos += t.step;
                    if let Some((a0, b0)) = lp {
                        if t.pos >= b0 as f64 {
                            t.pos -= (b0 - a0) as f64;
                        }
                    }
                }
                alive |= t.on;
            }
            if !alive {
                self.env = Env::default();
                return;
            }
            off += m;
        }
    }
}

// ------------------------------------------------------------ costruttori

pub fn analog(rate: f32, patch: Analog, voices: usize) -> Poly<AnalogVoice> {
    Poly::new(voices, || AnalogVoice::new(rate, patch))
}

pub fn epiano(rate: f32) -> Poly<EPianoVoice> {
    Poly::new(16, || EPianoVoice::new(rate))
}

pub fn organ(rate: f32, bars: [u8; 9]) -> Poly<OrganVoice> {
    Poly::new(12, || OrganVoice::new(rate, bars))
}

pub fn pluck(rate: f32, p: Pluck) -> Poly<PluckVoice> {
    Poly::new(8, || PluckVoice::new(rate, p))
}

pub fn strings(rate: f32) -> Poly<StringsVoice> {
    Poly::new(12, || StringsVoice::new(rate))
}

pub fn sampler(rate: f32, zones: Vec<Sample>, voices: usize) -> Poly<SamplerVoice> {
    shared_sampler(rate, zones.into(), voices)
}

/// Campionatore su zone già condivise (stessa memoria fra tracce e motori).
pub fn shared_sampler(rate: f32, zones: Arc<[Sample]>, voices: usize) -> Poly<SamplerVoice> {
    let rr = Arc::new(core::sync::atomic::AtomicU32::new(0));
    Poly::new(voices, || SamplerVoice::shared(rate, zones.clone(), rr.clone()))
}

// ------------------------------------------------------------ parte

/// Uno strumento con la sua partitura: suona al campione esatto dentro il mixer.
pub struct Part {
    pub inst: Box<dyn Instrument>,
    notes: Vec<Note>,
    next: usize,
    offs: Vec<(u64, u8)>,
    pos: u64,
}

impl Part {
    pub fn new(inst: Box<dyn Instrument>, mut notes: Vec<Note>) -> Self {
        notes.sort_by_key(|n| n.start);
        let offs = Vec::with_capacity(notes.len()); // al massimo una fine per nota: mai riallocato
        Part { inst, notes, next: 0, offs, pos: u64::MAX }
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Lascia le note della partitura; quelle tenute a mano sullo stesso strumento restano.
    fn release(&mut self) {
        let Part { inst, offs, .. } = self;
        offs.drain(..).for_each(|o| inst.note_off(o.1));
    }

    fn locate(&mut self, pos: u64) {
        self.release();
        self.next = self.notes.partition_point(|n| n.start < pos);
        // Chi arriva a metà di una nota tenuta la sente, invece di aspettare la prossima.
        for n in self.notes[..self.next].iter().filter(|n| n.start + n.len > pos) {
            self.inst.note_on(n.pitch, n.vel);
            self.offs.push((n.start + n.len, n.pitch));
        }
    }
}

impl Source for Part {
    fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]) {
        if pos != self.pos {
            self.locate(pos);
        }
        let end = pos + l.len() as u64;
        let mut t = pos;
        loop {
            let on = self.notes.get(self.next).map_or(u64::MAX, |n| n.start);
            let off = self.offs.iter().map(|o| o.0).min().unwrap_or(u64::MAX);
            let e = on.min(off).min(end);
            let (a, b) = ((t - pos) as usize, (e - pos) as usize);
            self.inst.render(&mut l[a..b], &mut r[a..b]);
            t = e;
            if e == end {
                break;
            }
            let Part { inst, offs, notes, next, .. } = self;
            offs.retain(|o| {
                if o.0 == e {
                    inst.note_off(o.1);
                }
                o.0 != e
            });
            while let Some(n) = notes.get(*next).filter(|n| n.start == e) {
                inst.note_on(n.pitch, n.vel);
                offs.push((e + n.len, n.pitch));
                *next += 1;
            }
        }
        self.pos = end;
    }

    fn stop(&mut self) {
        self.release();
        self.pos = u64::MAX;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::audio::{dsp::Effect, fx::ready};
    use crate::audio::mix::{tests::allocs, Clip, Mixer};
    use std::time::Instant;

    const FS: f32 = 48000.0;

    fn play(inst: &mut dyn Instrument, notes: &[(u8, u8)], on: usize, total: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; total], vec![0.0; total]);
        for &(p, v) in notes {
            inst.note_on(p, v);
        }
        let on = on.min(total);
        for (a, b) in [(0, on), (on, total)] {
            for i in (a..b).step_by(128) {
                let e = (i + 128).min(b);
                inst.render(&mut l[i..e], &mut r[i..e]);
            }
            notes.iter().for_each(|n| inst.note_off(n.0));
        }
        assert!(l.iter().chain(&r).all(|v| v.is_finite()), "NaN");
        (l, r)
    }

    /// Fondamentale per autocorrelazione (50..2000 Hz): il primo ritardo vicino al massimo.
    fn pitch(x: &[f32]) -> f32 {
        let x = &x[..x.len().min(4096)];
        let (lo, hi) = ((FS / 2000.0) as usize, (FS / 50.0) as usize);
        let ac: Vec<f32> = (0..hi + 2).map(|k| x.iter().zip(&x[k..]).map(|(a, b)| a * b).sum::<f32>() / (x.len() - k) as f32).collect();
        let mut s = lo; // salta il lobo intorno a zero
        while s < hi && ac[s + 1] <= ac[s] {
            s += 1;
        }
        let max = ac[s..=hi].iter().fold(0f32, |m, v| m.max(*v));
        let mut k = (s..=hi).find(|&k| ac[k] >= 0.9 * max).unwrap();
        while ac[k + 1] > ac[k] {
            k += 1;
        }
        let (a, b, c) = (ac[k - 1], ac[k], ac[k + 1]);
        FS / (k as f32 + 0.5 * (a - c) / (a - 2.0 * b + c))
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32
    }

    fn sine_pcm(f: f32, n: usize) -> Arc<Pcm> {
        Arc::new(Pcm { rate: 44100, channels: 1, data: (0..n).map(|i| (16000.0 * sin(TAU * f * i as f32 / 44100.0)) as i16).collect() })
    }

    fn all_instruments() -> Vec<(&'static str, Box<dyn Instrument>)> {
        let mut flute = Analog::lead();
        flute.osc = [(Wave::Saw, 0.0, 0.5), (Wave::Triangle, 0.0, 0.5)];
        (flute.lfo_pitch, flute.env_amt, flute.reso) = (0.0, 0.0, 0.0); // filtro fermo: l'altezza si misura pulita
        let mut z = Sample::new(sine_pcm(220.0, 44100), 57);
        z.looped = Some((100, 100 + 44100 / 220 * 100));
        vec![
            ("analog", Box::new(analog(FS, flute, 8))),
            ("epiano", Box::new(epiano(FS))),
            ("organ", Box::new(organ(FS, DRAWBARS[3].1))),
            ("guitar", Box::new(pluck(FS, Pluck::guitar()))),
            ("bass", Box::new(pluck(FS, Pluck::bass()))),
            ("harp", Box::new(pluck(FS, Pluck::harp()))),
            ("strings", Box::new(strings(FS))),
            ("sampler", Box::new(sampler(FS, vec![z], 8))),
        ]
    }

    #[test]
    fn envelope() {
        let mut e = Env::new(Adsr { a: 0.01, d: 0.1, s: 0.5, r: 0.2 }, 1000.0);
        e.on();
        let v: Vec<f32> = (0..400).map(|_| e.next()).collect();
        assert!((v[9] - 1.0).abs() < 1e-5 && (v[4] - 0.5).abs() < 1e-5);
        assert!((v[109] - 0.5).abs() < 0.001 && v[399] == 0.5 && e.st == 3);
        e.off();
        let rel: Vec<f32> = (0..400).map(|_| e.next()).collect();
        assert!((rel[199] / 0.5 - 0.001).abs() < 2e-4 && e.st == 0 && rel[399] == 0.0);
        let mut p = Env::new(Adsr { a: 0.0, d: 0.05, s: 0.0, r: 0.1 }, 1000.0);
        p.on();
        (0..200).for_each(|_| {
            p.next();
        });
        assert_eq!(p.st, 0);
    }

    #[test]
    fn tuning() {
        for (p, tol) in [(69u8, 0.004), (36, 0.01), (48, 0.01), (84, 0.01)] {
            for (name, mut inst) in all_instruments() {
                let (l, _) = play(inst.as_mut(), &[(p, 100)], 24000, 24000);
                let (f, want) = (pitch(&l[4800..]), midi_hz(p as f32));
                assert!((f / want - 1.0).abs() < tol, "{name} {p}: {f} {want}");
            }
        }
    }

    #[test]
    fn levels_release_and_determinism() {
        for ((name, mut a), (_, mut b)) in all_instruments().into_iter().zip(all_instruments()) {
            let chord = [(60, 90), (64, 100), (67, 110), (72, 127)];
            let x = play(a.as_mut(), &chord, 24000, 4 * 48000);
            let y = play(b.as_mut(), &chord, 24000, 4 * 48000);
            assert!(x == y, "{name}: non deterministico");
            let (l, r) = x;
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.05 && p < 2.0, "{name}: picco {p}"); // accordo di quattro note
            assert!(energy(&l[3 * 48000..]) < energy(&l[..24000]) * 1e-3, "{name}: non si spegne");
        }
    }

    #[test]
    fn velocity_matters() {
        for (name, mut inst) in all_instruments() {
            let soft = peak(&play(inst.as_mut(), &[(60, 20)], 9600, 9600).0);
            inst.all_off();
            play(inst.as_mut(), &[], 0, 96000);
            let hard = peak(&play(inst.as_mut(), &[(60, 127)], 9600, 9600).0);
            if name != "organ" {
                assert!(hard > soft * 1.5, "{name}: {soft} {hard}");
            }
        }
    }

    #[test]
    fn voice_allocation() {
        let mut p = analog(FS, Analog::lead(), 4);
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        for n in 60..64 {
            p.note_on(n, 100);
        }
        p.render(&mut l, &mut r);
        assert_eq!(p.playing(), 4);
        p.note_on(61, 100); // stessa nota: stessa voce
        assert_eq!(p.key.iter().filter(|k| **k == 61).count(), 1);
        p.note_off(62);
        p.note_on(70, 100); // ruba la rilasciata (62), non la più vecchia
        assert!(p.key.contains(&60) && !p.key.contains(&62) && p.key.contains(&70));
        p.note_on(71, 100); // tutte tenute: ruba la più vecchia (60)
        assert!(!p.key.contains(&60));
        p.note_on(63, 0); // velocity 0 = rilascio
        assert!(!p.held[p.key.iter().position(|k| *k == 63).unwrap()]);
        // Pedale: le note restano finché non si alza.
        let mut p = epiano(FS);
        p.pedal(true);
        p.note_on(60, 100);
        p.note_off(60);
        p.render(&mut l, &mut r);
        assert!(p.held.iter().any(|h| *h));
        p.pedal(false);
        assert!(p.held.iter().all(|h| !*h));
        p.note_on(64, 100);
        p.all_off();
        assert!(p.held.iter().all(|h| !*h));
    }

    #[test]
    fn drums() {
        let mut kit = Kit::new(FS);
        let band = |x: &[f32], lo: f32, hi: f32| {
            // energia in banda con un biquad passa-banda
            let mut b = crate::audio::dsp::Biquad::new(crate::audio::dsp::Coefs::new(crate::audio::dsp::Filter::BandPass, FS, sqrt(lo * hi), sqrt(lo * hi) / (hi - lo), 0.0));
            let mut y = x.to_vec();
            let mut z = x.to_vec();
            b.process(&mut y, &mut z);
            energy(&y)
        };
        for p in [36u8, 37, 38, 39, 41, 42, 44, 45, 46, 48, 49, 50, 51] {
            let (l, _) = play(&mut kit, &[(p, 110)], 0, 6 * 48000);
            let d = drum(p).unwrap();
            assert!(peak(&l) > 0.05 && peak(&l) < 1.5, "{d:?}: {}", peak(&l));
            assert_eq!(kit.0.playing(), 0, "{d:?} non finisce");
            let (lo, hi) = (band(&l[..9600], 30.0, 150.0), band(&l[..9600], 5000.0, 15000.0));
            match d {
                Drum::Kick | Drum::Tom(0) => assert!(lo > hi * 20.0, "{d:?} {lo} {hi}"),
                Drum::ClosedHat | Drum::OpenHat | Drum::PedalHat | Drum::Crash | Drum::Ride => assert!(hi > lo * 20.0, "{d:?} {lo} {hi}"),
                _ => {}
            }
        }
        assert!(drum(60).is_none());
        let (l, _) = play(&mut kit, &[(60, 100)], 0, 4800);
        assert!(peak(&l) == 0.0);
        // Il charleston chiuso zittisce l'aperto.
        let open = play(&mut kit, &[(46, 110)], 0, 24000).0;
        let mut kit2 = Kit::new(FS);
        kit2.note_on(46, 110);
        let mut l = vec![0.0; 24000];
        let mut r = vec![0.0; 24000];
        kit2.render(&mut l[..4800], &mut r[..4800]);
        kit2.note_on(42, 1);
        kit2.render(&mut l[4800..], &mut r[4800..]);
        assert!(energy(&l[12000..]) < energy(&open[12000..]) * 1e-3);
    }

    /// Strumento finto: 1 per ogni nota tenuta.
    struct Gate(u32);
    impl Instrument for Gate {
        fn note_on(&mut self, _: u8, _: u8) {
            self.0 += 1;
        }
        fn note_off(&mut self, _: u8) {
            self.0 -= 1;
        }
        fn all_off(&mut self) {
            self.0 = 0;
        }
        fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            l.iter_mut().chain(r.iter_mut()).for_each(|v| *v += self.0 as f32);
        }
    }

    #[test]
    fn part_is_sample_accurate() {
        let notes = vec![
            Note { pitch: 60, vel: 100, start: 1000, len: 500 },
            Note { pitch: 64, vel: 100, start: 1200, len: 1 },
            Note { pitch: 67, vel: 100, start: 4097, len: 0 },
            Note { pitch: 60, vel: 100, start: 1500, len: 10 }, // stessa nota subito dopo
        ];
        let mut part = Part::new(Box::new(Gate(0)), notes);
        let mut l = vec![0.0; 6000];
        let mut r = vec![0.0; 6000];
        let mut g = 7u32;
        let mut i = 0;
        while i < l.len() {
            g = g.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let k = ((g >> 16) as usize % 300 + 1).min(l.len() - i);
            part.render(i as u64, &mut l[i..i + k], &mut r[i..i + k]);
            i += k;
        }
        let at = |a: usize, b: usize, v: f32| l[a..b].iter().all(|x| *x == v);
        assert!(at(0, 1000, 0.0) && at(1000, 1200, 1.0) && l[1200] == 2.0 && at(1201, 1500, 1.0) && at(1500, 1510, 1.0) && at(1510, 6000, 0.0));
        // Salto indietro: si riparte dalla nuova posizione, con le note che lì sono tenute.
        let mut l2 = vec![0.0; 100];
        let mut r2 = vec![0.0; 100];
        part.render(1100, &mut l2, &mut r2);
        assert!(l2.iter().all(|x| *x == 1.0)); // la nota iniziata prima del salto è ancora tenuta
        part.stop();
        l2.fill(0.0);
        part.render(950, &mut l2, &mut r2);
        assert!(l2[..50].iter().all(|x| *x == 0.0) && l2[50..].iter().all(|x| *x == 1.0));
    }

    /// Una canzone intera nel mixer: otto strumenti, effetti, bus, master.
    fn song(rate: u32, secs: u64) -> Mixer {
        let fs = rate as f32;
        let beat = rate as u64 / 2; // 120 bpm
        let bars = secs * 2 / 4;
        let mut m = Mixer::new(rate, 256);
        let rv = m.add_bus().unwrap();
        m.buses[rv].fx.push(Box::new(ready("riverbero", fs, 120.0, 1.0, &[])));
        let dl = m.add_bus().unwrap();
        m.buses[dl].fx.push(Box::new(ready("eco", fs, 120.0, 1.0, &[])));
        let add = |m: &mut Mixer, inst: Box<dyn Instrument>, notes: Vec<Note>, send: f32| {
            let t = m.add_track();
            m.tracks[t].source = Some(Box::new(Part::new(inst, notes)));
            m.tracks[t].sends[rv] = send;
            m.tracks[t].sends[dl] = send * 0.5;
            m.tracks[t].strip.fx.push(Box::new(ready("compressore", fs, 120.0, 1.0, &[])));
            t
        };
        let q = |p: u8, b: u64, len: u64| Note { pitch: p, vel: 90 + (b % 4) as u8 * 10, start: b * beat / 2, len: len * beat / 2 };
        let chords = [[60u8, 64, 67, 71], [57, 60, 64, 67], [53, 57, 60, 64], [55, 59, 62, 65]];
        let mut drums = Vec::new();
        let (mut bass, mut keys, mut pad, mut gtr, mut org, mut lead, mut smp) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for bar in 0..bars {
            let c = chords[bar as usize % 4];
            let b0 = bar * 8;
            for e in 0..8 {
                drums.push(q(42, b0 + e, 1));
                bass.push(q(c[0] - 24, b0 + e, 1));
                gtr.push(q(c[(e % 4) as usize], b0 + e, 1));
                lead.push(q(c[(e * 3 % 4) as usize] + 12, b0 + e, 1));
            }
            for e in [0, 4] {
                drums.push(q(36, b0 + e, 1));
                drums.push(q(38, b0 + e + 2, 1));
            }
            for &p in &c {
                keys.push(q(p, b0, 6));
                pad.push(q(p - 12, b0, 8));
                org.push(q(p, b0 + 4, 4));
            }
            smp.push(q(c[0], b0, 8));
        }
        let mut z = Sample::new(sine_pcm(220.0, 44100), 57);
        z.looped = Some((1000, 30000));
        add(&mut m, Box::new(Kit::new(fs)), drums, 0.1);
        add(&mut m, Box::new(analog(fs, Analog::bass(), 4)), bass, 0.0);
        add(&mut m, Box::new(epiano(fs)), keys, 0.3);
        add(&mut m, Box::new(strings(fs)), pad, 0.4);
        add(&mut m, Box::new(pluck(fs, Pluck::guitar())), gtr, 0.2);
        add(&mut m, Box::new(organ(fs, DRAWBARS[0].1)), org, 0.2);
        add(&mut m, Box::new(analog(fs, Analog::lead(), 8)), lead, 0.3);
        add(&mut m, Box::new(sampler(fs, vec![z], 8)), smp, 0.2);
        let t = m.add_track();
        let clip = Arc::new(Pcm { rate, channels: 2, data: (0..rate as usize * 2).map(|i| ((i * 37 % 2000) as i16 - 1000) * 3).collect() });
        m.add_clip(t, Clip::new(clip, rate as u64)).unwrap();
        for (i, t) in m.tracks.iter_mut().enumerate() {
            t.strip.gain = 0.5;
            t.pan = (i as f32 * 0.37) % 1.4 - 0.7;
        }
        m.master.fx.push(Box::new(ready("limitatore", fs, 120.0, 1.0, &[])));
        m
    }

    #[test]
    fn song_renders_without_alloc() {
        let mut m = song(48000, 4);
        let mut out = vec![0i16; 2 * 4800];
        let mut peak = 0i16;
        let (_, n) = allocs(|| {
            for _ in 0..40 {
                m.render_i16(&mut out);
                peak = peak.max(out.iter().map(|v| v.saturating_abs()).max().unwrap());
            }
        });
        assert_eq!(n, 0, "allocazioni nel percorso audio");
        assert!(peak > 3000 && peak <= 29205, "{peak}"); // il limitatore tiene -1 dBFS
        let mut a = vec![0f32; 2 * 48000];
        let mut b = vec![0f32; 2 * 48000];
        song(48000, 2).render_f32(&mut a);
        song(48000, 2).render_f32(&mut b);
        assert!(a == b && a.iter().all(|v| v.is_finite()));
    }

    /// Sanità della CPU: in release la canzone completa deve girare ben più
    /// veloce del tempo reale (in debug si controlla solo che finisca).
    /// `cargo test --release audio::synth -- --nocapture` stampa il fattore.
    #[test]
    fn cpu_budget() {
        let secs = 4;
        let mut m = song(48000, secs);
        let mut out = vec![0f32; 2 * 512];
        let t = Instant::now();
        for _ in 0..(48000 * secs as usize / 512) {
            m.render_f32(&mut out);
        }
        let x = secs as f64 / t.elapsed().as_secs_f64();
        std::println!("canzone di prova: {x:.1}× il tempo reale");
        assert!(x > if cfg!(debug_assertions) { 0.05 } else { 4.0 }, "{x}");
    }
}
