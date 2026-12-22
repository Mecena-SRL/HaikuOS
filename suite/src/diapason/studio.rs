//! Le funzioni "da studio" sopra il brano: traccia accordi e strisce di accordi,
//! Session Player (basso, tastiere, chitarra) che seguono gli accordi, sequencer a
//! passi, Live Loops (celle, scene, quantizzazione dell'avvio, esecuzione registrata
//! nell'arrangiamento), gruppi di tracce, campionatori da file (SF2, SFZ, Quick
//! Sampler), quantizzazione alla scala, assistente di mastering e suoneria.
use super::sound::{render_with, Bank};
use super::{gen, plugin, Body, Kind, Note, Region, Song, Track, G, TPQ};
use alloc::{format, string::String, vec, vec::Vec};
use prisma::audio::dsp::Loudness;
use prisma::Pcm;

// ------------------------------------------------------------ accordi

/// Un accordo della traccia accordi: da `at` (tick) fino al successivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub at: u32,
    pub root: u8,
    pub q: u8,
}

/// Qualità: suffisso, intervalli dalla fondamentale.
pub const QUALITIES: [(&str, &[u8]); 9] = [("", &[0, 4, 7]), ("m", &[0, 3, 7]), ("7", &[0, 4, 7, 10]), ("maj7", &[0, 4, 7, 11]), ("m7", &[0, 3, 7, 10]), ("sus4", &[0, 5, 7]), ("°", &[0, 3, 6]), ("sus2", &[0, 2, 7]), ("6", &[0, 4, 7, 9])];

const NAMES: [&str; 12] = ["Do", "Do#", "Re", "Mib", "Mi", "Fa", "Fa#", "Sol", "Lab", "La", "Sib", "Si"];

impl Chord {
    pub fn name(&self) -> String {
        format!("{}{}", NAMES[self.root as usize % 12], QUALITIES[self.q as usize % QUALITIES.len()].0)
    }
    pub fn intervals(&self) -> &'static [u8] {
        QUALITIES[self.q as usize % QUALITIES.len()].1
    }
    /// Note dell'accordo dalla prima fondamentale sopra `base`, `n` voci (rivolto stretto).
    pub fn voicing(&self, base: u8, n: usize) -> Vec<u8> {
        let iv = self.intervals();
        let root = base + (self.root + 12 - base % 12) % 12;
        (0..n).map(|i| root + iv[i % iv.len()] + 12 * (i / iv.len()) as u8).collect()
    }
    /// Fondamentale più vicina a `around` (per le linee di basso).
    pub fn bass(&self, around: u8) -> u8 {
        let r = around - around % 12 + self.root;
        if r > around + 6 { r - 12 } else if r + 6 < around { r + 12 } else { r }
    }
}

/// Le sette triadi della tonalità, come le strisce di accordi delle Smart Instrument.
pub fn diatonic(key: u8, minor: bool) -> [Chord; 7] {
    let sc: [u8; 7] = if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    core::array::from_fn(|d| {
        let (a, b, c) = (sc[d], sc[(d + 2) % 7] + if d + 2 >= 7 { 12 } else { 0 }, sc[(d + 4) % 7] + if d + 4 >= 7 { 12 } else { 0 });
        let q = match (b - a, c - a) {
            (3, 7) => 1,
            (3, 6) => 6,
            _ => 0,
        };
        Chord { at: 0, root: (key + a) % 12, q }
    })
}

/// Grado in numeri romani (I, ii, V...) di un accordo nella tonalità, se c'è.
pub fn roman(key: u8, minor: bool, c: &Chord) -> Option<String> {
    let d = diatonic(key, minor).iter().position(|x| x.root == c.root)?;
    let r = ["I", "II", "III", "IV", "V", "VI", "VII"][d];
    Some(if matches!(c.q, 1 | 4 | 6) { r.to_lowercase() } else { r.into() })
}

