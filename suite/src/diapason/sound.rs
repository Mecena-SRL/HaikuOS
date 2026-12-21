//! Il suono del brano: libreria dei suoni (`PATCHES`), Smart Controls, effetti di traccia,
//! e il motore che monta tutto su `prisma::audio::mix::Mixer`. Lo stesso `Engine` suona in
//! tempo reale (desk, a blocchi, con ciclo, metronomo, conteggio e tastiera dal vivo) e
//! offline (`render_song`). Riverbero ed eco sono due bus comuni con mandate per traccia;
//! sul master un limitatore a -1 dBFS: niente distorsione digitale.
use super::{gen, plugin, Amp, Body, Fx, Kind, Song, Track, EQ_HZ, TPQ};
use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use prisma::audio::dsp::{self, Band, Effect, Filter};
use prisma::audio::math::db;
use prisma::audio::mix::{Clip, Mixer, Source};
use prisma::audio::phys;
use prisma::audio::synth::{self, Analog, Instrument, Note as SNote, Part, Pluck, Sample};
use prisma::Pcm;

/// Manopole degli Smart Controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Cutoff,
    Reso,
    Attack,
    Release,
    Bright,
    Sustain,
    Tone,
    Tremolo,
    Chorus,
    Drive,
    Crush,
    Comp,
    /// Mandate: leggono e scrivono `Fx::reverb` e `Fx::echo`.
    Room,
    Echo,
}

impl Knob {
    pub fn label(self) -> &'static str {
        match self {
            Knob::Cutoff => "Filtro",
            Knob::Reso => "Risonanza",
            Knob::Attack => "Attacco",
            Knob::Release => "Rilascio",
            Knob::Bright => "Brillantezza",
            Knob::Sustain => "Sostegno",
            Knob::Tone => "Tono",
            Knob::Tremolo => "Tremolo",
            Knob::Chorus => "Chorus",
            Knob::Drive => "Saturazione",
            Knob::Crush => "Lo-fi",
            Knob::Comp => "Compressione",
            Knob::Room => "Ambiente",
            Knob::Echo => "Eco",
        }
    }
}

/// Generatore di un suono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    EPiano,
    /// Registri da `synth::DRAWBARS`.
    Organ(u8),
    /// 0 basso, 1 solista, 2 pad, 3 ottoni, 4 pluck.
    Analog(u8),
    /// Karplus-Strong semplice: 0 chitarra, 1 basso, 2 arpa.
    Pluck(u8),
    /// Archi sintetici (pad).
    Strings,
    /// Coro sintetico: pad con formanti "aah".
    Choir,
    /// Batteria sintetica in tempo reale (General MIDI).
    Kit,
    /// Traccia audio: solo effetti.
    Audio,
    /// Pianoforte a modi: campioni generati alla prima richiesta.
    Piano,
    /// Corda fisica: 0 acustica, 1 classica, 2 elettrica, 3 basso, 4 slap, 5 plettro,
    /// 6 arpa, 7 pizzicato.
    Guitar(u8),
    /// Guida d'onda: 0 flauto, 1 clarinetto.
    Wind(u8),
    /// Ottoni ibridi: 0 sezione, 1 trombone, 2 corno, 3 sax.
    Brass(u8),
    /// Archi ad arco: numero di esecutori.
    Bowed(u8),
    /// Coro a formanti: 0 "aah", 1 "ooh".
    Voices(u8),
    /// Batteria a campioni generati: indice in `phys::KITS`.
    Drums(u8),
}

/// Un suono della libreria: nome, categoria (`CATS`), generatore, Smart Controls, amp.
pub struct Patch {
    pub name: &'static str,
    pub cat: u8,
    pub voice: Voice,
    pub knobs: [Knob; 4],
    pub amp: Option<u8>,
    /// EQ e compressione del preset.
    pub eq: [i8; 4],
    pub comp: u8,
    pub reverb: u8,
}

impl Patch {
    pub fn fx(&self) -> Fx {
        Fx { eq_on: self.eq != [0; 4], eq: self.eq, comp: self.comp, reverb: self.reverb, echo: 0, amp: self.amp.map(Amp::new) }
    }
}

/// Categorie della libreria, nell'ordine della barra laterale.
pub const CATS: [&str; 10] = ["Pianoforti", "Tastiere", "Synth", "Chitarre", "Bassi", "Archi", "Fiati", "Batteria", "Voce", "Amp"];

use Knob::*;
const fn p(name: &'static str, cat: u8, voice: Voice, knobs: [Knob; 4], amp: Option<u8>, eq: [i8; 4], comp: u8, reverb: u8) -> Patch {
    Patch { name, cat, voice, knobs, amp, eq, comp, reverb }
}

const PIANO: [Knob; 4] = [Tone, Comp, Chorus, Room];
const GTR: [Knob; 4] = [Bright, Sustain, Chorus, Room];
const BASS: [Knob; 4] = [Bright, Sustain, Comp, Drive];
const ORCH: [Knob; 4] = [Tone, Chorus, Comp, Room];
const KIT: [Knob; 4] = [Comp, Drive, Tone, Room];

