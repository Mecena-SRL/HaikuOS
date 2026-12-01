//! Sintetizzatore chiptune: un mixer a voci (quadra, impulso, triangolo, dente di sega, seno,
//! rumore), inviluppo semplice, glissando per gli effetti e un lettore di canzoni a passi.
//!
//! Uscita: `render` scrive campioni **mono** i16; `render_stereo` scrive coppie L,R
//! interleaved (stesso segnale sui due canali). La frequenza di campionamento si sceglie in
//! `Synth::new` (il kernel usa 48 kHz). Tutto intero tranne il calcolo del passo di fase
//! all'attacco di una nota (un f32 per nota): niente allocazioni durante `render`.
//!
//! Canzoni: ogni traccia è una voce; una parola per passo (`C4`, `D#4`, `Eb3`: nota e ottava;
//! `.` pausa; `-` tiene la nota). Un passo = un sedicesimo a `bpm` (quindi `rate*15/bpm`
//! campioni). Ogni traccia ricomincia da capo alla sua lunghezza (un ritmo di 16 passi
//! gira sotto una melodia di 64); la canzone finisce, o riparte se `looped`, alla traccia
//! più lunga.
//!
//! `Audio` collega il gioco (`Play.music`, `Play.sfx`) e l'editor (`Listen`) al `Synth`.

use crate::model::{get, Project, Song, Sound, Wave};
use alloc::string::String;
use alloc::vec::Vec;

/// Voci per la musica (una per traccia; le tracce in più sono ignorate).
pub const MUSIC_VOICES: usize = 6;
/// Voci per gli effetti (si riusano a giro).
pub const SFX_VOICES: usize = 3;
const VOICES: usize = MUSIC_VOICES + SFX_VOICES;
/// Campioni tra due aggiornamenti dell'inviluppo.
const CTRL: u32 = 16;
/// Inviluppo pieno.
const ENV: i32 = 1 << 12;
/// Codici dei passi: pausa, tieni; gli altri sono note MIDI (1..=127).
pub const REST: u8 = 0;
pub const HOLD: u8 = 255;

/// Frequenze dell'ottava 4 (Do4..Si4), in Hz.
const OCT4: [f32; 12] = [261.6256, 277.1826, 293.6648, 311.127, 329.6276, 349.2282, 369.9944, 391.9954, 415.3047, 440.0, 466.1638, 493.8833];

/// Nota MIDI da testo: `C4`, `C#4`, `Db4`, `A-1` non vale; ottave 0..=9. `None` se non è una nota.
pub fn note(tok: &str) -> Option<u8> {
    let b = tok.as_bytes();
    let semi: i32 = match b.first()? {
        b'C' | b'c' => 0,
        b'D' | b'd' => 2,
        b'E' | b'e' => 4,
        b'F' | b'f' => 5,
        b'G' | b'g' => 7,
        b'A' | b'a' => 9,
        b'B' | b'b' => 11,
        _ => return None,
    };
    let (acc, rest) = match b.get(1) {
        Some(b'#') => (1, &b[2..]),
        Some(b'b') => (-1, &b[2..]),
        _ => (0, &b[1..]),
    };
    let oct = match rest {
        [d @ b'0'..=b'9'] => (d - b'0') as i32,
        _ => return None,
    };
    let m = (oct + 1) * 12 + semi + acc;
    (1..=127).contains(&m).then_some(m as u8)
}

/// Codice di un passo: nota, `.` pausa, `-` tiene. `None` se la parola non vale.
pub fn step_code(tok: &str) -> Option<u8> {
    match tok {
        "." => Some(REST),
        "-" => Some(HOLD),
        t => note(t),
    }
}

/// Testo di una nota MIDI (con i diesis).
pub fn note_name(m: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut s = String::from(N[m as usize % 12]);
    let o = m as i32 / 12 - 1;
    s.push((b'0' + o.clamp(0, 9) as u8) as char);
    s
}

/// Frequenza in Hz della nota MIDI `m`.
pub fn freq(m: u8) -> f32 {
    let mut f = OCT4[m as usize % 12];
    let mut o = m as i32 / 12 - 5;
    while o > 0 {
        f *= 2.0;
        o -= 1;
    }
    while o < 0 {
        f *= 0.5;
        o += 1;
    }
    f
}