/// Accordo in vigore al tick `t`: quello della traccia accordi o il giro della
/// tonalità (I–V–vi–IV, in minore i–VI–III–VII) battuta per battuta.
pub fn chord_at(song: &Song, t: u32) -> Chord {
    if let Some(c) = song.chords.iter().rev().find(|c| c.at <= t).or(song.chords.first()) {
        return *c;
    }
    let d = diatonic(song.key, song.minor);
    let prog = if song.minor { [0, 5, 2, 6] } else { [0, 4, 5, 3] };
    d[prog[(t / song.bar()) as usize % 4]]
}

/// Accordi da testo: "Do Lam Fa Sol" o con le battute "1:Do 3:Lam" (una battuta l'uno).
pub fn parse_chords(song: &Song, s: &str) -> Result<Vec<Chord>, String> {
    let mut out = Vec::new();
    for (i, w) in s.split_whitespace().enumerate() {
        let (bar, name) = match w.split_once(':') {
            Some((b, n)) => (b.parse::<u32>().map_err(|_| format!("battuta? {w}"))?.max(1) - 1, n),
            None => (i as u32, w),
        };
        out.push(parse_chord(name).map(|(root, q)| Chord { at: bar * song.bar(), root, q }).ok_or_else(|| format!("accordo sconosciuto / unknown chord: {name}"))?);
    }
    out.sort_by_key(|c| c.at);
    Ok(out)
}

/// "Lam7" → (9, m7), "Fa#" → (6, maggiore), "Sib6", "Si°".
pub fn parse_chord(s: &str) -> Option<(u8, u8)> {
    let low = s.to_lowercase();
    let roots = [("do#", 1), ("reb", 1), ("re#", 3), ("mib", 3), ("fa#", 6), ("solb", 6), ("sol#", 8), ("lab", 8), ("la#", 10), ("sib", 10), ("do", 0), ("re", 2), ("mi", 4), ("fa", 5), ("sol", 7), ("la", 9), ("si", 11)];
    let (pre, root) = roots.iter().find(|(p, _)| low.starts_with(p))?;
    let rest = &low[pre.len()..];
    let q = QUALITIES.iter().enumerate().rev().find(|(_, (suf, _))| rest == suf.to_lowercase() || (rest == "min" && *suf == "m") || (rest == "dim" && *suf == "°"))?.0;
    Some((*root as u8, q as u8))
}

// ------------------------------------------------------------ Session Player

/// Session Player di una regione: strumento (0 basso, 1 tastiere, 2 chitarra), stile
/// (`STYLES`), complessità e intensità (0..=100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub kind: u8,
    pub style: u8,
    pub x: u8,
    pub y: u8,
}

/// Stili: (strumento, nome, descrizione).
pub const STYLES: [(u8, &str, &str); 12] = [
    (0, "Tonico", "Fondamentali sul battere, solido."),
    (0, "Groove", "Ottave e note di passaggio pop."),
    (0, "Walking", "Quarti che camminano, jazz."),
    (0, "Funk", "Sedicesimi sincopati e note morte."),
    (1, "Accordi", "Accordi pieni a ogni battuta."),
    (1, "Ballata", "Basso a sinistra, accordi spezzati."),
    (1, "Pop", "Ottavi ritmici con le spinte."),
    (1, "Arpeggio", "Arpeggi in ottavi o sedicesimi."),
    (2, "Pennata", "Pennate su e giù da cantautore."),
    (2, "Arpeggio", "Fingerpicking dolce."),
    (2, "Power", "Power chord in ottavi, rock."),
    (2, "Reggae", "Colpi in levare."),
];

pub const PLAYERS: [&str; 3] = ["Basso", "Tastiere", "Chitarra"];

impl Player {
    pub fn new(kind: u8) -> Player {
        Player { kind: kind.min(2), style: STYLES.iter().position(|s| s.0 == kind.min(2)).unwrap_or(0) as u8, x: 45, y: 60 }
    }
    pub fn style_name(&self) -> &'static str {
        STYLES[self.style as usize % STYLES.len()].1
    }
}

