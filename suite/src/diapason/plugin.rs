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
use prisma::audio::dsp::{self, Effect, Knobs};
use prisma::audio::fx;
use prisma::audio::math::{db, exp, exp2, sin, to_db};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Effect,
    /// Effetto da pedaliera (disegnato come un pedale).
    Pedal,
    /// Trasforma le note prima dello strumento.
    Midi,
    Instrument,
}

pub use fx::Param;

const fn pr(id: &'static str, name: &'static str, min: f32, max: f32, def: f32, unit: &'static str) -> Param {
    Param { id, name, unit, min, max, def, pick: &[], gear: false }
}

/// I comandi di un effetto di sistema più «Quanto effetto».
const fn whole<const N: usize>(p: &[Param]) -> [Param; N] {
    let mut v = [pr("mix", "Quanto effetto", 0.0, 100.0, 100.0, "%"); N];
    let mut i = 0;
    while i + 1 < N {
        v[i] = p[i];
        i += 1;
    }
    v
}
static TRANSIENTS: [Param; 8] = whole(fx::TRANSIENTS.params);
static TUNING: [Param; 12] = whole(fx::TUNING.params);
static ESSES: [Param; 10] = whole(fx::ESSES.params);
static CLEANING: [Param; 11] = whole(fx::CLEANING.params);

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
    /// Sensibilità, frequenza di partenza, risonanza, quanto effetto.
    v: [f32; 4],
}

impl Effect for Wah {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let [sens, lo, q, mix] = self.v;
        let (sens, q, mix) = (sens / 50.0, 1.0 + q / 10.0, mix / 100.0);
        let (ka, kr) = (exp(-1.0 / (0.004 * self.rate)), exp(-1.0 / (0.12 * self.rate)));
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let x = 0.5 * (a.abs() + b.abs());
            let k = if x > self.env { ka } else { kr };
            self.env = x + (self.env - x) * k;
            let f = (lo * exp2((self.env * sens * 8.0).min(3.5))).min(self.rate * 0.4);
            let g = 2.0 * sin(core::f32::consts::PI * f / self.rate);
            for (c, v) in [a, b].into_iter().enumerate() {
                let (lp, bp) = self.s[c];
                let hp = *v - lp - bp / q;
                let bp = bp + g * hp;
                let lp = lp + g * bp;
                self.s[c] = (lp, bp);
                *v += (bp * 1.6 - *v) * mix;
            }
        }
    }
    fn reset(&mut self) {
        self.s = [(0.0, 0.0); 2];
    }
    fn knobs(&self) -> Option<Knobs<'_>> {
        Some(Knobs { id: "wah", shape: 0, values: &self.v, mix: [1.0; 2] })
    }
    fn turn(&mut self, to: &Knobs) {
        self.v.copy_from_slice(to.values);
    }
}

// ------------------------------------------------------------ costruttori

// I cuori sono quelli di sistema (`prisma::audio::fx`), gli stessi di Moviola: qui si traducono i comandi.

fn with(f: fx::Fx, out: f32) -> Box<dyn Effect> {
    Box::new(f.louder(db(out)))
}

/// Un effetto di sistema con i suoi comandi così come sono, più «Quanto effetto» in fondo.
fn own(id: &'static str, rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    let mut f = fx::ready(id, rate, bpm, v.last().map_or(1.0, |m| m / 100.0), &[]);
    let all: Vec<(usize, f32)> = v[..v.len() - 1].iter().copied().enumerate().collect();
    f.load(&all);
    Box::new(f)
}
fn transients(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    own("transitori", rate, v, bpm)
}
fn tuning(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    own("intonazione", rate, v, bpm)
}
fn esses(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    own("sibilanti", rate, v, bpm)
}
fn cleaning(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    own("pulizia", rate, v, bpm)
}

