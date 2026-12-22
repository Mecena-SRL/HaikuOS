//! I 128 suoni General MIDI e cinque batterie, calcolati da noi: niente campioni registrati, solo gli
//! strumenti di `prisma` (corde, fiati, ottoni, archi, coro, sintetizzatori, corpi che risuonano),
//! suonati una volta su pochi tasti e tenuti a 16 bit per `synth`. Qui, e solo qui, c'è la virgola mobile:
//! fuori dal giro, su un core libero, una zona per volta (`bake`).

use alloc::{boxed::Box, vec, vec::Vec};

use prisma::audio::math::{exp2, midi_hz, sqrt, tanh, Rng};
use prisma::audio::phys::{self, Guitar, KitKind, Wind};
use prisma::audio::synth::{self, Adsr, Analog, Mode, Voice, Wave, DRAWBARS};

use crate::synth::{Zone, DRUMS};

/// Frequenza dei campioni: 16 kHz di banda bastano, e pesano un terzo meno.
const FS: u32 = 32_000;
const RATE: f32 = FS as f32;

/// Chi fa il suono.
#[derive(Clone, Copy)]
enum Make {
    /// Con l'intensità del martelletto.
    Piano(f32),
    EPiano,
    /// Corpo che risuona: rapporti, livelli, decadimenti (s, al Do centrale), e quanto colpo si sente.
    Modes(&'static [(f32, f32, f32)], f32),
    Organ([u8; 9]),
    Synth(fn() -> Analog),
    String(fn() -> Guitar),
    Wind(Wind),
    Brass(u8),
    Bowed(u8),
    Choir(u8),
    Ensemble,
    /// Un pezzo di batteria intonato sui tasti; `true`: all'incontrario.
    Drum(u8, bool),
}

/// Un suono: chi lo fa, i tasti dove rende, quanto dura il campione. I suoni tenuti girano in tondo
/// (`hold`) e si spengono in `off` secondi; gli altri si spengono da sé.
#[derive(Clone, Copy)]
struct Tone {
    make: Make,
    keys: (u8, u8),
    secs: f32,
    hold: bool,
    off: f32,
    /// Saturazione (0 niente) e seconda copia scordata di tanti centesimi.
    drive: f32,
    fat: f32,
}

const fn hit(make: Make, lo: u8, hi: u8, secs: f32) -> Tone {
    Tone { make, keys: (lo, hi), secs, hold: false, off: 0.25, drive: 0.0, fat: 0.0 }
}

const fn held(make: Make, lo: u8, hi: u8, off: f32) -> Tone {
    Tone { make, keys: (lo, hi), secs: 1.4, hold: true, off, drive: 0.0, fat: 0.0 }
}

/// Un sintetizzatore tenuto, dal suono di partenza.
const fn syn(a: fn() -> Analog) -> Tone {
    held(Make::Synth(a), 36, 92, 0.2)
}

/// Tappeti: attacco lento, giro lungo.
const fn pad(a: fn() -> Analog) -> Tone {
    Tone { secs: 3.0, off: 1.0, ..held(Make::Synth(a), 36, 84, 1.0) }
}

impl Tone {
    const fn drive(self, drive: f32) -> Tone {
        Tone { drive, ..self }
    }
    const fn fat(self, fat: f32) -> Tone {
        Tone { fat, ..self }
    }
    const fn off(self, off: f32) -> Tone {
        Tone { off, ..self }
    }
}

const BELL: &[(f32, f32, f32)] = &[(1.0, 1.0, 3.0), (2.756, 0.35, 1.5), (5.404, 0.2, 0.7), (8.93, 0.08, 0.35)];
/// Un inviluppo che si spegne da sé.
const fn once(d: f32) -> Adsr {
    Adsr { a: 0.002, d, s: 0.0, r: 0.2 }
}

/// Suoni fatti di solo rumore, o quasi (effetti).
fn wind(mode: Mode, cutoff: f32, reso: f32, amp: Adsr) -> Analog {
    Analog { osc: [(Wave::Noise, 0.0, 1.0), (Wave::Noise, 0.0, 0.0)], mode, cutoff, reso, env_amt: 0.0, keytrack: 0.3, amp, lfo_pitch: 0.0, ..Analog::lead() }
}

/// Ance: un impulso stretto in un passa-banda che fa da canna.
fn reed(pw: f32, cutoff: f32) -> Analog {
    Analog { osc: [(Wave::Square, 0.0, 0.8), (Wave::Saw, 0.0, 0.25)], pw, noise: 0.01, cutoff, reso: 0.12, env_amt: 0.8, keytrack: 0.35, amp: Adsr { a: 0.03, d: 0.2, s: 0.9, r: 0.08 }, lfo_pitch: 0.12, ..Analog::lead() }
}

#[rustfmt::skip]
static TONES: [Tone; 128] = {
    use Make::*;
    use Wave::*;
    const ORCH: f32 = 0.15;
    [
    // Pianoforti
    hit(Piano(0.8), 24, 104, 4.0),
    hit(Piano(1.0), 24, 104, 4.0),
    hit(Piano(0.9), 24, 104, 4.0).drive(1.2),
    hit(Piano(0.85), 24, 104, 4.0).fat(18.0),
    hit(EPiano, 28, 100, 3.0),
    hit(EPiano, 28, 100, 3.0).fat(9.0),
    hit(String(|| Guitar { pick: 0.08, bright: 1.0, decay: 4.0, damp: 0.08, stiff: 0.05, mute: 0.08, ..Guitar::acoustic() }), 29, 89, 2.5).off(0.1),
    hit(String(|| Guitar { pick: 0.05, bright: 0.9, decay: 2.5, damp: 0.15, mute: 0.05, ..Guitar::electric() }), 36, 88, 2.0).drive(1.5).off(0.08),
    // Percussioni intonate
    hit(Modes(&[(1.0, 1.0, 2.0), (4.0, 0.12, 0.5), (10.0, 0.04, 0.12)], 0.1), 60, 108, 1.6).off(0.6),
    hit(Modes(BELL, 0.05), 72, 108, 2.0).off(1.0),
    hit(Modes(&[(1.0, 1.0, 1.8), (2.0, 0.1, 0.8), (5.4, 0.25, 0.5), (8.9, 0.1, 0.2)], 0.05), 60, 96, 1.6).off(1.0),
    hit(Modes(&[(1.0, 1.0, 4.0), (4.0, 0.2, 1.2), (10.6, 0.06, 0.25)], 0.08), 53, 89, 3.0).off(0.6),
    hit(Modes(&[(1.0, 1.0, 0.9), (3.93, 0.3, 0.2), (9.2, 0.1, 0.06)], 0.35), 45, 96, 1.0).off(0.6),
    hit(Modes(&[(1.0, 1.0, 0.6), (3.0, 0.35, 0.2), (6.1, 0.15, 0.08)], 0.4), 60, 108, 0.8).off(0.6),
    hit(Modes(&[(0.5, 0.2, 5.0), (1.0, 1.0, 4.0), (1.505, 0.5, 3.0), (2.07, 0.4, 2.0), (2.7, 0.3, 1.4), (3.41, 0.2, 0.9)], 0.15), 60, 84, 4.0).off(1.5),
    hit(String(|| Guitar { pick: 0.12, bright: 0.95, decay: 5.0, damp: 0.1, mute: 1.0, ..Guitar::acoustic() }), 48, 88, 2.5).fat(6.0).off(1.0),
    // Organi
    held(Organ(DRAWBARS[0].1), 36, 96, 0.06),
    held(Organ([8, 8, 6, 0, 0, 0, 0, 0, 0]), 36, 96, 0.06),
    held(Organ(DRAWBARS[1].1), 36, 96, 0.06).drive(2.0),
    held(Organ([6, 0, 8, 8, 5, 7, 0, 0, 6]), 24, 96, 0.4).fat(4.0),
    held(Organ([0, 0, 8, 6, 5, 4, 3, 2, 1]), 36, 96, 0.1).drive(1.5),
    held(Synth(|| reed(0.3, 2200.0)), 53, 89, 0.1).fat(14.0),
    held(Synth(|| reed(0.4, 1800.0)), 60, 96, 0.1),
    held(Synth(|| Analog { sub: 0.3, ..reed(0.35, 1600.0) }), 41, 89, 0.1).fat(5.0),
    // Chitarre
    hit(String(Guitar::nylon), 40, 84, 3.0).off(0.15),
    hit(String(Guitar::acoustic), 40, 84, 3.0).off(0.15),
    hit(String(|| Guitar { bright: 0.45, damp: 0.35, ..Guitar::electric() }), 40, 86, 3.0).off(0.12),
    hit(String(Guitar::electric), 40, 86, 3.0).off(0.12),
    hit(String(|| Guitar { bright: 0.6, decay: 0.45, damp: 0.4, ..Guitar::electric() }), 40, 86, 0.8).off(0.08),
    hit(String(|| Guitar { decay: 12.0, ..Guitar::electric() }), 40, 86, 3.5).drive(5.0).off(0.12),
    hit(String(|| Guitar { decay: 16.0, bright: 1.0, ..Guitar::electric() }), 40, 86, 3.5).drive(16.0).off(0.12),
    hit(Modes(&[(1.0, 1.0, 3.0), (2.0, 0.3, 1.5), (3.0, 0.1, 0.8)], 0.02), 52, 98, 2.5).off(0.3),
    // Bassi
    hit(String(|| Guitar { bright: 0.35, decay: 2.8, damp: 0.5, ..Guitar::bass() }), 28, 60, 2.0).off(0.1),
    hit(String(Guitar::bass), 28, 60, 3.0).off(0.08),
    hit(String(Guitar::picked_bass), 28, 60, 3.0).off(0.08),
    hit(String(|| Guitar { bright: 0.25, damp: 0.55, decay: 10.0, stiff: 0.05, ..Guitar::bass() }), 28, 60, 3.0).fat(5.0).off(0.1),
    hit(String(Guitar::slap), 28, 60, 2.5).off(0.08),
    hit(String(|| Guitar { pick: 0.04, damp: 0.1, ..Guitar::slap() }), 28, 60, 2.5).off(0.08),
    held(Synth(Analog::bass), 24, 60, 0.08),
    held(Synth(|| Analog { osc: [(Square, 0.0, 0.6), (Square, -12.0, 0.4)], cutoff: 260.0, reso: 0.45, ..Analog::bass() }), 24, 60, 0.08),
    // Archi
    held(Bowed(1), 55, 100, ORCH),
    held(Bowed(1), 48, 88, ORCH),
    held(Bowed(1), 36, 76, ORCH),
    held(Bowed(2), 28, 60, ORCH),
    held(Bowed(4), 28, 96, ORCH).fat(8.0),
    hit(String(Guitar::pizzicato), 28, 96, 1.0),
    hit(String(Guitar::harp), 24, 102, 3.0).off(1.2),
    hit(Modes(&[(1.0, 1.0, 1.6), (1.5, 0.6, 1.1), (1.98, 0.35, 0.8), (2.44, 0.2, 0.5)], 0.6), 36, 57, 2.0).off(1.0),
    // Insiemi
    held(Bowed(3), 28, 96, 0.3),
    held(Bowed(4), 28, 96, 0.5).fat(6.0),
    held(Ensemble, 28, 96, 0.5),
    pad(|| Analog { osc: [(Saw, -0.06, 0.5), (Saw, 0.06, 0.5)], cutoff: 1500.0, ..Analog::pad() }).off(0.6),
    held(Choir(0), 48, 84, 0.3),
    held(Choir(1), 48, 84, 0.3),
    held(Synth(|| Analog { mode: Mode::Band, cutoff: 900.0, reso: 0.1, env_amt: 0.4, ..Analog::lead() }), 48, 84, 0.2),
    hit(Synth(|| Analog { sub: 0.4, noise: 0.15, cutoff: 1800.0, amp: once(0.6), ..Analog::brass() }), 36, 72, 0.8).fat(12.0),
    // Ottoni
    held(Brass(0), 54, 86, 0.1),
    held(Brass(1), 40, 72, 0.1),
    held(Brass(2), 28, 58, 0.12),
    held(Synth(|| Analog { mode: Mode::Band, cutoff: 1700.0, reso: 0.15, env_amt: 0.6, ..Analog::brass() }), 54, 86, 0.1),
    held(Brass(2), 41, 77, 0.15),
    held(Brass(0), 36, 84, 0.12).fat(10.0),
    held(Synth(Analog::brass), 36, 84, 0.2),
    held(Synth(|| Analog { cutoff: 320.0, env_amt: 2.0, ..Analog::brass() }), 36, 84, 0.3).fat(7.0),
    // Ance
    held(Brass(3), 56, 88, 0.1),
    held(Brass(3), 49, 80, 0.1),
    held(Brass(3), 42, 76, 0.1),
    held(Brass(3), 36, 68, 0.1),
    held(Synth(|| reed(0.12, 1500.0)), 58, 91, 0.08),
    held(Synth(|| reed(0.16, 1000.0)), 52, 81, 0.08),
    held(Synth(|| reed(0.2, 600.0)), 34, 72, 0.08),
    held(Wind(phys::Wind::Clarinet), 50, 91, 0.08),
    // Flauti
    held(Wind(phys::Wind::Flute), 74, 104, 0.08),
    held(Wind(phys::Wind::Flute), 60, 96, 0.1),
    held(Synth(|| Analog { osc: [(Triangle, 0.0, 0.8), (Sine, 12.0, 0.1)], noise: 0.03, cutoff: 2500.0, reso: 0.0, lfo_pitch: 0.08, ..Analog::lead() }), 60, 96, 0.08),
    held(Synth(|| Analog { osc: [(Sine, 0.0, 0.9), (Triangle, 0.0, 0.2)], noise: 0.12, cutoff: 1800.0, reso: 0.05, lfo_pitch: 0.1, ..Analog::lead() }), 60, 96, 0.12),
    held(Synth(|| Analog { osc: [(Sine, 0.0, 1.0), (Sine, 0.0, 0.0)], noise: 0.2, cutoff: 1200.0, reso: 0.1, lfo_pitch: 0.03, ..Analog::lead() }), 60, 96, 0.12),
    held(Synth(|| Analog { osc: [(Triangle, 0.0, 0.8), (Sine, 0.0, 0.2)], noise: 0.15, cutoff: 2200.0, lfo_pitch: 0.35, ..Analog::lead() }), 55, 84, 0.12),
    held(Synth(|| Analog { osc: [(Sine, 0.0, 1.0), (Sine, 0.0, 0.0)], noise: 0.02, cutoff: 6000.0, reso: 0.0, lfo_pitch: 0.2, ..Analog::lead() }), 60, 96, 0.1),
    held(Synth(|| Analog { osc: [(Sine, 0.0, 0.9), (Sine, 19.0, 0.06)], noise: 0.03, cutoff: 3000.0, reso: 0.0, lfo_pitch: 0.1, ..Analog::lead() }), 60, 84, 0.1),
    // Solisti sintetici
    syn(|| Analog { osc: [(Square, 0.0, 0.8), (Square, 0.05, 0.2)], cutoff: 3000.0, reso: 0.1, env_amt: 0.5, ..Analog::lead() }),
    syn(|| Analog { cutoff: 3500.0, reso: 0.1, env_amt: 0.8, ..Analog::lead() }),
    syn(|| Analog { osc: [(Triangle, 0.0, 0.9), (Sine, 12.0, 0.15)], noise: 0.06, cutoff: 3000.0, reso: 0.0, ..Analog::lead() }),
    syn(|| Analog { osc: [(Square, 0.0, 0.5), (Saw, 12.0, 0.3)], cutoff: 700.0, env_amt: 3.0, ..Analog::lead() }),
    syn(|| Analog { cutoff: 2500.0, reso: 0.5, ..Analog::lead() }).drive(5.0),
    syn(|| Analog { mode: Mode::Band, cutoff: 1100.0, reso: 0.2, env_amt: 0.5, ..Analog::lead() }),
    syn(|| Analog { osc: [(Saw, 0.0, 0.5), (Saw, 7.0, 0.5)], cutoff: 2500.0, reso: 0.1, env_amt: 0.8, ..Analog::lead() }),
    syn(|| Analog { osc: [(Saw, 0.0, 0.5), (Square, -12.0, 0.5)], sub: 0.2, ..Analog::lead() }),
    // Tappeti
    pad(|| Analog { osc: [(Saw, 0.0, 0.4), (Sine, 12.0, 0.4)], amp: Adsr { a: 0.05, d: 1.5, s: 0.6, r: 1.0 }, ..Analog::pad() }),
    pad(Analog::pad),
    pad(|| Analog { osc: [(Saw, -0.1, 0.5), (Saw, 0.1, 0.5)], cutoff: 1800.0, amp: Adsr { a: 0.05, d: 1.0, s: 0.8, r: 0.6 }, ..Analog::pad() }),
    pad(|| Analog { osc: [(Saw, -0.1, 0.5), (Saw, 0.1, 0.5)], mode: Mode::Band, cutoff: 800.0, ..Analog::pad() }),
    pad(|| Analog { osc: [(Triangle, 0.0, 0.7), (Saw, 0.05, 0.3)], cutoff: 1300.0, reso: 0.3, ..Analog::pad() }),
    pad(|| Analog { osc: [(Square, 0.0, 0.5), (Square, 7.02, 0.4)], pw: 0.2, cutoff: 1500.0, reso: 0.4, ..Analog::pad() }),
    pad(|| Analog { osc: [(Triangle, 0.05, 0.6), (Sine, 19.0, 0.2)], cutoff: 1200.0, ..Analog::pad() }).fat(8.0),
    pad(|| Analog { cutoff: 600.0, reso: 0.45, lfo_cut: 1.5, ..Analog::pad() }),
    // Effetti sintetici
    hit(Synth(|| Analog { osc: [(Sine, 0.0, 0.6), (Triangle, 12.0, 0.4)], cutoff: 3000.0, amp: once(1.2), ..Analog::pluck() }), 48, 96, 1.4).fat(10.0).off(1.0),
    pad(|| Analog { osc: [(Saw, 0.0, 0.5), (Saw, 7.0, 0.4)], cutoff: 1100.0, ..Analog::pad() }),
    hit(Modes(&[(1.0, 1.0, 2.5), (3.01, 0.5, 1.6), (6.7, 0.25, 0.8)], 0.0), 60, 96, 2.2).off(1.2),
    hit(String(|| Guitar { mute: 1.5, ..Guitar::nylon() }), 40, 84, 3.0).fat(9.0).off(1.2),
    pad(|| Analog { osc: [(Saw, 0.0, 0.4), (Square, 12.0, 0.4)], cutoff: 3500.0, amp: Adsr { a: 0.02, d: 1.5, s: 0.6, r: 1.0 }, ..Analog::pad() }),
    pad(|| Analog { osc: [(Square, 0.0, 0.5), (Sine, 6.0, 0.4)], noise: 0.05, cutoff: 700.0, reso: 0.5, lfo_hz: 0.5, lfo_cut: 1.2, ..Analog::pad() }),
    hit(Synth(|| Analog { osc: [(Triangle, 0.0, 0.6), (Triangle, 0.1, 0.4)], amp: once(1.5), ..Analog::pluck() }), 48, 96, 1.8).off(1.0),
    pad(|| Analog { osc: [(Saw, 0.0, 0.5), (Saw, 0.2, 0.4)], cutoff: 900.0, reso: 0.6, lfo_hz: 5.0, lfo_cut: 0.8, ..Analog::pad() }),
    // Dal mondo
    hit(String(|| Guitar { pick: 0.05, bright: 1.0, decay: 7.0, damp: 0.06, stiff: 0.35, ..Guitar::acoustic() }), 48, 77, 3.0).fat(7.0).off(0.4),
    hit(String(|| Guitar { pick: 0.07, bright: 1.0, decay: 1.4, damp: 0.16, ..Guitar::acoustic() }), 48, 84, 1.2),
    hit(String(|| Guitar { pick: 0.06, bright: 0.9, decay: 1.0, damp: 0.25, ..Guitar::acoustic() }), 50, 79, 1.0),
    hit(String(|| Guitar { pick: 0.1, bright: 0.85, decay: 4.0, damp: 0.15, mute: 0.6, ..Guitar::acoustic() }), 55, 84, 2.5).off(0.6),
    hit(Modes(&[(1.0, 1.0, 1.3), (5.4, 0.15, 0.2), (8.8, 0.06, 0.1)], 0.2), 48, 79, 1.2).off(0.6),
    held(Synth(|| Analog { sub: 0.35, ..reed(0.12, 1400.0) }), 36, 77, 0.08).fat(4.0),
    held(Bowed(1), 55, 96, ORCH),
    held(Synth(|| reed(0.1, 1900.0)), 60, 91, 0.08),
    // Percussive
    hit(Modes(&[(1.0, 1.0, 1.4), (2.0, 0.5, 1.0), (3.0, 0.4, 0.8), (4.2, 0.3, 0.6), (5.4, 0.2, 0.4)], 0.0), 72, 96, 1.4).off(1.0),
    hit(Modes(&[(1.0, 1.0, 0.5), (1.52, 0.6, 0.4), (2.9, 0.3, 0.2), (4.6, 0.15, 0.1)], 0.1), 60, 84, 0.6).off(0.5),
    hit(Modes(&[(1.0, 1.0, 1.2), (2.0, 0.6, 0.8), (3.0, 0.25, 0.4), (4.1, 0.12, 0.25)], 0.1), 52, 88, 1.2).off(0.5),
    hit(Modes(&[(1.0, 1.0, 0.09), (2.6, 0.4, 0.05), (4.1, 0.15, 0.03)], 0.5), 48, 84, 0.25),
    hit(Drum(41, false), 36, 72, 1.0).drive(1.5),
    hit(Drum(45, false), 36, 72, 0.9),
    hit(Synth(|| Analog { osc: [(Sine, 0.0, 1.0), (Noise, 0.0, 0.15)], cutoff: 2500.0, amp: once(0.35), ..Analog::pluck() }), 36, 72, 0.5),
    hit(Drum(49, true), 36, 72, 2.0),
    // Rumori
    hit(Synth(|| wind(Mode::Band, 3000.0, 0.2, once(0.12))), 48, 72, 0.2),
    hit(Synth(|| wind(Mode::Band, 1500.0, 0.05, Adsr { a: 0.05, d: 0.35, s: 0.0, r: 0.2 })), 48, 72, 0.5),
    pad(|| Analog { lfo_hz: 0.33, lfo_cut: 1.0, lfo_amp: 0.6, ..wind(Mode::Low12, 700.0, 0.0, Adsr { a: 0.8, d: 1.0, s: 0.9, r: 1.5 }) }),
    held(Synth(|| Analog { osc: [(Sine, 24.0, 1.0), (Sine, 24.0, 0.0)], cutoff: 9000.0, reso: 0.0, lfo_hz: 7.0, lfo_pitch: 3.0, lfo_amp: 0.9, ..Analog::lead() }), 48, 72, 0.1),
    held(Synth(|| Analog { osc: [(Square, 12.0, 0.6), (Square, 16.0, 0.4)], cutoff: 4000.0, lfo_hz: 20.0, lfo_amp: 1.0, lfo_pitch: 0.0, ..Analog::lead() }), 48, 72, 0.05),
    held(Synth(|| Analog { sub: 0.4, lfo_hz: 11.0, lfo_amp: 1.0, ..wind(Mode::Low12, 500.0, 0.1, Adsr { a: 0.2, d: 0.5, s: 1.0, r: 0.5 }) }), 48, 72, 0.5),
    pad(|| Analog { lfo_hz: 13.0, lfo_amp: 0.35, ..wind(Mode::Band, 1800.0, 0.02, Adsr { a: 0.3, d: 0.5, s: 0.9, r: 0.6 }) }),
    hit(Synth(|| Analog { env_amt: 4.0, ..wind(Mode::Low12, 500.0, 0.0, once(0.9)) }), 48, 72, 1.0).drive(4.0),
    ]
};

/// Le percussioni General MIDI: tasto, chi lo fa, quanto dura, chi zittisce chi.
enum Tap {
    /// Pezzo della batteria, con quanti semitoni più in alto, e le variazioni a giro.
    Kit(u8, i8, u8),
    /// Un corpo: frequenza, modi, colpo.
    Body(f32, &'static [(f32, f32, f32)], f32),
    /// Rumore: banda, risonanza, attacco, coda, quante volte e ogni quanti secondi.
    Hiss(f32, f32, f32, f32, u8, f32),
}

#[rustfmt::skip]
static TAPS: [(u8, Tap, f32, u8); 47] = {
    use Tap::*;
    const COW: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.4), (1.5, 0.7, 0.3), (2.62, 0.3, 0.15)];
    const WOOD: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.09), (2.6, 0.4, 0.05)];
    const TRI: &[(f32, f32, f32)] = &[(1.0, 0.6, 1.0), (1.63, 0.8, 0.9), (2.4, 0.6, 0.7), (3.3, 0.4, 0.5)];
    [
    (36, Kit(36, 0, 2), 0.9, 0), (38, Kit(38, 0, 2), 0.55, 0), (42, Kit(42, 0, 2), 0.22, 1), (46, Kit(46, 0, 1), 1.1, 1),
    (49, Kit(49, 0, 1), 2.2, 0), (51, Kit(51, 0, 1), 2.4, 0), (45, Kit(45, 0, 1), 0.9, 0), (48, Kit(48, 0, 1), 0.8, 0),
    (41, Kit(41, 0, 1), 1.0, 0), (35, Kit(36, -1, 1), 0.9, 0), (37, Kit(37, 0, 1), 0.2, 0), (39, Kit(39, 0, 2), 0.45, 0),
    (40, Kit(40, 0, 1), 0.55, 0), (43, Kit(43, 0, 1), 1.0, 0), (44, Kit(44, 0, 1), 0.16, 1), (47, Kit(47, 0, 1), 0.9, 0),
    (50, Kit(50, 0, 1), 0.8, 0), (52, Kit(49, -5, 1), 2.0, 0), (53, Kit(53, 0, 1), 2.0, 0), (54, Hiss(8000.0, 2.0, 0.001, 0.12, 2, 0.03), 0.25, 0),
    (55, Kit(49, 6, 1), 1.2, 0), (56, Kit(56, 0, 1), 0.4, 0), (57, Kit(49, 2, 1), 2.0, 0), (58, Hiss(2600.0, 6.0, 0.001, 0.03, 14, 0.035), 0.6, 0),
    (59, Kit(51, 2, 1), 2.0, 0), (60, Kit(50, 9, 1), 0.4, 0), (61, Kit(50, 4, 1), 0.45, 0), (62, Kit(50, 3, 1), 0.2, 0),
    (63, Kit(50, 2, 1), 0.6, 0), (64, Kit(48, 0, 1), 0.7, 0), (65, Kit(50, 7, 1), 0.6, 0), (66, Kit(50, 1, 1), 0.7, 0),
    (67, Body(910.0, COW, 0.1), 0.5, 0), (68, Body(680.0, COW, 0.1), 0.5, 0), (69, Hiss(6500.0, 1.0, 0.03, 0.06, 1, 0.0), 0.15, 0), (70, Hiss(7500.0, 1.5, 0.01, 0.04, 1, 0.0), 0.1, 0),
    (71, Body(2350.0, &[(1.0, 1.0, 0.3), (1.02, 0.6, 0.3)], 0.6), 0.25, 2), (72, Body(2250.0, &[(1.0, 1.0, 1.5), (1.02, 0.6, 1.5)], 0.6), 0.8, 2), (73, Hiss(3500.0, 3.0, 0.002, 0.012, 8, 0.012), 0.15, 3), (74, Hiss(3000.0, 3.0, 0.002, 0.015, 22, 0.018), 0.5, 3),
    (75, Body(2500.0, WOOD, 0.1), 0.2, 0), (76, Body(1250.0, WOOD, 0.3), 0.2, 0), (77, Body(850.0, WOOD, 0.3), 0.2, 0), (78, Body(520.0, &[(1.0, 1.0, 0.25), (2.0, 0.4, 0.15)], 0.2), 0.25, 4),
    (79, Body(330.0, &[(1.0, 1.0, 0.5), (2.0, 0.4, 0.3)], 0.2), 0.4, 4), (80, Body(2600.0, TRI, 0.0), 0.15, 5), (81, Body(2600.0, TRI, 0.0), 1.4, 5),
    ]
};