pub static PATCHES: [Patch; 52] = [
    p("Pianoforte a coda", 0, Voice::Piano, PIANO, None, [0; 4], 0, 25),
    p("Pianoforte intimo", 0, Voice::Piano, PIANO, None, [1, 0, -3, -6], 10, 30),
    p("Pianoforte pop", 0, Voice::Piano, PIANO, None, [0, -2, 2, 4], 30, 15),
    p("Piano elettrico", 0, Voice::EPiano, [Tone, Tremolo, Chorus, Room], None, [0; 4], 0, 20),
    p("Piano elettrico vintage", 0, Voice::EPiano, [Tone, Tremolo, Drive, Room], None, [2, 0, -2, -3], 20, 15),
    p("Organo jazz", 1, Voice::Organ(0), [Tone, Chorus, Drive, Room], None, [0; 4], 0, 15),
    p("Organo gospel", 1, Voice::Organ(1), [Tone, Chorus, Drive, Room], None, [0; 4], 10, 20),
    p("Organo rock", 1, Voice::Organ(2), [Tone, Chorus, Drive, Room], None, [2, 0, 2, 0], 20, 10),
    p("Flauto d'organo", 1, Voice::Organ(3), [Tone, Tremolo, Chorus, Room], None, [0; 4], 0, 30),
    p("Basso sintetico", 2, Voice::Analog(0), [Cutoff, Reso, Release, Drive], None, [2, 0, 0, 0], 30, 0),
    p("Solista sintetico", 2, Voice::Analog(1), [Cutoff, Reso, Attack, Echo], None, [0; 4], 0, 15),
    p("Pad caldo", 2, Voice::Analog(2), [Cutoff, Attack, Release, Room], None, [0, 0, 0, -2], 0, 35),
    p("Ottoni sintetici", 2, Voice::Analog(3), [Cutoff, Reso, Attack, Room], None, [0; 4], 10, 20),
    p("Pluck sintetico", 2, Voice::Analog(4), [Cutoff, Reso, Release, Echo], None, [0; 4], 0, 20),
    p("Archi sintetici", 2, Voice::Strings, [Tone, Chorus, Comp, Room], None, [0; 4], 0, 35),
    p("Chitarra acustica", 3, Voice::Guitar(0), GTR, None, [-2, 0, 2, 2], 20, 20),
    p("Chitarra classica", 3, Voice::Guitar(1), GTR, None, [0, 0, 0, -1], 10, 25),
    p("Chitarra pulita", 3, Voice::Guitar(2), GTR, Some(0), [0; 4], 0, 20),
    p("Chitarra crunch", 3, Voice::Guitar(2), [Bright, Sustain, Drive, Room], Some(1), [0; 4], 0, 15),
    p("Chitarra solista", 3, Voice::Guitar(2), [Bright, Sustain, Echo, Room], Some(2), [0; 4], 0, 20),
    p("Chitarra jazz", 3, Voice::Guitar(2), GTR, Some(0), [2, 0, -2, -6], 10, 20),
    p("Basso elettrico", 4, Voice::Guitar(3), BASS, None, [3, 0, 0, -2], 40, 0),
    p("Basso slap", 4, Voice::Guitar(4), BASS, None, [3, -3, 2, 2], 40, 0),
    p("Basso col plettro", 4, Voice::Guitar(5), BASS, None, [2, 0, 1, 0], 35, 0),
    p("Basso amplificato", 4, Voice::Guitar(3), BASS, Some(3), [0; 4], 30, 0),
    p("Basso sub", 4, Voice::Analog(0), [Cutoff, Reso, Release, Drive], None, [4, 0, -2, -4], 30, 0),
    p("Archi", 5, Voice::Bowed(3), ORCH, None, [0; 4], 0, 35),
    p("Archi da camera", 5, Voice::Bowed(2), ORCH, None, [0, 0, 1, 0], 0, 25),
    p("Violoncello", 5, Voice::Bowed(1), ORCH, None, [1, 0, 0, -1], 0, 30),
    p("Archi pizzicato", 5, Voice::Guitar(7), GTR, None, [0; 4], 0, 30),
    p("Arpa", 5, Voice::Guitar(6), GTR, None, [0; 4], 0, 40),
    p("Flauto", 6, Voice::Wind(0), ORCH, None, [0; 4], 0, 30),
    p("Clarinetto", 6, Voice::Wind(1), ORCH, None, [0; 4], 0, 25),
    p("Sezione fiati", 6, Voice::Brass(0), [Tone, Comp, Echo, Room], None, [0, 0, 1, 1], 20, 20),
    p("Trombone", 6, Voice::Brass(1), [Tone, Comp, Echo, Room], None, [0; 4], 10, 20),
    p("Corno", 6, Voice::Brass(2), [Tone, Comp, Echo, Room], None, [0; 4], 0, 30),
    p("Sax contralto", 6, Voice::Brass(3), [Tone, Comp, Echo, Room], None, [0, 0, 1, 0], 20, 20),
    p("Batteria Studio", 7, Voice::Drums(0), KIT, None, [0; 4], 30, 15),
    p("Batteria Spazzole", 7, Voice::Drums(1), KIT, None, [0, 0, 0, -1], 10, 25),
    p("Batteria Elettronica", 7, Voice::Drums(2), [Comp, Drive, Crush, Room], None, [4, 0, 0, 2], 40, 10),
    p("Batteria 808", 7, Voice::Drums(3), [Comp, Drive, Crush, Room], None, [3, 0, 0, 0], 30, 5),
    p("Batteria 909", 7, Voice::Drums(4), [Comp, Drive, Crush, Room], None, [2, 0, 0, 2], 35, 8),
    p("Batteria Lo-fi", 7, Voice::Drums(0), [Comp, Crush, Tone, Room], None, [2, 0, -3, -6], 40, 10),
    p("Voce pulita", 8, Voice::Audio, [Tone, Comp, Echo, Room], None, [-3, 0, 2, 2], 40, 20),
    p("Voce radio", 8, Voice::Audio, [Tone, Comp, Drive, Room], None, [-12, 4, 6, -12], 50, 5),
    p("Coro aah", 8, Voice::Voices(0), [Tone, Chorus, Echo, Room], None, [0; 4], 10, 45),
    p("Coro ooh", 8, Voice::Voices(1), [Tone, Chorus, Echo, Room], None, [0; 4], 10, 45),
    p("Coro sintetico", 8, Voice::Choir, [Cutoff, Attack, Chorus, Room], None, [0; 4], 10, 45),
    p("Amp Pulito", 9, Voice::Audio, [Tone, Comp, Echo, Room], Some(0), [0; 4], 0, 15),
    p("Amp Crunch", 9, Voice::Audio, [Tone, Comp, Echo, Room], Some(1), [0; 4], 0, 10),
    p("Amp Solista", 9, Voice::Audio, [Tone, Comp, Echo, Room], Some(2), [0; 4], 0, 15),
    p("Amp Basso", 9, Voice::Audio, [Tone, Comp, Drive, Room], Some(3), [0; 4], 20, 0),
];

