//! Diapason: lo studio musicale alla GarageBand, senza interfaccia. Il documento è il brano
//! (`Song`): tempo, tonalità, metrica, tracce (strumento, batterista, audio) con regioni,
//! effetti, automazione, marcatori di arrangiamento e ciclo. `sound` lo fa suonare con
//! `prisma::audio::{synth, mix, dsp}` (in tempo reale con `Engine`, offline con `render_song`),
//! `gen` crea modelli, batterista e loop, `tools` lo espone agli agenti MCP.
//!
//! Tempo in tick: `TPQ` per semiminima (un sedicesimo = 6, si possono fare le terzine).
//! Formato `.diapason`: righe di testo, vedi `Song::to_text`; si legge anche il vecchio
//! formato a una traccia (`bpm N` e una nota per riga in sedicesimi).
pub mod accordi;
pub mod carattere;
pub mod consegna;
mod deck;
pub mod gen;
pub mod mano;
pub mod monta;
pub mod musicisti;
pub mod nastro;
pub mod scambio;
pub mod scrivi;
pub mod parole;
pub mod plugin;
pub mod prove;
pub mod segni;
pub mod sound;
pub mod studio;
pub mod tools;
pub mod vento;

pub use gen::{drummers, loops, Drummer, Loop, Template, TEMPLATES};
pub use plugin::{Preset, Slot, PLUGINS};
pub use deck::{Direct, Mark, Place, Queue, Stage, Watch};
pub use nastro::Nastro;
pub use prove::Colpo;
pub use sound::{render_at, render_song, render_with, Bank, Engine, Knob, Patch, Remote, Voice, CATS, PATCHES};
pub use studio::{Cell, Chord, Live, Player, Sampler, Stack, Steps};
pub use tools::tools;

use alloc::{format, string::String, vec, vec::Vec};

/// Tick per semiminima: a 100 al minuto uno dura 0,6 ms, meno di quanto si senta.
pub const TPQ: u32 = 960;
/// Un ventiquattresimo di movimento: la grana con cui sono scritti ritmi, loop e modelli.
pub const G: u32 = TPQ / 24;
/// Una battuta di 4/4.
pub const BATTUTA: u32 = 4 * TPQ;
/// Brano più lungo: 256 battute di 4/4 (tiene sotto controllo file e agenti).
pub const MAX_BARS: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// Inizio (dalla regione) e durata in tick.
    pub at: u32,
    pub len: u32,
    /// Altezza MIDI (60 = Do4) e intensità 1..=127.
    pub key: u8,
    pub vel: u8,
}

impl Note {
    pub fn new(at: i64, len: i64, key: i64, vel: i64) -> Note {
        let max = (MAX_BARS * 4 * TPQ) as i64;
        let at = at.clamp(0, max - 1);
        Note { at: at as u32, len: len.clamp(1, max - at) as u32, key: key.clamp(0, 127) as u8, vel: vel.clamp(1, 127) as u8 }
    }
    pub fn end(&self) -> u32 {
        self.at + self.len
    }
}

/// Batterista di una regione gialla: chi suona e come (piano XY e pezzi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Groove {
    /// Indice in `drummers()`.
    pub who: u8,
    /// Piano XY: semplice → complesso, piano → forte (0..=100).
    pub x: u8,
    pub y: u8,
    /// Pezzi: `KICK` (cassa e rullante), `HATS` (charleston e piatti), `TOMS`, `PERC`.
    pub parts: u8,
    /// Quantità di rullate e swing, 0..=100.
    pub fill: u8,
    pub swing: u8,
    pub modo: musicisti::Modo,
    /// I colpi messi e tolti a mano.
    pub tuoi: musicisti::Tuoi,
}

pub const KICK: u8 = 1;
pub const HATS: u8 = 2;
pub const TOMS: u8 = 4;
pub const PERC: u8 = 8;

impl Default for Groove {
    fn default() -> Groove {
        Groove { who: 0, x: 40, y: 55, parts: KICK | HATS | TOMS, fill: 40, swing: 0, modo: Default::default(), tuoi: Default::default() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// Regione MIDI (verde): note relative all'inizio.
    Midi(Vec<Note>),
    /// Regione del batterista (gialla).
    Drums(Groove),
    /// Loop della libreria (`loops()`): verde se MIDI, blu se audio; si ripete sulla regione.
    Loop(u16),
    /// Session Player (basso, tastiere, chitarra) che segue la traccia accordi.
    Session(Player),
    /// Sequencer a passi: righe di note con un'intensità per passo.
    Steps(Steps),
    /// File audio (blu) con Smart Tempo, Flex e correzione dell'intonazione.
    Audio(AudioRef),
}

/// Regione audio da file: percorso, tempo originale (0 = non seguire il brano),
/// correzione dell'intonazione 0..=100 e Flex (adatta la durata al tempo del brano).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRef {
    pub path: String,
    pub bpm: u16,
    pub tune: u8,
    pub flex: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    /// Inizio e lunghezza in tick.
    pub at: u32,
    pub len: u32,
    pub name: String,
    pub body: Body,
    /// Regioni audio: guadagno (dB), dissolvenze in tick, trasposizione in semitoni.
    pub gain: i8,
    pub fade_in: u32,
    pub fade_out: u32,
    pub shift: i8,
    /// Da che punto del suo contenuto comincia: tagliare o accorciare non butta via niente.
    pub skip: u32,
    /// Da quale prova della cartella viene (la prima è 1); 0 se non è una prova.
    pub prova: u8,
}

impl Region {
    pub fn new(at: u32, len: u32, name: &str, body: Body) -> Region {
        Region { at, len: len.max(1), name: name.into(), body, gain: 0, fade_in: 0, fade_out: 0, shift: 0, skip: 0, prova: 0 }
    }
    pub fn end(&self) -> u32 {
        self.at + self.len
    }
    pub fn notes(&self) -> &[Note] {
        match &self.body {
            Body::Midi(n) => n,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Strumento software (regioni verdi).
    Inst,
    /// Batterista (regioni gialle).
    Drummer,
    /// Audio (regioni blu).
    Audio,
    /// Traccia master: solo volume, effetti e automazione.
    Master,
    /// Sala ed Eco, dove arrivano le mandate di tutte le tracce.
    Bus,
}

/// I canali del mixer che non sono tracce (`Song::canale`).
pub const SALA: usize = usize::MAX - 2;
pub const ECO: usize = usize::MAX - 1;
pub const USCITA: usize = usize::MAX;

/// Amp Designer: modello (0 pulito, 1 crunch, 2 solista, 3 basso) e manopole 0..=100.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amp {
    pub model: u8,
    pub gain: u8,
    pub bass: u8,
    pub mid: u8,
    pub treble: u8,
    pub presence: u8,
    pub master: u8,
}

pub const AMPS: [&str; 4] = ["Pulito", "Crunch", "Solista", "Basso"];

impl Amp {
    pub fn new(model: u8) -> Amp {
        Amp { model: model.min(3), gain: [20, 55, 75, 35][model.min(3) as usize], bass: 50, mid: 50, treble: 55, presence: 50, master: 60 }
    }
}

/// Effetti di una traccia (o del master): EQ a 4 bande, compressore, mandate a riverbero e
/// eco (bus comuni), amplificatore. 0 = spento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fx {
    pub eq_on: bool,
    /// Bassi (100 Hz, shelf), medio-bassi (400 Hz), medio-alti (2,5 kHz), alti (8 kHz, shelf), dB.
    pub eq: [i8; 4],
    pub comp: u8,
    pub reverb: u8,
    pub echo: u8,
    pub amp: Option<Amp>,
}

impl Default for Fx {
    fn default() -> Fx {
        Fx { eq_on: false, eq: [0; 4], comp: 0, reverb: 0, echo: 0, amp: None }
    }
}

pub const EQ_HZ: [f32; 4] = [100.0, 400.0, 2500.0, 8000.0];
pub const EQ_NAMES: [&str; 4] = ["Bassi", "Medio-bassi", "Medio-alti", "Alti"];

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub name: String,
    pub kind: Kind,
    /// Suono: indice in `PATCHES`.
    pub patch: u16,
    /// Volume 0..=100 (80 = 0 dB) e panorama -50..=50.
    pub vol: u8,
    pub pan: i8,
    pub mute: bool,
    pub solo: bool,
    /// Pronta a registrare.
    pub arm: bool,
    /// Smart Controls (0..=100): le prime manopole del suono (le altre sono le mandate).
    pub knobs: [u8; 4],
    pub fx: Fx,
    /// Automazione: (tick, volume 0..=100) e (tick, panorama -50..=50), in ordine.
    pub auto_vol: Vec<(u32, u8)>,
    pub auto_pan: Vec<(u32, i8)>,
    /// Corsia di automazione visibile.
    pub show_auto: bool,
    pub regions: Vec<Region>,
    /// Le prove registrate, una riga per prova: `regions` è la voce unica che se ne fa.
    pub prove: Vec<Vec<Region>>,
    /// I colori passati sulle prove.
    pub segni: Vec<segni::Segno>,
    /// Che cosa fa quando un accordo del brano cambia (`accordi::SEGUE`).
    pub segue: u8,
    /// Plugin in serie (MIDI prima dello strumento, effetti dopo quelli del suono).
    pub fxs: Vec<Slot>,
    /// Strumento a campioni del brano (`Song::samplers`) al posto del suono.
    pub sampler: Option<String>,
    /// Gruppo di tracce (Track Stack) a cui appartiene, 0 = nessuno.
    pub stack: u8,
}