/// Note del Session Player sulla regione `r` (tick relativi all'inizio della regione).
pub fn session_notes(song: &Song, r: &Region, p: &Player) -> Vec<Note> {
    let (bar, beat) = (song.bar(), song.beat());
    let st = STYLES[p.style as usize % STYLES.len()].1;
    let (x, y) = (p.x as u32, p.y as u32);
    let base = 45 + y * 70 / 100;
    let mut v = Vec::new();
    let mut put = |at: u32, len: u32, key: u8, vel: u32| {
        if at < r.len {
            let h = gen::hash(at / G * 7 + key as u32);
            v.push(Note::new(at as i64, len.min(r.len - at) as i64, key as i64, (vel + h % 9).min(127) as i64));
        }
    };
    let mut t = 0;
    while t < r.len {
        let c = chord_at(song, r.at + t);
        let next = song.chords.iter().find(|k| k.at > r.at + t).map_or(u32::MAX, |k| k.at - r.at);
        let end = ((t / bar + 1) * bar).min(next).min(r.len);
        let span = end - t;
        let b = c.bass(40);
        let busy = x > 60;
        match (p.kind, st) {
            (0, "Tonico") => {
                for k in (0..span).step_by(if busy { beat as usize } else { 2 * beat as usize }) {
                    put(t + k, beat * if busy { 1 } else { 2 } - 2 * G, b, base);
                }
            }
            (0, "Groove") => {
                for (i, k) in (0..span).step_by(TPQ as usize / 2).enumerate() {
                    let key = if i % 4 == 3 { b + 12 } else if busy && i % 8 == 6 { b + 7 } else { b };
                    if i % 2 == 0 || busy || i % 8 == 3 {
                        put(t + k, TPQ / 2 - 2 * G, key, base - 10 * (i % 2) as u32);
                    }
                }
            }
            (0, "Walking") => {
                let tones = [0i32, c.intervals()[1] as i32, 7, if busy { 9 } else { 5 }];
                for (i, k) in (0..span).step_by(beat as usize).enumerate() {
                    // l'ultima nota della battuta si avvicina all'accordo dopo
                    let nx = chord_at(song, r.at + end).bass(40) as i32;
                    let key = if k + beat >= span { nx - 1 } else { b as i32 + tones[i % 4] };
                    put(t + k, beat - 3 * G, key.clamp(28, 60) as u8, base);
                }
            }
            (0, _) => {
                let pat = b"X..xX.x.X..xx.X.";
                for (i, k) in (0..span).step_by(TPQ as usize / 4).enumerate() {
                    match pat[i % 16] {
                        b'X' => put(t + k, 5 * G, b, base + 10),
                        b'x' if busy || i % 3 == 0 => put(t + k, 3 * G, b + 12, base - 15),
                        _ => {}
                    }
                }
            }
            (1, "Accordi") => {
                for k in (0..span).step_by(if busy { 2 * beat as usize } else { bar as usize }) {
                    for key in c.voicing(55, 4) {
                        put(t + k, if busy { 2 * beat } else { span } - 3 * G, key, base - 8);
                    }
                    put(t + k, span.min(bar) - 3 * G, c.bass(43), base - 12);
                }
            }
            (1, "Ballata") => {
                put(t, span - 2 * G, c.bass(40), base - 5);
                let up = c.voicing(60, 3);
                for (i, k) in (0..span).step_by(TPQ as usize / 2).enumerate().skip(1) {
                    if i % 2 == 0 || busy {
                        put(t + k, TPQ / 2, up[i % 3], base - 20);
                    }
                }
            }
            (1, "Pop") => {
                let pat = b"X.x.X.x.";
                for (i, k) in (0..span).step_by(TPQ as usize / 2).enumerate() {
                    if pat[i % 8] != b'.' && (busy || pat[i % 8] == b'X' || i % 4 == 2) {
                        for key in c.voicing(57, 3) {
                            put(t + k, TPQ / 2 - 2 * G, key, base - if pat[i % 8] == b'X' { 0 } else { 15 });
                        }
                    }
                }
            }
            (1, _) | (2, "Arpeggio") => {
                let step = if busy { TPQ / 4 } else { TPQ / 2 };
                let up = c.voicing(if p.kind == 2 { 52 } else { 60 }, 4);
                let order = [0usize, 1, 2, 3, 2, 1];
                for (i, k) in (0..span).step_by(step as usize).enumerate() {
                    put(t + k, step * 2, up[order[i % 6]], base - 12 + (i % 4 == 0) as u32 * 14);
                }
            }
            (2, "Pennata") => {
                let pat = if busy { b"D.DUD.DUD.DUD.DU" } else { b"D...D.U.U.D.D.U." };
                for (i, k) in (0..span).step_by(TPQ as usize / 4).enumerate() {
                    let ch = pat[i % 16];
                    if ch == b'.' {
                        continue;
                    }
                    let mut keys = c.voicing(52, 5);
                    if ch == b'U' {
                        keys.reverse();
                        keys.truncate(3);
                    }
                    // Le corde suonano fino alla pennata dopo.
                    let dura = (1..).find(|d| pat[(i + d) % 16] != b'.').unwrap_or(1) as u32 * TPQ / 4;
                    for key in keys {
                        put(t + k, dura, key, base - if ch == b'U' { 18 } else { 0 });
                    }
                }
            }
            (2, "Power") => {
                for (i, k) in (0..span).step_by(TPQ as usize / 2).enumerate() {
                    let r0 = c.bass(45);
                    for key in [r0, r0 + 7, r0 + 12] {
                        put(t + k, TPQ / 2 - 3 * G, key, base + (i % 2 == 0) as u32 * 10);
                    }
                }
            }
            _ => {
                for k in (beat / 2..span).step_by(beat as usize) {
                    for key in c.voicing(60, 3) {
                        put(t + k, beat / 3, key, base - 5);
                    }
                }
            }
        }
        t = end;
    }
    if p.kind > 0 {
        // Al pianoforte prima il basso; la chitarra ha già l'ordine della pennata.
        if p.kind == 1 {
            v.sort_by_key(|n| (n.at, n.key));
        }
        gen::sfasa(&mut v);
        v.retain(|n| n.at < r.len);
        v.iter_mut().for_each(|n| n.len = n.len.min(r.len - n.at));
    }
    v.sort_by_key(|n| (n.at, n.key));
    v
}