/// Indice del suono per nome (0 se non c'è).
pub fn patch(name: &str) -> u16 {
    PATCHES.iter().position(|p| p.name.eq_ignore_ascii_case(name)).unwrap_or(0) as u16
}

/// Manopola 0..=100 → -1..=1 attorno al centro.
fn k(v: u8) -> f32 {
    (v as f32 - 50.0) / 50.0
}

/// Lo strumento della traccia, con le manopole che toccano il generatore. I suoni a
/// campioni (pianoforte, batterie, campionatori da file) li dà la `Bank`.
pub fn instrument(t: &Track, rate: f32, bank: &mut Bank) -> Option<Box<dyn Instrument>> {
    if let Some(z) = t.sampler.as_deref().and_then(|n| bank.sampler(n)) {
        return Some(if t.kind == Kind::Drummer { Box::new(phys::DrumKit::new(rate, z)) } else { Box::new(synth::shared_sampler(rate, z, 16)) });
    }
    let p = t.patch();
    let knob = |kn: Knob| p.knobs.iter().position(|&x| x == kn).map(|i| k(t.knobs[i]));
    let oct = |x: f32| prisma::audio::math::exp2(x);
    Some(match p.voice {
        Voice::EPiano => Box::new(synth::epiano(rate)),
        Voice::Organ(i) => Box::new(synth::organ(rate, synth::DRAWBARS[i as usize % 4].1)),
        Voice::Analog(_) | Voice::Choir => {
            let i = if let Voice::Analog(i) = p.voice { i } else { 2 };
            let mut a = match (p.voice, i) {
                (Voice::Choir, _) => Analog { osc: [(synth::Wave::Saw, -0.1, 0.5), (synth::Wave::Saw, 0.1, 0.5)], ..Analog::pad() },
                (_, 0) => Analog::bass(),
                (_, 1) => Analog::lead(),
                (_, 2) => Analog::pad(),
                (_, 3) => Analog::brass(),
                _ => Analog::pluck(),
            };
            a.cutoff *= knob(Cutoff).map_or(1.0, |x| oct(x * 2.0));
            a.reso = (a.reso + knob(Reso).unwrap_or(0.0) * 0.4).clamp(0.0, 0.95);
            a.amp.a *= knob(Attack).map_or(1.0, |x| oct(x * 3.0));
            a.amp.r *= knob(Release).map_or(1.0, |x| oct(x * 2.5));
            Box::new(synth::analog(rate, a, if i == 0 && p.voice != Voice::Choir { 4 } else { 8 }))
        }
        Voice::Pluck(i) => {
            let mut pl = [Pluck::guitar(), Pluck::bass(), Pluck::harp()][i as usize % 3];
            pl.bright = (pl.bright + knob(Bright).unwrap_or(0.0) * 0.25).clamp(0.05, 0.98);
            pl.decay *= knob(Sustain).map_or(1.0, |x| oct(x * 1.5));
            Box::new(synth::pluck(rate, pl))
        }
        Voice::Guitar(i) => {
            let mut g = [phys::Guitar::acoustic(), phys::Guitar::nylon(), phys::Guitar::electric(), phys::Guitar::bass(), phys::Guitar::slap(), phys::Guitar::picked_bass(), phys::Guitar::harp(), phys::Guitar::pizzicato()][i as usize % 8];
            g.bright = (g.bright + knob(Bright).unwrap_or(0.0) * 0.3).clamp(0.05, 1.0);
            g.damp = (g.damp - knob(Bright).unwrap_or(0.0) * 0.12).clamp(0.02, 0.8);
            g.decay *= knob(Sustain).map_or(1.0, |x| oct(x * 1.5));
            Box::new(phys::guitar(rate, g))
        }
        Voice::Strings => Box::new(synth::strings(rate)),
        Voice::Kit => Box::new(synth::Kit::new(rate)),
        Voice::Piano => Box::new(synth::shared_sampler(rate, bank.generated(0, rate as u32), 24)),
        Voice::Drums(k) => Box::new(phys::DrumKit::new(rate, bank.generated(1 + k, rate as u32))),
        Voice::Wind(i) => Box::new(phys::wind(rate, if i == 0 { phys::Wind::Flute } else { phys::Wind::Clarinet })),
        Voice::Brass(i) => Box::new(phys::brass(rate, i)),
        Voice::Bowed(n) => Box::new(phys::bowed(rate, n as usize)),
        Voice::Voices(v) => Box::new(phys::choir(rate, v)),
        Voice::Audio => return None,
    })
}

// ---------------------------------------------------------- banca dei campioni

/// Cache dei suoni a campioni: pianoforte e batterie generati alla prima richiesta (per
/// frequenza), strumenti caricati da file (SF2, SFZ, Quick Sampler) e file audio delle
/// regioni (decodificati e poi adattati al brano: tempo, altezza, intonazione).
#[derive(Default, Clone)]
pub struct Bank {
    gen: Vec<(u8, u32, Arc<[Sample]>)>,
    user: Vec<(String, Arc<[Sample]>)>,
    files: Vec<(String, Arc<Pcm>)>,
    audio: Vec<(String, Arc<Pcm>)>,
    /// File che non si sono trovati o letti (per avvisare chi usa l'app).
    pub missing: Vec<String>,
}

impl Bank {
    pub fn new() -> Bank {
        Bank::default()
    }

    /// Campioni generati: 0 pianoforte, 1.. batterie (`phys::KITS`).
    pub fn generated(&mut self, which: u8, rate: u32) -> Arc<[Sample]> {
        if let Some(g) = self.gen.iter().find(|g| g.0 == which && g.1 == rate) {
            return g.2.clone();
        }
        let z: Arc<[Sample]> = match which {
            0 => phys::piano_bank(rate),
            k => phys::kit_bank(phys::KITS[(k as usize - 1) % phys::KITS.len()].0, rate),
        }
        .into();
        // al massimo tre frequenze per suono: la memoria resta piccola
        if self.gen.iter().filter(|g| g.0 == which).count() >= 3 {
            let i = self.gen.iter().position(|g| g.0 == which).unwrap_or(0);
            self.gen.remove(i);
        }
        self.gen.push((which, rate, z.clone()));
        z
    }

