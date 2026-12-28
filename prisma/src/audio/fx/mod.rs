//! Gli effetti di sistema: un cuore di calcolo per ognuno, senza finestra né sistema attorno. Diapason e
//! Moviola li prendono da `EFFECTS`, li tengono in una cornice (`Fx`) e danno blocchi di suono e valori.
//! La cornice fa per tutti ciò che è uguale: acceso, quanto effetto, prima e dopo, differenza, volume pari,
//! misure, e il suono diretto tenuto in pari col ritardo del cuore. Mentre suona non si alloca: succede
//! solo alla costruzione e quando un valore nuovo chiede un ritardo più lungo.
//! Disegno e comandi: docs/studio/diapason-censimento.md, «Gli effetti di sistema».
use super::dsp::{kweight, Biquad, Coefs, Effect, Filter, Knobs, Probe};
use super::math::*;
use alloc::{boxed::Box, vec, vec::Vec};

mod amp;
mod clean;
mod comp;
mod conv;
mod deess;
mod echo;
mod eq;
mod gate;
mod heat;
mod limit;
mod measure;
mod models;
mod movement;
mod over;
mod pitch;
mod reverb;
mod stft;
mod transient;
mod tune;
mod width;
pub use gate::learn as gate_learn;
pub use measure::Measures;
pub use {clean::INFO as CLEANING, deess::INFO as ESSES, transient::INFO as TRANSIENTS, tune::INFO as TUNING};

/// Un comando: `pick` sono le parole fra cui si sceglie, se il valore è una scelta (0, 1, 2…).
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub id: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub pick: &'static [&'static str],
    /// Cambia il giro del suono: mentre suona non basta girarlo, l'effetto si sostituisce con uno nuovo.
    pub gear: bool,
}

const fn num(id: &'static str, name: &'static str, unit: &'static str, min: f32, max: f32, def: f32) -> Param {
    Param { id, name, unit, min, max, def, pick: &[], gear: false }
}

const fn pick(id: &'static str, name: &'static str, words: &'static [&'static str]) -> Param {
    Param { id, name, unit: "", min: 0.0, max: (words.len() - 1) as f32, def: 0.0, pick: words, gear: false }
}

/// Una scelta che cambia il giro del suono: vedi `Param::gear`.
const fn gear(id: &'static str, name: &'static str, words: &'static [&'static str]) -> Param {
    Param { gear: true, ..pick(id, name, words) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Tone,
    Volume,
    Voice,
    Space,
    Order,
}

/// Un effetto. I valori sono in fila: prima `params`, poi `each` ripetuto `n` volte (i punti
/// dell'equalizzatore, le bande del compressore).
pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    pub family: Family,
    pub params: &'static [Param],
    pub each: &'static [Param],
    pub n: usize,
    /// Quanto effetto all'inizio.
    pub mix: f32,
    /// Aggiunge al suono invece di cambiarlo: fino a metà il diretto resta intero.
    pub adds: bool,
    make: fn(f32) -> Box<dyn Core>,
}

pub static EFFECTS: &[&Info] = &[
    &eq::INFO,
    &heat::INFO,
    &amp::INFO,
    &comp::INFO,
    &transient::INFO,
    &limit::INFO,
    &tune::INFO,
    &deess::INFO,
    &clean::INFO,
    &reverb::INFO,
    &echo::INFO,
    &movement::INFO,
    &gate::INFO,
    &width::INFO,
];

pub fn find(id: &str) -> Option<&'static Info> {
    EFFECTS.iter().copied().find(|e| e.id == id)
}

impl Info {
    pub fn len(&self) -> usize {
        self.params.len() + self.each.len() * self.n
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn param(&self, i: usize) -> &'static Param {
        self.params.get(i).unwrap_or_else(|| &self.each[(i - self.params.len()) % self.each.len()])
    }

    /// Il posto di un valore: `soglia`, o `2.soglia` per la terza banda.
    pub fn index(&self, id: &str) -> Option<usize> {
        match id.split_once('.') {
            Some((k, id)) => {
                let k: usize = k.parse().ok().filter(|k| *k < self.n)?;
                Some(self.params.len() + k * self.each.len() + self.each.iter().position(|p| p.id == id)?)
            }
            None => self.params.iter().position(|p| p.id == id),
        }
    }
}