/// La sala e l'eco di un brano nuovo.
fn bus() -> [Track; 2] {
    [("Sala", plugin::hall(48000.0, 0.78, 0.45, 1.0)), ("Eco", plugin::echo(48000.0, 120.0, 3.0, 35.0, 4500.0, 1.0))].map(|(nome, f)| {
        let mut t = Track::new(Kind::Bus, 0);
        t.name = nome.into();
        t.fxs.extend(Slot::di(&f));
        t
    })
}

impl Track {
    /// Ciò che il suono si porta dentro (amplificatore, equalizzatore, compressore) e i vecchi plugin diventano
    /// effetti di sistema in catena: stesso suono, ma si vedono e si toccano.
    fn esplicito(&mut self, bpm: f32) {
        let rate = 48000.0;
        let mut v = Vec::new();
        let f = &mut self.fx;
        if let Some(a) = f.amp.take() {
            v.extend(Slot::di(&*plugin::head(rate, a.model, [a.gain, a.bass, a.mid, a.treble, a.presence, a.master].map(|x| x as f32))));
        }
        if core::mem::take(&mut f.eq_on) {
            v.extend(Slot::di(&sound::eq(f, rate)));
        }
        let c = core::mem::take(&mut f.comp) as f32;
        if c > 0.0 {
            v.extend(Slot::di(&plugin::squeeze(rate, [-c * 0.3, 1.5 + c / 20.0, 10.0, 120.0, c * 0.1])));
        }
        v.extend(self.fxs.drain(..).map(|s| {
            let nuovo = s.sys().is_none().then(|| s.effect(rate, bpm).and_then(|e| Slot::di(&*e))).flatten();
            nuovo.unwrap_or(s)
        }));
        self.fxs = v;
    }
    pub fn new(kind: Kind, patch: u16) -> Track {
        let p = &PATCHES[(patch as usize).min(PATCHES.len() - 1)];
        let mut t = Track {
            name: p.name.into(),
            kind,
            patch,
            vol: 80,
            pan: 0,
            mute: false,
            solo: false,
            arm: false,
            knobs: [50; 4],
            fx: p.fx(),
            auto_vol: Vec::new(),
            auto_pan: Vec::new(),
            show_auto: false,
            regions: Vec::new(),
            prove: Vec::new(),
            segni: Vec::new(),
            segue: 0,
            fxs: Vec::new(),
            sampler: None,
            stack: 0,
        };
        if kind == Kind::Master {
            t.name = "Master".into();
            t.vol = 70;
        }
        if matches!(kind, Kind::Master | Kind::Bus) {
            t.fx = Fx::default();
        }
        t
    }
    pub fn patch(&self) -> &'static Patch {
        &PATCHES[(self.patch as usize).min(PATCHES.len() - 1)]
    }
    /// Cambia suono: nome e effetti del preset, manopole al centro.
    pub fn set_patch(&mut self, i: u16) {
        let old = self.patch().name;
        self.patch = i.min(PATCHES.len() as u16 - 1);
        if self.name == old {
            self.name = self.patch().name.into();
        }
        let (rev, echo) = (self.fx.reverb, self.fx.echo);
        self.fx = Fx { reverb: rev, echo, ..self.patch().fx() };
        self.knobs = [50; 4];
    }
    /// Valore della manopola `i` degli Smart Controls (le mandate leggono gli effetti).
    pub fn knob(&self, i: usize) -> u8 {
        match self.patch().knobs[i] {
            Knob::Room => self.fx.reverb,
            Knob::Echo => self.fx.echo,
            _ => self.knobs[i],
        }
    }
    pub fn set_knob(&mut self, i: usize, v: u8) {
        let v = v.min(100);
        match self.patch().knobs[i] {
            Knob::Room => self.fx.reverb = v,
            Knob::Echo => self.fx.echo = v,
            _ => self.knobs[i] = v,
        }
    }
    pub fn end(&self) -> u32 {
        self.regions.iter().map(Region::end).max().unwrap_or(0)
    }
    /// Volume (0..=100) al tick `t`: automazione interpolata o fader.
    pub fn vol_at(&self, t: u32) -> u8 {
        lerp(&self.auto_vol, t).map_or(self.vol, |v| v as u8)
    }
    pub fn pan_at(&self, t: u32) -> i8 {
        lerp(&self.auto_pan, t).map_or(self.pan, |v| v as i8)
    }
}

