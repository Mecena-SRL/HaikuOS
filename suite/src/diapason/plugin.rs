//! Plugin di Diapason: un'interfaccia semplice e uguale per tutti.
//!
//! Un plugin è una voce del registro (`PLUGINS`): identificatore, nome, tipo (effetto,
//! pedale, MIDI, strumento), categoria e parametri con nome, intervallo, valore
//! predefinito e unità. Gli effetti costruiscono un `dsp::Effect` dai valori, i plugin
//! MIDI trasformano le note (arpeggiatore, scala, accordi, umanizza); gli strumenti
//! sono i suoni della libreria e i campionatori caricati da file (SF2, SFZ, Quick
//! Sampler). Ogni traccia ha una catena di `Slot` (plugin acceso o spento con i suoi
//! valori); l'interfaccia disegna da sola manopole generiche dai descrittori.
//!
//! I binari VST/AU/CLAP/LV2 non girano su HaikuOS: niente codice di terzi dentro il
//! motore. Le catene e i preset si scambiano in testo con il formato `.dpreset`:
//!
//! ```text
//! dpreset 1
//! nome Voce radio
//! tipo effetti
//! plugin eq on lowcut=300 low=-12 lowmid=4 highmid=6 high=-12 out=0
//! plugin comp on threshold=-24 ratio=6
//! ```
use super::{Note, Song, TPQ};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use prisma::audio::dsp::{self, Band, Effect, Filter, Shape};
use prisma::audio::math::{db, exp, exp2, fract, sin};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Effect,
    /// Effetto da pedaliera (disegnato come un pedale).
    Pedal,
    /// Trasforma le note prima dello strumento.
    Midi,
    Instrument,
}

/// Un parametro: identificatore (per il testo), nome, minimo, massimo, predefinito, unità.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub unit: &'static str,
}

const fn pr(id: &'static str, name: &'static str, min: f32, max: f32, def: f32, unit: &'static str) -> Param {
    Param { id, name, min, max, def, unit }
}

/// Contesto delle note per i plugin MIDI.
pub struct Ctx {
    pub bar: u32,
    pub key: u8,
    pub minor: bool,
}

pub type FxFn = fn(f32, &[f32], f32) -> Box<dyn Effect>;
pub type MidiFn = fn(&[f32], &Ctx, Vec<Note>) -> Vec<Note>;

pub enum Build {
    Fx(FxFn),
    Midi(MidiFn),
    Inst,
}

pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub cat: &'static str,
    pub desc: &'static str,
    /// Colore del pedale o della finestra (0xRRGGBB).
    pub color: u32,
    pub params: &'static [Param],
    pub build: Build,
}

impl Info {
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.def).collect()
    }
}

// ------------------------------------------------------------ effetti propri

/// Wah automatico: passa-banda risonante spinto dall'inviluppo del segnale.
struct Wah {
    rate: f32,
    env: f32,
    s: [(f32, f32); 2],
    sens: f32,
    lo: f32,
    q: f32,
    mix: f32,
}

impl Effect for Wah {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (ka, kr) = (exp(-1.0 / (0.004 * self.rate)), exp(-1.0 / (0.12 * self.rate)));
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = 0.5 * (a.abs() + b.abs());
            let k = if x > self.env { ka } else { kr };
            self.env = x + (self.env - x) * k;
            let f = (self.lo * exp2((self.env * self.sens * 8.0).min(3.5))).min(self.rate * 0.4);
            let g = 2.0 * sin(core::f32::consts::PI * f / self.rate);
            for (c, v) in [a, b].into_iter().enumerate() {
                let (lp, bp) = self.s[c];
                let hp = *v - lp - bp / self.q;
                let bp = bp + g * hp;
                let lp = lp + g * bp;
                self.s[c] = (lp, bp);
                *v += (bp * 1.6 - *v) * self.mix;
            }
        }
    }
    fn reset(&mut self) {
        self.s = [(0.0, 0.0); 2];
    }
}

/// Filtro passa-basso risonante mosso da un LFO (AutoFilter).
struct AutoFilter {
    rate: f32,
    ph: f32,
    speed: f32,
    cut: f32,
    depth: f32,
    q: f32,
    s: [(f32, f32); 2],
}

impl Effect for AutoFilter {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.ph = fract(self.ph + self.speed / self.rate);
            let f = (self.cut * exp2(sin(core::f32::consts::TAU * self.ph) * self.depth * 3.0)).clamp(30.0, self.rate * 0.4);
            let g = 2.0 * sin(core::f32::consts::PI * f / self.rate);
            for (c, v) in [a, b].into_iter().enumerate() {
                let (lp, bp) = self.s[c];
                let hp = *v - lp - bp / self.q;
                let bp = bp + g * hp;
                let lp = lp + g * bp;
                self.s[c] = (lp, bp);
                *v = lp;
            }
        }
    }
    fn reset(&mut self) {
        self.s = [(0.0, 0.0); 2];
    }
}