/// Campioni per passo (un sedicesimo) a `bpm`.
pub fn step_samples(rate: u32, bpm: u16) -> u32 {
    (rate * 15 / bpm.max(1) as u32).max(1)
}

/// Passi della canzone (la traccia più lunga).
pub fn song_steps(s: &Song) -> u32 {
    s.tracks.iter().map(|t| t.notes.split_whitespace().count() as u32).max().unwrap_or(0)
}

/// Durata in millisecondi di un giro della canzone.
pub fn song_ms(s: &Song) -> u32 {
    (song_steps(s) as u64 * 15_000 / s.bpm.max(1) as u64) as u32
}

#[derive(Clone, Copy, Default)]
struct Voice {
    wave: Wave,
    phase: u32,
    step: u32,
    /// Glissando: variazione del passo per campione e campioni rimasti.
    dstep: i32,
    glide: u32,
    vol: i32,
    env: i32,
    /// Ampiezza corrente (env * vol), aggiornata ogni `CTRL` campioni.
    amp: i32,
    gate: bool,
    /// Livello di sostegno e discese per aggiornamento (attacco, decadimento, rilascio).
    sustain: i32,
    decay: i32,
    release: i32,
    /// Effetti: aggiornamenti rimasti prima del rilascio (0 = finché non si spegne).
    left: u32,
    lfsr: u16,
    nout: i32,
}

impl Voice {
    #[inline]
    fn sample(&mut self) -> i32 {
        let p = self.phase;
        let (np, wrap) = p.overflowing_add(self.step);
        self.phase = np;
        if self.glide > 0 {
            self.glide -= 1;
            self.step = self.step.wrapping_add_signed(self.dstep);
        }
        let v = match self.wave {
            Wave::Square => {
                if p < 1 << 31 {
                    24000
                } else {
                    -24000
                }
            }
            Wave::Pulse => {
                if p < 1 << 29 {
                    24000
                } else {
                    -24000
                }
            }
            Wave::Triangle => {
                let t = (p >> 16) as i32;
                if t < 32768 {
                    t * 2 - 32768
                } else {
                    (65535 - t) * 2 - 32768
                }
            }
            Wave::Saw => (p >> 16) as i32 - 32768,
            Wave::Sine => {
                // Parabola 4x(1-|x|): basta per un seno chiptune.
                let x = (p >> 16) as i32 - 32768;
                -((x * (32768 - x.abs())) >> 13).clamp(-32767, 32767)
            }
            Wave::Noise => {
                if wrap {
                    let bit = (self.lfsr ^ (self.lfsr >> 1)) & 1;
                    self.lfsr = (self.lfsr >> 1) | (bit << 14);
                    self.nout = if self.lfsr & 1 == 0 { 20000 } else { -20000 };
                }
                self.nout
            }
        };
        (v * self.amp) >> 16
    }

    /// Inviluppo, un passo ogni `CTRL` campioni.
    fn ctrl(&mut self) {
        if self.left > 0 {
            self.left -= 1;
            if self.left == 0 {
                self.gate = false;
            }
        }
        if self.gate {
            if self.env > self.sustain {
                self.env = (self.env - self.decay).max(self.sustain);
            }
        } else {
            self.env = (self.env - self.release).max(0);
        }
        self.amp = (self.env * self.vol) >> 1;
    }

    fn on(&self) -> bool {
        self.gate || self.env > 0
    }
}

/// Passo di fase per `f` Hz.
fn phase_step(f: f32, rate: u32) -> u32 {
    let s = f * 4_294_967_296.0 / rate as f32;
    if s >= 4_294_967_295.0 {
        u32::MAX
    } else if s < 1.0 {
        1
    } else {
        s as u32
    }
}

/// Il rumore cambia valore 32 volte per ciclo della "nota": più alta = più fruscio.
fn wave_freq(w: Wave, f: f32) -> f32 {
    if w == Wave::Noise {
        f * 32.0
    } else {
        f
    }
}

struct Player {
    /// Passi di ogni traccia (codici `REST`/`HOLD`/nota), onda e volume.
    tracks: Vec<(Vec<u8>, Wave, i32)>,
    len: u32,
    pos: u32,
    step_len: u32,
    count: u32,
    looped: bool,
}