fn lerp<T: Copy + Into<i32>>(pts: &[(u32, T)], t: u32) -> Option<i32> {
    let i = pts.partition_point(|p| p.0 <= t);
    let (a, b) = (pts.get(i.wrapping_sub(1)), pts.get(i));
    match (a, b) {
        (Some(a), Some(b)) => Some(a.1.into() + (b.1.into() - a.1.into()) * (t - a.0) as i32 / (b.0 - a.0).max(1) as i32),
        (Some(p), None) | (None, Some(p)) => Some(p.1.into()),
        _ => None,
    }
}

/// Sezione dell'arrangiamento (Intro, Strofa...): inizio e lunghezza in battute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub at: u32,
    pub len: u32,
    pub name: String,
}

pub const SECTIONS: [&str; 6] = ["Intro", "Strofa", "Ritornello", "Bridge", "Assolo", "Finale"];

#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub bpm: u32,
    /// Tonalità: tonica 0..=11 (0 = Do) e modo.
    pub key: u8,
    pub minor: bool,
    /// Metrica: battiti per battuta e unità (4 o 8).
    pub sig: (u8, u8),
    pub tracks: Vec<Track>,
    pub master: Track,
    pub markers: Vec<Marker>,
    /// L'etichetta di quando il brano esce: vuoti, li sa chi lo consegna (il nome del file, chi usa il computer).
    pub titolo: String,
    pub autore: String,
    /// Un numero d'ordine fra le copertine pronte, o il posto di un'immagine.
    pub copertina: String,
    /// La tavola di quello che si consegna: quale mix (una colonna) di quale parte, vuota se è tutto il brano.
    pub tavola: Vec<(u8, String)>,
    /// Il testo da cantare, una frase dopo l'altra.
    pub versi: Vec<parole::Verso>,
    /// Ciclo in battute [da, a) e se è attivo.
    pub cycle: (u32, u32),
    pub cycle_on: bool,
    /// Metronomo e conteggio di una battuta prima di registrare.
    pub click: bool,
    pub count_in: bool,
    /// Eco del master: ritardo in sedicesimi e ripetizioni (0..=90 %).
    /// Sala ed Eco.
    pub buses: [Track; 2],
    /// Traccia accordi (per i Session Player e le strisce di accordi).
    pub chords: Vec<Chord>,
    /// Strumenti a campioni caricati da file (SF2, SFZ, Quick Sampler).
    pub samplers: Vec<Sampler>,
    /// Gruppi di tracce (Track Stack).
    pub stacks: Vec<Stack>,
    /// Griglia Live Loops: celle e scene.
    pub live: Live,
}

impl Default for Song {
    fn default() -> Song {
        Song {
            bpm: 120,
            key: 0,
            minor: false,
            sig: (4, 4),
            tracks: Vec::new(),
            master: Track::new(Kind::Master, 0),
            titolo: String::new(),
            autore: String::new(),
            copertina: String::new(),
            tavola: vec![(0, String::new())],
            markers: Vec::new(),
            versi: Vec::new(),
            cycle: (0, 4),
            cycle_on: false,
            click: false,
            count_in: true,
            buses: bus(),
            chords: Vec::new(),
            samplers: Vec::new(),
            stacks: Vec::new(),
            live: Live::default(),
        }
    }
}

const NAMES: [&str; 12] = ["Do", "Do#", "Re", "Mib", "Mi", "Fa", "Fa#", "Sol", "Lab", "La", "Sib", "Si"];

/// Nome italiano della nota MIDI, con l'ottava (60 → "Do4").
pub fn name(key: u8) -> String {
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}

/// Tonalità leggibile: "Do magg.", "La min.".
pub fn key_name(key: u8, minor: bool) -> String {
    format!("{} {}", NAMES[key as usize % 12], if minor { "min." } else { "magg." })
}

/// Tonica da nome italiano ("Do", "fa#", "Sib").
pub fn parse_key(s: &str) -> Option<u8> {
    let s = s.trim().to_lowercase();
    let alt = ["do", "do#", "re", "re#", "mi", "fa", "fa#", "sol", "sol#", "la", "la#", "si"];
    (0..12u8).find(|&i| NAMES[i as usize].to_lowercase() == s || alt[i as usize] == s)
}