/// Larghezza stereo (medio/laterale) e guadagno.
struct Stereo {
    width: f32,
    gain: f32,
}

impl Effect for Stereo {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let (m, s) = (0.5 * (*a + *b), 0.5 * (*a - *b) * self.width);
            (*a, *b) = ((m + s) * self.gain, (m - s) * self.gain);
        }
    }
}

// ------------------------------------------------------------ costruttori

fn eq(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut b = vec![Band::new(Filter::HighPass, v[0].max(10.0), 0.7, 0.0)];
    for (i, (f, k)) in [(100.0, Filter::LowShelf), (400.0, Filter::Peak), (2500.0, Filter::Peak), (8000.0, Filter::HighShelf)].into_iter().enumerate() {
        b.push(Band::new(k, f, if i % 3 == 0 { 0.7 } else { 1.0 }, v[i + 1]));
    }
    b.push(Band::new(Filter::HighShelf, 20.0, 0.7, v[5]));
    Box::new(dsp::Eq::new(rate, &b))
}
fn comp(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut c = dsp::Compressor::new(rate);
    (c.threshold, c.ratio, c.makeup) = (v[0], v[1], v[4]);
    c.times(v[2], v[3]);
    Box::new(c)
}
fn limiter(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut chain: Vec<Box<dyn Effect>> = vec![Box::new(Stereo { width: 1.0, gain: db(v[0]) })];
    chain.push(Box::new(dsp::Limiter::new(rate, v[1], 1.5, v[2])));
    Box::new(Chain(chain))
}
fn gate(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Gate::new(rate, v[0], v[1], 1.0, 20.0, v[2]))
}
fn reverb(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut r = dsp::Reverb::new(rate);
    (r.room, r.damp, r.wet, r.dry) = (v[0] / 100.0, v[1] / 100.0, v[2] / 100.0, 1.0 - v[2] / 200.0);
    Box::new(r)
}
fn delay(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    let t = (v[0] * 15.0 / bpm.max(30.0)).min(2.0);
    let mut d = dsp::Delay::new(rate, 2.0, t, v[1] / 100.0, v[2] / 100.0);
    d.set_damp(v[3]);
    Box::new(d)
}
fn chorus(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut c = dsp::Chorus::new(rate);
    (c.speed, c.depth, c.mix) = (v[0], c.depth * v[1] / 50.0, v[2] / 100.0);
    Box::new(c)
}
fn flanger(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut c = dsp::Chorus::flanger(rate);
    (c.speed, c.feedback, c.mix) = (v[0], v[1] / 100.0, v[2] / 100.0);
    Box::new(c)
}
fn phaser(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut p = dsp::Phaser::new(rate);
    (p.speed, p.feedback, p.mix) = (v[0], v[1] / 100.0, v[2] / 100.0);
    Box::new(p)
}
fn tremolo(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Tremolo::new(rate, v[0], v[1] / 100.0))
}
fn drive(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Drive::new(rate, Shape::Soft, v[0] * 0.36, 1500.0 * exp2(v[1] / 25.0), v[2] - v[0] * 0.2))
}
fn fuzz(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Drive::new(rate, Shape::Fuzz, 12.0 + v[0] * 0.3, 1200.0 * exp2(v[1] / 25.0), v[2] - 8.0 - v[0] * 0.2))
}
fn crusher(_: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Crusher::new(v[0], v[1]))
}
fn amp(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut m = match v[0] as u8 {
        0 => dsp::Amp::clean(rate),
        1 => dsp::Amp::crunch(rate),
        2 => dsp::Amp::lead(rate),
        _ => dsp::Amp::bass(rate),
    };
    let k = |x: f32| (x - 50.0) / 50.0 * 12.0;
    m.drive.gain = db(v[1] * 0.4);
    m.drive.level = db(-v[1] * 0.18);
    m.tone(k(v[2]), k(v[3]), k(v[4]), k(v[5]));
    m.master = db((v[6] - 60.0) * 0.3);
    Box::new(m)
}
fn pitch(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut p = dsp::PitchShift::new(rate, v[0]);
    p.mix = v[1] / 100.0;
    Box::new(p)
}
fn wah(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(Wah { rate, env: 0.0, s: [(0.0, 0.0); 2], sens: v[0] / 50.0, lo: v[1], q: 1.0 + v[2] / 10.0, mix: v[3] / 100.0 })
}
fn autofilter(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(AutoFilter { rate, ph: 0.0, speed: v[0], cut: v[1], depth: v[2] / 100.0, q: 0.7 + v[3] / 15.0, s: [(0.0, 0.0); 2] })
}
fn stereo(_: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(Stereo { width: v[0] / 100.0, gain: db(v[1]) })
}