/// Il tempo del brano all'inizio del blocco.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub bpm: f32,
    /// Quarti dall'inizio.
    pub beat: f64,
    /// Il brano sta andando: da fermo i movimenti a tempo continuano da soli.
    pub rolling: bool,
}

impl Default for Time {
    fn default() -> Time {
        Time { bpm: 120.0, beat: 0.0, rolling: false }
    }
}

/// Il cuore di un effetto. Blocchi di al più `BLOCK` campioni.
trait Core: Send {
    /// Tutti i valori, nell'ordine di `Info`, già nei limiti.
    fn set(&mut self, v: &[f32]);
    /// `key`: il suono da cui ascolta, cioè l'ingresso stesso o un'altra traccia.
    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], t: &Time);
    /// Ritardo in campioni.
    fn delay(&self) -> usize {
        0
    }
    /// Vedi `Knobs::shape`.
    fn shape(&self) -> usize {
        self.delay()
    }
    /// Quanto sta cambiando il volume adesso, in dB; `k` è la banda o il punto.
    fn gain(&self, _k: usize) -> f32 {
        0.0
    }
    /// La curva da disegnare, tutta o di un punto o una banda sola: dB a una frequenza per i toni, dB
    /// d'uscita per dB d'ingresso per i volumi.
    fn curve(&self, _k: Option<usize>, x: f32) -> f32 {
        x
    }
    /// Il suono diretto, con la stessa fase di quello lavorato.
    fn pass(&mut self, x: [f32; 2]) -> [f32; 2] {
        x
    }
    /// Un suono da cui partire, come la coda di un luogo vero.
    fn sound(&mut self, _l: &[f32], _r: &[f32]) {}
    /// Un colpo cominciato nell'ultimo blocco: quando e quanto forte.
    fn hit(&self) -> Option<(usize, f32)> {
        None
    }
    fn reset(&mut self);
}

const BLOCK: usize = 256;
/// Una manopola girata mentre suona arriva in venti millesimi di secondo, a passi di tanti campioni.
const GLIDE: usize = 32;

/// Che cosa si sente.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hear {
    #[default]
    After,
    Before,
    /// Solo ciò che l'effetto cambia.
    Delta,
}

/// Picchi dell'ultimo blocco, sinistra e destra.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub input: [f32; 2],
    pub output: [f32; 2],
}

/// Un effetto nella sua cornice.
pub struct Fx {
    pub info: &'static Info,
    pub on: bool,
    /// Quanto effetto, da 0 a 1.
    pub mix: f32,
    /// Volume d'uscita, da moltiplicare.
    pub out: f32,
    pub hear: Hear,
    /// «A volume pari»: Prima si sente forte quanto Dopo, se no vince il più forte.
    pub even: bool,
    pub meter: Meter,
    /// Il tempo del brano, quando a chiamare è un mixer (`Effect`).
    pub now: Time,
    /// I colpi sentiti nell'ultima chiamata (istante, forza), per farne note.
    pub hits: Vec<(usize, f32)>,
    values: Vec<f32>,
    /// Dove sono arrivati i valori mentre girano, e quanti passi mancano.
    now_at: Vec<f32>,
    left: u32,
    core: Box<dyn Core>,
    dry: Late,
    /// Peso dell'effetto e del suono diretto, che si muovono in un centesimo di secondo.
    w: [f32; 2],
    step: f32,
    loud: [Loud; 2],
}

impl Fx {
    pub fn new(info: &'static Info, rate: f32) -> Fx {
        let values: Vec<f32> = (0..info.len()).map(|i| info.param(i).def).collect();
        let mut core = (info.make)(rate);
        core.set(&values);
        let dry = Late::new(core.delay());
        Fx { info, on: true, mix: info.mix, out: 1.0, hear: Hear::After, even: true, meter: Meter::default(), now: Time::default(), hits: Vec::with_capacity(16), now_at: values.clone(), values, left: 0, core, dry, w: weights(info, info.mix), step: 100.0 / rate, loud: [Loud::new(rate), Loud::new(rate)] }
    }