/// Ogni percussione con le sue variazioni.
fn taps() -> impl Iterator<Item = (&'static (u8, Tap, f32, u8), u8)> {
    TAPS.iter().flat_map(|t| (0..if let Tap::Kit(_, _, n) = t.1 { n } else { 1 }).map(move |v| (t, v)))
}

/// Il suono da preparare per `key`: le varianti di batteria che si somigliano sono una sola.
pub fn base(key: u16) -> u16 {
    if key & DRUMS == 0 {
        return key & 127;
    }
    DRUMS | match key & 127 {
        24 => 24,
        25 => 25,
        26..=31 => 26,
        32..=47 => 40,
        _ => 0,
    }
}

/// Quante zone ha un suono (`base`).
pub fn count(key: u16) -> usize {
    if key & DRUMS != 0 { taps().count() } else { roots(TONES[key as usize & 127].keys) as usize }
}

/// Un tasto campionato ogni otto semitoni.
const GAP: u8 = 8;

fn roots((lo, hi): (u8, u8)) -> u8 {
    (hi - lo) / GAP + 1
}

/// Calcola la zona `n` di un suono: da pochi millisecondi a qualche decimo di secondo. Le prime sono le
/// più usate (il centro della tastiera, cassa e rullante).
pub fn bake(key: u16, n: usize) -> Zone {
    if key & DRUMS != 0 { tap(key, n) } else { tone(&TONES[key as usize & 127], n as u8) }
}