/// Più effetti in serie dentro uno slot.
struct Chain(Vec<Box<dyn Effect>>);

impl Effect for Chain {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.0.iter_mut().for_each(|e| e.process(l, r));
    }
    fn reset(&mut self) {
        self.0.iter_mut().for_each(|e| e.reset());
    }
}

// ------------------------------------------------------------ plugin MIDI

/// Arpeggiatore: le note tenute insieme diventano un arpeggio a passo di griglia.
fn arp(v: &[f32], _: &Ctx, notes: Vec<Note>) -> Vec<Note> {
    let step = [TPQ, TPQ / 2, TPQ / 4, TPQ / 3][(v[1] as usize).min(3)];
    let (mode, octs, gate) = (v[0] as u8, (v[2] as u8).clamp(1, 3), v[3] / 100.0);
    let (Some(a), Some(b)) = (notes.iter().map(|n| n.at).min(), notes.iter().map(Note::end).max()) else { return notes };
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut t = a / step * step;
    while t < b {
        let mut held: Vec<&Note> = notes.iter().filter(|n| n.at <= t && t < n.end()).collect();
        if !held.is_empty() {
            held.sort_by_key(|n| n.key);
            let n = held.len();
            let total = n * octs as usize;
            let pick = |k: usize| (held[k % n].key as u32 + 12 * (k / n) as u32).min(127) as u8;
            let vel = held.iter().map(|n| n.vel as u32).max().unwrap_or(100) as u8;
            let len = ((step as f32 * gate) as u32).max(1);
            match mode {
                4 => out.extend(held.iter().map(|h| Note { at: t, len, key: h.key, vel })),
                _ => {
                    let k = match mode {
                        1 => total - 1 - i % total,
                        2 => {
                            let span = (2 * total).saturating_sub(2).max(1);
                            let p = i % span;
                            if p < total { p } else { span - p }
                        }
                        3 => (super::gen::hash(i as u32 * 7 + t) as usize) % total,
                        _ => i % total,
                    };
                    out.push(Note { at: t, len, key: pick(k), vel });
                }
            }
            i += 1;
        } else {
            i = 0;
        }
        t += step;
    }
    out
}

/// Scala: ogni nota sulla più vicina della scala del brano (o cromatica = niente).
fn scale(v: &[f32], c: &Ctx, mut notes: Vec<Note>) -> Vec<Note> {
    let sc: &[u8] = match v[0] as u8 {
        0 if c.minor => &[0, 2, 3, 5, 7, 8, 10],
        0 => &[0, 2, 4, 5, 7, 9, 11],
        1 => &[0, 2, 4, 7, 9],
        2 => &[0, 3, 5, 7, 10],
        3 => &[0, 3, 5, 6, 7, 10],
        4 => &[0, 2, 3, 5, 7, 9, 10],
        _ => return notes,
    };
    for n in notes.iter_mut() {
        n.key = snap(n.key, c.key, sc);
    }
    notes
}

/// Nota più vicina nella scala `sc` con tonica `root` (a pari distanza, sotto).
pub fn snap(key: u8, root: u8, sc: &[u8]) -> u8 {
    (0..=6i32).flat_map(|d| [-d, d]).map(|d| key as i32 + d).find(|&k| (0..128).contains(&k) && sc.contains(&(((k - root as i32).rem_euclid(12)) as u8))).unwrap_or(key as i32) as u8
}

/// Accordo da una nota: aggiunge terza (della scala), quinta e ottava.
fn chordify(v: &[f32], c: &Ctx, notes: Vec<Note>) -> Vec<Note> {
    let sc: &[u8] = if c.minor { &[0, 2, 3, 5, 7, 8, 10] } else { &[0, 2, 4, 5, 7, 9, 11] };
    let mut out = Vec::new();
    for n in notes {
        out.push(n);
        let deg = (0..7).find(|&d| (n.key as i32 - c.key as i32).rem_euclid(12) as u8 == sc[d]);
        let ups: Vec<i32> = match deg {
            Some(d) => (1..=(v[0] as usize).clamp(1, 3)).map(|k| {
                let j = d + 2 * k;
                sc[j % 7] as i32 + 12 * (j / 7) as i32 - sc[d] as i32
            }).collect(),
            None => vec![4, 7],
        };
        for u in ups {
            out.push(Note { key: (n.key as i32 + u).min(127) as u8, vel: (n.vel as f32 * 0.85) as u8, ..n });
        }
        if v[1] > 0.5 {
            out.push(Note { key: n.key.saturating_sub(12), ..n });
        }
    }
    out.sort_by_key(|n| (n.at, n.key));
    out
}