/// Il sintetizzatore: musica a passi + effetti, mixati in i16.
pub struct Synth {
    pub rate: u32,
    /// Volume generale 0..=256.
    pub master: i32,
    v: [Voice; VOICES],
    song: Option<Player>,
    next_sfx: usize,
    tick: u32,
}

impl Synth {
    pub fn new(rate: u32) -> Synth {
        let mut v = [Voice::default(); VOICES];
        for x in &mut v {
            x.lfsr = 1;
        }
        Synth { rate: rate.max(1000), master: 256, v, song: None, next_sfx: 0, tick: 0 }
    }

    /// Aggiornamenti d'inviluppo in `ms` millisecondi.
    fn ticks(&self, ms: u32) -> i32 {
        ((self.rate / CTRL) * ms / 1000).max(1) as i32
    }

    /// Fa partire una canzone dall'inizio (sostituisce quella che suona).
    pub fn play_song(&mut self, s: &Song) {
        self.stop_music();
        let tracks: Vec<(Vec<u8>, Wave, i32)> = s
            .tracks
            .iter()
            .take(MUSIC_VOICES)
            .map(|t| (t.notes.split_whitespace().map(|w| step_code(w).unwrap_or(REST)).collect(), t.wave, t.vol.min(15) as i32))
            .collect();
        let len = tracks.iter().map(|t| t.0.len() as u32).max().unwrap_or(0);
        if len == 0 {
            return;
        }
        self.song = Some(Player { tracks, len, pos: 0, step_len: step_samples(self.rate, s.bpm), count: 0, looped: s.looped });
    }

    /// Ferma la musica (le note sfumano).
    pub fn stop_music(&mut self) {
        self.song = None;
        for v in &mut self.v[..MUSIC_VOICES] {
            v.gate = false;
            v.left = 0;
        }
    }

    /// C'è una canzone in corso.
    pub fn music_on(&self) -> bool {
        self.song.is_some()
    }

    /// Qualcosa suona ancora (musica o code di note ed effetti).
    pub fn busy(&self) -> bool {
        self.song.is_some() || self.v.iter().any(|v| v.on())
    }

    /// Suona un effetto su una delle voci effetti.
    pub fn sfx(&mut self, s: &Sound) {
        let i = MUSIC_VOICES + self.next_sfx;
        self.next_sfx = (self.next_sfx + 1) % SFX_VOICES;
        let rate = self.rate;
        let ms = s.ms.clamp(5, 10_000);
        let f0 = wave_freq(s.wave, s.freq.max(1) as f32);
        let f1 = wave_freq(s.wave, if s.to == 0 { s.freq.max(1) } else { s.to } as f32);
        let (a, b) = (phase_step(f0, rate), phase_step(f1, rate));
        let n = (rate as u64 * ms as u64 / 1000).max(1) as u32;
        let left = self.ticks(ms) as u32;
        let rel = ENV / self.ticks(20);
        let v = &mut self.v[i];
        v.wave = s.wave;
        v.step = a;
        v.dstep = ((b as i64 - a as i64) / n as i64) as i32;
        v.glide = if a == b { 0 } else { n };
        v.vol = s.vol.min(15) as i32;
        v.env = ENV;
        v.gate = true;
        v.sustain = ENV;
        v.decay = 0;
        v.release = rel.max(1);
        v.left = left;
        v.amp = (v.env * v.vol) >> 1;
    }

    /// Attacca la nota `m` sulla voce `i`.
    fn note_on(&mut self, i: usize, m: u8, wave: Wave, vol: i32) {
        let rate = self.rate;
        let (dn, dt, rl) = (self.ticks(90), self.ticks(140), self.ticks(40));
        let v = &mut self.v[i];
        v.wave = wave;
        v.step = phase_step(wave_freq(wave, freq(m)), rate);
        v.glide = 0;
        v.vol = vol;
        v.env = ENV;
        v.gate = true;
        v.left = 0;
        if wave == Wave::Noise {
            // Percussione: si spegne da sola.
            v.sustain = 0;
            v.decay = (ENV / dn).max(1);
        } else {
            v.sustain = ENV * 5 / 8;
            v.decay = (ENV * 3 / 8 / dt).max(1);
        }
        v.release = (ENV / rl).max(1);
        v.amp = (v.env * v.vol) >> 1;
    }