// ------------------------------------------------------------ sequencer a passi

/// Sequencer a passi: ventiquattresimi di movimento per passo (6 = sedicesimo), numero di passi, righe (nota, intensità
/// per passo; 0 = spento).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    pub grid: u8,
    pub len: u8,
    pub rows: Vec<(u8, Vec<u8>)>,
}

impl Steps {
    /// Schema di batteria di partenza: cassa, rullante, charleston chiuso e aperto, battimani.
    pub fn drums() -> Steps {
        let row = |key: u8, pat: &[u8; 16]| (key, pat.iter().map(|&c| match c {
            b'X' => 110,
            b'x' => 75,
            _ => 0,
        }).collect());
        Steps { grid: 6, len: 16, rows: vec![row(36, b"X......xX.x....."), row(38, b"....X.......X..x"), row(42, b"x.x.x.x.x.x.x.xX"), row(46, b"..............x."), row(39, b"................")] }
    }
    pub fn notes(&self, len: u32) -> Vec<Note> {
        let passo = self.grid as u32 * G;
        let cycle = passo * self.len as u32;
        let mut v = Vec::new();
        let mut at = 0;
        while at < len && cycle > 0 {
            for (key, vels) in &self.rows {
                for (i, &vel) in vels.iter().enumerate() {
                    let t = at + i as u32 * passo;
                    if vel > 0 && t < len {
                        v.push(Note::new(t as i64, ((passo - G) as i64).max(1), *key as i64, vel as i64));
                    }
                }
            }
            at += cycle;
        }
        v.sort_by_key(|n| (n.at, n.key));
        v
    }
}

// ------------------------------------------------------------ campionatori, gruppi

/// Strumento a campioni da file: nome, percorso (`.sf2`, `.sfz` o audio per il Quick
/// Sampler), preset del SoundFont, nota radice del Quick Sampler (0 = trovala) e loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sampler {
    pub name: String,
    pub path: String,
    pub preset: u16,
    pub root: u8,
    pub looped: bool,
}