/// Umanizza: piccoli spostamenti di tempo e d'intensità, deterministici.
fn humanize(v: &[f32], _: &Ctx, mut notes: Vec<Note>) -> Vec<Note> {
    for (i, n) in notes.iter_mut().enumerate() {
        let h = super::gen::hash(i as u32 * 31 + n.at + n.key as u32);
        let dt = (h % 7) as i32 - 3;
        let dv = ((h >> 8) % 21) as i32 - 10;
        n.at = (n.at as i32 + dt * v[0] as i32 / 100).max(0) as u32;
        n.vel = (n.vel as i32 + dv * v[1] as i32 / 50).clamp(1, 127) as u8;
    }
    notes
}

// ------------------------------------------------------------ registro

use Build::{Fx, Midi};
use Kind::{Effect as E, Midi as M, Pedal as P};

pub static PLUGINS: [Info; 23] = [
    Info { id: "eq", name: "EQ di canale", kind: E, cat: "EQ", desc: "Taglio dei bassi e quattro bande.", color: 0x64D2FF, build: Fx(eq), params: &[pr("lowcut", "Taglio bassi", 10.0, 400.0, 20.0, "Hz"), pr("low", "Bassi", -18.0, 18.0, 0.0, "dB"), pr("lowmid", "Medio-bassi", -18.0, 18.0, 0.0, "dB"), pr("highmid", "Medio-alti", -18.0, 18.0, 0.0, "dB"), pr("high", "Alti", -18.0, 18.0, 0.0, "dB"), pr("out", "Uscita", -12.0, 12.0, 0.0, "dB")] },
    Info { id: "comp", name: "Compressore", kind: E, cat: "Dinamica", desc: "Uniforma il volume e dà corpo.", color: 0xFFB340, build: Fx(comp), params: &[pr("threshold", "Soglia", -48.0, 0.0, -18.0, "dB"), pr("ratio", "Rapporto", 1.0, 20.0, 4.0, ":1"), pr("attack", "Attacco", 0.5, 100.0, 10.0, "ms"), pr("release", "Rilascio", 20.0, 800.0, 120.0, "ms"), pr("makeup", "Guadagno", 0.0, 24.0, 3.0, "dB")] },
    Info { id: "limiter", name: "Limitatore", kind: E, cat: "Dinamica", desc: "Più forte senza mai distorcere.", color: 0xFF6482, build: Fx(limiter), params: &[pr("gain", "Guadagno", 0.0, 18.0, 0.0, "dB"), pr("ceiling", "Tetto", -6.0, 0.0, -1.0, "dB"), pr("release", "Rilascio", 10.0, 500.0, 80.0, "ms")] },
    Info { id: "gate", name: "Noise gate", kind: E, cat: "Dinamica", desc: "Zittisce il fruscio fra le note.", color: 0x8E8E93, build: Fx(gate), params: &[pr("threshold", "Soglia", -80.0, -10.0, -50.0, "dB"), pr("range", "Riduzione", -80.0, 0.0, -40.0, "dB"), pr("release", "Rilascio", 10.0, 500.0, 100.0, "ms")] },
    Info { id: "reverb", name: "Riverbero", kind: E, cat: "Spazio", desc: "Una stanza, una sala o una cattedrale.", color: 0x5E5CE6, build: Fx(reverb), params: &[pr("room", "Stanza", 0.0, 100.0, 70.0, "%"), pr("damp", "Smorzamento", 0.0, 100.0, 45.0, "%"), pr("mix", "Mix", 0.0, 100.0, 25.0, "%")] },
    Info { id: "delay", name: "Eco stereo", kind: E, cat: "Spazio", desc: "Ripetizioni a tempo del brano.", color: 0x30D5C8, build: Fx(delay), params: &[pr("time", "Tempo", 1.0, 16.0, 3.0, "/16"), pr("feedback", "Ripetizioni", 0.0, 90.0, 35.0, "%"), pr("mix", "Mix", 0.0, 100.0, 30.0, "%"), pr("tone", "Tono", 800.0, 12000.0, 4500.0, "Hz")] },
    Info { id: "chorus", name: "Chorus", kind: P, cat: "Modulazione", desc: "Raddoppia e allarga il suono.", color: 0x5AC8FA, build: Fx(chorus), params: &[pr("speed", "Velocità", 0.1, 5.0, 0.8, "Hz"), pr("depth", "Profondità", 0.0, 100.0, 50.0, "%"), pr("mix", "Mix", 0.0, 100.0, 50.0, "%")] },
    Info { id: "flanger", name: "Flanger", kind: P, cat: "Modulazione", desc: "Il getto d'aria degli anni '70.", color: 0xBF5AF2, build: Fx(flanger), params: &[pr("speed", "Velocità", 0.05, 4.0, 0.3, "Hz"), pr("feedback", "Ritorno", 0.0, 90.0, 50.0, "%"), pr("mix", "Mix", 0.0, 100.0, 50.0, "%")] },
    Info { id: "phaser", name: "Phaser", kind: P, cat: "Modulazione", desc: "Vortice morbido.", color: 0xFF9F0A, build: Fx(phaser), params: &[pr("speed", "Velocità", 0.05, 5.0, 0.5, "Hz"), pr("feedback", "Ritorno", 0.0, 90.0, 50.0, "%"), pr("mix", "Mix", 0.0, 100.0, 50.0, "%")] },
    Info { id: "tremolo", name: "Tremolo", kind: P, cat: "Modulazione", desc: "Il volume che pulsa, da amplificatore vintage.", color: 0x63E06A, build: Fx(tremolo), params: &[pr("speed", "Velocità", 0.5, 12.0, 5.0, "Hz"), pr("depth", "Profondità", 0.0, 100.0, 50.0, "%")] },
    Info { id: "wah", name: "Auto-wah", kind: P, cat: "Filtro", desc: "Il wah che segue la pennata.", color: 0xFFD60A, build: Fx(wah), params: &[pr("sens", "Sensibilità", 0.0, 100.0, 50.0, "%"), pr("low", "Da", 200.0, 1200.0, 400.0, "Hz"), pr("q", "Risonanza", 0.0, 100.0, 40.0, "%"), pr("mix", "Mix", 0.0, 100.0, 100.0, "%")] },
    Info { id: "drive", name: "Overdrive", kind: P, cat: "Distorsione", desc: "Saturazione calda a valvole.", color: 0x34C759, build: Fx(drive), params: &[pr("drive", "Drive", 0.0, 100.0, 40.0, "%"), pr("tone", "Tono", 0.0, 100.0, 50.0, "%"), pr("level", "Livello", -12.0, 12.0, 0.0, "dB")] },
    Info { id: "fuzz", name: "Fuzz", kind: P, cat: "Distorsione", desc: "Squadrato e sporco.", color: 0xFF453A, build: Fx(fuzz), params: &[pr("fuzz", "Fuzz", 0.0, 100.0, 60.0, "%"), pr("tone", "Tono", 0.0, 100.0, 50.0, "%"), pr("level", "Livello", -12.0, 12.0, 0.0, "dB")] },
    Info { id: "crusher", name: "Bitcrusher", kind: E, cat: "Distorsione", desc: "Lo-fi: meno bit e campioni.", color: 0xAC8E68, build: Fx(crusher), params: &[pr("bits", "Bit", 4.0, 16.0, 10.0, ""), pr("down", "Riduzione", 1.0, 16.0, 2.0, "×")] },
    Info { id: "amp", name: "Amp Designer", kind: E, cat: "Amp", desc: "Amplificatore e cassa per chitarra e basso.", color: 0xC9A27A, build: Fx(amp), params: &[pr("model", "Modello", 0.0, 3.0, 1.0, ""), pr("gain", "Gain", 0.0, 100.0, 50.0, ""), pr("bass", "Bassi", 0.0, 100.0, 50.0, ""), pr("mid", "Medi", 0.0, 100.0, 50.0, ""), pr("treble", "Alti", 0.0, 100.0, 55.0, ""), pr("presence", "Presenza", 0.0, 100.0, 50.0, ""), pr("master", "Master", 0.0, 100.0, 60.0, "")] },
    Info { id: "autofilter", name: "AutoFilter", kind: E, cat: "Filtro", desc: "Filtro risonante che respira a tempo.", color: 0x0A84FF, build: Fx(autofilter), params: &[pr("speed", "Velocità", 0.05, 8.0, 0.5, "Hz"), pr("cutoff", "Taglio", 100.0, 8000.0, 1200.0, "Hz"), pr("depth", "Profondità", 0.0, 100.0, 50.0, "%"), pr("reso", "Risonanza", 0.0, 100.0, 30.0, "%")] },
    Info { id: "pitch", name: "Pitch shifter", kind: E, cat: "Intonazione", desc: "Sposta l'altezza senza cambiare il tempo.", color: 0xFF375F, build: Fx(pitch), params: &[pr("semis", "Semitoni", -12.0, 12.0, 12.0, "st"), pr("mix", "Mix", 0.0, 100.0, 50.0, "%")] },
    Info { id: "stereo", name: "Stereo e guadagno", kind: E, cat: "Utilità", desc: "Allarga o stringe l'immagine stereo.", color: 0x98989D, build: Fx(stereo), params: &[pr("width", "Larghezza", 0.0, 200.0, 100.0, "%"), pr("gain", "Guadagno", -24.0, 12.0, 0.0, "dB")] },
    Info { id: "arp", name: "Arpeggiatore", kind: M, cat: "MIDI", desc: "Gli accordi tenuti diventano arpeggi.", color: 0x7D7AFF, build: Midi(arp), params: &[pr("mode", "Modo", 0.0, 4.0, 0.0, ""), pr("rate", "Passo", 0.0, 3.0, 2.0, ""), pr("octaves", "Ottave", 1.0, 3.0, 1.0, ""), pr("gate", "Durata", 10.0, 100.0, 80.0, "%")] },
    Info { id: "scale", name: "Quantizza scala", kind: M, cat: "MIDI", desc: "Niente note stonate: tutto nella scala.", color: 0x7D7AFF, build: Midi(scale), params: &[pr("scale", "Scala", 0.0, 5.0, 0.0, "")] },
    Info { id: "chord", name: "Accordi da una nota", kind: M, cat: "MIDI", desc: "Un tasto, un accordo nella tonalità.", color: 0x7D7AFF, build: Midi(chordify), params: &[pr("voices", "Voci in più", 1.0, 3.0, 2.0, ""), pr("bass", "Basso all'ottava", 0.0, 1.0, 0.0, "")] },
    Info { id: "humanize", name: "Umanizza", kind: M, cat: "MIDI", desc: "Tempo e intensità come un musicista vero.", color: 0x7D7AFF, build: Midi(humanize), params: &[pr("time", "Tempo", 0.0, 100.0, 40.0, "%"), pr("vel", "Intensità", 0.0, 100.0, 40.0, "%")] },
    Info { id: "sampler", name: "Campionatore", kind: Kind::Instrument, cat: "Strumento", desc: "SoundFont 2, SFZ e Quick Sampler.", color: 0xFF9F0A, build: Build::Inst, params: &[] },
];

