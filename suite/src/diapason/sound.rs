//! Il suono del brano: libreria dei suoni (`PATCHES`), Smart Controls, effetti di traccia,
//! e il motore che monta tutto su `prisma::audio::mix::Mixer`. Lo stesso `Engine` suona in
//! tempo reale (desk, a blocchi, con ciclo, metronomo, conteggio e tastiera dal vivo) e
//! offline (`render_song`). Riverbero ed eco sono due bus comuni con mandate per traccia;
//! sul master un limitatore a -1 dBFS: niente distorsione digitale.
use super::deck::Watch;
use super::deck::{Change, Deck, Direct, Ears, Fader, Hands, Keys, Lane, Mark, Mic, Order, Place, Stage, Wire, BLOCK, MARKS};
use super::{gen, plugin, Amp, Body, Fx, Kind, Region, Song, Track, EQ_HZ, TPQ};
use alloc::{boxed::Box, collections::VecDeque, string::String, sync::Arc, vec, vec::Vec};
use prisma::audio::dsp::{self, Effect};
use prisma::audio::math::db;
use prisma::audio::mix::{Clip, Source, Track as Channel};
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
    /// Lo strumento registrato (docs/diapason.md §4) che ne prende il posto, quando è sul disco: il file nella raccolta.
    pub fn recorded(&self) -> Option<&'static str> {
        Some(match self.name {
            "Pianoforte a coda" | "Pianoforte intimo" | "Pianoforte pop" => "pianoforte.sfz",
            "Piano elettrico" | "Piano elettrico vintage" => "rhodes.sfz",
            "Chitarra acustica" => "chitarra.sfz",
            "Chitarra pulita" | "Chitarra crunch" | "Chitarra solista" | "Chitarra jazz" => "elettrica.sfz",
            "Basso elettrico" | "Basso amplificato" => "basso.sfz",
            "Archi" | "Archi da camera" | "Violoncello" => "archi.sfz",
            "Archi pizzicato" => "pizzicato.sfz",
            "Arpa" => "arpa.sfz",
            "Flauto" => "flauto.sfz",
            "Clarinetto" => "clarinetto.sfz",
            "Sezione fiati" => "fiati.sfz",
            "Trombone" => "trombone.sfz",
            "Corno" => "corno.sfz",
            "Sax tenore" => "sassofono.sfz",
            "Batteria Studio" | "Batteria Lo-fi" => "batteria.sfz",
            _ => return None,
        })
    }
    pub fn fx(&self) -> Fx {
        Fx { eq_on: self.eq != [0; 4], eq: self.eq, comp: self.comp, reverb: self.reverb, echo: 0, amp: self.amp.map(Amp::new) }
    }
}