fn tone(t: &Tone, n: u8) -> Zone {
    let ((lo, hi), all) = (t.keys, roots(t.keys));
    let mut near: Vec<u8> = (0..all).collect();
    near.sort_by_key(|k| (k * 2 + 1).abs_diff(all));
    let k = near[n as usize];
    let root = lo + (hi - lo) % GAP / 2 + k * GAP;
    let mut x = play(t, root);
    if t.fat > 0.0 {
        fatten(&mut x, exp2(t.fat / 1200.0));
    }
    let mut z = finish(x, t.drive, root, t.hold);
    z.keys = (if k == 0 { 0 } else { root - GAP / 2 }, if k + 1 == all { 127 } else { root + GAP / 2 - 1 });
    z.env.r = (t.off * 1e6) as u32;
    z
}

/// Suona una nota forte sul tasto `root`.
fn play(t: &Tone, root: u8) -> Vec<f32> {
    let len = t.secs * if t.hold { 1.0 } else { exp2((60.0 - root as f32) / 48.0).clamp(0.4, 1.0) };
    let mut v: Box<dyn Voice> = match t.make {
        Make::Piano(v) => {
            let mut x = phys::piano_note(RATE, root, v, root as u32);
            x.truncate((len * RATE) as usize);
            return x;
        }
        Make::Modes(m, knock) => {
            // Più acuto è il tasto, prima si spegne.
            let k = exp2((60.0 - root as f32) / 24.0);
            let m: Vec<_> = m.iter().map(|&(r, a, d)| (r, a, d * k)).collect();
            let mut x = phys::modes(RATE, midi_hz(root as f32), &m, len);
            knocked(&mut x, midi_hz(root as f32) * 3.0, knock);
            return x;
        }
        Make::Drum(piece, back) => {
            // Il tamburo è uno: qui cambia solo la velocità a cui si rilegge.
            let mut x = phys::drum_hit(KitKind::Studio, piece, 0.9, 1, RATE * exp2((60.0 - root as f32) / 12.0), t.secs);
            x.truncate((len * RATE) as usize);
            if back {
                x.reverse();
            }
            return x;
        }
        Make::EPiano => Box::new(synth::EPianoVoice::new(RATE)),
        Make::Organ(b) => Box::new(synth::OrganVoice::new(RATE, b)),
        Make::Synth(a) => Box::new(synth::AnalogVoice::new(RATE, a())),
        Make::String(g) => Box::new(phys::StringVoice::new(RATE, g())),
        Make::Wind(k) => Box::new(phys::WindVoice::new(RATE, k)),
        Make::Brass(k) => Box::new(phys::BrassVoice::new(RATE, k)),
        Make::Bowed(n) => Box::new(phys::BowedVoice::new(RATE, n as usize)),
        Make::Choir(v) => Box::new(phys::ChoirVoice::new(RATE, v)),
        Make::Ensemble => Box::new(synth::StringsVoice::new(RATE)),
    };
    let n = (len * RATE) as usize;
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    v.start(root, 112);
    v.render(&mut l, &mut r);
    l.iter_mut().zip(&r).for_each(|(a, b)| *a += b);
    l
}