/// Nomi leggibili dei valori a scelta (modo dell'arpeggiatore, modello dell'amp...).
pub fn choice(id: &str, p: usize, v: f32) -> Option<&'static str> {
    let i = v as usize;
    let list: &[&str] = match (id, p) {
        ("arp", 0) => &["Su", "Giù", "Su e giù", "Casuale", "Accordo"],
        ("arp", 1) => &["1/4", "1/8", "1/16", "1/8T"],
        ("scale", 0) => &["Del brano", "Pentatonica magg.", "Pentatonica min.", "Blues", "Dorica", "Cromatica"],
        ("amp", 0) => &super::AMPS,
        ("chord", 1) => &["No", "Sì"],
        _ => return None,
    };
    list.get(i).copied()
}

pub fn find(id: &str) -> Option<&'static Info> {
    PLUGINS.iter().find(|p| p.id.eq_ignore_ascii_case(id) || p.name.eq_ignore_ascii_case(id))
}

/// Uno slot di una catena: plugin, acceso, valori dei parametri.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub id: String,
    pub on: bool,
    pub vals: Vec<f32>,
}

impl Slot {
    pub fn new(id: &str) -> Option<Slot> {
        find(id).map(|i| Slot { id: i.id.into(), on: true, vals: i.defaults() })
    }
    pub fn info(&self) -> Option<&'static Info> {
        find(&self.id)
    }
    /// Valore del parametro `i` portato nel suo intervallo.
    pub fn set(&mut self, i: usize, v: f32) {
        if let (Some(p), Some(x)) = (self.info().and_then(|f| f.params.get(i)), self.vals.get_mut(i)) {
            *x = v.clamp(p.min, p.max);
        }
    }
    /// `id on|off k=v ...` (valori con nome: si leggono anche fuori ordine).
    pub fn to_text(&self) -> String {
        let mut s = format!("{} {}", self.id, if self.on { "on" } else { "off" });
        if let Some(i) = self.info() {
            for (p, v) in i.params.iter().zip(&self.vals) {
                s += &format!(" {}={}", p.id, fmt(*v));
            }
        }
        s
    }
    pub fn from_text(s: &str) -> Option<Slot> {
        let mut it = s.split_whitespace();
        let mut slot = Slot::new(it.next()?)?;
        for w in it {
            match w {
                "on" | "1" => slot.on = true,
                "off" | "0" => slot.on = false,
                _ => {
                    let (k, v) = w.split_once('=')?;
                    let i = slot.info()?.params.iter().position(|p| p.id == k);
                    if let (Some(i), Ok(v)) = (i, v.parse::<f32>()) {
                        slot.set(i, v);
                    }
                }
            }
        }
        Some(slot)
    }
    /// L'effetto pronto da mettere nel canale (`None` per MIDI, strumenti o spento).
    pub fn effect(&self, rate: f32, bpm: f32) -> Option<Box<dyn Effect>> {
        match self.info()?.build {
            Fx(f) if self.on => Some(f(rate, &self.vals, bpm)),
            _ => None,
        }
    }
    /// Le note dopo il plugin MIDI (uguali se non lo è o è spento).
    pub fn midi(&self, c: &Ctx, notes: Vec<Note>) -> Vec<Note> {
        match self.info().map(|i| &i.build) {
            Some(Midi(f)) if self.on => f(&self.vals, c, notes),
            _ => notes,
        }
    }
}