/// Categorie della libreria, nell'ordine della barra laterale.
/// Quanto si apre di un campione che qualcuno suona dal vivo: cinque secondi, l'ultimo che si spegne.
const HELD: usize = 5 * 48_000;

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
    p("Sax tenore", 6, Voice::Brass(3), [Tone, Comp, Echo, Room], None, [0, 0, 1, 0], 20, 20),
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
    if let Some(z) = bank.zones(t) {
        return Some(if t.kind == Kind::Drummer { Box::new(phys::DrumKit::new(rate, z)) } else { Box::new(synth::shared_sampler(rate, z, 32)) });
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

/// Un campione da aprire: quale zona, per quanti fotogrammi, e se è il brano a volerlo.
type Zone = (usize, usize, bool);

/// Cache dei suoni a campioni: pianoforte e batterie generati alla prima richiesta (per
/// frequenza), strumenti caricati da file (SF2, SFZ, Quick Sampler) e file audio delle
/// regioni (decodificati e poi adattati al brano: tempo, altezza, intonazione).
#[derive(Default, Clone)]
pub struct Bank {
    gen: Vec<(u8, u32, Arc<[Sample]>)>,
    user: Vec<(String, Arc<[Sample]>)>,
    /// Strumenti SFZ: di ogni zona il percorso del campione, e quanti fotogrammi se ne sono aperti.
    maps: Vec<(String, Vec<(String, usize)>)>,
    /// Strumenti registrati del sistema: quelli che il brano usa, quelli pronti, quelli che non si sono potuti
    /// aprire, e i campioni ancora da aprire.
    asked: Vec<&'static str>,
    recorded: Vec<&'static str>,
    failed: Vec<&'static str>,
    todo: Vec<(&'static str, Zone)>,
    /// Lo strumento che si apre intero, perché qualcuno lo suona; e se lasciarlo, che la memoria serve ad altro.
    whole: Option<&'static str>,
    tight: bool,
    /// I campioni appena aperti: entrano nello strumento tutti insieme, che ogni volta le note si interrompono.
    draft: Option<(String, Vec<Sample>)>,
    /// I file audio, e di quanto vanno abbassati (`Nastro::volume`); quante volte sono cambiati.
    files: Vec<(String, Arc<Pcm>, f32)>,
    aperti: u32,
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
    /// I campioni che suonano la traccia: i suoi, o quelli dello strumento registrato se è pronto.
    pub fn zones(&self, t: &Track) -> Option<Arc<[Sample]>> {
        let own = t.sampler.as_deref();
        own.or_else(|| t.patch().recorded().filter(|n| self.recorded.contains(n))).and_then(|n| self.sampler(n))
    }
    pub fn add_sampler(&mut self, name: &str, zones: Vec<Sample>) {
        self.user.retain(|u| u.0 != name);
        self.user.push((name.into(), zones.into()));
    }
    pub fn file(&self, path: &str) -> Option<Arc<Pcm>> {
        self.files.iter().find(|f| f.0 == path).map(|f| f.1.clone())
    }
    pub fn add_file(&mut self, path: &str, p: Pcm) {
        self.metti_file(path, p, 1.0);
    }
    pub fn add_tape(&mut self, path: &str, n: super::Nastro) {
        let v = n.volume();
        self.metti_file(path, n.pcm, v);
    }
    fn metti_file(&mut self, path: &str, p: Pcm, vol: f32) {
        self.togli_file(path);
        self.files.push((path.into(), Arc::new(p), vol));
        self.aperti += 1;
    }
    fn togli_file(&mut self, path: &str) {
        self.files.retain(|f| f.0 != path);
        self.audio.retain(|a| a.0.split('|').next() != Some(path));
    }
    /// Lascia i file audio che non servono più, quando la memoria serve ad altro.
    pub fn lascia_file(&mut self, serve: impl Fn(&str) -> bool) {
        self.files.retain(|f| serve(&f.0));
        self.audio.clear();
    }

    /// Carica quello che manca al brano: campionatori e file audio. `read` dà i byte di un
    /// percorso (sull'host il disco, nella scrivania il file system).
    pub fn prepare(&mut self, song: &Song, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        for s in &song.samplers {
            if s.path.to_lowercase().ends_with(".sfz") {
                let need = self.need(song, &s.name, &s.path, [false; 2], read);
                if !need.is_some_and(|v| v.into_iter().fold(true, |ok, i| self.open(&s.name, &s.path, i, read) && ok)) {
                    self.missing.push(s.path.clone());
                }
                self.publish();
                continue;
            }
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
                match read(&p).and_then(|b| super::Nastro::apri(&b)) {
                    Some(n) => self.add_tape(&p, n),
                    None => self.missing.push(p),
                }
            }
        }
    }

    /// Gli strumenti registrati che il brano chiede: legge le mappe e segna i campioni da aprire, che `step`
    /// apre uno per volta. Finché ne manca uno la traccia tiene il suono calcolato; `read` riceve il nome nella raccolta.
    /// Lo strumento della traccia `live`, che qualcuno suona adesso, si apre per ogni tasto.
    pub fn record(&mut self, song: &Song, live: Option<usize>, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        self.todo.clear();
        self.publish();
        let live = live.and_then(|i| song.tracks.get(i)).filter(|t| t.sampler.is_none()).and_then(|t| t.patch().recorded());
        // Quello di prima resta intero finché il posto non serve.
        let tight = core::mem::take(&mut self.tight);
        let old = self.whole.filter(|_| live != self.whole && (live.is_some() || tight));
        if old.is_some() || live.is_some() {
            self.whole = live;
        }
        let mut names: Vec<&str> = song.tracks.iter().filter(|t| t.sampler.is_none()).filter_map(|t| t.patch().recorded()).collect();
        names.sort_unstable();
        names.dedup();
        if names != self.asked {
            // Quelli che il brano non usa più lasciano il posto agli altri.
            for n in core::mem::take(&mut self.asked).into_iter().filter(|n| !names.contains(n)) {
                self.forget(n);
            }
            self.asked = names.clone();
            self.failed.clear();
        }
        names.retain(|n| !self.failed.contains(n));
        for n in names {
            match self.need(song, n, n, [live == Some(n), old == Some(n)], read) {
                Some(v) if v.is_empty() && !self.recorded.contains(&n) => self.recorded.push(n),
                Some(v) => self.todo.extend(v.into_iter().map(|i| (n, i))),
                None => self.failed.push(n),
            }
        }
        // Prima il brano, poi il resto di ciò che si suona.
        self.todo.sort_by_key(|t| t.1 .2);
    }
    /// Apre il prossimo campione. `Some(true)`: uno strumento è pronto; `None`: non c'è più niente da aprire.
    pub fn step(&mut self, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Option<bool> {
        let (n, i) = self.todo.pop()?;
        if !self.open(n, n, i, read) {
            // Un campione che non si legge (manca la memoria): lo strumento resta quello di prima. A chi suona dal
            // vivo bastano quelli aperti: ogni tasto prende il più vicino.
            self.todo.retain(|t| t.0 != n);
            if !i.2 && self.draft.as_ref().is_some_and(|d| d.1.iter().any(|z| !z.empty())) {
                if !self.recorded.contains(&n) {
                    self.recorded.push(n);
                }
            } else if !self.recorded.contains(&n) {
                self.forget(n);
                self.failed.push(n);
            }
            self.publish();
            return Some(false);
        }
        let done = !self.todo.iter().any(|t| t.0 == n && (t.1 .2 || !i.2));
        if done {
            self.publish();
        }
        if done && !self.recorded.contains(&n) {
            self.recorded.push(n);
        }
        Some(done)
    }
    fn forget(&mut self, name: &str) {
        self.recorded.retain(|n| *n != name);
        self.user.retain(|u| u.0 != name);
        self.maps.retain(|m| m.0 != name);
    }
    /// Lo strumento registrato della traccia non si è potuto aprire.
    pub fn failed(&self, t: &Track) -> bool {
        t.patch().recorded().is_some_and(|n| self.failed.contains(&n))
    }
    /// Il prossimo `record` riprova anche quelli.
    pub fn retry(&mut self) {
        self.failed.clear();
        self.tight = true;
    }
    /// Quanti campioni restano da aprire.
    pub fn left(&self) -> usize {
        self.todo.len()
    }

    /// I campioni di uno strumento SFZ che il brano suona e che mancano ancora, ognuno coi fotogrammi che servono
    /// alla sua nota più lunga; la prima volta ne legge la mappa. `None` se non si legge. `all`: li vuole tutti;
    /// `less`: lascia andare quelli che il brano non suona.
    fn need(&mut self, song: &Song, name: &str, path: &str, [all, less]: [bool; 2], read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Option<Vec<Zone>> {
        if self.sampler(name).is_none() {
            let z = prisma::audio::sfz::zones(&String::from_utf8(read(path)?).ok()?).ok()?;
            let (mut z, p): (Vec<Sample>, Vec<(String, usize)>) = z.into_iter().map(|(z, p)| (z, (p, 0))).unzip();
            if self.asked.iter().any(|a| *a == name) {
                z.iter_mut().for_each(|z| human(name, z));
            }
            self.maps.retain(|m| m.0 != name);
            self.maps.push((name.into(), p));
            self.add_sampler(name, z);
        }
        let (z, m) = (self.sampler(name)?, &self.maps.iter().find(|m| m.0 == name)?.1);
        // Per ogni nota e forza, i secondi più lunghi.
        let mut on = vec![0f32; 128 * 128];
        for t in song.tracks.iter().filter(|t| t.sampler.as_deref().or(t.patch().recorded()) == Some(name)) {
            for n in t.regions.iter().flat_map(|r| plugin::midi(&t.fxs, song, gen::notes(song, r))) {
                let o = &mut on[(n.key as usize & 127) * 128 + (n.vel as usize & 127)];
                *o = o.max(song.ms(n.len) as f32 / 1000.0 + 0.01);
            }
        }
        let mut need = vec![0; z.len()];
        for (kv, &sec) in on.iter().enumerate().filter(|o| *o.1 > 0.0) {
            let (k, v) = ((kv / 128) as u8, (kv % 128) as u8);
            let mut any = false;
            let mut ask = |i: usize| {
                // Fino a -80 dB dopo il rilascio, all'altezza della nota; un anello vuole tutto il campione.
                let step = prisma::audio::math::exp2((k as f32 - z[i].root as f32 + z[i].tune) / 12.0);
                let n = if z[i].looped.is_some() { usize::MAX } else { ((sec + z[i].adsr.r * 1.4) * step * 48_000.0) as usize };
                need[i] = need[i].max(n);
            };
            (0..z.len()).filter(|&i| z[i].covers(k, v)).for_each(|i| {
                any = true;
                ask(i);
            });
            if let Some(i) = (!any).then(|| synth::nearest(&z, k, v, |_| true)).flatten() {
                ask(i);
            }
        }
        if less && need.iter().zip(m).any(|(&n, m)| n == 0 && m.1 > 0) {
            let mut v = z.to_vec();
            let m = &mut self.maps.iter_mut().find(|m| m.0 == name)?.1;
            for i in (0..v.len()).filter(|&i| need[i] == 0) {
                (v[i].pcm, m[i].1) = (Arc::new(Pcm { rate: 48_000, channels: 1, data: Vec::new() }), 0);
            }
            self.add_sampler(name, v);
        }
        let m = &self.maps.iter().find(|m| m.0 == name)?.1;
        // Più tasti possono usare lo stesso file: lo si apre lungo per tutti.
        let far = |i: usize| (0..z.len()).filter(|&j| m[j].0 == m[i].0).map(|j| need[j].max(if all { HELD } else { 0 })).max().unwrap_or(0);
        let long = |i: usize| if all && z[i].looped.is_some() { usize::MAX } else { far(i) };
        let mut v: Vec<Zone> = (0..z.len()).filter(|&i| all || need[i] > 0).map(|i| (i, long(i), need[i] > 0)).filter(|&(i, n, _)| m[i].1 < n).collect();
        // `step` comincia dal fondo: quelli del brano, poi un colpo a mezza forza per ogni tasto, poi gli altri.
        v.sort_by_key(|&(i, _, song)| (song, z[i].covers(z[i].lo, 90), z[i].seq.0 < 2));
        Some(v)
    }

    /// I campioni aperti entrano nello strumento.
    fn publish(&mut self) {
        if let Some((n, z)) = self.draft.take() {
            if let Some(u) = self.user.iter_mut().find(|u| u.0 == n) {
                u.1 = z.into();
            }
        }
    }

    /// Apre un campione di uno strumento, per `n` fotogrammi; quelli già aperti da un altro tasto si riusano.
    fn open(&mut self, name: &str, path: &str, (i, n, _): Zone, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> bool {
        if self.draft.as_ref().is_none_or(|d| d.0 != name) {
            self.publish();
            self.draft = self.sampler(name).map(|z| (name.into(), z.to_vec()));
        }
        let (Some((_, z)), Some(m)) = (&mut self.draft, self.maps.iter_mut().find(|m| m.0 == name)) else { return true };
        let dir = path.rsplit_once('/').map_or("", |d| &path[..=d.0.len()]);
        let twin = (0..z.len()).find(|&j| m.1[j].0 == m.1[i].0 && m.1[j].1 >= n).map(|j| (z[j].pcm.clone(), m.1[j].1));
        let Some((pcm, long)) = twin.or_else(|| {
            let b = read(&alloc::format!("{dir}{}", m.1[i].0.trim_start_matches("./")))?;
            first(&b, n).map(|(p, long)| (Arc::new(p), long))
        }) else { return false };
        z[i].fill(pcm);
        m.1[i].1 = long;
        true
    }

    /// Il file di una regione audio pronto per il motore: alla frequenza `rate`, adattato
    /// al tempo del brano (Flex), trasposto e intonato. Calcolato una volta e tenuto; se è già come serve, è il file.
    /// Col volume a cui va suonato.
    pub fn region_audio(&mut self, song: &Song, a: &super::AudioRef, shift: i8, rate: u32) -> Option<(Arc<Pcm>, f32)> {
        let (_, src, vol) = self.files.iter().find(|f| f.0 == a.path)?.clone();
        let tempo = a.flex && a.bpm > 0 && a.bpm as u32 != song.bpm;
        if src.rate == rate && src.channels <= 2 && !tempo && shift == 0 && a.tune == 0 {
            return Some((src, vol));
        }
        let key = alloc::format!("{}|{rate}|{}|{}|{shift}|{}|{}|{}|{}", a.path, song.bpm, a.bpm, a.tune, a.flex as u8, song.key, song.minor as u8);
        if let Some(x) = self.audio.iter().find(|x| x.0 == key) {
            return Some((x.1.clone(), vol));
        }
        let mut p = prisma::audio::resample::resample(&src, rate, prisma::audio::resample::Quality::Fast).ok()?;
        if p.channels == 1 {
            p = Pcm { rate, channels: 2, data: p.data.iter().flat_map(|&s| [s, s]).collect() };
        }
        if tempo {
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
        Some((p, vol))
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
    if !matches!(t.kind, Kind::Master | Kind::Bus) {
        for (i, &kn) in t.patch().knobs.iter().enumerate() {
            let x = t.knobs[i];
            let on = x > 0;
            match kn {
                Tone if x != 50 => v.push(Box::new(plugin::points(rate, &[(2.0, 3000.0, k(x) * 9.0, 1.0), (1.0, 200.0, -k(x) * 3.0, 1.0)]))),
                Tremolo if on => v.push(Box::new(plugin::sway(rate, 3.0, 4.5, x as f32 / 1.3, 1.0, &[("largo", 0.0)]))),
                Chorus if on => v.push(Box::new(plugin::sway(rate, 0.0, 0.8, 50.0, x as f32 / 200.0, &[]))),
                // Spinge poco: basta il calcolo diretto, che pesa un terzo.
                Drive if on => v.push(Box::new(prisma::audio::fx::ready("saturazione", rate, bpm, 1.0, &[("tipo", 1.0), ("spinta", x as f32 * 0.25), ("precisione", 1.0)]))),
                Crush if x > 50 => v.push(Box::new(dsp::Crusher::new(16.0 - (x - 50) as f32 / 5.0, 1.0 + (x - 50) as f32 / 12.0))),
                Comp if on => v.push(Box::new(plugin::squeeze(rate, [-(x as f32) * 0.3, 1.5 + x as f32 / 25.0, 10.0, 120.0, x as f32 * 0.08]))),
                _ => {}
            }
        }
    }
    let f = &t.fx;
    if let Some(a) = f.amp {
        v.push(plugin::head(rate, a.model, [a.gain, a.bass, a.mid, a.treble, a.presence, a.master].map(|x| x as f32)));
    }
    if f.eq_on {
        v.push(Box::new(eq(f, rate)));
    }
    if f.comp > 0 {
        v.push(Box::new(plugin::squeeze(rate, [-(f.comp as f32) * 0.3, 1.5 + f.comp as f32 / 20.0, 10.0, 120.0, f.comp as f32 * 0.1])));
    }
    v.extend(plugin::effects(&t.fxs, rate, bpm));
    v
}

/// EQ a quattro bande della traccia (anche per disegnare la curva).
pub fn eq(f: &Fx, rate: f32) -> prisma::audio::fx::Fx {
    let shape = [1.0, 0.0, 0.0, 2.0];
    let bands: [_; 4] = core::array::from_fn(|i| (shape[i], EQ_HZ[i], f.eq[i] as f32, if i % 3 == 0 { 1.0 } else { 1.4 }));
    plugin::points(rate, &bands)
}

/// Volume del fader (0..=100, 80 = 0 dB, 100 = +6 dB) in guadagno.
pub fn gain(v: u8) -> f32 {
    if v == 0 { 0.0 } else { db((v as f32 - 80.0) * 0.3) }
}

// ---------------------------------------------------------------- motore

/// Chi prepara: il brano com'era all'ultima modifica, e ciò che serve per capire la prossima.
struct Prep {
    rate: u32,
    song: Song,
    live: Option<usize>,
    /// Per traccia: la coda della tastiera, e se le note sono montate (chi tace si monta quando torna).
    keys: Vec<Arc<Keys>>,
    ready: Vec<bool>,
    /// Per traccia: i campioni che suona, per accorgersi che la banca ne ha aperti altri.
    zones: Vec<Option<Arc<[Sample]>>>,
    /// Quanti file audio aveva aperto la banca l'ultima volta.
    aperti: u32,
    /// Solo una traccia, da suonare adesso (`Engine::direct`).
    hands: Option<Hands>,
    /// Gli effetti saltati perché fanno aspettare: della traccia, della sala, dell'eco, e tutti insieme.
    slow: [Vec<&'static str>; 3],
    skipped: Vec<&'static str>,
}

/// Il brano montato: prepara i suoni e li dà al `Deck`, che li suona. Ogni modifica si passa a `update`, anche
/// mentre suona: si rifà solo ciò che è cambiato, e il resto non se ne accorge.
pub struct Engine {
    prep: Prep,
    deck: Box<Deck>,
}

/// Un effetto che ascolta e basta.
struct Orecchio(dsp::Loudness);
impl Effect for Orecchio {
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.0.push(l, r);
    }
    fn reset(&mut self) {}
    fn probe(&self) -> Option<dsp::Probe> {
        Some(dsp::Probe { gain: self.0.integrated(), ..Default::default() })
    }
}

impl Engine {
    /// Monta il brano: `live` è la traccia che riceve le note dalla tastiera. I suoni a
    /// campioni si generano qui (una banca usa e getta): meglio `with` con una banca tenuta.
    pub fn new(song: &Song, rate: u32, live: Option<usize>) -> Engine {
        Engine::with(song, rate, live, &mut Bank::new())
    }

    pub fn with(song: &Song, rate: u32, live: Option<usize>, bank: &mut Bank) -> Engine {
        Engine::make(song, rate, live, None, bank)
    }

    /// La traccia `i` da suonare o cantare adesso, dentro il giro della scheda: solo lei, col suo strumento o con ciò
    /// che entra, e gli effetti che non fanno aspettare (al massimo un millesimo). Il resto del brano lo suona un altro
    /// motore, calcolato in anticipo. A `Remote::update` si passa sempre il brano intero.
    pub fn direct(song: &Song, i: usize, rate: u32, bank: &mut Bank) -> (Remote, Direct) {
        let hands = (Arc::new(Mic::new(BLOCK)), Arc::new(Keys::new(256)));
        let (remote, stage) = Engine::make(&alone(song, i), rate, Some(0), Some(hands.clone()), bank).split();
        (remote, Direct { stage, hands })
    }

    fn make(song: &Song, rate: u32, live: Option<usize>, hands: Option<Hands>, bank: &mut Bank) -> Engine {
        let mut deck = Box::new(Deck::new(song, rate));
        let mut prep = Prep { rate, song: Song::default(), live, keys: Vec::new(), ready: Vec::new(), zones: Vec::new(), aperti: 0, hands, slow: Default::default(), skipped: Vec::new() };
        deck.take(Box::new(prep.change(song, true, bank)));
        deck.spent.clear();
        Engine { prep, deck }
    }

    /// Il brano com'è adesso. La testina, le code e le note delle tracce rimaste uguali non si interrompono; solo
    /// un altro tempo o un'altra metrica rimontano tutto, dallo stesso punto.
    pub fn update(&mut self, song: &Song, live: Option<usize>, bank: &mut Bank) {
        self.deck.spent.clear();
        match self.prep.update(song, live, bank) {
            Some(Order::Change(c)) => self.deck.take(c),
            Some(Order::Deck(mut d)) => {
                d.seek(self.tick());
                self.deck = d;
            }
            _ => {}
        }
    }

    /// Divide il motore: `Remote` resta a chi disegna, `Stage` va al processore che suona.
    pub fn split(self) -> (Remote, Stage) {
        let wire = Wire::new();
        let mark = || Box::new(Mark { tracks: Vec::with_capacity(self.prep.song.tracks.len() + 8), ..Mark::default() });
        let blank = (0..MARKS).map(|_| mark()).collect();
        (Remote { prep: self.prep, wire: wire.clone(), marks: VecDeque::new() }, Stage { deck: self.deck, wire, at: 0, blank, watch: None })
    }

    pub fn rate(&self) -> u32 {
        self.prep.rate
    }
    /// Posizione attuale in tick.
    pub fn tick(&self) -> u32 {
        self.deck.tick()
    }
    pub fn seek(&mut self, t: u32) {
        self.deck.seek(t);
    }
    /// Una battuta di conteggio prima di partire.
    pub fn count_in(&mut self) {
        self.deck.count_in();
    }
    pub fn counting(&self) -> bool {
        self.deck.counting()
    }
    /// Nota dal vivo sulla traccia `live` (intensità 0 = rilascio).
    pub fn play(&mut self, key: u8, vel: u8) {
        self.prep.play(key, vel);
    }
    /// Picchi (dB, sinistro e destro) delle tracce del brano e del master, per gli strumenti.
    pub fn meters(&self) -> (Vec<[f32; 2]>, [f32; 2]) {
        let (tracks, master) = self.deck.meters();
        (tracks.collect(), master)
    }
    /// Riempie `out` (L,R interlacciati, i16) e avanza la testina.
    pub fn render(&mut self, out: &mut [i16]) {
        self.deck.render(out, |x| (x * 32767.0).clamp(-32767.0, 32767.0) as i16);
    }
    /// Come `render`, coi campioni come li fa il mixer: per i file.
    pub fn render_f32(&mut self, out: &mut [f32]) {
        self.deck.render(out, |x| x);
    }
    /// Da adesso ascolta anche com'è il brano prima degli effetti dell'uscita.
    pub fn origlia(&mut self, rate: u32) {
        self.deck.mix.master.fx.insert(0, Box::new(Orecchio(dsp::Loudness::new(rate, 2))));
    }
    /// E quanto forte sarebbe da solo, in LUFS.
    pub fn origliato(&self) -> Option<f32> {
        let m = &self.deck.mix.master;
        Some(m.fx.first()?.probe()?.gain + prisma::audio::math::to_db(m.gain))
    }
    /// Le misure di un effetto, dopo un `render`.
    pub fn guarda(&mut self, w: Watch) -> Option<dsp::Probe> {
        self.deck.watched(w).and_then(|e| e.probe())
    }
    /// Di quanti fotogrammi gli effetti fanno arrivare tardi il suono.
    pub fn ritardo(&self) -> usize {
        self.deck.late as usize
    }
}

/// Il motore dalla parte di chi disegna, quando suona un altro processore (`Engine::split`): manda le modifiche
/// e sa che cosa si sente adesso.
pub struct Remote {
    prep: Prep,
    wire: Arc<Wire>,
    marks: VecDeque<Box<Mark>>,
}

impl Remote {
    /// Come `Engine::update`. Falso se chi suona non ha ancora preso le modifiche di prima: si riprova.
    pub fn update(&mut self, song: &Song, live: Option<usize>, bank: &mut Bank) -> bool {
        self.collect();
        // Il posto dei fogli in bianco che tornano resta libero.
        let ok = self.wire.to.room() > MARKS;
        if let Some(o) = ok.then(|| self.prep.update(song, live, bank)).flatten() {
            self.wire.to.push(o);
        }
        ok
    }

    /// Riparte da `t`, e i fotogrammi di `heard` da zero. Solo mentre chi suona è fermo.
    pub fn seek(&mut self, t: u32) {
        self.collect();
        while let Some(m) = self.marks.pop_front() {
            self.recycle(m);
        }
        self.wire.to.push(Order::Seek(t));
    }

    /// Dopo `seek`: prima di partire una battuta di conteggio, che in `heard` si conta.
    pub fn count_in(&mut self) {
        self.wire.to.push(Order::Count);
    }

    pub fn play(&mut self, key: u8, vel: u8) {
        self.prep.play(key, vel);
    }

    /// Dal vivo: i nomi degli effetti che non si sentono, perché farebbero aspettare.
    pub fn slow(&self) -> &[&'static str] {
        &self.prep.skipped
    }

    /// L'effetto che si sta guardando: le sue misure arrivano in `Mark::probe`.
    pub fn guarda(&mut self, w: Option<Watch>) {
        self.wire.to.push(Order::Watch(w));
    }

    /// Che cosa si sente al fotogramma `now` da quando si è partiti.
    pub fn heard(&mut self, now: u64) -> Option<&Mark> {
        self.collect();
        while self.marks.get(1).is_some_and(|m| m.at <= now) {
            if let Some(m) = self.marks.pop_front() {
                self.recycle(m);
            }
        }
        self.marks.front().map(|m| &**m)
    }

    fn recycle(&self, mut m: Box<Mark>) {
        m.tracks.clear();
        m.tracks.reserve(self.prep.song.tracks.len());
        self.wire.to.push(Order::Mark(m));
    }

    /// Prende ciò che torna: i fogli scritti si tengono, il resto si butta qui.
    fn collect(&mut self) {
        while let Some(o) = self.wire.back.pop() {
            if let Order::Mark(m) = o {
                self.marks.push_back(m);
            }
        }
    }
}

impl Prep {
    fn play(&self, key: u8, vel: u8) {
        if let Some(q) = self.live.and_then(|i| self.keys.get(i)) {
            q.push((key as u32) << 8 | vel as u32);
        }
    }

    /// Che cosa mandare a chi suona perché il brano diventi `song`: niente, una modifica, o un motore nuovo.
    fn update(&mut self, song: &Song, live: Option<usize>, bank: &mut Bank) -> Option<Order> {
        let one;
        let (song, live) = if self.hands.is_some() {
            one = alone(song, live?);
            (&one, Some(0))
        } else {
            (song, live)
        };
        if (song.bpm, song.sig) != (self.song.bpm, self.song.sig) {
            let e = Engine::make(song, self.rate, live, self.hands.clone(), bank);
            *self = e.prep;
            return Some(Order::Deck(e.deck));
        }
        self.live = live;
        let more = !song.tracks.iter().zip(&self.zones).all(|(t, z)| same_zones(z, &bank.zones(t)));
        let more = more || self.aperti != bank.aperti && song.tracks.iter().any(di_file);
        (more || *song != self.song).then(|| Order::Change(Box::new(self.change(song, false, bank))))
    }

    /// Che cosa cambia dal brano di adesso a `new`, già pronto da suonare. `all`: è la prima volta.
    fn change(&mut self, new: &Song, all: bool, bank: &mut Bank) -> Change {
        let (rate, old) = (self.rate as f32, &self.song);
        let to_f = |t: u32| frames(new.bpm, self.rate, t);
        let bpm = new.bpm as f32;
        let from = places(&old.tracks, &new.tracks);
        let moved = from.len() != old.tracks.len() || from.iter().enumerate().any(|(i, f)| *f != Some(i));
        let mut c = Change {
            moves: moved.then(|| (from.clone(), from.iter().map(|_| Channel::new(rate, BLOCK)).collect())),
            cycle: new.cycle_on.then(|| (to_f(new.cycle.0 * new.bar()), to_f(new.cycle.1 * new.bar()))).filter(|c| c.1 > c.0),
            click: new.click,
            master: (gain(new.master.vol), new.master.auto_vol.iter().map(|p| (to_f(p.0), gain(p.1))).collect()),
            ..Change::default()
        };
        let (mut keys, mut ready, mut zones) = (Vec::new(), Vec::new(), Vec::new());
        for (i, t) in new.tracks.iter().enumerate() {
            let was = from[i].map(|k| &old.tracks[k]);
            let sg = super::studio::stack_gain(new, t);
            c.faders.push(Fader { gain: gain(t.vol) * sg, pan: t.pan as f32 / 50.0, mute: t.mute, solo: t.solo, sends: [t.fx.reverb as f32 / 100.0 * 0.7, t.fx.echo as f32 / 100.0 * 0.6] });
            let mut pts: Vec<u32> = t.auto_vol.iter().map(|p| p.0).chain(t.auto_pan.iter().map(|p| p.0)).collect();
            pts.sort_unstable();
            pts.dedup();
            c.auto.push(pts.iter().map(|&p| (to_f(p), gain(t.vol_at(p)) * sg, t.pan_at(p) as f32 / 50.0)).collect());
            if was.is_none_or(|w| !same_effects(w, t)) {
                let mut v = effects(t, rate, bpm);
                if self.hands.is_some() {
                    self.slow[0] = hurry(&mut v, rate);
                }
                c.chains.push((Place::Track(i), v));
            }
            // tracce mute (o escluse dal solo): niente da suonare
            let audible = !t.mute && (!new.solo_any() || t.solo);
            let had = from[i].is_some_and(|k| self.ready[k]);
            let same = was.is_some_and(|w| same_sound(w, t)) && (old.key, old.minor) == (new.key, new.minor) && (t.sampler.is_none() || old.samplers == new.samplers);
            zones.push(bank.zones(t));
            let same = same && from[i].is_some_and(|k| same_zones(&self.zones[k], &zones[i])) && (self.aperti == bank.aperti || !di_file(t));
            ready.push(had && same || audible);
            let fresh = || Arc::new(Keys::new(64));
            let mut q = from[i].map_or_else(fresh, |k| self.keys[k].clone());
            if audible && !(had && same) {
                q = self.hands.as_ref().map_or_else(fresh, |h| h.1.clone());
                let (part, clips) = sounds(new, t, self.rate, bank);
                let source = match (part, &self.hands) {
                    (Some(part), _) => Some(Box::new(Lane { part, keys: q.clone() }) as Box<dyn Source>),
                    (None, Some(h)) => Some(Box::new(Ears(h.0.clone())) as Box<dyn Source>),
                    _ => None,
                };
                c.parts.push((i, source, clips));
            } else if had && !same {
                c.parts.push((i, None, Vec::new()));
            }
            keys.push(q);
        }
        // La sala ha poca uscita di suo: si raddoppia.
        for (b, t) in new.buses.iter().enumerate() {
            c.buses[b] = (gain(t.vol) * [2.0, 1.0][b], t.mute);
            if all || !same_effects(&old.buses[b], t) {
                let mut v = effects(t, rate, bpm);
                if self.hands.is_some() {
                    self.slow[1 + b] = hurry(&mut v, rate);
                }
                c.chains.push((Place::Bus(b), v));
            }
        }
        if all || !same_effects(&old.master, &new.master) {
            let mut v = effects(&new.master, rate, bpm);
            if self.hands.is_none() {
                v.push(Box::new(plugin::ceiling(rate, 0.0, -1.0, 80.0)));
            }
            c.chains.push((Place::Master, v));
        }
        self.skipped = self.slow.concat();
        (self.keys, self.ready, self.zones, self.aperti, self.song) = (keys, ready, zones, bank.aperti, new.clone());
        c
    }
}

/// Il brano con la sola traccia `i`, senza ciò che ha già registrato: ciò che serve per suonarla adesso.
fn alone(song: &Song, i: usize) -> Song {
    let t = &song.tracks[i];
    let bare = |t: &Track| Track { name: t.name.clone(), fx: t.fx.clone(), fxs: t.fxs.clone(), sampler: t.sampler.clone(), regions: Vec::new(), prove: Vec::new(), segni: Vec::new(), auto_vol: Vec::new(), auto_pan: Vec::new(), mute: false, solo: false, ..*t };
    let master = Track { vol: song.master.vol, ..Track::new(Kind::Master, 0) };
    let Song { bpm, key, minor, sig, .. } = *song;
    Song { bpm, key, minor, sig, buses: song.buses.clone(), tracks: vec![bare(t)], master, samplers: song.samplers.clone(), stacks: song.stacks.clone(), ..Song::default() }
}

/// Gli effetti come servono a chi suona dal vivo: nessuno guarda avanti, e chi arriva comunque tardi più di un
/// millesimo si salta. Dice quali.
fn hurry(v: &mut Vec<Box<dyn Effect>>, rate: f32) -> Vec<&'static str> {
    let mut slow = Vec::new();
    v.retain_mut(|e| {
        e.hurry();
        let ok = e.delay() as f32 <= rate / 1000.0;
        if !ok {
            slow.push(e.knobs().and_then(|k| prisma::audio::fx::find(k.id)).map_or("Effetto", |i| i.name));
        }
        ok
    });
    slow
}

/// Tick in fotogrammi, per eccesso: tornando indietro (`Deck::tick`) si ritrova lo stesso tick.
pub(super) fn frames(bpm: u32, rate: u32, t: u32) -> u64 {
    (t as u64 * rate as u64 * 60).div_ceil(bpm.max(1) as u64 * TPQ as u64)
}

/// Da dove viene ogni traccia: chi è rimasto com'era e dov'era, chi si è solo spostato, chi è cambiato sul posto.
fn places(old: &[Track], new: &[Track]) -> Vec<Option<usize>> {
    let mut from: Vec<Option<usize>> = new.iter().enumerate().map(|(i, t)| Some(i).filter(|&i| old.get(i) == Some(t))).collect();
    let mut left: Vec<usize> = (0..old.len()).filter(|k| from.get(*k).is_none_or(Option::is_none)).collect();
    for equal in [true, false] {
        for i in 0..new.len() {
            if from[i].is_none() {
                let at = left.iter().position(|&k| if equal { old[k] == new[i] } else { k == i });
                from[i] = at.map(|at| left.remove(at));
            }
        }
    }
    from
}

/// Nessuno suona due volte lo stesso colpo: di quanto cambiano l'altezza (centesimi; i martelli del pianoforte non la
/// cambiano), la forza (dB) e la chiarezza (ottave). E chi suona più piano di com'è stato registrato il campione
/// suona anche più scuro.
fn human(name: &str, z: &mut Sample) {
    let (cents, db, bright) = match name {
        "pianoforte.sfz" => (0.0, 0.4, 0.15),
        "batteria.sfz" => (12.0, 0.9, 0.3),
        "archi.sfz" | "flauto.sfz" => (4.0, 0.5, 0.2),
        _ => (3.0, 0.7, 0.25),
    };
    z.random = [cents / 100.0, db, bright];
    z.dark = (24_000.0 * prisma::audio::math::exp2(-3.5 * z.vhi as f32 / 127.0), 3.5);
}

/// I primi `n` fotogrammi di un campione, e quanti sono (`MAX`: è tutto lì). Due canali uguali ne fanno uno.
///
/// Quello di chi suona dal vivo (`HELD`) finisce piano: il tasto può restare giù fino in fondo.
fn first(b: &[u8], n: usize) -> Option<(Pcm, usize)> {
    let mut s = prisma::audio::Stream::open(b).ok()?;
    let (ch, mut data, mut long) = (s.channels.max(1) as usize, Vec::new(), n);
    while data.len() / ch < n {
        let Some(f) = s.next_frame() else {
            long = usize::MAX;
            break;
        };
        data.extend_from_slice(f);
    }
    data.truncate(n.saturating_mul(ch));
    if n == HELD && long == n {
        let fade = HELD / 5;
        data[(n - fade) * ch..].iter_mut().enumerate().for_each(|(i, x)| *x = (*x as i32 * (fade - i / ch) as i32 / fade as i32) as i16);
    }
    // Le registrazioni con un microfono solo: fra i due canali resta appena il rumore del codec.
    let one = ch == 2 && data.chunks_exact(2).all(|x| (x[0] as i32 - x[1] as i32).abs() <= 32);
    if one {
        data = data.chunks_exact(2).map(|x| x[0]).collect();
    }
    data.shrink_to_fit();
    Some((Pcm { rate: s.rate, channels: if one { 1 } else { ch as u16 }, data }, long))
}

fn same_zones(a: &Option<Arc<[Sample]>>, b: &Option<Arc<[Sample]>>) -> bool {
    a.as_ref().map(Arc::as_ptr) == b.as_ref().map(Arc::as_ptr)
}

/// La traccia suona dei file audio.
fn di_file(t: &Track) -> bool {
    t.regions.iter().any(|r| matches!(r.body, Body::Audio(_)))
}

/// Le due tracce hanno gli stessi effetti (le mandate sono del mixer).
fn same_effects(a: &Track, b: &Track) -> bool {
    let dry = |t: &Track| Fx { reverb: 0, echo: 0, ..t.fx.clone() };
    (a.patch, a.knobs, &a.fxs) == (b.patch, b.knobs, &b.fxs) && dry(a) == dry(b)
}

/// Le due tracce suonano le stesse cose con lo stesso strumento.
fn same_sound(a: &Track, b: &Track) -> bool {
    let knobs = |t: &Track| t.patch().knobs.iter().zip(t.knobs).map(|(k, v)| if matches!(k, Cutoff | Reso | Attack | Release | Bright | Sustain) { v } else { 0 }).collect::<Vec<u8>>();
    let midi = |t: &Track| t.fxs.iter().filter(|s| s.info().is_some_and(|i| i.kind == plugin::Kind::Midi)).cloned().collect::<Vec<_>>();
    (a.kind, a.patch, &a.sampler, &a.regions) == (b.kind, b.patch, &b.sampler, &b.regions) && knobs(a) == knobs(b) && midi(a) == midi(b)
}

/// Lo strumento con le sue note e i pezzi audio di una traccia.
fn sounds(song: &Song, t: &Track, rate: u32, bank: &mut Bank) -> (Option<Part>, Vec<Clip>) {
    let to_f = |t: u32| frames(song.bpm, rate, t);
    let (mut notes, mut clips) = (Vec::new(), Vec::new());
    for (i, r) in t.regions.iter().enumerate() {
        if let Body::Audio(a) = &r.body {
            // file audio (blu): adattato al brano e messo come clip
            let Some((pcm, vol)) = bank.region_audio(song, a, r.shift, rate) else { continue };
            // Dove comincia il file nel brano: chi taglia un pezzo non sposta il resto, neanche di un campione.
            let zero = -(((r.skip as i64 - r.at as i64) * rate as i64 * 60).div_euclid(song.bpm.max(1) as i64 * TPQ as i64));
            let uguale = |q: &Region| matches!(&q.body, Body::Audio(b) if a == b) && (q.at + r.skip, q.gain, q.shift) == (r.at + q.skip, r.gain, r.shift);
            // Ai bordi un attimo di dissolvenza, che non scrocchi; fra due prove un passaggio di un centesimo.
            let bordo = |q: Option<&Region>, f: u32| match q.filter(|q| matches!(q.body, Body::Audio(_))) {
                _ if f > 0 => (0, to_f(f)),
                Some(q) if uguale(q) => (0, 0),
                Some(_) => (rate as u64 / 200, rate as u64 / 100),
                None => (0, rate as u64 / 500),
            };
            let (prima, su) = bordo(i.checked_sub(1).and_then(|i| t.regions.get(i)).filter(|q| q.end() == r.at), r.fade_in);
            let (dopo, giu) = bordo(t.regions.get(i + 1).filter(|q| q.at == r.end()), r.fade_out);
            let mut c = Clip::new(pcm, to_f(r.at).saturating_sub(prima).max(zero.max(0) as u64));
            c.offset = (c.start as i64 - zero) as u64;
            c.len = (to_f(r.end()) + dopo).saturating_sub(c.start).min(c.len.saturating_sub(c.offset));
            c.gain = db(r.gain as f32) * vol;
            (c.fade_in, c.fade_out) = (su.min(c.len), giu.min(c.len));
            clips.push(c);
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
                clips.push(c);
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
    (instrument(t, rate as f32, bank).map(|inst| Part::new(inst, notes)), clips)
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
    let mut data = vec![0i16; (length(&s, rate) + e.deck.late) as usize * 2];
    e.render(&mut data);
    data.drain(..e.deck.late as usize * 2);
    Pcm { rate, channels: 2, data }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    /// Metà della pila di un processore nel kernel (`x86/kernel/src/smp.rs`).
    const STACK: usize = 16 << 10;

    fn small() -> Song {
        let mut s = (TEMPLATES[1].make)();
        // prime due battute: basta per sentire tutto in un test veloce anche in debug
        for t in s.tracks.iter_mut() {
            t.regions.retain(|r| r.at < 2 * BATTUTA);
            t.regions.iter_mut().for_each(|r| r.len = r.len.min(2 * BATTUTA - r.at));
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
            let body = if p.voice == Voice::Audio { Body::Loop(gen::loops().iter().position(|l| l.audio).unwrap() as u16) } else if kind == Kind::Drummer { Body::Drums(Default::default()) } else { Body::Midi(vec![super::super::Note::new(0, 1920, 48, 100), super::super::Note::new(0, 1920, 55, 100)]) };
            s.tracks[t].regions.push(Region::new(0, BATTUTA, "r", body));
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
        assert!(e.tick() < BATTUTA, "il ciclo torna all'inizio: {}", e.tick());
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

    /// Ogni modifica rifà solo ciò che tocca.
    #[test]
    fn si_rifa_solo_cio_che_cambia() {
        let s = small();
        let n = s.tracks.len();
        assert!(n >= 3);
        // (tracce spostate, strumenti rifatti, catene rifatte)
        let told = |live: &dyn Fn(&mut Song)| {
            let mut e = Engine::new(&s, 8000, None);
            let mut new = s.clone();
            live(&mut new);
            let c = e.prep.change(&new, false, &mut Bank::new());
            (c.moves.map(|m| m.0), c.parts.iter().map(|p| p.0).collect::<Vec<_>>(), c.chains.len())
        };
        assert_eq!(told(&|s| s.tracks[1].vol = 20), (None, vec![], 0));
        assert_eq!(told(&|s| (s.tracks[1].pan, s.tracks[0].fx.reverb, s.master.vol) = (9, 77, 60)), (None, vec![], 0));
        assert_eq!(told(&|s| s.tracks[1].fx.comp = 44), (None, vec![], 1));
        assert_eq!(told(&|s| s.buses[1].fxs[0].vals[0] += 1.0), (None, vec![], 1));
        assert_eq!(told(&|s| s.tracks[2].regions[0].at += TPQ), (None, vec![2], 0));
        assert_eq!(told(&|s| s.key = 5).1.len(), n, "un'altra tonalità: tutte le note");
        assert_eq!(told(&|s| s.tracks[1].mute = true), (None, vec![], 0));
        assert_eq!(told(&|s| drop(s.tracks.remove(0))), (Some((1..n).map(Some).collect()), vec![], 0));
        assert_eq!(told(&|s| s.tracks.swap(0, 2)), (Some([2, 1, 0].into_iter().chain(3..n).map(Some).collect()), vec![], 0));
        let twice = told(&|s| s.tracks.insert(1, Track { vol: 33, ..s.tracks[0].clone() }));
        assert_eq!((twice.0.map(|f| f.iter().flatten().count()), twice.1.len(), twice.2), (Some(n), 1, 1), "una traccia in più");
    }

    /// Le modifiche mentre suona non scrocchiano, la testina non si ferma e alla fine suona come montato da capo.
    #[test]
    fn modifiche_mentre_suona() {
        let organ = PATCHES.iter().position(|p| matches!(p.voice, Voice::Organ(_))).unwrap() as u16;
        let mut s = Song::default();
        for key in [48, 54] {
            let t = s.add_track(Kind::Inst, Some(organ));
            s.tracks[t].fx = Fx::default();
            s.tracks[t].regions.push(Region::new(0, BATTUTA * 8, "r", Body::Midi(vec![super::super::Note::new(0, BATTUTA as i64 * 8, key, 90)])));
        }
        type Edit = (&'static str, fn(&mut Song), bool);
        let edits: [Edit; 10] = [
            ("volume", |s| s.tracks[0].vol = 55, true),
            ("panorama", |s| s.tracks[0].pan = 40, true),
            ("muto", |s| s.tracks[1].mute = true, true),
            ("di nuovo", |s| s.tracks[1].mute = false, false),
            ("effetto in più", |s| s.tracks[0].fxs.push(plugin::Slot::new("comp").unwrap()), true),
            ("un altro, che arriva tardi", |s| s.tracks[0].fxs.push(plugin::Slot::new("limiter").unwrap()), true),
            ("manopola", |s| s.tracks[0].fxs[0].set(0, -40.0), true),
            ("spento", |s| s.tracks[0].fxs[0].on = false, true),
            ("traccia via", |s| drop(s.tracks.remove(1)), true),
            ("manopola del master", |s| s.master.fx.comp = 30, true),
        ];
        let rate = 44_100;
        let mut bank = Bank::new();
        let mut e = Engine::with(&s, rate, None, &mut bank);
        let play = |e: &mut Engine| {
            let mut o = vec![0i16; rate as usize / 2 * 2];
            for b in o.chunks_mut(1470 * 2) {
                e.render(b);
            }
            let mut l: Vec<f32> = o.iter().step_by(2).map(|x| *x as f32 / 32768.0).collect();
            let mut r: Vec<f32> = o.iter().skip(1).step_by(2).map(|x| *x as f32 / 32768.0).collect();
            let level = prisma::audio::math::to_db(prisma::audio::math::sqrt(l.iter().chain(&r).skip(l.len() / 2).map(|x| x * x).sum::<f32>() / l.len() as f32));
            let mut high = plugin::points(rate as f32, &[(3.0, 9000.0, 0.0, 1.0), (3.0, 9000.0, 0.0, 1.0)]);
            dsp::Effect::process(&mut high, &mut l, &mut r);
            (prisma::audio::math::to_db(l.iter().chain(&r).skip(400).fold(0f32, |m, x| m.max(x.abs()))), level)
        };
        play(&mut e);
        let (still, _) = play(&mut e);
        for (name, edit, whole) in edits {
            edit(&mut s);
            let at = e.tick();
            e.update(&s, None, &mut bank);
            assert_eq!(e.tick(), at, "{name}: la testina resta dov'è");
            let (click, _) = play(&mut e);
            let (_, level) = play(&mut e);
            let mut f = Engine::with(&s, rate, None, &mut bank);
            (play(&mut f), play(&mut f), play(&mut f));
            let (_, fresh) = play(&mut f);
            std::println!("{name}: scrocchio {click:.0} dB (fermo {still:.0}), volume {level:.1} contro {fresh:.1} da capo");
            assert!(click < still.max(-60.0) + 6.0, "{name}: {click} contro {still}");
            assert!(!whole || (level - fresh).abs() < 1.5, "{name}: {level} contro {fresh}");
        }
    }

    /// Diviso in due fa gli stessi campioni che intero, anche con le modifiche, e dice che cosa si sente e quando.
    #[test]
    fn diviso_suona_uguale() {
        let mut s = small();
        (s.cycle, s.cycle_on) = ((0, 1), true);
        let mut bank = Bank::new();
        let mut one = Engine::with(&s, 48_000, None, &mut bank);
        let (mut far, mut stage) = Engine::with(&s, 48_000, None, &mut bank).split();
        let (mut a, mut b) = (vec![0i32; 512], vec![0i32; 512]);
        let mut ticks = Vec::new();
        for i in 0..1200usize {
            match i {
                100 => s.tracks[0].vol = 40,
                200 => s.tracks[1].fx.comp = 60,
                300 => s.tracks[2].mute = true,
                400 => drop(s.tracks.remove(1)),
                500 => s.bpm += 13,
                _ => {}
            }
            if i % 100 == 0 {
                one.update(&s, None, &mut bank);
                assert!(far.update(&s, None, &mut bank));
            }
            ticks.push(one.tick());
            one.deck.render(&mut a, |x| (x.clamp(-1.0, 1.0) * 2147483520.0) as i32);
            stage.fill(&mut b);
            assert!(a == b, "blocco {i}");
            // Si sente ciò che è stato calcolato trenta blocchi fa.
            if let Some(k) = i.checked_sub(30) {
                let m = far.heard(k as u64 * 256 + 100).unwrap();
                assert_eq!((m.at, m.tick), (k as u64 * 256, ticks[k]), "blocco {i}");
            }
        }
        assert_eq!(far.heard(u64::MAX).unwrap().tracks.len(), s.tracks.len());
        far.seek(96);
        stage.fill(&mut b);
        assert_eq!(far.heard(0).map(|m| (m.at, m.tick)), Some((0, 96)));
    }

    /// Su un processore con una pila piccola come nel kernel, mentre di qua si cambia di tutto.
    #[test]
    fn su_un_altro_processore() {
        use core::sync::atomic::{AtomicBool, Ordering::*};
        for tpl in [1, 2] {
            let mut s = (TEMPLATES[tpl].make)();
            (s.cycle, s.cycle_on) = ((0, 4), true);
            let mut bank = Bank::new();
            let (mut far, mut stage) = Engine::with(&s, 48_000, None, &mut bank).split();
            let go = Arc::new(AtomicBool::new(true));
            let there = go.clone();
            let cook = std::thread::Builder::new().stack_size(STACK).spawn(move || {
                let (mut q, mut n, mut loud) = ([0i32; 512], 0u64, false);
                while there.load(Acquire) {
                    stage.fill(&mut q);
                    loud |= q.iter().any(|x| *x > 1 << 24);
                    n += 1;
                }
                (n, loud)
            });
            let n = s.tracks.len();
            let mut sent = 0;
            for i in 0..400usize {
                let k = i % s.tracks.len();
                match i % 9 {
                    0 => s.tracks[k].vol = (i % 100) as u8,
                    1 => s.tracks[k].fx.comp = (i % 90) as u8,
                    2 => s.tracks[k].mute ^= true,
                    3 => s.tracks.swap(0, k),
                    4 if s.tracks.len() < n + 3 => s.tracks.insert(k, s.tracks[k].clone()),
                    5 if s.tracks.len() > n => drop(s.tracks.remove(k)),
                    6 => s.tracks[k].fxs.push(plugin::Slot::new(["comp", "limiter", "reverb"][i % 3]).unwrap()),
                    7 => s.tracks[k].fxs.clear(),
                    8 if i % 90 == 8 => s.bpm = 80 + i as u32 % 60,
                    _ => {}
                }
                sent += far.update(&s, None, &mut bank) as usize;
                far.heard(i as u64 * 64);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            go.store(false, Release);
            let (n, loud) = cook.unwrap().join().unwrap();
            assert!(sent > 200 && n > 400 && loud, "{sent} modifiche, {n} blocchi");
        }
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
                t.regions.retain(|r| r.at < 8 * BATTUTA);
                t.regions.iter_mut().for_each(|r| r.len = r.len.min(8 * BATTUTA - r.at));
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

    /// Di uno strumento registrato si aprono solo i campioni che il brano suona, una volta sola.
    #[test]
    fn a_big_sampler_loads_what_the_song_plays() {
        let (mut s, mut bank, mut read) = (Song::default(), Bank::new(), Vec::new());
        s.samplers.push(Sampler { name: "Tiny".into(), path: "sfz/tiny.sfz".into(), preset: 0, root: 0, looped: false });
        let t = s.add_track(Kind::Inst, None);
        s.tracks[t].sampler = Some("Tiny".into());
        for (vel, want) in [(50, vec!["tiny.sfz", "low.wav"]), (100, vec!["tiny.sfz", "low.wav", "high.wav"]), (50, vec!["tiny.sfz", "low.wav", "high.wav"])] {
            s.tracks[t].regions = vec![Region::new(0, BATTUTA, "r", Body::Midi(vec![super::super::Note::new(0, 960, 45, vel)]))];
            bank.prepare(&s, &mut |p| {
                read.push(String::from(p.rsplit('/').next().unwrap()));
                std::fs::read(std::format!("../prisma/tests/{p}")).ok()
            });
            assert_eq!(read, want);
            assert!(bank.missing.is_empty() && render_with(&s, 16_000, &mut bank).data.iter().any(|x| x.abs() > 300));
        }
    }

    /// Lo strumento registrato entra quando ha tutti i campioni, anche mentre il brano suona; senza, resta il calcolo.
    #[test]
    fn a_recorded_instrument_takes_over_when_it_is_ready() {
        let (mut s, mut bank) = (Song::default(), Bank::new());
        let t = s.add_track(Kind::Inst, Some(patch("Flauto")));
        s.tracks[t].regions = vec![Region::new(0, BATTUTA, "r", Body::Midi(vec![super::super::Note::new(0, 960, 45, 50), super::super::Note::new(960, 960, 45, 100)]))];
        let mut read = |p: &str| std::fs::read(std::format!("../prisma/tests/sfz/{}", if p == "flauto.sfz" { "tiny.sfz" } else { p })).ok();
        bank.record(&s, None, &mut |_| None);
        assert!(bank.step(&mut read).is_none() && bank.zones(&s.tracks[t]).is_none() && bank.failed(&s.tracks[t]));
        bank.retry();
        let mut e = Engine::with(&s, 16_000, None, &mut bank);
        bank.record(&s, None, &mut read);
        // La nota piano ha due colpi che si alternano, dallo stesso file.
        assert_eq!((bank.left(), bank.step(&mut read), bank.step(&mut read), bank.zones(&s.tracks[t]).is_some()), (3, Some(false), Some(false), false));
        assert_eq!((bank.step(&mut read), bank.step(&mut read), bank.zones(&s.tracks[t]).is_some()), (Some(true), None, true));
        let mut out = vec![0i16; 3200];
        e.update(&s, None, &mut bank);
        e.render(&mut out);
        assert!(e.prep.zones[t].is_some() && out.iter().any(|x| x.abs() > 100));
        bank.record(&s, None, &mut read);
        assert_eq!(bank.left(), 0);
        // Un altro strumento: quello di prima lascia la memoria.
        s.tracks[t].set_patch(patch("Synth lead"));
        bank.record(&s, None, &mut read);
        assert!(bank.zones(&s.tracks[t]).is_none() && bank.sampler("flauto.sfz").is_none());
    }

    /// Chi suona dal vivo ha ogni tasto e ogni forza: prima il brano, poi il resto finché c'è posto.
    #[test]
    fn a_live_instrument_opens_whole() {
        let (mut s, mut bank) = (Song::default(), Bank::new());
        let t = s.add_track(Kind::Inst, Some(patch("Flauto")));
        s.tracks[t].regions = vec![Region::new(0, BATTUTA, "r", Body::Midi(vec![super::super::Note::new(0, 960, 45, 50)]))];
        let mut read = |p: &str| std::fs::read(std::format!("../prisma/tests/sfz/{}", if p == "flauto.sfz" { "tiny.sfz" } else { p })).ok();
        let none = |b: &Bank| b.sampler("flauto.sfz").unwrap().iter().filter(|z| z.empty()).count();
        bank.record(&s, Some(t), &mut read);
        assert_eq!((bank.left(), bank.step(&mut read), bank.step(&mut read), none(&bank), bank.zones(&s.tracks[t]).is_some()), (4, Some(false), Some(true), 2, true));
        // La memoria finisce: resta pronto con quelli che ha.
        assert_eq!((bank.step(&mut |_| None), bank.step(&mut read), none(&bank), bank.zones(&s.tracks[t]).is_some()), (Some(false), None, 2, true));
        bank.record(&s, Some(t), &mut read);
        assert_eq!((bank.step(&mut read), bank.step(&mut read), none(&bank)), (Some(false), Some(true), 0));
        // Smettendo si tiene, finché il posto non serve.
        bank.record(&s, None, &mut read);
        assert_eq!(none(&bank), 0);
        bank.retry();
        bank.record(&s, None, &mut read);
        assert_eq!((none(&bank), bank.left()), (2, 0));
    }

    #[test]
    fn a_sample_opens_only_as_long_as_its_notes() {
        let data = (0..20_000).flat_map(|i| [i % 999, i % 999 + 9]).collect();
        let wav = prisma::audio::wav::encode(&Pcm { rate: 48_000, channels: 2, data });
        let (p, n) = first(&wav, 5_000).unwrap();
        assert_eq!((p.channels, p.data.len(), n), (1, 5_000, 5_000));
        let (p, n) = first(&wav, 50_000).unwrap();
        assert_eq!((p.data.len(), n), (20_000, usize::MAX));
        // Quello di chi suona dal vivo si spegne nell'ultimo secondo.
        let long = prisma::audio::wav::encode(&Pcm { rate: 48_000, channels: 1, data: vec![1000; HELD + 1] });
        let (p, _) = first(&long, HELD).unwrap();
        assert_eq!([0, HELD - HELD / 5, HELD - HELD / 10, HELD - 1].map(|i| p.data[i]), [1000, 1000, 500, 0]);
    }
}
