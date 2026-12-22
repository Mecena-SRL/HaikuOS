//! Gli effetti di sistema: un cuore di calcolo per ognuno, senza finestra né sistema attorno. Diapason e
//! Moviola li prendono da `EFFECTS`, li tengono in una cornice (`Fx`) e danno blocchi di suono e valori.
//! La cornice fa per tutti ciò che è uguale: acceso, quanto effetto, prima e dopo, differenza, volume pari,
//! misure, e il suono diretto tenuto in pari col ritardo del cuore. Dopo la costruzione si alloca solo
//! quando un valore cambia il ritardo.
//! Disegno e comandi: docs/studio/diapason-censimento.md, «Gli effetti di sistema».
use super::dsp::{kweight, Biquad, Coefs, Filter};
use super::math::*;
use alloc::{boxed::Box, vec, vec::Vec};

mod comp;
mod eq;
mod gate;
mod limit;
mod stft;
pub use gate::learn as gate_learn;

/// Un comando: `pick` sono le parole fra cui si sceglie, se il valore è una scelta (0, 1, 2…).
#[derive(Debug)]
pub struct Param {
    pub id: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub pick: &'static [&'static str],
}

const fn num(id: &'static str, name: &'static str, unit: &'static str, min: f32, max: f32, def: f32) -> Param {
    Param { id, name, unit, min, max, def, pick: &[] }
}

const fn pick(id: &'static str, name: &'static str, words: &'static [&'static str]) -> Param {
    Param { id, name, unit: "", min: 0.0, max: (words.len() - 1) as f32, def: 0.0, pick: words }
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
    make: fn(f32) -> Box<dyn Core>,
}

pub static EFFECTS: &[&Info] = &[&eq::INFO, &comp::INFO, &limit::INFO, &gate::INFO];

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
}

impl Default for Time {
    fn default() -> Time {
        Time { bpm: 120.0, beat: 0.0 }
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
    /// Un colpo cominciato nell'ultimo blocco: quando e quanto forte.
    fn hit(&self) -> Option<(usize, f32)> {
        None
    }
    fn reset(&mut self);
}

const BLOCK: usize = 256;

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
    pub hear: Hear,
    /// «A volume pari»: Prima si sente forte quanto Dopo, se no vince il più forte.
    pub even: bool,
    pub meter: Meter,
    /// I colpi sentiti nell'ultima chiamata (istante, forza), per farne note.
    pub hits: Vec<(usize, f32)>,
    values: Vec<f32>,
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
        Fx { info, on: true, mix: 1.0, hear: Hear::After, even: true, meter: Meter::default(), hits: Vec::with_capacity(16), values, core, dry, w: [1.0, 0.0], step: 100.0 / rate, loud: [Loud::new(rate), Loud::new(rate)] }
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
        self.core.set(&self.values);
        if self.core.delay() != self.dry.len() {
            self.dry = Late::new(self.core.delay());
        }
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
        for (i, (l, r)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
            let (n, at) = (l.len(), i * BLOCK);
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
            let to = match self.hear {
                _ if !self.on => [0.0, 1.0],
                Hear::After => [self.mix, 1.0 - self.mix],
                Hear::Before => [0.0, even],
                Hear::Delta => [1.0, -1.0],
            };
            for i in 0..n {
                let d = self.core.pass(self.dry.tick([dry[0][i], dry[1][i]]));
                for (w, to) in self.w.iter_mut().zip(to) {
                    *w += (to - *w).clamp(-self.step, self.step);
                }
                let ([x, y], [w, v]) = ([&mut l[i], &mut r[i]], self.w);
                if self.even {
                    let after = |c: f32, d: f32| c * self.mix + d * (1.0 - self.mix);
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
        }
    }
}

/// Un ritardo stereo di lunghezza fissa.
struct Late {
    b: Vec<[f32; 2]>,
    i: usize,
}

impl Late {
    fn new(n: usize) -> Late {
        Late { b: vec![[0.0; 2]; n], i: 0 }
    }
    fn len(&self) -> usize {
        self.b.len()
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
    fn reset(&mut self) {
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

/// Coefficiente di un inseguitore che copre i due terzi della strada in `ms`.
fn follow(rate: f32, ms: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { exp(-1000.0 / (ms * rate)) }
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