/// Punti dell'equalizzatore: forma, frequenza, dB, larghezza in ottave.
pub(super) fn points(rate: f32, bands: &[(f32, f32, f32, f32)]) -> fx::Fx {
    let mut f = fx::ready("equalizzatore", rate, 120.0, 1.0, &[]);
    let each = f.info.each.len();
    let all: Vec<(usize, f32)> = bands.iter().enumerate().flat_map(|(i, b)| [1.0, b.0, b.1, b.2, b.3].into_iter().enumerate().map(move |(k, v)| (i * each + k, v))).collect();
    f.load(&all);
    f
}
fn eq(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut b = vec![(1.0, 100.0, v[1], 1.0), (0.0, 400.0, v[2], 1.4), (0.0, 2500.0, v[3], 1.4), (2.0, 8000.0, v[4], 1.0)];
    if v[0] > 20.0 {
        b.push((3.0, v[0], 0.0, 1.0));
    }
    with(points(rate, &b), v[5])
}
/// Soglia, rapporto, attacco, ritorno, recupero.
pub(super) fn squeeze(rate: f32, v: [f32; 5]) -> fx::Fx {
    fx::ready("compressore", rate, 120.0, 1.0, &[("soglia", v[0]), ("rapporto", v[1]), ("attacco", v[2]), ("ritorno", v[3]), ("recupera", v[4])])
}
fn comp(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(squeeze(rate, [v[0], v[1], v[2], v[3], v[4]]))
}
/// Spinta, tetto e ritorno.
pub(super) fn ceiling(rate: f32, push: f32, top: f32, release: f32) -> fx::Fx {
    fx::ready("limitatore", rate, 120.0, 1.0, &[("spinta", push), ("tetto", top), ("ritorno_da", 1.0), ("ritorno", release)])
}
fn limiter(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(ceiling(rate, v[0], v[1], v[2]))
}
fn gate(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(fx::ready("porta", rate, 120.0, 1.0, &[("apre", v[0]), ("chiude", v[0] - 6.0), ("lascia", v[1]), ("chiude_in", v[2])]))
}
/// Una sala: `room` e `damp` da 0 a 1, `mix` come in `Fx`.
pub(super) fn hall(rate: f32, room: f32, damp: f32, mix: f32) -> fx::Fx {
    let lasts = -1.86 / to_db(room * 0.28 + 0.7);
    fx::ready("riverbero", rate, 120.0, mix, &[("tipo", 1.0), ("grande", 100.0 * exp2(room * 5.0)), ("dura", lasts), ("acuti", 100.0 - 90.0 * damp)])
}
fn reverb(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(hall(rate, v[0] / 100.0, v[1] / 100.0, v[2] / 200.0))
}
/// Un'eco a tempo: sedicesimi, ripetizioni in %, taglio degli acuti, `mix` come in `Fx`.
pub(super) fn echo(rate: f32, bpm: f32, every: f32, back: f32, tone: f32, mix: f32) -> fx::Fx {
    fx::ready("eco", rate, bpm, mix, &[("carattere", 2.0), ("ogni", every), ("torna", back), ("acuti", tone), ("oscilla", 0.0)])
}
fn delay(rate: f32, v: &[f32], bpm: f32) -> Box<dyn Effect> {
    Box::new(echo(rate, bpm, v[0], v[1], v[3], v[2] / 200.0))
}
/// Un movimento libero: moto, velocità, profondità in %, altro.
pub(super) fn sway(rate: f32, kind: f32, hz: f32, deep: f32, mix: f32, more: &[(&str, f32)]) -> fx::Fx {
    fx::ready("movimento", rate, 120.0, mix, &[&[("moto", kind), ("da", 1.0), ("hz", hz), ("profondo", deep)][..], more].concat())
}
fn chorus(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(sway(rate, 0.0, v[0], v[1], v[2] / 100.0, &[]))
}
fn flanger(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(sway(rate, 1.0, v[0], 50.0, v[2] / 100.0, &[("torna", v[1])]))
}
fn phaser(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(sway(rate, 2.0, v[0], 70.0, v[2] / 100.0, &[("torna", v[1])]))
}
fn tremolo(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(sway(rate, 3.0, v[0], v[1], 1.0, &[("largo", 0.0)]))
}
fn autofilter(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(sway(rate, 7.0, v[0], v[2], 1.0, &[("centro", v[1]), ("torna", v[3] * 0.9), ("largo", 0.0)]))
}
/// Saturazione: tipo, spinta in dB, tono da 0 a 100.
pub(super) fn heat(rate: f32, kind: f32, push: f32, tone: f32) -> fx::Fx {
    fx::ready("saturazione", rate, 120.0, 1.0, &[("tipo", kind), ("spinta", push), ("tono", tone * 2.0 - 100.0)])
}
fn drive(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    with(heat(rate, 1.0, v[0] * 0.36, v[1]), v[2])
}
fn fuzz(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    with(heat(rate, 2.0, 12.0 + v[0] * 0.24, v[1]), v[2] - 6.5)
}
fn crusher(_: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(dsp::Crusher::new(v[0], v[1]))
}
/// Testata (pulito, crunch, solista, basso) e le sei manopole da 0 a 100.
pub(super) fn head(rate: f32, model: u8, v: [f32; 6]) -> Box<dyn Effect> {
    let (testa, cassa) = [(0.0, 1.0), (1.0, 1.0), (2.0, 2.0), (4.0, 4.0)][model.min(3) as usize];
    let v = v.map(|v| v / 10.0);
    let f = fx::ready("ampli", rate, 120.0, 1.0, &[("testa", testa), ("cassa", cassa), ("guadagno", v[0]), ("bassi", v[1]), ("medi", v[2]), ("alti", v[3]), ("presenza", v[4]), ("volume", v[5])]);
    with(f, -3.0)
}
fn amp(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    head(rate, v[0] as u8, [v[1], v[2], v[3], v[4], v[5], v[6]])
}
fn pitch(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    let mut p = dsp::PitchShift::new(rate, v[0]);
    p.mix = v[1] / 100.0;
    Box::new(p)
}
fn wah(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    Box::new(Wah { rate, env: 0.0, s: [(0.0, 0.0); 2], v: [v[0], v[1], v[2], v[3]] })
}
fn stereo(rate: f32, v: &[f32], _: f32) -> Box<dyn Effect> {
    with(fx::ready("larghezza", rate, 120.0, 1.0, &[("largo", v[0])]), v[1])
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
        let dt = (h % 71) as i32 - 35;
        let dv = ((h >> 8) % 21) as i32 - 10;
        n.at = (n.at as i32 + dt * v[0] as i32 / 100).max(0) as u32;
        n.vel = (n.vel as i32 + dv * v[1] as i32 / 50).clamp(1, 127) as u8;
    }
    notes
}