fn fmt(v: f32) -> String {
    if v == (v as i32) as f32 { format!("{}", v as i32) } else { format!("{:.2}", v) }
}

/// Valore leggibile con l'unità ("−6 dB", "Su e giù").
pub fn show(id: &str, i: usize, p: &Param, v: f32) -> String {
    if let Some(c) = choice(id, i, v) {
        return c.into();
    }
    let n = if (p.max - p.min) >= 20.0 { format!("{}", v as i32) } else { format!("{:.1}", v) };
    if p.unit.is_empty() { n } else { format!("{n} {}", p.unit) }
}

// ------------------------------------------------------------ .dpreset

/// Un preset: nome, tipo ("effetti" = catena, "strumento" = suono + catena), suono
/// della libreria (facoltativo) e catena.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub name: String,
    pub instrument: bool,
    pub patch: Option<String>,
    pub chain: Vec<Slot>,
}

impl Preset {
    pub fn to_text(&self) -> String {
        let mut s = format!("dpreset 1\nnome {}\ntipo {}\n", self.name, if self.instrument { "strumento" } else { "effetti" });
        if let Some(p) = &self.patch {
            s += &format!("suono {p}\n");
        }
        for sl in &self.chain {
            s += &format!("plugin {}\n", sl.to_text());
        }
        s
    }
    pub fn from_text(t: &str) -> Result<Preset, String> {
        let mut p = Preset { name: "Preset".into(), instrument: false, patch: None, chain: Vec::new() };
        let mut ok = false;
        for l in t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (w, rest) = l.split_once(' ').unwrap_or((l, ""));
            match w {
                "dpreset" => ok = true,
                "nome" | "name" => p.name = rest.trim().into(),
                "tipo" | "type" => p.instrument = matches!(rest.trim(), "strumento" | "instrument"),
                "suono" | "patch" => p.patch = Some(rest.trim().into()),
                "plugin" => p.chain.push(Slot::from_text(rest).ok_or_else(|| format!("plugin sconosciuto / unknown plugin: {rest}"))?),
                _ => return Err(format!("riga rotta / bad line: {l}")),
            }
        }
        if !ok {
            return Err("non è un .dpreset / not a .dpreset".into());
        }
        Ok(p)
    }
}