impl Song {
    /// Tick per battuta e per battito.
    pub fn bar(&self) -> u32 {
        self.sig.0.max(1) as u32 * TPQ * 4 / self.sig.1.max(1) as u32
    }
    pub fn beat(&self) -> u32 {
        TPQ * 4 / self.sig.1.max(1) as u32
    }
    /// Fine dell'ultima regione, in tick.
    pub fn end(&self) -> u32 {
        self.tracks.iter().map(Track::end).max().unwrap_or(0)
    }
    /// Battute occupate (almeno una).
    pub fn bars(&self) -> u32 {
        self.end().div_ceil(self.bar()).max(1)
    }
    /// Tick → ms e viceversa.
    pub fn ms(&self, t: u32) -> u64 {
        t as u64 * 60_000 / (self.bpm.max(1) as u64 * TPQ as u64)
    }
    pub fn tick_at(&self, ms: u64) -> u32 {
        (ms * self.bpm as u64 * TPQ as u64 / 60_000).min(u32::MAX as u64) as u32
    }
    pub fn len_ms(&self) -> u64 {
        self.ms(self.end())
    }
    /// Posizione "battuta.battito.sedicesimo" (da 1), come il display di GarageBand.
    pub fn bbt(&self, t: u32) -> (u32, u32, u32) {
        let (bar, beat) = (self.bar(), self.beat());
        (t / bar + 1, t % bar / beat + 1, t % beat / (TPQ / 4).max(1) + 1)
    }
    /// Scala del brano (7 note dalla tonica, in semitoni).
    pub fn scale(&self) -> [u8; 7] {
        if self.minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] }
    }
    /// Il canale `i` del mixer: una traccia, `SALA`, `ECO` o `USCITA`.
    pub fn canale(&self, i: usize) -> Option<&Track> {
        match i {
            USCITA => Some(&self.master),
            SALA | ECO => Some(&self.buses[i - SALA]),
            _ => self.tracks.get(i),
        }
    }
    pub fn canale_mut(&mut self, i: usize) -> Option<&mut Track> {
        match i {
            USCITA => Some(&mut self.master),
            SALA | ECO => Some(&mut self.buses[i - SALA]),
            _ => self.tracks.get_mut(i),
        }
    }

    /// Un comando dell'eco del brano: `ogni` (sedicesimi) o `torna` (%).
    pub fn eco(&self, id: &str) -> u8 {
        self.buses[1].fxs.first().and_then(|e| Some(e.vals[e.index(id)?] as u8)).unwrap_or(0)
    }
    pub fn set_eco(&mut self, id: &str, v: u8) {
        if let Some(e) = self.buses[1].fxs.first_mut() {
            if let Some(i) = e.index(id) {
                e.set(i, v as f32);
            }
        }
    }

    /// Cambia il suono del canale `i`: gli effetti di fabbrica di quello di prima se ne vanno con lui.
    pub fn cambia_suono(&mut self, i: usize, patch: u16) {
        let bpm = self.bpm as f32;
        if let Some(t) = self.canale_mut(i) {
            let mut prima = Track::new(t.kind, t.patch);
            prima.esplicito(bpm);
            t.fxs.retain(|s| !prima.fxs.contains(s));
            t.set_patch(patch);
            t.esplicito(bpm);
        }
    }

    /// Vedi `Track::esplicito`.
    pub fn esplicito(&mut self) {
        let bpm = self.bpm as f32;
        self.tracks.iter_mut().chain([&mut self.master]).for_each(|t| t.esplicito(bpm));
    }

    pub fn solo_any(&self) -> bool {
        self.tracks.iter().any(|t| t.solo)
    }

    /// Nuova traccia del tipo dato con il suo suono predefinito; ritorna l'indice.
    pub fn add_track(&mut self, kind: Kind, patch: Option<u16>) -> usize {
        let p = patch.unwrap_or(match kind {
            Kind::Drummer => sound::patch("Batteria Studio"),
            Kind::Audio => sound::patch("Voce pulita"),
            _ => sound::patch("Piano elettrico"),
        });
        self.tracks.push(Track::new(kind, p));
        self.tracks.len() - 1
    }

    /// Sposta una sezione: il marcatore e tutte le regioni che ci cominciano.
    pub fn move_marker(&mut self, i: usize, to_bar: u32) {
        let Some(m) = self.markers.get(i).cloned() else { return };
        let to = to_bar.min(MAX_BARS - m.len.max(1));
        let bar = self.bar();
        let (a, b, d) = (m.at * bar, (m.at + m.len) * bar, to as i64 - m.at as i64);
        for r in self.tracks.iter_mut().flat_map(|t| t.regions.iter_mut()).filter(|r| (a..b).contains(&r.at)) {
            r.at = (r.at as i64 + d * bar as i64).max(0) as u32;
        }
        for v in self.versi.iter_mut().filter(|v| (a..b).contains(&v.at)) {
            v.at = (v.at as i64 + d * bar as i64).max(0) as u32;
        }
        self.versi.sort_by_key(|v| v.at);
        self.markers[i].at = to;
        self.markers.sort_by_key(|m| m.at);
    }

    /// Quantizza le note di una regione MIDI alla griglia `grid` (tick), con forza 0..=100.
    pub fn quantize(&mut self, t: usize, r: usize, grid: u32, strength: u8) {
        let g = grid.max(1);
        if let Some(Body::Midi(n)) = self.tracks.get_mut(t).and_then(|t| t.regions.get_mut(r)).map(|r| &mut r.body) {
            for n in n.iter_mut() {
                let q = (n.at + g / 2) / g * g;
                n.at = (n.at as i64 + (q as i64 - n.at as i64) * strength.min(100) as i64 / 100) as u32;
            }
            n.sort_by_key(|n| (n.at, n.key));
        }
    }

    /// Traspone una regione: note MIDI o loop audio, in semitoni.
    pub fn transpose(&mut self, t: usize, r: usize, semis: i32) {
        let Some(reg) = self.tracks.get_mut(t).and_then(|t| t.regions.get_mut(r)) else { return };
        match &mut reg.body {
            Body::Midi(n) => n.iter_mut().for_each(|n| n.key = (n.key as i32 + semis).clamp(0, 127) as u8),
            _ => reg.shift = (reg.shift as i32 + semis).clamp(-24, 24) as i8,
        }
    }

    /// Note suonate da una regione (MIDI, loop o batterista), relative al suo inizio.
    pub fn region_notes(&self, r: &Region) -> Vec<Note> {
        gen::notes(self, r)
    }

    // ---------------------------------------------------------------- testo

    /// Una riga per voce: impostazioni del brano, poi ogni traccia con i suoi effetti,
    /// l'automazione, le regioni e le loro note (`n inizio durata altezza intensità`).
    pub fn to_text(&self) -> String {
        let mut s = format!(
            "diapason 3\ntempo {}\ntonalita {} {}\nmetrica {} {}\nciclo {} {} {}\nmetronomo {}\nconteggio {}\n",
            self.bpm, self.key, if self.minor { "min" } else { "magg" }, self.sig.0, self.sig.1, self.cycle.0, self.cycle.1, self.cycle_on as u8, self.click as u8, self.count_in as u8
        );
        for (k, v) in [("titolo", &self.titolo), ("autore", &self.autore), ("copertina", &self.copertina)] {
            if !v.is_empty() {
                s += &format!("{k} {v}\n");
            }
        }
        if self.tavola != [(0, String::new())] {
            s += "tavola\n";
            for (c, parte) in &self.tavola {
                s += &format!("consegna {c} {parte}\n");
            }
        }
        for m in &self.markers {
            s += &format!("marcatore {} {} {}\n", m.at, m.len, m.name);
        }
        for v in &self.versi {
            s += &format!("verso {} {} {}\n", v.at, v.len, v.testo);
        }
        for c in &self.chords {
            s += &format!("accordo {} {} {}\n", c.at, c.root, c.q);
        }
        for c in &self.samplers {
            s += &format!("campionatore {} {} {} | {} | {}\n", c.preset, c.root, c.looped as u8, c.path, c.name);
        }
        for g in &self.stacks {
            s += &format!("gruppo {} {} {} {}\n", g.id, g.open as u8, g.vol, g.name);
        }
        // La sala e l'eco si scrivono solo se qualcuno le ha toccate.
        let nuovi = bus();
        let bus = self.buses.iter().zip(&nuovi).zip(["sala", "eco"]).filter(|((a, b), _)| a != b).map(|((t, _), k)| (t, k));
        for (t, k) in core::iter::once((&self.master, "master")).chain(bus).chain(self.tracks.iter().map(|t| (t, ["strumento", "batterista", "audio"][(t.kind as usize).min(2)]))) {
            let fl = [(t.mute, 'm'), (t.solo, 's'), (t.arm, 'r'), (t.show_auto, 'a')].iter().map(|&(on, c)| if on { c } else { '-' }).collect::<String>();
            s += &format!("traccia {k} {} {} {} {fl} {}\n", t.patch().name.replace(' ', "_"), t.vol, t.pan, t.name);
            s += &format!("manopole {} {} {} {}\n", t.knobs[0], t.knobs[1], t.knobs[2], t.knobs[3]);
            let f = &t.fx;
            s += &format!("effetti {} {} {} {} {} {} {} {}\n", f.eq_on as u8, f.eq[0], f.eq[1], f.eq[2], f.eq[3], f.comp, f.reverb, f.echo);
            if let Some(a) = f.amp {
                s += &format!("amp {} {} {} {} {} {} {}\n", a.model, a.gain, a.bass, a.mid, a.treble, a.presence, a.master);
            }
            for sl in &t.fxs {
                s += &format!("plugin {}\n", sl.to_text());
            }
            if let Some(c) = &t.sampler {
                s += &format!("strumento {c}\n");
            }
            if t.stack > 0 {
                s += &format!("nel_gruppo {}\n", t.stack);
            }
            if t.segue > 0 {
                s += &format!("segue {}\n", t.segue);
            }
            if !t.auto_vol.is_empty() {
                s += "auto volume";
                t.auto_vol.iter().for_each(|p| s += &format!(" {}:{}", p.0, p.1));
                s += "\n";
            }
            if !t.auto_pan.is_empty() {
                s += "auto pan";
                t.auto_pan.iter().for_each(|p| s += &format!(" {}:{}", p.0, p.1));
                s += "\n";
            }
            for r in &t.regions {
                s += &region_text(r);
            }
            for (i, v) in t.prove.iter().enumerate() {
                s += &format!("cartella {}\n", i + 1);
                v.iter().for_each(|r| s += &region_text(r));
            }
            t.segni.iter().for_each(|x| s += &format!("segno {} {} {} {}\n", x.prova, x.da, x.a, x.voto));
        }
        if !self.live.cells.is_empty() || self.live != Live::default() {
            s += &format!("live {} {}\n", self.live.quant, self.live.scenes);
            for c in &self.live.cells {
                s += &format!("cella {} {}\n", c.track, c.scene);
                s += &region_text(&c.region);
            }
        }
        s
    }

    pub fn from_text(s: &str) -> Result<Song, String> {
        let bad = |l: &str| format!("riga rotta / bad line: {l}");
        let mut song = Song::default();
        if !s.trim_start().starts_with("diapason") {
            return old(s);
        }
        // il canale a cui vanno le righe che seguono (`Song::canale`)
        let mut cur: Option<usize> = None;
        // cella Live Loops in attesa della sua regione, e se le note vanno alle celle
        let (mut cell, mut in_live): (Option<(u8, u8)>, bool) = (None, false);
        // la riga della cartella delle prove a cui vanno le regioni (0: la traccia)
        let mut fila = 0;
        for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (w, rest) = l.split_once(' ').unwrap_or((l, ""));
            let nums = || rest.split_whitespace().map(|x| x.parse::<i64>()).collect::<Result<Vec<_>, _>>();
            let n = |i: usize, v: &[i64], lo: i64, hi: i64| v.get(i).copied().unwrap_or(lo).clamp(lo, hi);
            fn track(song: &mut Song, cur: Option<usize>) -> Option<&mut Track> {
                song.canale_mut(cur?)
            }
            /// La regione a cui vanno le righe che la seguono.
            fn ultima(song: &mut Song, cur: Option<usize>, in_live: bool, fila: usize) -> Option<&mut Region> {
                if in_live {
                    return song.live.cells.last_mut().map(|c| &mut c.region);
                }
                let t = track(song, cur)?;
                if fila > 0 { t.prove.get_mut(fila - 1)?.last_mut() } else { t.regions.last_mut() }
            }
            match w {
                "diapason" => {}
                "tempo" => song.bpm = n(0, &nums().map_err(|_| bad(l))?, 30, 300) as u32,
                "tonalita" => {
                    let mut it = rest.split_whitespace();
                    song.key = it.next().and_then(|k| k.parse::<u8>().ok()).ok_or_else(|| bad(l))? % 12;
                    song.minor = it.next() == Some("min");
                }
                "metrica" => {
                    let v = nums().map_err(|_| bad(l))?;
                    song.sig = (n(0, &v, 1, 12) as u8, if n(1, &v, 4, 8) == 8 { 8 } else { 4 });
                }
                "ciclo" => {
                    let v = nums().map_err(|_| bad(l))?;
                    let a = n(0, &v, 0, MAX_BARS as i64 - 1) as u32;
                    song.cycle = (a, (n(1, &v, 0, MAX_BARS as i64) as u32).max(a + 1));
                    song.cycle_on = n(2, &v, 0, 1) == 1;
                }
                "accordo" => {
                    let v = nums().map_err(|_| bad(l))?;
                    if song.chords.len() < 1024 {
                        song.chords.push(Chord { at: n(0, &v, 0, (MAX_BARS * 4 * TPQ) as i64) as u32, root: n(1, &v, 0, 11) as u8, q: n(2, &v, 0, studio::QUALITIES.len() as i64 - 1) as u8 });
                    }
                }
                "campionatore" => {
                    let mut it = rest.splitn(3, '|');
                    let v: Vec<i64> = it.next().unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    let (path, name) = (it.next().unwrap_or("").trim(), it.next().unwrap_or("").trim());
                    if v.len() != 3 || name.is_empty() {
                        return Err(bad(l));
                    }
                    song.samplers.push(Sampler { name: name.into(), path: path.into(), preset: v[0].clamp(0, 65535) as u16, root: v[1].clamp(0, 127) as u8, looped: v[2] == 1 });
                }
                "gruppo" => {
                    let mut it = rest.splitn(4, ' ');
                    let mut num = || it.next().and_then(|x| x.parse::<u8>().ok()).ok_or_else(|| bad(l));
                    let (id, open, vol) = (num()?.max(1), num()? == 1, num()?.min(100));
                    song.stacks.push(Stack { id, open, vol, name: it.next().unwrap_or("Gruppo").into() });
                }
                "plugin" => {
                    let sl = Slot::from_text(rest).ok_or_else(|| bad(l))?;
                    if let Some(t) = track(&mut song, cur).filter(|t| t.fxs.len() < 16) {
                        t.fxs.push(sl);
                    }
                }
                "strumento" => {
                    if let Some(t) = track(&mut song, cur) {
                        t.sampler = Some(rest.trim().into());
                    }
                }
                "nel_gruppo" => {
                    let v = nums().map_err(|_| bad(l))?;
                    if let Some(t) = track(&mut song, cur) {
                        t.stack = n(0, &v, 0, 255) as u8;
                    }
                }
                "segue" => {
                    let v = nums().map_err(|_| bad(l))?;
                    track(&mut song, cur).into_iter().for_each(|t| t.segue = n(0, &v, 0, 2) as u8);
                }
                "live" => {
                    let v = nums().map_err(|_| bad(l))?;
                    (song.live.quant, song.live.scenes) = (n(0, &v, 0, 2) as u8, n(1, &v, 1, 16) as u8);
                }
                "cella" => {
                    let v = nums().map_err(|_| bad(l))?;
                    cell = Some((n(0, &v, 0, 63) as u8, n(1, &v, 0, 15) as u8));
                }
                "file" => {
                    let last = ultima(&mut song, cur, in_live, fila);
                    if let Some(Body::Audio(a)) = last.map(|r| &mut r.body) {
                        a.path = rest.trim().into();
                    }
                }
                "riga" => {
                    let mut it = rest.split_whitespace();
                    let key = it.next().and_then(|x| x.parse::<u8>().ok()).ok_or_else(|| bad(l))?.min(127);
                    let vels: Vec<u8> = it.next().unwrap_or("").as_bytes().chunks(2).filter_map(|c| core::str::from_utf8(c).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).map(|v| v.min(127)).collect();
                    let last = ultima(&mut song, cur, in_live, fila);
                    if let Some(Body::Steps(st)) = last.map(|r| &mut r.body) {
                        if st.rows.len() < 32 {
                            let len = st.len as usize;
                            st.rows.push((key, (0..len).map(|i| vels.get(i).copied().unwrap_or(0)).collect()));
                        }
                    }
                }
                "metronomo" => song.click = rest.trim() == "1",
                "conteggio" => song.count_in = rest.trim() == "1",
                "eco" => {
                    let v = nums().map_err(|_| bad(l))?;
                    // I brani di prima tenevano qui i due valori dell'eco.
                    song.set_eco("ogni", n(0, &v, 1, 16) as u8);
                    song.set_eco("torna", n(1, &v, 0, 90) as u8);
                }
                "marcatore" => {
                    let mut it = rest.splitn(3, ' ');
                    let mut num = || it.next().and_then(|x| x.parse::<u32>().ok()).ok_or_else(|| bad(l));
                    let (at, len) = (num()?.min(MAX_BARS - 1), num()?.clamp(1, MAX_BARS));
                    song.markers.push(Marker { at, len, name: it.next().unwrap_or("Sezione").into() });
                }
                "titolo" => song.titolo = rest.into(),
                "autore" => song.autore = rest.into(),
                "copertina" => song.copertina = rest.into(),
                "tavola" => song.tavola.clear(),
                "consegna" => {
                    let (c, parte) = rest.split_once(' ').unwrap_or((rest, ""));
                    song.tavola.push((c.parse().map_err(|_| bad(l))?, parte.into()));
                }
                "verso" => {
                    let mut it = rest.splitn(3, ' ');
                    let mut num = || it.next().and_then(|x| x.parse::<u32>().ok()).ok_or_else(|| bad(l));
                    let (at, len) = (num()?.min(MAX_BARS * 64 * TPQ), num()?.clamp(1, MAX_BARS * 64 * TPQ));
                    song.versi.push(parole::Verso { at, len, testo: it.next().unwrap_or("").into() });
                }
                "cartella" => {
                    let k = n(0, &nums().map_err(|_| bad(l))?, 1, 99) as usize;
                    if let Some(t) = track(&mut song, cur) {
                        t.prove.resize(k.max(t.prove.len()), Vec::new());
                        fila = k;
                    }
                }
                "segno" => {
                    let v = nums().map_err(|_| bad(l))?;
                    let (prova, voto, da) = (n(0, &v, 1, 99) as u8, n(3, &v, 1, 3) as u8, n(1, &v, 0, (MAX_BARS * 64 * TPQ) as i64) as u32);
                    let x = segni::Segno { prova, da, a: n(2, &v, da as i64 + 1, (MAX_BARS * 64 * TPQ) as i64 + 1) as u32, voto };
                    track(&mut song, cur).into_iter().for_each(|t| t.segni.push(x));
                }
                "prova" => {
                    let k = n(0, &nums().map_err(|_| bad(l))?, 0, 99) as u8;
                    if let Some(r) = ultima(&mut song, cur, in_live, fila) {
                        r.prova = k;
                    }
                }
                "traccia" => {
                    fila = 0;
                    let mut it = rest.splitn(6, ' ');
                    let kind = match it.next() {
                        Some("batterista") => Kind::Drummer,
                        Some("audio") => Kind::Audio,
                        Some("master") => Kind::Master,
                        Some("sala") => Kind::Bus,
                        Some("eco") => Kind::Bus,
                        _ => Kind::Inst,
                    };
                    let eco = rest.starts_with("eco ");
                    let patch = sound::patch(&it.next().unwrap_or("").replace('_', " "));
                    let mut t = Track::new(kind, patch);
                    t.vol = it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(80).clamp(0, 100) as u8;
                    t.pan = it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0).clamp(-50, 50) as i8;
                    let fl = it.next().unwrap_or("");
                    (t.mute, t.solo, t.arm, t.show_auto) = (fl.contains('m'), fl.contains('s'), fl.contains('r'), fl.contains('a'));
                    if let Some(nm) = it.next().filter(|s| !s.is_empty()) {
                        t.name = nm.into();
                    }
                    if kind == Kind::Master {
                        song.master = t;
                        cur = Some(USCITA);
                    } else if kind == Kind::Bus {
                        song.buses[eco as usize] = t;
                        cur = Some(SALA + eco as usize);
                    } else if song.tracks.len() < 64 {
                        song.tracks.push(t);
                        cur = Some(song.tracks.len() - 1);
                    } else {
                        cur = None;
                    }
                }
                "manopole" => {
                    let v = nums().map_err(|_| bad(l))?;
                    if let Some(t) = track(&mut song, cur) {
                        t.knobs = core::array::from_fn(|i| n(i, &v, 0, 100) as u8);
                    }
                }
                "effetti" => {
                    let v = nums().map_err(|_| bad(l))?;
                    if let Some(t) = track(&mut song, cur) {
                        let amp = t.fx.amp;
                        t.fx = Fx { eq_on: n(0, &v, 0, 1) == 1, eq: core::array::from_fn(|i| n(i + 1, &v, -24, 24) as i8), comp: n(5, &v, 0, 100) as u8, reverb: n(6, &v, 0, 100) as u8, echo: n(7, &v, 0, 100) as u8, amp };
                    }
                }
                "amp" => {
                    let v = nums().map_err(|_| bad(l))?;
                    let k = |i| n(i, &v, 0, 100) as u8;
                    if let Some(t) = track(&mut song, cur) {
                        t.fx.amp = Some(Amp { model: n(0, &v, 0, 3) as u8, gain: k(1), bass: k(2), mid: k(3), treble: k(4), presence: k(5), master: k(6) });
                    }
                }
                "auto" => {
                    let (what, pts) = rest.split_once(' ').unwrap_or((rest, ""));
                    let mut v = Vec::new();
                    for p in pts.split_whitespace() {
                        let (a, b) = p.split_once(':').ok_or_else(|| bad(l))?;
                        v.push((a.parse::<u32>().map_err(|_| bad(l))?.min(MAX_BARS * BATTUTA), b.parse::<i32>().map_err(|_| bad(l))?));
                    }
                    v.sort_by_key(|p| p.0);
                    v.truncate(1024);
                    if let Some(t) = track(&mut song, cur) {
                        match what {
                            "pan" => t.auto_pan = v.iter().map(|p| (p.0, p.1.clamp(-50, 50) as i8)).collect(),
                            _ => t.auto_vol = v.iter().map(|p| (p.0, p.1.clamp(0, 100) as u8)).collect(),
                        }
                    }
                }
                "regione" => {
                    let (head, nm) = rest.split_once('|').unwrap_or((rest, ""));
                    let v: Vec<&str> = head.split_whitespace().collect();
                    let num = |i: usize| v.get(i).and_then(|x| x.parse::<i64>().ok()).ok_or_else(|| bad(l));
                    let max = (MAX_BARS * 4 * TPQ) as i64;
                    let at = num(0)?.clamp(0, max - 1);
                    let len = num(1)?.clamp(1, max - at);
                    let bit = |i: usize| num(i).map_or(0, |x| x as u32);
                    let modo = |i: usize| if v.len() < i + 4 { Default::default() } else { musicisti::Modo { idea: bit(i) as u8, dietro: bit(i + 1).min(50) as u8, segue: bit(i + 2) == 1, spazio: bit(i + 3) == 1 } };
                    let body = match v.get(6).copied() {
                        Some("batterista") => {
                            let g = |i: usize| num(i).map(|x| x.clamp(0, 100) as u8);
                            Body::Drums(Groove { who: g(7)?.min(drummers().len() as u8 - 1), x: g(8)?, y: g(9)?, parts: g(10)? & 15, fill: g(11)?, swing: g(12)?, modo: modo(13), tuoi: core::array::from_fn(|i| (bit(17 + 2 * i), bit(18 + 2 * i))) })
                        }
                        Some("loop") => Body::Loop(num(7)?.clamp(0, gen::LOOPS as i64 - 1) as u16),
                        Some("sessione") => {
                            let g = |i: usize| num(i).map(|x| x.clamp(0, 100) as u8);
                            Body::Session(Player { kind: g(7)?.min(2), style: g(8)?.min(studio::STYLES.len() as u8 - 1), x: g(9)?, y: g(10)?, modo: modo(11) })
                        }
                        Some("passi") => Body::Steps(Steps { grid: num(7)?.clamp(1, 24) as u8, len: num(8)?.clamp(1, 64) as u8, rows: Vec::new() }),
                        Some("audio") => Body::Audio(AudioRef { path: String::new(), bpm: num(7)?.clamp(0, 300) as u16, tune: num(8)?.clamp(0, 100) as u8, flex: num(9)? == 1 }),
                        _ => Body::Midi(Vec::new()),
                    };
                    let mut r = Region::new(at as u32, len as u32, nm.trim(), body);
                    (r.gain, r.fade_in, r.fade_out, r.shift) = (num(2)?.clamp(-24, 12) as i8, num(3)?.clamp(0, len) as u32, num(4)?.clamp(0, len) as u32, num(5)?.clamp(-24, 24) as i8);
                    if let Some((t, sc)) = cell.take() {
                        if song.live.cells.len() < 512 {
                            song.live.cells.push(Cell { track: t, scene: sc, region: r });
                            in_live = true;
                        }
                        continue;
                    }
                    in_live = false;
                    if let Some(t) = track(&mut song, cur).filter(|t| !matches!(t.kind, Kind::Master | Kind::Bus)) {
                        let v = if fila > 0 { &mut t.prove[fila - 1] } else { &mut t.regions };
                        if v.len() < 512 {
                            v.push(r);
                        }
                    }
                }
                "da" => {
                    let k = nums().ok().and_then(|v| v.first().copied()).ok_or_else(|| bad(l))?;
                    let last = ultima(&mut song, cur, in_live, fila);
                    if let Some(r) = last {
                        r.skip = k.clamp(0, (MAX_BARS * 64 * TPQ) as i64) as u32;
                    }
                }
                "n" => {
                    let v = nums().map_err(|_| bad(l))?;
                    if v.len() != 4 {
                        return Err(bad(l));
                    }
                    let last = ultima(&mut song, cur, in_live, fila);
                    if let Some(Body::Midi(notes)) = last.map(|r| &mut r.body) {
                        if notes.len() < 4096 {
                            notes.push(Note::new(v[0], v[1], v[2], v[3]));
                        }
                    }
                }
                _ => return Err(bad(l)),
            }
        }
        // Fino alla versione 2 un movimento era diviso in 24.
        if s.trim_start().split_whitespace().nth(1) != Some("3") {
            song.infittisci();
        }
        Ok(song)
    }

    /// Porta un brano dalla griglia a 24 tick per movimento a quella di oggi.
    fn infittisci(&mut self) {
        self.chords.iter_mut().for_each(|c| c.at *= G);
        for t in core::iter::once(&mut self.master).chain(&mut self.tracks) {
            t.auto_vol.iter_mut().for_each(|p| p.0 *= G);
            t.auto_pan.iter_mut().for_each(|p| p.0 *= G);
        }
        for r in self.tracks.iter_mut().flat_map(|t| &mut t.regions).chain(self.live.cells.iter_mut().map(|c| &mut c.region)) {
            [&mut r.at, &mut r.len, &mut r.skip, &mut r.fade_in, &mut r.fade_out].into_iter().for_each(|x| *x *= G);
            if let Body::Midi(n) = &mut r.body {
                n.iter_mut().for_each(|n| (n.at, n.len) = (n.at * G, n.len * G));
            }
        }
    }
}