impl Sampler {
    pub fn kind(&self) -> &'static str {
        let p = self.path.to_lowercase();
        if p.ends_with(".sf2") {
            "SoundFont"
        } else if p.ends_with(".sfz") {
            "SFZ"
        } else {
            "Quick Sampler"
        }
    }
}

/// Gruppo di tracce (Track Stack): identificatore, nome, aperto, volume del gruppo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    pub id: u8,
    pub name: String,
    pub open: bool,
    pub vol: u8,
}

/// Raggruppa le tracce `ids` in un nuovo gruppo; ritorna il suo identificatore.
pub fn stack(song: &mut Song, ids: &[usize], name: &str) -> u8 {
    let id = (1..=255).find(|i| !song.stacks.iter().any(|s| s.id == *i)).unwrap_or(255);
    song.stacks.push(Stack { id, name: name.into(), open: true, vol: 80 });
    for &i in ids {
        if let Some(t) = song.tracks.get_mut(i) {
            t.stack = id;
        }
    }
    id
}

/// Guadagno del gruppo di una traccia (1 se non è in un gruppo).
pub fn stack_gain(song: &Song, t: &Track) -> f32 {
    song.stacks.iter().find(|s| s.id == t.stack && t.stack > 0).map_or(1.0, |s| super::sound::gain(s.vol))
}

// ------------------------------------------------------------ Live Loops

/// Una cella della griglia: traccia, scena, il suo contenuto (una regione che si ripete).
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub track: u8,
    pub scene: u8,
    pub region: Region,
}

/// Griglia Live Loops: quantizzazione dell'avvio (0 battuta, 1 battito, 2 subito),
/// scene e celle.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub quant: u8,
    pub scenes: u8,
    pub cells: Vec<Cell>,
}

impl Default for Live {
    fn default() -> Live {
        Live { quant: 0, scenes: 4, cells: Vec::new() }
    }
}

impl Live {
    pub fn cell(&self, track: usize, scene: usize) -> Option<&Cell> {
        self.cells.iter().find(|c| c.track as usize == track && c.scene as usize == scene)
    }
    /// Tick in cui parte una cella lanciata al tick `t`.
    pub fn launch_at(&self, song: &Song, t: u32) -> u32 {
        let q = match self.quant {
            0 => song.bar(),
            1 => song.beat(),
            _ => 1,
        };
        t.div_ceil(q) * q
    }
    /// Riempie la griglia con le regioni del brano: una scena per sezione.
    pub fn from_song(song: &Song) -> Live {
        let bar = song.bar();
        let mut cells = Vec::new();
        let marks: Vec<(u32, u32)> = if song.markers.is_empty() { vec![(0, song.bars().min(8))] } else { song.markers.iter().map(|m| (m.at, m.len)).collect() };
        let mut scene = 0u8;
        for (at, _) in marks.iter().take(8) {
            for (ti, t) in song.tracks.iter().enumerate() {
                if let Some(r) = t.regions.iter().find(|r| r.at == at * bar) {
                    let mut r = r.clone();
                    r.at = 0;
                    cells.push(Cell { track: ti as u8, scene, region: r });
                }
            }
            scene += 1;
        }
        Live { quant: 0, scenes: scene.max(4), cells }
    }
}

/// Il brano che suona la griglia: ogni traccia ripete la sua cella attiva (`active[t]` =
/// scena) a partire dal tick `from`, per `bars` battute.
pub fn live_song(song: &Song, active: &[Option<u8>], from: u32, bars: u32) -> Song {
    let mut s = song.clone();
    let bar = s.bar();
    for (ti, t) in s.tracks.iter_mut().enumerate() {
        t.regions.clear();
        let Some(c) = active.get(ti).copied().flatten().and_then(|sc| song.live.cell(ti, sc as usize)) else { continue };
        let len = c.region.len.max(1);
        let mut at = from / len * len;
        while at < from + bars * bar {
            let mut r = c.region.clone();
            r.at = at;
            t.regions.push(r);
            at += len;
        }
    }
    s.cycle_on = false;
    s
}