    /// Lo stesso, col volume d'uscita moltiplicato da subito per `gain`.
    pub fn louder(mut self, gain: f32) -> Fx {
        self.out = gain;
        self.w = weights(self.info, self.mix).map(|w| w * gain);
        self
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// Cambia un valore, tenuto nei suoi limiti.
    pub fn set(&mut self, i: usize, v: f32) {
        self.load(&[(i, v)]);
    }

    /// Cambia più valori insieme.
    pub fn load(&mut self, all: &[(usize, f32)]) {
        for &(i, v) in all.iter().filter(|(_, v)| v.is_finite()) {
            if let Some(x) = self.values.get_mut(i) {
                let p = self.info.param(i);
                *x = v.clamp(p.min, p.max);
            }
        }
        self.now_at.copy_from_slice(&self.values);
        self.left = 0;
        self.core.set(&self.values);
        if self.core.delay() != self.dry.len() {
            self.dry = Late::new(self.core.delay());
        }
    }

    /// Dà all'effetto un suono da cui partire, alla sua frequenza: la coda di un luogo vero al Riverbero.
    pub fn sound(&mut self, l: &[f32], r: &[f32]) {
        self.core.sound(l, r);
    }

    /// Ritardo in campioni: lo stesso acceso o spento, così le altre tracce restano a tempo.
    pub fn delay(&self) -> usize {
        self.core.delay()
    }

    /// Vedi `Core::gain`.
    pub fn gain(&self, k: usize) -> f32 {
        self.core.gain(k)
    }

    /// Vedi `Core::curve`.
    pub fn curve(&self, k: Option<usize>, x: f32) -> f32 {
        self.core.curve(k, x)
    }

    /// Svuota code e stati, dopo un salto.
    pub fn reset(&mut self) {
        self.core.reset();
        self.dry.reset();
        self.loud.iter_mut().for_each(Loud::reset);
    }

    /// Un blocco di suono sul posto. `side`: un'altra traccia da cui ascoltare, lunga uguale.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], side: Option<[&[f32]; 2]>, t: Time) {
        let rate = self.loud[0].rate;
        self.meter = Meter::default();
        self.hits.clear();
        let (len, mut at) = (l.len().min(r.len()), 0);
        while at < len {
            let n = (len - at).min(if self.left > 0 { GLIDE } else { BLOCK });
            self.glide();
            let (l, r) = (&mut l[at..at + n], &mut r[at..at + n]);
            let mut dry = [[0f32; BLOCK]; 2];
            dry[0][..n].copy_from_slice(l);
            dry[1][..n].copy_from_slice(r);
            let t = Time { beat: t.beat + at as f64 / rate as f64 * t.bpm as f64 / 60.0, ..t };
            let key = side.filter(|s| s.iter().all(|s| s.len() >= at + n)).map_or([&dry[0][..n], &dry[1][..n]], |s| s.map(|s| &s[at..at + n]));
            self.core.process(l, r, key, &t);
            if let Some((i, v)) = self.core.hit().filter(|_| self.hits.len() < 16) {
                self.hits.push((at + i, v));
            }
            let even = if self.even { self.loud[0].gain_to(&self.loud[1]) } else { 1.0 };
            let [wet, dir] = weights(self.info, self.mix).map(|w| w * self.out);
            let to = match self.hear {
                _ if !self.on => [0.0, 1.0],
                Hear::After => [wet, dir],
                Hear::Before => [0.0, even],
                Hear::Delta => [wet, dir - 1.0],
            };
            for i in 0..n {
                let d = self.core.pass(self.dry.tick([dry[0][i], dry[1][i]]));
                for (w, to) in self.w.iter_mut().zip(to) {
                    *w += (to - *w).clamp(-self.step, self.step);
                }
                let ([x, y], [w, v]) = ([&mut l[i], &mut r[i]], self.w);
                if self.even {
                    let after = |c: f32, d: f32| c * wet + d * dir;
                    let a = [after(*x, d[0]), after(*y, d[1])];
                    self.loud[0].push(d);
                    self.loud[1].push(a);
                }
                (*x, *y) = (*x * w + d[0] * v, *y * w + d[1] * v);
            }
            for c in 0..2 {
                let top = |s: &[f32], m: f32| s.iter().fold(m, |m, x| m.max(x.abs()));
                self.meter.input[c] = top(&dry[c][..n], self.meter.input[c]);
                self.meter.output[c] = top(if c == 0 { l } else { r }, self.meter.output[c]);
            }
            at += n;
        }
    }