/// Il colpo del martelletto o della bacchetta: un soffio di rumore all'inizio.
fn knocked(x: &mut [f32], fc: f32, g: f32) {
    if g > 0.0 {
        phys::noise(x, RATE, &mut Rng(77), 1, fc.min(9000.0), 0.8, 0.0003, 0.02, g);
    }
}

/// Aggiunge una copia appena più acuta: due corde, due voci, un musette.
fn fatten(x: &mut [f32], ratio: f32) {
    let y = x.to_vec();
    let n = y.len();
    for (i, v) in x.iter_mut().enumerate() {
        let p = i as f32 * (ratio - 1.0);
        let (k, f) = (i + p as usize, p - p as usize as f32);
        *v = (*v + if k + 1 < n { y[k] + (y[k + 1] - y[k]) * f } else { 0.0 }) * 0.6;
    }
}

/// A 16 bit, a volume uguale per tutti; i suoni tenuti trovano il punto dove girare in tondo.
fn finish(mut x: Vec<f32>, drive: f32, root: u8, hold: bool) -> Zone {
    let peak = |x: &[f32]| x.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    if drive > 0.0 {
        let g = drive / peak(&x);
        x.iter_mut().for_each(|v| *v = tanh(*v * g));
    }
    let top = peak(&x);
    // Il decimo di secondo più forte decide quanto suona forte.
    let loud = x.chunks((RATE / 10.0) as usize).map(|c| c.iter().map(|v| v * v).sum::<f32>() / (RATE / 10.0)).fold(0f32, f32::max);
    let gain = (0.22 * top / sqrt(loud).max(1e-6)).min(1.0);
    let mut pcm: Vec<i16> = x.iter().map(|v| (v * 32_000.0 / top) as i16).collect();
    drop(x);
    let looped = if hold { Some(round_trip(&mut pcm)) } else { None };
    if !hold {
        // L'ultimo quinto sfuma: chi non si è ancora spento non finisce di colpo.
        let n = pcm.len();
        let fade = (n / 5) as i32;
        for (i, v) in pcm[n - fade as usize..].iter_mut().enumerate() {
            let g = ((fade - i as i32) << 12) / fade;
            *v = (*v as i32 * (g * g >> 12) >> 12) as i16;
        }
    }
    Zone { gain: (gain * 65536.0) as u32, looped, ..Zone::new(pcm, FS, root) }
}