/// Esecuzione nell'arrangiamento: le scene in ordine (scena, battute) diventano regioni
/// e sezioni del brano.
pub fn perform(song: &mut Song, order: &[(u8, u32)]) {
    let bar = song.bar();
    let mut at = 0;
    for t in song.tracks.iter_mut() {
        t.regions.clear();
    }
    song.markers.clear();
    for &(sc, bars) in order {
        let len = bars.max(1) * bar;
        for c in song.live.cells.iter().filter(|c| c.scene == sc) {
            if let Some(t) = song.tracks.get_mut(c.track as usize) {
                let mut r = c.region.clone();
                r.at = at;
                r.len = len;
                t.regions.push(r);
            }
        }
        let name = super::SECTIONS.get(sc as usize).copied().unwrap_or("Scena");
        song.markers.push(super::Marker { at: at / bar, len: bars.max(1), name: name.into() });
        at += len;
    }
}

// ------------------------------------------------------------ editing

/// Porta le note di una regione MIDI nella scala del brano.
pub fn scale_quantize(song: &mut Song, t: usize, r: usize) {
    let sc = song.scale();
    let key = song.key;
    if let Some(Body::Midi(n)) = song.tracks.get_mut(t).and_then(|t| t.regions.get_mut(r)).map(|r| &mut r.body) {
        for n in n.iter_mut() {
            n.key = plugin::snap(n.key, key, &sc);
        }
    }
}

// ------------------------------------------------------------ mastering

/// Obiettivi dell'assistente: nome, loudness integrata (LUFS), carattere.
pub const MASTER_STYLES: [(&str, f32); 4] = [("Bilanciato", -14.0), ("Caldo", -14.0), ("Brillante", -13.0), ("Potente", -10.0)];

/// Esito dell'assistente: loudness prima e dopo, picco, correzioni.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterReport {
    pub before: f32,
    pub after: f32,
    pub peak_db: f32,
    pub eq: [f32; 3],
    pub gain: f32,
}

/// Energia relativa (dB) di gravi (<200 Hz), medi e acuti (>4 kHz).
fn balance(p: &Pcm) -> [f32; 3] {
    use prisma::audio::math::{exp, to_db};
    let rate = p.rate as f32;
    let (kl, kh) = (1.0 - exp(-core::f32::consts::TAU * 200.0 / rate), 1.0 - exp(-core::f32::consts::TAU * 4000.0 / rate));
    let (mut lo, mut mid) = (0.0f32, 0.0f32);
    let mut e = [1e-12f64; 3];
    for c in p.data.chunks(2) {
        let x = (c[0] as f32 + c[c.len() - 1] as f32) / 65536.0;
        lo += (x - lo) * kl;
        mid += (x - mid) * kh;
        e[0] += (lo * lo) as f64;
        e[1] += ((mid - lo) * (mid - lo)) as f64;
        e[2] += ((x - mid) * (x - mid)) as f64;
    }
    let tot = e.iter().sum::<f64>();
    core::array::from_fn(|i| to_db((e[i] / tot) as f32) * 0.5)
}

fn lufs(p: &Pcm) -> (f32, f32) {
    let mut l = Loudness::new(p.rate, 2);
    l.push_pcm(p);
    (l.integrated(), l.peak())
}