/// Preset di fabbrica, nello stesso formato dei file.
pub const FACTORY: [&str; 8] = [
    "dpreset 1\nnome Voce radio\ntipo effetti\nplugin eq on lowcut=300 low=-12 lowmid=4 highmid=6 high=-12 out=0\nplugin comp on threshold=-26 ratio=6 attack=5 release=100 makeup=8\nplugin drive on drive=20 tone=60 level=-2\n",
    "dpreset 1\nnome Voce calda\ntipo effetti\nplugin eq on lowcut=80 low=2 lowmid=-2 highmid=2 high=3 out=0\nplugin comp on threshold=-20 ratio=3 attack=10 release=150 makeup=5\nplugin reverb on room=60 damp=50 mix=18\n",
    "dpreset 1\nnome Chitarra ambient\ntipo effetti\nplugin chorus on speed=0.6 depth=60 mix=40\nplugin delay on time=6 feedback=55 mix=35 tone=3500\nplugin reverb on room=90 damp=30 mix=40\n",
    "dpreset 1\nnome Chitarra rock\ntipo effetti\nplugin drive on drive=55 tone=60 level=0\nplugin amp on model=2 gain=70 bass=55 mid=60 treble=60 presence=55 master=60\n",
    "dpreset 1\nnome Basso funk\ntipo strumento\nsuono Basso slap\nplugin comp on threshold=-22 ratio=5 attack=3 release=80 makeup=6\nplugin wah on sens=55 low=350 q=45 mix=60\n",
    "dpreset 1\nnome Lo-fi\ntipo effetti\nplugin eq on lowcut=90 low=0 lowmid=2 highmid=-3 high=-10 out=0\nplugin crusher on bits=9 down=3\nplugin tremolo on speed=0.4 depth=15\n",
    "dpreset 1\nnome Pad che respira\ntipo strumento\nsuono Pad caldo\nplugin autofilter on speed=0.25 cutoff=1500 depth=60 reso=35\nplugin stereo on width=160 gain=0\n",
    "dpreset 1\nnome Arpeggio sedicesimi\ntipo strumento\nsuono Pluck sintetico\nplugin arp on mode=2 rate=2 octaves=2 gate=60\nplugin delay on time=3 feedback=30 mix=20 tone=5000\n",
];