    /// Passo della canzone: note nuove, tieni, pause.
    fn song_step(&mut self) {
        let Some(p) = self.song.as_mut() else { return };
        if p.pos >= p.len {
            if !p.looped {
                self.stop_music();
                return;
            }
            p.pos = 0;
        }
        let pos = p.pos;
        p.pos += 1;
        let mut ev = [(REST, Wave::Square, 0); MUSIC_VOICES];
        let mut active = [false; MUSIC_VOICES];
        for (i, (steps, w, vol)) in p.tracks.iter().enumerate() {
            let n = steps.len() as u32;
            if n == 0 || (!p.looped && pos >= n) {
                continue;
            }
            ev[i] = (steps[(pos % n) as usize], *w, *vol);
            active[i] = true;
        }
        for i in 0..MUSIC_VOICES {
            match ev[i] {
                (HOLD, ..) => {}
                (REST, ..) => self.v[i].gate = false,
                (m, w, vol) if active[i] => self.note_on(i, m, w, vol),
                _ => {}
            }
        }
    }

    /// Riempie `out` di campioni mono.
    pub fn render(&mut self, out: &mut [i16]) {
        for o in out.iter_mut() {
            if self.tick == 0 {
                self.tick = CTRL;
                for v in &mut self.v {
                    v.ctrl();
                }
            }
            self.tick -= 1;
            if let Some(p) = self.song.as_mut() {
                if p.count == 0 {
                    p.count = p.step_len;
                    self.song_step();
                }
                if let Some(p) = self.song.as_mut() {
                    p.count -= 1;
                }
            }
            let mut acc = 0i32;
            for v in &mut self.v {
                if v.amp != 0 {
                    acc += v.sample();
                }
            }
            *o = ((acc * self.master) >> 8).clamp(-32767, 32767) as i16;
        }
    }

    /// Riempie `out` di coppie L,R (stesso segnale): `out.len()` pari.
    pub fn render_stereo(&mut self, out: &mut [i16]) {
        let mut tmp = [0i16; 256];
        for chunk in out.chunks_mut(512) {
            let n = chunk.len() / 2;
            self.render(&mut tmp[..n]);
            for (i, s) in tmp[..n].iter().enumerate() {
                chunk[2 * i] = *s;
                chunk[2 * i + 1] = *s;
            }
        }
    }
}

// ------------------------------------------------------------------ WAV

/// File WAV PCM 16 bit (`channels` = 1 o 2, campioni interleaved).
pub fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + data as usize);
    let mut put = |b: &[u8]| o.extend_from_slice(b);
    put(b"RIFF");
    put(&(36 + data).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&1u16.to_le_bytes());
    put(&channels.to_le_bytes());
    put(&rate.to_le_bytes());
    put(&(rate * channels as u32 * 2).to_le_bytes());
    put(&(channels * 2).to_le_bytes());
    put(&16u16.to_le_bytes());
    put(b"data");
    put(&data.to_le_bytes());
    for s in samples {
        put(&s.to_le_bytes());
    }
    o
}

// ------------------------------------------------------------------ gioco ed editor

/// Richiesta d'ascolto dall'editor (pannello Suoni): l'host la passa ad `Audio::listen`.
#[derive(Clone, PartialEq, Debug)]
pub enum Listen {
    Song(Song),
    Sound(Sound),
    Stop,
}

/// Ponte tra gioco/editor e sintetizzatore: a ogni fotogramma `follow` legge `Play.music`
/// (cambia canzone solo quando cambia l'id) e svuota `Play.sfx`.
pub struct Audio {
    pub synth: Synth,
    music: String,
    /// Suoni e canzoni preset, letti una volta.
    pre: Project,
}

impl Audio {
    pub fn new(rate: u32) -> Audio {
        let pre = crate::format::parse(crate::presets::AUDIO).unwrap_or_default();
        Audio { synth: Synth::new(rate), music: String::new(), pre }
    }

    /// Canzone `id`: del progetto, altrimenti preset.
    pub fn song<'a>(&'a self, proj: &'a Project, id: &str) -> Option<&'a Song> {
        get(&proj.songs, id).or_else(|| get(&self.pre.songs, id))
    }