    /// Un passo dei valori verso dove li vuole la mano; le scelte scattano subito.
    fn glide(&mut self) {
        if self.left > 0 {
            for (i, (x, to)) in self.now_at.iter_mut().zip(&self.values).enumerate() {
                *x = if self.left == 1 || !self.info.param(i).pick.is_empty() { *to } else { *x + (to - *x) / self.left as f32 };
            }
            self.left -= 1;
            self.core.set(&self.now_at);
        }
    }
}

/// Un effetto pronto per la catena di un mixer, coi valori per nome.
pub fn ready(id: &str, rate: f32, bpm: f32, mix: f32, set: &[(&str, f32)]) -> Fx {
    let info = find(id).unwrap_or(EFFECTS[0]);
    let mut f = Fx::new(info, rate);
    let all: Vec<(usize, f32)> = set.iter().filter_map(|(k, v)| Some((info.index(k)?, *v))).collect();
    debug_assert!(info.id == id && all.len() == set.len(), "{id}: un nome non c'è");
    f.load(&all);
    (f.mix, f.w, f.even, f.now.bpm) = (mix, weights(info, mix), false, bpm);
    f
}

impl Effect for Fx {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let t = self.now;
        Fx::process(self, l, r, None, t);
    }
    fn reset(&mut self) {
        Fx::reset(self);
    }
    fn delay(&self) -> usize {
        Fx::delay(self)
    }
    fn probe(&self) -> Option<Probe> {
        Some(Probe { input: self.meter.input, output: self.meter.output, gain: self.gain(0) })
    }
    fn listen(&mut self, hear: u8, even: bool) {
        (self.hear, self.even) = ([Hear::After, Hear::Before, Hear::Delta][hear.min(2) as usize], even);
    }
    fn hurry(&mut self) {
        for (id, v) in [("prima", 0.0), ("precisione", 1.0)] {
            if let Some(i) = self.info.index(id) {
                self.set(i, v);
            }
        }
    }
    fn at(&mut self, frame: u64) {
        self.now.beat = frame as f64 / self.loud[0].rate as f64 * self.now.bpm as f64 / 60.0;
        self.now.rolling = true;
    }
    fn knobs(&self) -> Option<Knobs<'_>> {
        let gears = self.values.iter().enumerate().filter(|(i, _)| self.info.param(*i).gear);
        Some(Knobs { id: self.info.id, shape: gears.fold(self.core.shape(), |s, (_, v)| s.wrapping_mul(31).wrapping_add(*v as usize)), values: &self.values, mix: [self.mix, self.out] })
    }
    fn turn(&mut self, to: &Knobs) {
        [self.mix, self.out] = to.mix;
        if to.values != self.values {
            self.values.copy_from_slice(to.values);
            self.left = (0.02 * self.loud[0].rate) as u32 / GLIDE as u32;
        }
    }
}

/// Quanto effetto e quanto suono diretto per una manopola sola.
fn weights(info: &Info, mix: f32) -> [f32; 2] {
    let m = mix.clamp(0.0, 1.0);
    if info.adds { [(2.0 * m).min(1.0), (2.0 - 2.0 * m).min(1.0)] } else { [m, 1.0 - m] }
}

/// Un ritardo stereo di lunghezza fissa, anche per mettere in pari tracce i cui effetti arrivano tardi.
#[derive(Default)]
pub struct Late {
    b: Vec<[f32; 2]>,
    i: usize,
}