pub fn factory() -> Vec<Preset> {
    FACTORY.iter().filter_map(|t| Preset::from_text(t).ok()).collect()
}

/// Catena di effetti (accesi) di una lista di slot.
pub fn effects(slots: &[Slot], rate: f32, bpm: f32) -> Vec<Box<dyn Effect>> {
    slots.iter().filter_map(|s| s.effect(rate, bpm)).collect()
}

/// Note dopo i plugin MIDI della catena.
pub fn midi(slots: &[Slot], song: &Song, notes: Vec<Note>) -> Vec<Note> {
    let c = Ctx { bar: song.bar(), key: song.key, minor: song.minor };
    slots.iter().fold(notes, |n, s| s.midi(&c, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plugin_builds_and_processes_cleanly() {
        for p in &PLUGINS {
            let s = Slot::new(p.id).unwrap();
            assert_eq!(s.vals.len(), p.params.len());
            assert!(p.params.iter().all(|q| q.min <= q.def && q.def <= q.max), "{}", p.id);
            if let Some(mut e) = s.effect(22050.0, 120.0) {
                let mut l: Vec<f32> = (0..2048).map(|i| sin(i as f32 * 0.05) * 0.5).collect();
                let mut r = l.clone();
                e.process(&mut l, &mut r);
                assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 4.0), "{}", p.id);
            }
        }
    }

    #[test]
    fn slots_and_dpreset_round_trip() {
        let mut s = Slot::new("comp").unwrap();
        s.set(0, -30.0);
        s.set(1, 99.0);
        assert_eq!(s.vals[1], 20.0, "nell'intervallo");
        s.on = false;
        assert_eq!(Slot::from_text(&s.to_text()), Some(s.clone()));
        assert_eq!(Slot::from_text("eq on high=3").unwrap().vals[4], 3.0);
        for p in factory() {
            assert_eq!(Preset::from_text(&p.to_text()).unwrap(), p);
        }
        assert_eq!(factory().len(), FACTORY.len());
        assert!(Preset::from_text("nome x").is_err());
        assert!(Preset::from_text("dpreset 1\nplugin boh on").is_err());
    }

    #[test]
    fn midi_plugins() {
        let c = Ctx { bar: 96, key: 0, minor: false };
        let chord = vec![Note::new(0, 96, 60, 100), Note::new(0, 96, 64, 100), Note::new(0, 96, 67, 100)];
        let up = arp(&[0.0, 2.0, 1.0, 80.0], &c, chord.clone());
        assert_eq!(up.len(), 16);
        assert_eq!(up.iter().take(4).map(|n| n.key).collect::<Vec<_>>(), [60, 64, 67, 60]);
        let two = arp(&[2.0, 1.0, 2.0, 50.0], &c, chord.clone());
        assert_eq!(two.iter().map(|n| n.key).max(), Some(79));
        let q = scale(&[0.0], &c, vec![Note::new(0, 6, 61, 90), Note::new(6, 6, 66, 90)]);
        assert_eq!(q.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 65]);
        let ch = chordify(&[2.0, 0.0], &c, vec![Note::new(0, 24, 62, 90)]);
        assert_eq!(ch.iter().map(|n| n.key).collect::<Vec<_>>(), [62, 65, 69], "Re minore in Do");
        let h = humanize(&[100.0, 100.0], &c, chord.clone());
        assert!(h.iter().zip(&chord).any(|(a, b)| a.at != b.at || a.vel != b.vel));
    }
}