    pub fn sound<'a>(&'a self, proj: &'a Project, id: &str) -> Option<&'a Sound> {
        get(&proj.sounds, id).or_else(|| get(&self.pre.sounds, id))
    }

    /// Cambia musica se `id` è diverso da quella in corso (vuoto = silenzio).
    pub fn music(&mut self, proj: &Project, id: &str) {
        if self.music == id {
            return;
        }
        self.music = id.into();
        match get(&proj.songs, id).or_else(|| get(&self.pre.songs, id)) {
            Some(s) => self.synth.play_song(s),
            None => self.synth.stop_music(),
        }
    }

    pub fn effect(&mut self, proj: &Project, id: &str) {
        if let Some(s) = get(&proj.sounds, id).or_else(|| get(&self.pre.sounds, id)) {
            self.synth.sfx(s);
        }
    }

    /// Segue il gioco: musica corrente ed effetti in coda (che svuota).
    pub fn follow(&mut self, play: &mut crate::play::Play) {
        let m = core::mem::take(&mut play.music);
        self.music(&play.proj, &m);
        play.music = m;
        for id in core::mem::take(&mut play.sfx) {
            self.effect(&play.proj, &id);
        }
    }

    /// Esegue una richiesta d'ascolto dell'editor.
    pub fn listen(&mut self, l: &Listen) {
        match l {
            Listen::Song(s) => {
                self.music = String::from("\u{0}editor");
                self.synth.play_song(s);
            }
            Listen::Sound(s) => self.synth.sfx(s),
            Listen::Stop => self.stop(),
        }
    }

    /// Silenzio: ferma la musica (all'uscita dal gioco).
    pub fn stop(&mut self) {
        self.music.clear();
        self.synth.stop_music();
    }
}