    pub fn sampler(&self, name: &str) -> Option<Arc<[Sample]>> {
        self.user.iter().find(|u| u.0 == name).map(|u| u.1.clone())
    }
    pub fn add_sampler(&mut self, name: &str, zones: Vec<Sample>) {
        self.user.retain(|u| u.0 != name);
        self.user.push((name.into(), zones.into()));
    }
    pub fn file(&self, path: &str) -> Option<Arc<Pcm>> {
        self.files.iter().find(|f| f.0 == path).map(|f| f.1.clone())
    }
    pub fn add_file(&mut self, path: &str, p: Pcm) {
        self.files.retain(|f| f.0 != path);
        self.audio.retain(|a| !a.0.starts_with(path));
        self.files.push((path.into(), Arc::new(p)));
    }

    /// Carica quello che manca al brano: campionatori e file audio. `read` dà i byte di un
    /// percorso (sull'host il disco, nella scrivania il file system).
    pub fn prepare(&mut self, song: &Song, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        for s in &song.samplers {
            if self.sampler(&s.name).is_some() {
                continue;
            }
            match load_sampler(s, read) {
                Some(z) => self.add_sampler(&s.name, z),
                None => self.missing.push(s.path.clone()),
            }
        }
        let paths: Vec<String> = song.tracks.iter().flat_map(|t| &t.regions).chain(song.live.cells.iter().map(|c| &c.region)).filter_map(|r| if let Body::Audio(a) = &r.body { Some(a.path.clone()) } else { None }).collect();
        for p in paths {
            if self.file(&p).is_none() {
                match read(&p).and_then(|b| prisma::audio::decode(&b).ok()) {
                    Some(pcm) => self.add_file(&p, pcm),
                    None => self.missing.push(p),
                }
            }
        }
    }

    /// Il file di una regione audio pronto per il motore: alla frequenza `rate`, adattato
    /// al tempo del brano (Flex), trasposto e intonato. Calcolato una volta e tenuto.
    pub fn region_audio(&mut self, song: &Song, a: &super::AudioRef, shift: i8, rate: u32) -> Option<Arc<Pcm>> {
        let key = alloc::format!("{}|{rate}|{}|{}|{shift}|{}|{}|{}|{}", a.path, song.bpm, a.bpm, a.tune, a.flex as u8, song.key, song.minor as u8);
        if let Some(x) = self.audio.iter().find(|x| x.0 == key) {
            return Some(x.1.clone());
        }
        let src = self.file(&a.path)?;
        let mut p = prisma::audio::resample::resample(&src, rate, prisma::audio::resample::Quality::Fast).ok()?;
        if p.channels == 1 {
            p = Pcm { rate, channels: 2, data: p.data.iter().flat_map(|&s| [s, s]).collect() };
        }
        if a.flex && a.bpm > 0 && a.bpm as u32 != song.bpm {
            p = stretch(&p, song.bpm as f32 / a.bpm as f32);
        }
        if shift != 0 {
            let mut ps = dsp::PitchShift::new(rate as f32, shift as f32);
            p = process(&p, &mut ps);
        }
        if a.tune > 0 {
            let mask = song.scale().iter().fold(0u16, |m, &s| m | 1 << s);
            p = prisma::audio::tune::retune(&p, song.key, mask, a.tune as f32 / 100.0, 60.0 - a.tune as f32 * 0.55);
        }
        let p = Arc::new(p);
        if self.audio.len() > 32 {
            self.audio.remove(0);
        }
        self.audio.push((key, p.clone()));
        Some(p)
    }
}

/// Zone di un campionatore dai suoi file.
pub fn load_sampler(s: &super::Sampler, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Option<Vec<Sample>> {
    let low = s.path.to_lowercase();
    if low.ends_with(".sf2") {
        let p = prisma::audio::sf2::load(&read(&s.path)?).ok()?;
        return p.into_iter().nth(s.preset as usize).map(|p| p.zones).filter(|z| !z.is_empty());
    }
    if low.ends_with(".sfz") {
        let text = String::from_utf8(read(&s.path)?).ok()?;
        let dir = s.path.rsplit_once('/').map_or(String::new(), |d| alloc::format!("{}/", d.0));
        return prisma::audio::sfz::parse(&text, &mut |rel: &str| {
            let rel = rel.trim_start_matches("./");
            prisma::audio::decode(&read(&alloc::format!("{dir}{rel}"))?).ok()
        })
        .ok();
    }
    // Quick Sampler: un file audio diventa uno strumento su tutta la tastiera
    let pcm = prisma::audio::tune::trim(&prisma::audio::decode(&read(&s.path)?).ok()?);
    let root = if s.root > 0 { s.root } else { prisma::audio::tune::root(&pcm).unwrap_or(60) };
    let looped = if s.looped { prisma::audio::tune::find_loop(&pcm) } else { None };
    let mut z = Sample::new(Arc::new(pcm), root);
    z.looped = looped;
    z.adsr = synth::Adsr { a: 0.003, d: 0.2, s: 1.0, r: 0.25 };
    Some(vec![z])
}

/// Tutto un `Pcm` attraverso un effetto.
fn process(p: &Pcm, e: &mut dyn Effect) -> Pcm {
    let fr = p.data.len() / 2;
    let mut l: Vec<f32> = (0..fr).map(|i| p.data[2 * i] as f32 / 32768.0).collect();
    let mut r: Vec<f32> = (0..fr).map(|i| p.data[2 * i + 1] as f32 / 32768.0).collect();
    for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        e.process(a, b);
    }
    Pcm { rate: p.rate, channels: 2, data: l.iter().zip(&r).flat_map(|(a, b)| [(a * 32767.0).clamp(-32767.0, 32767.0) as i16, (b * 32767.0).clamp(-32767.0, 32767.0) as i16]).collect() }
}