// ------------------------------------------------------------ registro

use Build::{Fx, Midi};
use Kind::{Effect as E, Midi as M, Pedal as P};

pub static PLUGINS: [Info; 27] = [
    Info { id: "eq", name: "EQ di canale", kind: E, cat: "EQ", desc: "Taglio dei bassi e quattro bande.", color: 0x64D2FF, build: Fx(eq), params: &[pr("lowcut", "Taglio bassi", 10.0, 400.0, 20.0, "Hz"), pr("low", "Bassi", -18.0, 18.0, 0.0, "dB"), pr("lowmid", "Medio-bassi", -18.0, 18.0, 0.0, "dB"), pr("highmid", "Medio-alti", -18.0, 18.0, 0.0, "dB"), pr("high", "Alti", -18.0, 18.0, 0.0, "dB"), pr("out", "Uscita", -12.0, 12.0, 0.0, "dB")] },
    Info { id: "comp", name: "Compressore", kind: E, cat: "Dinamica", desc: "Uniforma il volume e dà corpo.", color: 0xFFB340, build: Fx(comp), params: &[pr("threshold", "Soglia", -48.0, 0.0, -18.0, "dB"), pr("ratio", "Rapporto", 1.0, 20.0, 4.0, ":1"), pr("attack", "Attacco", 0.5, 100.0, 10.0, "ms"), pr("release", "Rilascio", 20.0, 800.0, 120.0, "ms"), pr("makeup", "Guadagno", 0.0, 24.0, 3.0, "dB")] },
    Info { id: "limiter", name: "Limitatore", kind: E, cat: "Dinamica", desc: "Più forte senza mai distorcere.", color: 0xFF6482, build: Fx(limiter), params: &[pr("gain", "Guadagno", 0.0, 18.0, 0.0, "dB"), pr("ceiling", "Tetto", -6.0, 0.0, -1.0, "dB"), pr("release", "Rilascio", 10.0, 500.0, 80.0, "ms")] },
    Info { id: "gate", name: "Noise gate", kind: E, cat: "Dinamica", desc: "Zittisce il fruscio fra le note.", color: 0x8E8E93, build: Fx(gate), params: &[pr("threshold", "Soglia", -80.0, -10.0, -50.0, "dB"), pr("range", "Riduzione", -80.0, 0.0, -40.0, "dB"), pr("release", "Rilascio", 10.0, 500.0, 100.0, "ms")] },
    Info { id: "transitori", name: "Transitori", kind: E, cat: "Dinamica", desc: "Più colpo o più coda, a qualunque volume.", color: 0xFF9F0A, build: Fx(transients), params: &TRANSIENTS },
    Info { id: "intonazione", name: "Intonazione", kind: E, cat: "Voce", desc: "Ogni nota al suo posto, senza cambiare chi canta.", color: 0xFF375F, build: Fx(tuning), params: &TUNING },
    Info { id: "sibilanti", name: "Sibilanti", kind: E, cat: "Voce", desc: "Abbassa le esse che pungono.", color: 0x66D4CF, build: Fx(esses), params: &ESSES },
    Info { id: "pulizia", name: "Pulizia", kind: E, cat: "Voce", desc: "Via fruscio, ronzio, stanza, colpetti e vento.", color: 0x8E8E93, build: Fx(cleaning), params: &CLEANING },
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
    if let Some(pick) = find(id).and_then(|f| f.params.get(p)).map(|p| p.pick).filter(|p| !p.is_empty()) {
        return pick.get(i).copied();
    }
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

fn by_id(id: &str) -> Option<&'static Info> {
    PLUGINS.iter().find(|p| p.id == id)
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
        // Prima l'identificatore esatto, poi quello di sistema, infine il nome scritto da una persona.
        if let Some(i) = by_id(id).or_else(|| fx::find(id).is_none().then(|| find(id)).flatten()) {
            return Some(Slot { id: i.id.into(), on: true, vals: i.defaults() });
        }
        // Un effetto di sistema: i suoi valori in fila, poi «Quanto effetto».
        let i = fx::find(id)?;
        Some(Slot { id: i.id.into(), on: true, vals: (0..i.len()).map(|k| i.param(k).def).chain([i.mix * 100.0]).collect() })
    }
    /// Un effetto già montato, detto coi comandi di sistema; `None` se non è uno di quelli o alza il volume.
    pub fn di(e: &dyn Effect) -> Option<Slot> {
        let k = e.knobs()?;
        fx::find(k.id)?;
        ((k.mix[1] - 1.0).abs() < 0.01).then(|| Slot { id: k.id.into(), on: true, vals: k.values.iter().copied().chain([k.mix[0] * 100.0]).collect() })
    }
    /// L'effetto di sistema che è, se i suoi valori sono quelli di sistema.
    pub fn sys(&self) -> Option<&'static fx::Info> {
        fx::find(&self.id)
    }
    pub fn name(&self) -> &'static str {
        self.sys().map(|i| i.name).or_else(|| self.info().map(|i| i.name)).unwrap_or("Effetto")
    }
    /// Il nome e i limiti del valore `i`; l'ultimo di un effetto di sistema è «Quanto effetto».
    pub fn param(&self, i: usize) -> Option<&'static Param> {
        const MIX: Param = pr("mix", "Quanto effetto", 0.0, 100.0, 100.0, "%");
        match (self.info(), self.sys()) {
            (Some(f), _) => f.params.get(i),
            (None, Some(f)) if i < f.len() => Some(f.param(i)),
            (None, Some(f)) => (i == f.len()).then_some(&MIX),
            _ => None,
        }
    }
    /// Il posto di un valore dato il nome (`soglia`, `2.soglia`, `mix`).
    pub fn index(&self, id: &str) -> Option<usize> {
        match (self.info(), self.sys()) {
            (Some(f), _) => f.params.iter().position(|p| p.id == id),
            (None, Some(f)) => f.index(id).or_else(|| (id == "mix").then_some(f.len())),
            _ => None,
        }
    }
    pub fn info(&self) -> Option<&'static Info> {
        by_id(&self.id)
    }
    /// Valore del parametro `i` portato nel suo intervallo.
    pub fn set(&mut self, i: usize, v: f32) {
        if let (Some(p), Some(x)) = (self.param(i), self.vals.get_mut(i)) {
            *x = v.clamp(p.min, p.max);
        }
    }
    /// `id on|off k=v ...` (valori con nome: si leggono anche fuori ordine). Di un effetto di sistema si
    /// scrivono solo quelli diversi da com'è nuovo.
    pub fn to_text(&self) -> String {
        let mut s = format!("{} {}", self.id, if self.on { "on" } else { "off" });
        let sys = self.info().is_none().then(|| Slot::new(&self.id)).flatten();
        for (i, v) in self.vals.iter().enumerate() {
            let Some(p) = self.param(i) else { break };
            if sys.as_ref().is_some_and(|d| d.vals[i] == *v) {
                continue;
            }
            let banda = self.sys().filter(|f| self.info().is_none() && i >= f.params.len() && i < f.len()).map(|f| (i - f.params.len()) / f.each.len());
            match banda {
                Some(k) => s += &format!(" {k}.{}={}", p.id, fmt(*v)),
                None => s += &format!(" {}={}", p.id, fmt(*v)),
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
                    if let (Some(i), Ok(v)) = (slot.index(k), v.parse::<f32>()) {
                        slot.set(i, v);
                    }
                }
            }
        }
        Some(slot)
    }
    /// L'effetto pronto da mettere nel canale (`None` per MIDI, strumenti o spento).
    pub fn effect(&self, rate: f32, bpm: f32) -> Option<Box<dyn Effect>> {
        match self.info() {
            Some(Info { build: Fx(f), .. }) if self.on => Some(f(rate, &self.vals, bpm)),
            None if self.on => self.sys().map(|i| own(i.id, rate, &self.vals, bpm)),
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
    if v == (v as i32) as f32 { format!("{}", v as i32) } else { format!("{v}") }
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
        let c = Ctx { bar: 4 * TPQ, key: 0, minor: false };
        let chord = vec![Note::new(0, 3840, 60, 100), Note::new(0, 3840, 64, 100), Note::new(0, 3840, 67, 100)];
        let up = arp(&[0.0, 2.0, 1.0, 80.0], &c, chord.clone());
        assert_eq!(up.len(), 16);
        assert_eq!(up.iter().take(4).map(|n| n.key).collect::<Vec<_>>(), [60, 64, 67, 60]);
        let two = arp(&[2.0, 1.0, 2.0, 50.0], &c, chord.clone());
        assert_eq!(two.iter().map(|n| n.key).max(), Some(79));
        let q = scale(&[0.0], &c, vec![Note::new(0, 240, 61, 90), Note::new(240, 240, 66, 90)]);
        assert_eq!(q.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 65]);
        let ch = chordify(&[2.0, 0.0], &c, vec![Note::new(0, 960, 62, 90)]);
        assert_eq!(ch.iter().map(|n| n.key).collect::<Vec<_>>(), [62, 65, 69], "Re minore in Do");
        let h = humanize(&[100.0, 100.0], &c, chord.clone());
        assert!(h.iter().zip(&chord).any(|(a, b)| a.at != b.at || a.vel != b.vel));
    }
}