/// Assistente di mastering: misura il mix, corregge l'equilibrio tonale (±4 dB),
/// comprime con dolcezza e porta la loudness all'obiettivo con il limitatore a -1 dBTP.
/// Scrive la catena sul master, ne riporta il volume a 0 dB e ritorna il resoconto.
pub fn master(song: &mut Song, bank: &mut Bank, style: usize) -> MasterReport {
    let (name, target) = MASTER_STYLES[style.min(MASTER_STYLES.len() - 1)];
    let rate = 22_050;
    song.master.fxs.retain(|s| !matches!(s.id.as_str(), "eq" | "comp" | "limiter"));
    // Il volume del master sta dopo il limitatore: abbassato, costringerebbe a schiacciare il brano per arrivare all'obiettivo.
    song.master.vol = 80;
    let dry = render_with(song, rate, bank);
    let (before, _) = lufs(&dry);
    let bal = balance(&dry);
    // equilibrio di riferimento di un mix pop (gravi, medi, acuti relativi) più il carattere
    let tilt = match name {
        "Caldo" => [1.5, 0.0, -1.5],
        "Brillante" => [-0.5, 0.0, 2.0],
        "Potente" => [1.0, 0.0, 1.0],
        _ => [0.0; 3],
    };
    let refb = [-3.5, -1.8, -12.0];
    let eq: [f32; 3] = core::array::from_fn(|i| ((refb[i] - bal[i]) * 0.5 + tilt[i]).clamp(-4.0, 4.0));
    let mut e = plugin::Slot::new("eq").unwrap_or_else(|| unreachable!());
    e.vals = vec![30.0, eq[0], 0.0, eq[1] * 0.5, eq[2], 0.0];
    let mut c = plugin::Slot::new("comp").unwrap_or_else(|| unreachable!());
    c.vals = vec![-20.0, if name == "Potente" { 3.0 } else { 2.0 }, 20.0, 180.0, 2.0];
    let mut lim = plugin::Slot::new("limiter").unwrap_or_else(|| unreachable!());
    let mut gain = 0.0f32;
    let mut after = before;
    let mut peak = 0.0;
    // tre passate: ognuna impara quanto rende un dB in più, perché il limitatore ne mangia una parte
    let mut yields = 1.0f32;
    for _ in 0..3 {
        let (was, had) = (gain, after);
        gain = (gain + (target - after) / yields).clamp(0.0, 18.0);
        lim.vals = vec![gain, -1.0, 80.0];
        song.master.fxs = vec![e.clone(), c.clone(), lim.clone()];
        let wet = render_with(song, rate, bank);
        (after, peak) = lufs(&wet);
        if gain - was > 0.1 {
            yields = ((after - had) / (gain - was)).clamp(0.3, 1.0);
        }
    }
    MasterReport { before, after, peak_db: peak, eq, gain }
}

// ------------------------------------------------------------ suoneria

/// Suoneria: 30 secondi dal ritornello (o dall'inizio), con dissolvenze.
pub fn ringtone(song: &Song, bank: &mut Bank, rate: u32) -> Pcm {
    let bar = song.bar();
    let end = song.tracks.iter().flat_map(|t| t.regions.iter().map(|r| r.end())).max().unwrap_or(0);
    let from = song.markers.iter().find(|m| m.name.starts_with("Ritornello") && m.at * bar + 4 * bar < end).map_or(0, |m| m.at * bar);
    let mut s = song.clone();
    s.cycle_on = false;
    for t in s.tracks.iter_mut() {
        t.regions.retain(|r| r.end() > from);
        for r in t.regions.iter_mut() {
            if r.at < from {
                // la parte prima dell'inizio si taglia (le note restano allineate)
                let cut = from - r.at;
                if let Body::Midi(n) = &mut r.body {
                    n.retain(|n| n.at >= cut);
                    n.iter_mut().for_each(|n| n.at -= cut);
                }
                (r.at, r.len) = (from, r.len - cut);
            }
            r.at -= from;
        }
    }
    s.markers.clear();
    let mut p = render_with(&s, rate, bank);
    let n = (rate as usize * 30).min(p.data.len() / 2);
    p.data.truncate(n * 2);
    let (fi, fo) = (rate as usize / 2, rate as usize * 2);
    for f in 0..n {
        let g = (f as f32 / fi as f32).min((n - f) as f32 / fo as f32).min(1.0);
        p.data[2 * f] = (p.data[2 * f] as f32 * g) as i16;
        p.data[2 * f + 1] = (p.data[2 * f + 1] as f32 * g) as i16;
    }
    p
}