// ------------------------------------------------------------------ prove

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;

    fn song(bpm: u16, looped: bool, tracks: &[(Wave, u8, &str)]) -> Song {
        Song { id: "s".into(), name: "S".into(), bpm, looped, tracks: tracks.iter().map(|(w, v, n)| Track { wave: *w, vol: *v, notes: (*n).into() }).collect() }
    }

    #[test]
    fn notes_parse() {
        assert_eq!(note("A4"), Some(69));
        assert_eq!(note("C4"), Some(60));
        assert_eq!(note("C#4"), Some(61));
        assert_eq!(note("Db4"), Some(61));
        assert_eq!(note("Bb1"), Some(34));
        assert_eq!(note("H4"), None);
        assert_eq!(note("C"), None);
        assert_eq!(step_code("."), Some(REST));
        assert_eq!(step_code("-"), Some(HOLD));
        assert_eq!(note_name(69), "A4");
        assert_eq!(note_name(61), "C#4");
        assert!((freq(69) - 440.0).abs() < 0.01);
        assert!((freq(57) - 220.0).abs() < 0.01);
        assert!((freq(81) - 880.0).abs() < 0.01);
    }

    /// Un La4 a onda quadra cambia segno 880 volte al secondo.
    #[test]
    fn a4_has_the_right_period() {
        let mut s = Synth::new(48_000);
        s.play_song(&song(60, true, &[(Wave::Square, 15, "A4")]));
        let mut buf = alloc::vec![0i16; 48_000];
        s.render(&mut buf);
        let ups = buf.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
        assert!((438..=442).contains(&ups), "{ups}");
    }

    #[test]
    fn no_overflow_with_everything_loud() {
        let mut s = Synth::new(8_000);
        let n = "C2 G9 C9 B0 - . A4";
        s.play_song(&song(400, true, &[(Wave::Square, 15, n), (Wave::Saw, 15, n), (Wave::Noise, 15, n), (Wave::Sine, 15, n), (Wave::Triangle, 15, n), (Wave::Pulse, 15, n)]));
        for w in [Wave::Square, Wave::Noise, Wave::Saw] {
            s.sfx(&Sound { id: "x".into(), wave: w, freq: 20, to: 30_000, ms: 900, vol: 15 });
        }
        let mut buf = alloc::vec![0i16; 16_000];
        s.render(&mut buf);
        assert!(buf.iter().any(|&x| x > 10_000) && buf.iter().any(|&x| x < -10_000));
        assert!(buf.iter().all(|&x| x != i16::MIN));
    }

    #[test]
    fn song_ends_unless_looped_and_hold_rest() {
        let mut s = Synth::new(8_000);
        // 4 passi a 120 bpm = 4 * 1000 campioni.
        s.play_song(&song(120, false, &[(Wave::Triangle, 10, "C4 - . E4")]));
        let mut buf = alloc::vec![0i16; 1000];
        s.render(&mut buf);
        assert!(s.music_on() && buf.iter().any(|&x| x != 0));
        let mut buf = alloc::vec![0i16; 4000];
        s.render(&mut buf);
        assert!(!s.music_on());
        let mut buf = alloc::vec![0i16; 4000];
        s.render(&mut buf);
        assert!(buf[3000..].iter().all(|&x| x == 0) && !s.busy());
        s.play_song(&song(120, true, &[(Wave::Triangle, 10, "C4 - . E4")]));
        let mut buf = alloc::vec![0i16; 20_000];
        s.render(&mut buf);
        assert!(s.music_on() && buf[19_000..].iter().any(|&x| x != 0));
    }

    #[test]
    fn sfx_glides_and_stops() {
        let mut s = Synth::new(48_000);
        s.sfx(&Sound { id: "x".into(), wave: Wave::Square, freq: 200, to: 2000, ms: 500, vol: 10 });
        let mut buf = alloc::vec![0i16; 24_000];
        s.render(&mut buf);
        let ups = |b: &[i16]| b.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
        let (a, b) = (ups(&buf[..4800]), ups(&buf[19_200..]));
        assert!(a < b, "{a} {b}");
        let mut buf = alloc::vec![0i16; 4800];
        s.render(&mut buf);
        assert!(!s.busy() && buf[2400..].iter().all(|&x| x == 0));
    }

    #[test]
    fn play_music_follows_maps_and_battles() {
        use crate::model::Loc;
        use crate::play::{testkit::*, Mode, Play};
        let proj = project("map erba \"Erba\" music=foresta\n  |.....\nend\n");
        let mut p = Play::at(&proj, Loc { map: "erba".into(), x: 1, y: 0 });
        assert_eq!(p.music, "foresta");
        let mut a = Audio::new(8000);
        a.follow(&mut p);
        assert!(a.synth.music_on());
        p.start_battle("slimes");
        assert_eq!(p.music, "battaglia");
        a.follow(&mut p);
        let mut buf = alloc::vec![0i16; 4000];
        a.synth.render(&mut buf);
        assert!(buf.iter().any(|&x| x.abs() > 1000));
        let (mut colpo, mut fanfara) = (false, false);
        for _ in 0..500 {
            if !matches!(p.mode, Mode::Battle(_)) {
                break;
            }
            p.key(crate::play::Key::Ok);
            for _ in 0..40 {
                p.tick();
                colpo |= p.sfx.iter().any(|h| h == "colpo");
                fanfara |= p.music == "vittoria";
                a.follow(&mut p);
            }
        }
        assert!(colpo && fanfara);
        assert_eq!(p.music, "foresta");
        assert!(p.sfx.is_empty());
        // Un evento sceglie la musica (boss): la battaglia la tiene.
        p.music = "boss".into();
        p.start_battle("slimes");
        assert_eq!(p.music, "boss");
    }

    #[test]
    fn wav_header() {
        let w = wav(&[1, -1, 2, -2], 48_000, 2);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 8);
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 48_000);
    }

    #[test]
    fn presets_parse_and_sound() {
        let a = Audio::new(8000);
        assert!(a.pre.songs.len() >= 11 && a.pre.sounds.len() >= 17);
        for s in &a.pre.songs {
            for t in &s.tracks {
                for w in t.notes.split_whitespace() {
                    assert!(step_code(w).is_some(), "{}: '{w}'", s.id);
                }
            }
            let mut syn = Synth::new(8000);
            syn.play_song(s);
            let mut buf = alloc::vec![0i16; 8000];
            syn.render(&mut buf);
            assert!(buf.iter().any(|&x| x.abs() > 1000), "{} muta", s.id);
        }
    }
}