/// Una regione in testo: la riga `regione` e quelle del suo contenuto.
fn region_text(r: &Region) -> String {
    let modo = |m: &musicisti::Modo| format!(" {} {} {} {}", m.idea, m.dietro, m.segue as u8, m.spazio as u8);
    let body = match &r.body {
        Body::Midi(_) => String::from("midi"),
        Body::Drums(g) => {
            let mut s = format!("batterista {} {} {} {} {} {}{}", g.who, g.x, g.y, g.parts, g.fill, g.swing, modo(&g.modo));
            if g.tuoi != musicisti::Tuoi::default() {
                g.tuoi.iter().for_each(|t| s += &format!(" {} {}", t.0, t.1));
            }
            s
        }
        Body::Loop(id) => format!("loop {id}"),
        Body::Session(p) => format!("sessione {} {} {} {}{}", p.kind, p.style, p.x, p.y, modo(&p.modo)),
        Body::Steps(st) => format!("passi {} {}", st.grid, st.len),
        Body::Audio(a) => format!("audio {} {} {}", a.bpm, a.tune, a.flex as u8),
    };
    let mut s = format!("regione {} {} {} {} {} {} {body} | {}\n", r.at, r.len, r.gain, r.fade_in, r.fade_out, r.shift, r.name);
    if r.skip > 0 {
        s += &format!("da {}\n", r.skip);
    }
    if r.prova > 0 {
        s += &format!("prova {}\n", r.prova);
    }
    match &r.body {
        Body::Steps(st) => {
            for (k, v) in &st.rows {
                s += &format!("riga {k} {}\n", v.iter().map(|x| format!("{x:02x}")).collect::<String>());
            }
        }
        Body::Audio(a) => s += &format!("file {}\n", a.path),
        _ => {}
    }
    for n in r.notes() {
        s += &format!("n {} {} {} {}\n", n.at, n.len, n.key, n.vel);
    }
    s
}