/// Nuova traccia con un Session Player su tutto il brano (o 8 battute).
pub fn add_session(song: &mut Song, kind: u8) -> usize {
    let patch = super::sound::patch(["Basso elettrico", "Pianoforte a coda", "Chitarra acustica"][kind.min(2) as usize]);
    let t = song.add_track(Kind::Inst, Some(patch));
    let bars = song.bars().max(8);
    let p = Player::new(kind);
    song.tracks[t].name = format!("{} (sessione)", PLAYERS[p.kind as usize]);
    let bar = song.bar();
    song.tracks[t].regions.push(Region::new(0, bars * bar, p.style_name(), Body::Session(p)));
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diapason::{Region, TEMPLATES};

    #[test]
    fn chords_names_and_strips() {
        let d = diatonic(0, false);
        assert_eq!(d.iter().map(Chord::name).collect::<Vec<_>>(), ["Do", "Rem", "Mim", "Fa", "Sol", "Lam", "Si°"]);
        assert_eq!(diatonic(9, true)[0].name(), "Lam");
        assert_eq!(parse_chord("Lam7"), Some((9, 4)));
        assert_eq!(parse_chord("fa#"), Some((6, 0)));
        assert_eq!(parse_chord("Sib6"), Some((10, 8)));
        assert_eq!(parse_chord("Xyz"), None);
        let s = Song::default();
        let c = parse_chords(&s, "Do Lam 4:Fa").unwrap();
        assert_eq!((c[1].at, c[2].at, c[2].root), (4 * TPQ, 12 * TPQ, 5));
        assert_eq!(Chord { at: 0, root: 7, q: 2 }.voicing(48, 4), [55, 59, 62, 65]);
        assert_eq!(roman(0, false, &c[1]).as_deref(), Some("vi"));
    }

    #[test]
    fn session_players_follow_the_chords() {
        let mut s = Song::default();
        s.chords = parse_chords(&s, "Do Fa Sol Do").unwrap();
        for (i, st) in STYLES.iter().enumerate() {
            let p = Player { kind: st.0, style: i as u8, x: 70, y: 60 };
            let r = Region::new(0, 16 * TPQ, "s", Body::Session(p));
            let n = session_notes(&s, &r, &p);
            assert!(n.len() >= 4, "{}", st.1);
            assert!(n.iter().all(|n| n.end() <= 16 * TPQ), "{}", st.1);
            // nella seconda battuta (Fa) la nota più grave è un Fa (tranne il walking)
            if st.1 != "Walking" {
                let low = n.iter().filter(|n| (4 * TPQ..8 * TPQ).contains(&n.at)).map(|n| n.key).min().unwrap();
                assert!([5, 9, 0].contains(&(low % 12)), "{}: {low}", st.1);
            }
        }
    }

    #[test]
    fn steps_live_and_perform() {
        let st = Steps::drums();
        let n = st.notes(8 * TPQ);
        assert_eq!(n.iter().filter(|n| n.key == 36).count(), 8);
        let mut s = (TEMPLATES[6].make)();
        s.live = Live::from_song(&s);
        assert!(s.live.cells.len() >= 6);
        let ls = live_song(&s, &[Some(1), None, Some(1)], 12 * TPQ, 4);
        assert!(!ls.tracks[0].regions.is_empty() && ls.tracks[1].regions.is_empty());
        assert_eq!(s.live.launch_at(&s, 100 * G), 8 * TPQ);
        s.live.quant = 1;
        assert_eq!(s.live.launch_at(&s, 100 * G), 5 * TPQ);
        perform(&mut s, &[(0, 4), (1, 8), (2, 8)]);
        assert_eq!(s.markers.len(), 3);
        assert_eq!(s.bars(), 20);
        let back = Song::from_text(&s.to_text()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn mastering_reaches_the_target_without_clipping() {
        let mut s = (TEMPLATES[4].make)();
        for t in s.tracks.iter_mut() {
            t.regions.retain(|r| r.at < 32 * TPQ);
            t.regions.iter_mut().for_each(|r| r.len = r.len.min(32 * TPQ - r.at));
        }
        s.master.vol = 50;
        let mut bank = Bank::new();
        let r = master(&mut s, &mut bank, 0);
        assert!((r.after - -14.0).abs() < 1.5, "{r:?}");
        assert!(r.peak_db <= -0.5, "{r:?}");
        assert_eq!(s.master.fxs.len(), 3);
        let p = ringtone(&s, &mut bank, 8000);
        assert!(p.data.len() <= 8000 * 2 * 30 && p.data.len() > 8000 * 2 * 5);
    }
}