/// Flex Time: cambia la durata (velocità `speed`, 2 = metà) senza cambiare l'altezza.
pub fn stretch(p: &Pcm, speed: f32) -> Pcm {
    let mut st = dsp::Stretch::new(2, p.rate, speed);
    let input: Vec<f32> = p.data.iter().map(|&s| s as f32 / 32768.0).collect();
    let mut out = Vec::with_capacity((input.len() as f32 / speed) as usize + 4096);
    let mut buf = vec![0.0f32; 8192];
    let mut at = 0;
    while at < input.len() {
        let (read, wrote) = st.process(&input[at..], &mut buf);
        out.extend_from_slice(&buf[..wrote]);
        at += read;
        if read == 0 && wrote == 0 {
            break;
        }
    }
    loop {
        let n = st.finish(&mut buf);
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Pcm { rate: p.rate, channels: 2, data: out.iter().map(|v| (v * 32767.0).clamp(-32767.0, 32767.0) as i16).collect() }
}

/// Catena d'effetti della traccia: manopole del suono, amp, EQ, compressore (le mandate a
/// riverbero ed eco le fa il mixer).
pub fn effects(t: &Track, rate: f32, bpm: f32) -> Vec<Box<dyn Effect>> {
    let mut v: Vec<Box<dyn Effect>> = Vec::new();
    if t.kind != Kind::Master {
        for (i, &kn) in t.patch().knobs.iter().enumerate() {
            let x = t.knobs[i];
            let on = x > 0;
            match kn {
                Tone if x != 50 => v.push(Box::new(dsp::Eq::new(rate, &[Band::new(Filter::HighShelf, 3000.0, 0.7, k(x) * 9.0), Band::new(Filter::LowShelf, 200.0, 0.7, -k(x) * 3.0)]))),
                Tremolo if on => v.push(Box::new(dsp::Tremolo::new(rate, 4.5, x as f32 / 130.0))),
                Chorus if on => {
                    let mut c = dsp::Chorus::new(rate);
                    c.mix = x as f32 / 200.0;
                    v.push(Box::new(c));
                }
                Drive if on => v.push(Box::new(dsp::Drive::new(rate, dsp::Shape::Soft, x as f32 * 0.25, 7000.0, -(x as f32) * 0.12))),
                Crush if x > 50 => v.push(Box::new(dsp::Crusher::new(16.0 - (x - 50) as f32 / 5.0, 1.0 + (x - 50) as f32 / 12.0))),
                Comp if on => {
                    let mut c = dsp::Compressor::new(rate);
                    (c.threshold, c.ratio, c.makeup) = (-(x as f32) * 0.3, 1.5 + x as f32 / 25.0, x as f32 * 0.08);
                    v.push(Box::new(c));
                }
                _ => {}
            }
        }
    }
    let f = &t.fx;
    if let Some(a) = f.amp {
        let mut m = match a.model {
            0 => dsp::Amp::clean(rate),
            1 => dsp::Amp::crunch(rate),
            2 => dsp::Amp::lead(rate),
            _ => dsp::Amp::bass(rate),
        };
        m.drive.gain = db(a.gain as f32 * 0.4);
        m.drive.level = db(-(a.gain as f32) * 0.18);
        m.tone(k(a.bass) * 12.0, k(a.mid) * 12.0, k(a.treble) * 12.0, k(a.presence) * 12.0);
        m.master = db((a.master as f32 - 60.0) * 0.3);
        v.push(Box::new(m));
    }
    if f.eq_on {
        v.push(Box::new(eq(f, rate)));
    }
    if f.comp > 0 {
        let mut c = dsp::Compressor::new(rate);
        (c.threshold, c.ratio, c.makeup) = (-(f.comp as f32) * 0.3, 1.5 + f.comp as f32 / 20.0, f.comp as f32 * 0.1);
        v.push(Box::new(c));
    }
    v.extend(plugin::effects(&t.fxs, rate, bpm));
    v
}

/// EQ a quattro bande della traccia (anche per disegnare la curva).
pub fn eq(f: &Fx, rate: f32) -> dsp::Eq {
    let kinds = [Filter::LowShelf, Filter::Peak, Filter::Peak, Filter::HighShelf];
    let bands: Vec<Band> = (0..4).map(|i| Band::new(kinds[i], EQ_HZ[i], if i % 3 == 0 { 0.7 } else { 1.0 }, f.eq[i] as f32)).collect();
    dsp::Eq::new(rate, &bands)
}

/// Volume del fader (0..=100, 80 = 0 dB, 100 = +6 dB) in guadagno.
pub fn gain(v: u8) -> f32 {
    if v == 0 { 0.0 } else { db((v as f32 - 80.0) * 0.3) }
}

// ---------------------------------------------------------- tastiera dal vivo

/// Coda di note dal vivo (tastiera musicale) verso la traccia selezionata: un produttore
/// (l'app) e un consumatore (la sorgente nel mixer), senza blocchi.
struct Keys {
    q: [AtomicU32; 64],
    w: AtomicUsize,
    r: AtomicUsize,
}

impl Keys {
    fn new() -> Keys {
        Keys { q: core::array::from_fn(|_| AtomicU32::new(0)), w: AtomicUsize::new(0), r: AtomicUsize::new(0) }
    }
    fn push(&self, ev: u32) {
        let w = self.w.load(Ordering::Relaxed);
        if w.wrapping_sub(self.r.load(Ordering::Acquire)) < 64 {
            self.q[w % 64].store(ev, Ordering::Relaxed);
            self.w.store(w.wrapping_add(1), Ordering::Release);
        }
    }
    fn pop(&self) -> Option<u32> {
        let r = self.r.load(Ordering::Relaxed);
        (r != self.w.load(Ordering::Acquire)).then(|| {
            let v = self.q[r % 64].load(Ordering::Relaxed);
            self.r.store(r.wrapping_add(1), Ordering::Release);
            v
        })
    }
}

/// Sorgente di una traccia: la sua parte e, per la traccia selezionata, uno strumento
/// gemello per le note suonate dal vivo.
struct Lane {
    part: Option<Part>,
    live: Option<(Box<dyn Instrument>, Arc<Keys>)>,
}

impl Source for Lane {
    fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]) {
        if let Some(p) = self.part.as_mut() {
            p.render(pos, l, r);
        }
        if let Some((inst, q)) = self.live.as_mut() {
            while let Some(e) = q.pop() {
                let (key, vel) = ((e >> 8) as u8, e as u8);
                if vel > 0 { inst.note_on(key, vel) } else { inst.note_off(key) }
            }
            inst.render(l, r);
        }
    }
    fn stop(&mut self) {
        if let Some(p) = self.part.as_mut() {
            p.stop();
        }
    }
}