/// Vecchio formato: `bpm N`, poi `inizio durata altezza intensità` in sedicesimi.
fn old(s: &str) -> Result<Song, String> {
    let mut song = Song::default();
    let mut notes = Vec::new();
    for l in s.lines().filter(|l| !l.trim().is_empty()) {
        let v: Vec<u32> = l.trim_start_matches("bpm").split_whitespace().map(|x| x.parse().map_err(|_| format!("riga rotta / bad line: {l}"))).collect::<Result<_, _>>()?;
        match v[..] {
            [b] if l.starts_with("bpm") => song.bpm = b.clamp(30, 300),
            [at, len, key, vel] => notes.push(Note::new(at as i64 * (6 * G) as i64, len as i64 * (6 * G) as i64, key as i64, vel as i64)),
            _ => return Err(format!("riga rotta / bad line: {l}")),
        }
    }
    notes.sort_by_key(|n| (n.at, n.key));
    let i = song.add_track(Kind::Inst, None);
    let end = notes.iter().map(Note::end).max().unwrap_or(0);
    let len = end.div_ceil(song.bar()).max(1) * song.bar();
    song.tracks[i].regions.push(Region::new(0, len, "Melodia", Body::Midi(notes)));
    Ok(song)
}

/// Regione MIDI vuota lunga `bars` battute, per registrare o disegnare.
pub fn empty_region(song: &Song, at: u32, bars: u32) -> Region {
    Region::new(at, bars.max(1) * song.bar(), "Regione MIDI", Body::Midi(vec![]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip_and_old_format() {
        for t in &TEMPLATES {
            let s = (t.make)();
            let back = Song::from_text(&s.to_text()).unwrap();
            assert_eq!(back, s, "{}", t.name);
        }
        let s = Song::from_text("bpm 108\n0 2 60 96\n24 8 72 110\n").unwrap();
        assert_eq!(s.bpm, 108);
        let r = &s.tracks[0].regions[0];
        assert_eq!(r.notes()[1], Note { at: 6 * TPQ, len: 2 * TPQ, key: 72, vel: 110 });
        assert_eq!(r.len, 2 * BATTUTA);
        assert!(Song::from_text("1 2").is_err());
        assert!(Song::from_text("diapason 2\nboh 3").is_err());
        // I brani salvati con 24 tick per movimento suonano come prima.
        let v = "traccia strumento x 80 0 ---- A\nregione 96 48 0 12 0 0 midi | R\nn 24 12 60 90\n";
        let (due, tre) = (Song::from_text(&format!("diapason 2\n{v}")).unwrap(), Song::from_text(&format!("diapason 3\n{v}")).unwrap());
        let (r, q) = (&due.tracks[0].regions[0], &tre.tracks[0].regions[0]);
        assert_eq!((r.at, r.len, r.fade_in, r.notes()[0].at), (BATTUTA, 2 * TPQ, TPQ / 2, TPQ));
        assert_eq!((q.at, q.notes()[0].len), (96, 12));
        // limiti: numeri enormi restano nel brano
        let s = Song::from_text("diapason 2\ntraccia strumento x 999 -999 msra A\nregione 99999999 99999999 0 0 0 0 midi | R\nn 4294967290 16 300 0\n").unwrap();
        let t = &s.tracks[0];
        assert_eq!((t.vol, t.pan, t.mute, t.solo), (100, -50, true, true));
        assert!(t.regions[0].end() <= MAX_BARS * BATTUTA * G);
        assert_eq!(t.regions[0].notes()[0].key, 127);
    }

    #[test]
    fn positions_quantize_markers() {
        let mut s = Song { bpm: 120, ..Song::default() };
        assert_eq!(s.bbt(0), (1, 1, 1));
        assert_eq!(s.bbt(BATTUTA + TPQ + TPQ / 4), (2, 2, 2));
        assert_eq!(s.ms(BATTUTA), 2000);
        s.sig = (6, 8);
        assert_eq!(s.bar(), 3 * TPQ);
        s.sig = (4, 4);
        let i = s.add_track(Kind::Inst, None);
        s.tracks[i].regions.push(Region::new(0, BATTUTA, "A", Body::Midi(vec![Note::new(7, 6, 60, 90), Note::new(20, 6, 62, 90)])));
        s.quantize(i, 0, 6, 100);
        assert_eq!(s.tracks[i].regions[0].notes().iter().map(|n| n.at).collect::<Vec<_>>(), [6, 18]);
        s.transpose(i, 0, 12);
        assert_eq!(s.tracks[i].regions[0].notes()[0].key, 72);
        s.markers = vec![Marker { at: 0, len: 1, name: "Intro".into() }, Marker { at: 1, len: 1, name: "Strofa".into() }];
        s.move_marker(0, 4);
        assert_eq!((s.markers[1].at, s.tracks[i].regions[0].at), (4, 4 * BATTUTA));
        assert_eq!(key_name(9, true), "La min.");
        assert_eq!(parse_key("fa#"), Some(6));
        let mut t = Track::new(Kind::Inst, 0);
        t.auto_vol = vec![(0, 0), (100, 100)];
        assert_eq!(t.vol_at(50), 50);
        assert_eq!(t.vol_at(500), 100);
    }
}

#[cfg(test)]
mod canali {
    use super::*;

    #[test]
    fn gli_effetti_si_vedono_e_suonano_uguali() {
        let mut s = vento::brano();
        (s.cycle_on, s.click) = (false, false);
        let pezzo = |s: &Song| {
            let mut e = sound::Engine::new(s, 22050, None);
            e.seek(13 * s.bar());
            let mut q = vec![0i16; 44100];
            e.render(&mut q);
            q
        };
        let prima = pezzo(&s);
        s.esplicito();
        assert!(s.tracks.iter().all(|t| !t.fx.eq_on && t.fx.comp == 0 && t.fx.amp.is_none()));
        assert!(s.master.fxs[0].id == "compressore" && s.tracks.iter().any(|t| t.fxs.iter().any(|f| f.id == "equalizzatore")));
        assert!(pezzo(&s) == prima, "stesso suono");
        // Si salvano e si riaprono, con la sala e l'eco toccati.
        s.buses[0].vol = 70;
        s.set_eco("torna", 50);
        s.master.fxs.extend(plugin::Slot::new("riverbero"));
        let d = Song::from_text(&s.to_text()).unwrap();
        assert!(d == s, "{}", s.to_text());
        assert!(Song::from_text("diapason 3\neco 6 20\n").unwrap().eco("ogni") == 6);
    }
}