impl Late {
    pub fn new(n: usize) -> Late {
        Late { b: vec![[0.0; 2]; n], i: 0 }
    }
    pub(crate) fn len(&self) -> usize {
        self.b.len()
    }
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.b.is_empty() {
            l.iter_mut().zip(r).for_each(|(l, r)| [*l, *r] = self.tick([*l, *r]));
        }
    }
    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.b.is_empty() {
            return x;
        }
        let y = core::mem::replace(&mut self.b[self.i], x);
        self.i = (self.i + 1) % self.b.len();
        y
    }
    pub(crate) fn reset(&mut self) {
        self.b.fill([0.0; 2]);
    }
}

/// Quanto è forte, a orecchio (BS.1770), negli ultimi tre secondi.
struct Loud {
    rate: f32,
    f: [Biquad; 2],
    e: f64,
    k: f64,
}

impl Loud {
    fn new(rate: f32) -> Loud {
        Loud { rate, f: kweight(rate), e: 0.0, k: 1.0 / (3.0 * rate as f64) }
    }
    #[inline]
    fn push(&mut self, x: [f32; 2]) {
        for (c, x) in x.into_iter().enumerate() {
            let v = self.f[0].tick(c, x);
            let y = self.f[1].tick(c, v) as f64;
            self.e += (y * y - self.e) * self.k;
        }
    }
    /// Di quanto alzare questo per farlo forte come l'altro.
    fn gain_to(&self, o: &Loud) -> f32 {
        if self.e < 1e-9 || o.e < 1e-9 { 1.0 } else { sqrt((o.e / self.e) as f32).clamp(0.06, 16.0) }
    }
    fn reset(&mut self) {
        self.f.iter_mut().for_each(|f| *f = Biquad::new(f.c));
        self.e = 0.0;
    }
}

/// Somma dei prodotti, otto per volta.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in a8.zip(b8) {
        for i in 0..8 {
            s[i] += a[i] * b[i];
        }
    }
    s.iter().sum::<f32>() + rest
}

/// Coefficiente di un inseguitore che copre i due terzi della strada in `ms`.
fn follow(rate: f32, ms: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { exp(-1000.0 / (ms * rate)) }
}

/// «Si fa da parte»: abbassa l'effetto mentre si suona e lo lascia tornare nelle pause.
#[derive(Default)]
struct Duck {
    depth: f32,
    up: f32,
    down: f32,
    env: f32,
    g: f32,
}

impl Duck {
    fn set(&mut self, rate: f32, depth: f32) {
        (self.depth, self.up, self.down) = (depth, follow(rate, 15.0), follow(rate, 250.0));
    }
    #[inline]
    fn tick(&mut self, key: [f32; 2]) -> f32 {
        if self.depth <= 0.0 && self.g < 0.01 {
            return 1.0;
        }
        self.env = key[0].abs().max(key[1].abs()).max(self.env * self.down);
        // Sotto i -40 dB è una pausa, sopra i -20 si sta suonando.
        let to = self.depth * ((to_db(self.env) + 40.0) / 20.0).clamp(0.0, 1.0);
        self.g = to + (self.g - to) * if to > self.g { self.up } else { self.down };
        db(-self.g)
    }
}

/// Toglie bassi e acuti al suono da cui un effetto ascolta.
struct Ear {
    f: [Biquad; 2],
    on: [bool; 2],
}

impl Ear {
    fn new() -> Ear {
        Ear { f: [Biquad::default(); 2], on: [false; 2] }
    }
    /// Sotto `lo` e sopra `hi` non sente; agli estremi i filtri si spengono.
    fn set(&mut self, rate: f32, lo: f32, hi: f32) {
        self.on = [lo > 20.0, hi < 20_000.0];
        self.f[0].c = Coefs::matched(Filter::HighPass, rate, lo, 0.7071, 0.0);
        self.f[1].c = Coefs::matched(Filter::LowPass, rate, hi, 0.7071, 0.0);
    }
    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut x = x;
        for (f, _) in self.f.iter_mut().zip(self.on).filter(|(_, on)| *on) {
            x = [f.tick(0, x[0]), f.tick(1, x[1])];
        }
        x
    }
    fn reset(&mut self) {
        self.f.iter_mut().for_each(|f| *f = Biquad::new(f.c));
    }
}