// ---------------------------------------------------------------- motore

/// Automazione di una traccia del mixer: (fotogramma, volume, pan).
type Auto = (usize, Vec<(u64, f32, f32)>);

pub struct Engine {
    pub rate: u32,
    mix: Mixer,
    bpm: u32,
    /// Tick per battuta e per battito.
    bar: u32,
    beat: u32,
    /// Traccia del brano → traccia del mixer.
    map: Vec<usize>,
    auto: Vec<Auto>,
    master_auto: Vec<(u64, f32)>,
    master_gain: f32,
    /// Ciclo in fotogrammi.
    pub cycle: Option<(u64, u64)>,
    pub click: bool,
    /// Fotogrammi di conteggio che restano prima di partire.
    count: u64,
    keys: Option<Arc<Keys>>,
    l: Vec<f32>,
    r: Vec<f32>,
    /// Fotogramma dell'ultimo battito suonato dal metronomo e fase del clic.
    tick_ph: (u64, u32, f32),
}

const BLOCK: usize = 256;

impl Engine {
    /// Monta il brano: `live` è la traccia che riceve le note dalla tastiera. I suoni a
    /// campioni si generano qui (una banca usa e getta): meglio `with` con una banca tenuta.
    pub fn new(song: &Song, rate: u32, live: Option<usize>) -> Engine {
        Engine::with(song, rate, live, &mut Bank::new())
    }

    pub fn with(song: &Song, rate: u32, live: Option<usize>, bank: &mut Bank) -> Engine {
        let fr = rate as f32;
        let bpm = song.bpm as f32;
        let mut mix = Mixer::new(rate, BLOCK);
        let to_f = |t: u32| t as u64 * rate as u64 * 60 / (song.bpm.max(1) as u64 * TPQ as u64);
        // bus 0: riverbero, bus 1: eco
        let _ = mix.add_bus();
        let _ = mix.add_bus();
        let mut rev = dsp::Reverb::new(fr);
        (rev.wet, rev.dry, rev.room, rev.damp) = (0.9, 0.0, 0.78, 0.45);
        mix.buses[0].fx.push(Box::new(rev));
        let echo_s = song.echo_time.max(1) as f32 * 15.0 / song.bpm.max(1) as f32;
        let mut d = dsp::Delay::new(fr, 2.0, echo_s.min(2.0), song.echo_fb.min(90) as f32 / 100.0, 1.0);
        d.set_damp(4500.0);
        mix.buses[1].fx.push(Box::new(d));
        let mut map = Vec::new();
        let mut auto = Vec::new();
        let mut keys = None;
        for (ti, t) in song.tracks.iter().enumerate() {
            let i = mix.add_track();
            map.push(i);
            let inst = instrument(t, fr, bank);
            let mut notes = Vec::new();
            // tracce mute (o escluse dal solo): niente da suonare
            let audible = !t.mute && (!song.solo_any() || t.solo);
            for r in t.regions.iter().filter(|_| audible) {
                if let Body::Audio(a) = &r.body {
                    // file audio (blu): adattato al brano e messo come clip
                    let Some(pcm) = bank.region_audio(song, a, r.shift, rate) else { continue };
                    let mut c = Clip::new(pcm, to_f(r.at));
                    c.len = c.len.min(to_f(r.end()) - to_f(r.at));
                    c.gain = db(r.gain as f32);
                    (c.fade_in, c.fade_out) = (to_f(r.fade_in), to_f(r.fade_out).min(c.len));
                    let _ = mix.add_clip(i, c);
                    continue;
                }
                if gen::is_audio(r) {
                    // loop audio (blu): suonato una volta in PCM e ripetuto come clip
                    let Body::Loop(id) = r.body else { continue };
                    let pcm = Arc::new(gen::loop_pcm(song, id, r.shift, rate));
                    let step = (pcm.data.len() / 2) as u64;
                    let (a, b) = (to_f(r.at), to_f(r.end()));
                    let mut s = a;
                    while s < b && step > 0 {
                        let mut c = Clip::new(pcm.clone(), s);
                        c.len = c.len.min(b - s);
                        c.gain = db(r.gain as f32);
                        c.fade_in = if s == a { to_f(r.fade_in) } else { 0 };
                        c.fade_out = if s + step >= b { to_f(r.fade_out).min(c.len) } else { 0 };
                        let _ = mix.add_clip(i, c);
                        s += step;
                    }
                    continue;
                }
                for n in plugin::midi(&t.fxs, song, gen::notes(song, r)) {
                    if n.at < r.len {
                        let end = n.end().min(r.len);
                        notes.push(SNote { pitch: n.key, vel: n.vel, start: to_f(r.at + n.at), len: (to_f(r.at + end) - to_f(r.at + n.at)).max(1) });
                    }
                }
            }
            let part = inst.map(|inst| Part::new(inst, notes));
            let live_inst = (live == Some(ti)).then(|| instrument(t, fr, bank)).flatten().map(|inst| {
                let q = Arc::new(Keys::new());
                keys = Some(q.clone());
                (inst, q)
            });
            let tr = &mut mix.tracks[i];
            tr.source = Some(Box::new(Lane { part, live: live_inst }));
            tr.strip.fx = effects(t, fr, bpm);
            let sg = super::studio::stack_gain(song, t);
            tr.strip.gain = gain(t.vol) * sg;
            tr.pan = t.pan as f32 / 50.0;
            tr.strip.mute = t.mute;
            tr.solo = t.solo;
            tr.sends[0] = t.fx.reverb as f32 / 100.0 * 0.7;
            tr.sends[1] = t.fx.echo as f32 / 100.0 * 0.6;
            if !t.auto_vol.is_empty() || !t.auto_pan.is_empty() {
                let mut pts: Vec<u32> = t.auto_vol.iter().map(|p| p.0).chain(t.auto_pan.iter().map(|p| p.0)).collect();
                pts.sort_unstable();
                pts.dedup();
                auto.push((i, pts.iter().map(|&p| (to_f(p), gain(t.vol_at(p)) * sg, t.pan_at(p) as f32 / 50.0)).collect()));
            }
        }
        let m = &song.master;
        mix.master.fx = effects(m, fr, bpm);
        mix.master.fx.push(Box::new(dsp::Limiter::new(fr, -1.0, 1.5, 80.0)));
        mix.master.gain = gain(m.vol);
        let master_auto = m.auto_vol.iter().map(|p| (to_f(p.0), gain(p.1))).collect();
        let cycle = song.cycle_on.then(|| (to_f(song.cycle.0 * song.bar()), to_f(song.cycle.1 * song.bar()))).filter(|c| c.1 > c.0);
        Engine { rate, mix, bpm: song.bpm.max(1), bar: song.bar(), beat: song.beat(), map, auto, master_auto, master_gain: gain(m.vol), cycle, click: song.click, count: 0, keys, l: vec![0.0; BLOCK], r: vec![0.0; BLOCK], tick_ph: (u64::MAX, 0, 0.0) }
    }