/// Dove un suono tenuto può ricominciare: la fine che somiglia di più a com'era all'inizio del giro,
/// cercata su un periodo di vibrato; poi un decimo di secondo di dissolvenza tra le due.
fn round_trip(pcm: &mut Vec<i16>) -> (u32, u32) {
    let fade = FS as usize / 10;
    let start = pcm.len() * 2 / 5;
    let span = (FS as usize / 5).min((pcm.len() - start) / 3);
    let dot = |a: usize, b: usize, step: usize| (0..fade).step_by(step).map(|i| pcm[a + i] as i64 * pcm[b + i] as i64).sum::<i64>();
    let a = start - fade;
    let power = |b: usize| dot(b, b, 4).max(1);
    // Correlazione al quadrato col suo segno, a virgola fissa. Prima ogni due campioni, poi vicino al meglio.
    let like = |b: usize| {
        let d = dot(a, b, 4) >> 10;
        d.signum() * (d as i128 * d as i128 * (1 << 40) / (power(b) as i128 * power(a) as i128)) as i64
    };
    let last = pcm.len() - fade;
    let rough = (last - span..last).step_by(2).max_by_key(|&b| like(b)).unwrap_or(last);
    let b = (rough - 1..=(rough + 1).min(last)).max_by_key(|&b| like(b)).unwrap_or(rough);
    // Quanto si somigliano (Q15): due suoni uguali si sommano, due diversi si sommano in potenza.
    let r = ((dot(a, b, 1) as f32 / sqrt(dot(a, a, 1) as f32 * dot(b, b, 1) as f32 + 1.0)).max(0.0) * 32768.0) as i64;
    for i in 0..fade {
        let y = ((i as i64) << 15) / fade as i64;
        let x = (1 << 15) - y;
        let norm = (x * x + y * y + (x * y >> 15) * 2 * r).isqrt();
        let v = (pcm[b + i] as i64 * x + pcm[a + i] as i64 * y) / norm;
        pcm[b + i] = v.clamp(-32767, 32767) as i16;
    }
    pcm.truncate(b + fade);
    (start as u32, (b + fade) as u32)
}