    fn frames(&self, t: u32) -> u64 {
        t as u64 * self.rate as u64 * 60 / (self.bpm as u64 * TPQ as u64)
    }
    /// Posizione attuale in tick.
    pub fn tick(&self) -> u32 {
        (self.mix.pos() * self.bpm as u64 * TPQ as u64 / (self.rate as u64 * 60)) as u32
    }
    pub fn seek(&mut self, t: u32) {
        self.mix.seek(self.frames(t));
    }
    /// Una battuta di conteggio prima di partire.
    pub fn count_in(&mut self) {
        self.count = self.frames(self.bar);
    }
    pub fn counting(&self) -> bool {
        self.count > 0
    }
    /// Nota dal vivo sulla traccia `live` (intensità 0 = rilascio).
    pub fn play(&mut self, key: u8, vel: u8) {
        if let Some(q) = &self.keys {
            q.push((key as u32) << 8 | vel as u32);
        }
    }
    /// Picchi (dB, sinistro e destro) delle tracce del brano e del master, per gli strumenti.
    pub fn meters(&self) -> (Vec<[f32; 2]>, [f32; 2]) {
        (self.map.iter().map(|&i| self.mix.tracks[i].strip.meter.peak_db()).collect(), self.mix.master.meter.peak_db())
    }

    /// Riempie `out` (L,R interlacciati, i16) e avanza la testina.
    /// Fine ciclo e fine conteggio accorciano il blocco e si riparte da lì, senza buchi.
    pub fn render(&mut self, mut o: &mut [i16]) {
        while o.len() >= 2 {
            let mut n = (o.len() / 2).min(BLOCK);
            let pos = self.mix.pos();
            if self.count > 0 {
                // conteggio: solo il metronomo, la testina sta ferma
                n = n.min(self.count as usize);
                self.l[..n].fill(0.0);
                self.r[..n].fill(0.0);
                self.clicks(self.frames(self.bar) - self.count, n, true);
                self.count -= n as u64;
            } else {
                if let Some((a, b)) = self.cycle {
                    if pos >= b {
                        self.mix.seek(a);
                    }
                    let pos = self.mix.pos();
                    if pos < b {
                        n = n.min((b - pos) as usize);
                    }
                }
                self.automate(self.mix.pos());
                let p = self.mix.pos();
                self.mix.render(&mut self.l[..n], &mut self.r[..n]);
                if self.click {
                    self.clicks(p, n, false);
                }
            }
            for i in 0..n {
                o[2 * i] = (self.l[i] * 32767.0).clamp(-32767.0, 32767.0) as i16;
                o[2 * i + 1] = (self.r[i] * 32767.0).clamp(-32767.0, 32767.0) as i16;
            }
            o = &mut o[2 * n..];
        }
    }

    /// Volume e pan delle tracce automatizzate all'inizio del blocco (il mixer fa le rampe).
    fn automate(&mut self, pos: u64) {
        let at = |pts: &[(u64, f32, f32)]| {
            let i = pts.partition_point(|p| p.0 <= pos);
            match (pts.get(i.wrapping_sub(1)), pts.get(i)) {
                (Some(a), Some(b)) => {
                    let t = (pos - a.0) as f32 / (b.0 - a.0).max(1) as f32;
                    (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
                }
                (Some(p), None) | (None, Some(p)) => (p.1, p.2),
                _ => (1.0, 0.0),
            }
        };
        for (i, pts) in &self.auto {
            let (g, p) = at(pts);
            let t = &mut self.mix.tracks[*i];
            t.strip.gain = g;
            t.pan = p;
        }
        if !self.master_auto.is_empty() {
            let m = &self.master_auto;
            let i = m.partition_point(|p| p.0 <= pos);
            self.mix.master.gain = match (m.get(i.wrapping_sub(1)), m.get(i)) {
                (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (pos - a.0) as f32 / (b.0 - a.0).max(1) as f32,
                (Some(p), None) | (None, Some(p)) => p.1,
                _ => self.master_gain,
            };
        }
    }

    /// Metronomo: un "tic" breve sui battiti, più acuto sul primo della battuta.
    fn clicks(&mut self, from: u64, n: usize, counting: bool) {
        let beat = self.frames(self.beat).max(1);
        let len = self.rate as u64 / 40;
        for i in 0..n {
            let f = from + i as u64;
            let (b, k) = (f / beat, f % beat);
            if k >= len {
                continue;
            }
            if self.tick_ph.0 != b {
                let first = (b * self.beat as u64) % self.bar as u64 == 0;
                self.tick_ph = (b, if first { 1760 } else { 1320 }, 0.0);
            }
            let env = 1.0 - k as f32 / len as f32;
            self.tick_ph.2 = prisma::audio::math::fract(self.tick_ph.2 + self.tick_ph.1 as f32 / self.rate as f32);
            let s = if self.tick_ph.2 < 0.5 { 0.25 } else { -0.25 } * env * env * if counting { 1.2 } else { 1.0 };
            self.l[i] += s;
            self.r[i] += s;
        }
    }
}

/// Fine del brano più la coda del riverbero, in fotogrammi a `rate`.
fn length(song: &Song, rate: u32) -> u64 {
    song.ms(song.end()) * rate as u64 / 1000 + rate as u64 * 2
}

/// Mixdown dell'intero brano (stereo, 44,1 kHz): niente ciclo né metronomo.
pub fn render_song(song: &Song) -> Pcm {
    render_at(song, 44_100)
}

pub fn render_at(song: &Song, rate: u32) -> Pcm {
    render_with(song, rate, &mut Bank::new())
}

/// Mixdown con una banca dei campioni (campionatori da file, file audio, cache).
pub fn render_with(song: &Song, rate: u32, bank: &mut Bank) -> Pcm {
    let s = Song { cycle_on: false, click: false, ..song.clone() };
    let mut e = Engine::with(&s, rate, None, bank);
    let mut data = vec![0i16; length(&s, rate) as usize * 2];
    e.render(&mut data);
    Pcm { rate, channels: 2, data }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn small() -> Song {
        let mut s = (TEMPLATES[1].make)();
        // prime due battute: basta per sentire tutto in un test veloce anche in debug
        for t in s.tracks.iter_mut() {
            t.regions.retain(|r| r.at < 2 * 96);
            t.regions.iter_mut().for_each(|r| r.len = r.len.min(2 * 96 - r.at));
        }
        s
    }

    #[test]
    fn render_song_is_loud_clean_and_deterministic() {
        let s = small();
        let a = render_at(&s, 22_050);
        assert_eq!(a.channels, 2);
        assert_eq!(a.frames() as u64, length(&s, 22_050));
        let peak = a.data.iter().map(|x| x.unsigned_abs()).max().unwrap();
        let rms = (a.data.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / a.data.len() as f64).sqrt();
        assert!(peak < 32000, "niente clip: {peak}");
        assert!(rms > 500.0, "si sente: {rms}");
        assert_eq!(render_at(&s, 22_050).data, a.data, "deterministico");
        // muto e solo cambiano il mix
        let mut m = s.clone();
        m.tracks.iter_mut().for_each(|t| t.mute = true);
        assert!(render_at(&m, 22_050).data.iter().all(|&x| x.abs() < 4));
    }

    #[test]
    fn every_patch_and_template_sounds() {
        for (i, p) in PATCHES.iter().enumerate() {
            let mut s = Song::default();
            let kind = if p.voice == Voice::Kit { Kind::Drummer } else { Kind::Inst };
            let t = s.add_track(kind, Some(i as u16));
            s.tracks[t].knobs = [90; 4];
            let body = if p.voice == Voice::Audio { Body::Loop(gen::loops().iter().position(|l| l.audio).unwrap() as u16) } else if kind == Kind::Drummer { Body::Drums(Default::default()) } else { Body::Midi(vec![super::super::Note::new(0, 48, 48, 100), super::super::Note::new(0, 48, 55, 100)]) };
            s.tracks[t].regions.push(Region::new(0, 96, "r", body));
            let pcm = render_at(&s, 16_000);
            let peak = pcm.data.iter().map(|x| x.unsigned_abs()).max().unwrap();
            assert!(peak > 300 && peak < 32000, "{}: {peak}", p.name);
        }
    }

    #[test]
    fn cycle_click_count_and_live_keys() {
        let mut s = small();
        (s.cycle, s.cycle_on, s.click) = ((0, 1), true, true);
        let mut e = Engine::new(&s, 8000, Some(1));
        let mut buf = vec![0i16; 8000 * 2 * 3];
        e.render(&mut buf);
        assert!(e.tick() < 96, "il ciclo torna all'inizio: {}", e.tick());
        e.count_in();
        assert!(e.counting());
        let t = e.tick();
        e.render(&mut buf[..2000]);
        assert_eq!(e.tick(), t, "durante il conteggio la testina è ferma");
        let mut s = Song::default();
        s.add_track(Kind::Inst, None);
        let mut e = Engine::new(&s, 8000, Some(0));
        e.play(60, 100);
        let mut b = vec![0i16; 4000];
        e.render(&mut b);
        assert!(b.iter().any(|x| x.abs() > 300), "la tastiera suona");
    }

    /// Misura: `cargo test --release --features host cpu_four_tracks -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cpu_four_tracks_eight_bars() {
        extern crate std;
        for tpl in 0..TEMPLATES.len() {
            let mut s = (TEMPLATES[tpl].make)();
            s.tracks.truncate(4);
            if s.tracks.len() < 4 {
                continue;
            }
            for t in s.tracks.iter_mut() {
                t.regions.retain(|r| r.at < 8 * 96);
                t.regions.iter_mut().for_each(|r| r.len = r.len.min(8 * 96 - r.at));
            }
            let mut bank = Bank::new();
            let _ = render_with(&s, 44_100, &mut bank); // campioni generati la prima volta
            let t0 = std::time::Instant::now();
            let p = render_with(&s, 44_100, &mut bank);
            let dt = t0.elapsed().as_secs_f64();
            let secs = p.frames() as f64 / 44_100.0;
            std::println!("{}: {} — {:.2} s di audio in {:.3} s = {:.1}% di un core ({:.0}× tempo reale)", TEMPLATES[tpl].name, s.tracks.iter().map(|t| t.patch().name).collect::<Vec<_>>().join(", "), secs, dt, dt / secs * 100.0, secs / dt);
        }
    }
}