fn tap(key: u16, n: usize) -> Zone {
    let kit = match key & 127 {
        24 => KitKind::Electronic,
        25 => KitKind::Tr808,
        26 => KitKind::Tr909,
        40 => KitKind::Brush,
        _ => KitKind::Studio,
    };
    let Some((&(note, ref how, len, choke), turn)) = taps().nth(n) else { return Zone::new(Vec::new(), FS, 60) };
    let mut turns = (0, 1);
    let (x, up) = match *how {
        Tap::Kit(piece, up, n) => {
            turns = (turn, n);
            (phys::drum_hit(kit, piece, 0.9, kit as u32 * 101 + turn as u32 * 31, RATE, len), up)
        }
        Tap::Body(f, m, knock) => {
            let mut x = phys::modes(RATE, f, m, len);
            knocked(&mut x, f * 2.0, knock);
            (x, 0)
        }
        Tap::Hiss(f, q, att, t60, times, every) => {
            let mut x = vec![0.0; (len * RATE) as usize];
            let mut rng = Rng(note as u32);
            for k in 0..times {
                let at = ((k as f32 * every * RATE) as usize).min(x.len());
                phys::noise(&mut x[at..], RATE, &mut rng, 1, f, q, att, t60, 1.0);
            }
            (x, 0)
        }
    };
    let mut z = finish(x, 0.0, (note as i8 - up) as u8, false);
    (z.keys, z.turn, z.choke, z.whole) = ((note, note), turns, choke, true);
    // Seduti alla batteria: charleston e piatti ai lati, cassa e rullante in mezzo.
    z.pan = match note {
        41 | 43 | 45 | 51 | 53 | 59 => 24,
        42 | 44 | 46 | 49 | 55 | 57 => -20,
        52 | 54 | 60..=81 => [-28, 28][note as usize % 2],
        _ => 0,
    };
    z
}
