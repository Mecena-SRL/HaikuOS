//! Contenuti generati: i batteristi (ritmi da stile, piano XY, pezzi e rullate), la libreria
//! dei loop (per genere, strumento, tonalità e tempo; verdi MIDI o blu audio) e i modelli di
//! progetto del selettore iniziale. Tutto deterministico: stessi parametri, stesse note.
use super::sound::{patch, render_at, Voice, PATCHES};
use super::{Body, Groove, Kind, Marker, Note, Region, Song, BATTUTA, G, HATS, KICK, PERC, TOMS, TPQ};
use alloc::{format, string::String, vec, vec::Vec};
use prisma::Pcm;

/// Mescola un intero (variazioni deterministiche).
fn h(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ x >> 16
}

// ------------------------------------------------------------- batteristi

pub struct Drummer {
    pub name: &'static str,
    pub genre: &'static str,
    pub desc: &'static str,
    /// Suono della batteria (in `PATCHES`).
    pub kit: &'static str,
    /// Cassa e rullante su 16 sedicesimi: X forte, x medio, o se complesso, g nota fantasma.
    pub kick: &'static [u8; 16],
    pub snare: &'static [u8; 16],
    /// Swing di base 0..=100 e battimani al posto del rullante.
    pub swing: u8,
    pub clap: bool,
    /// Carattere dei piatti: 0 charleston, 1 ride jazz, 2 trap (rullate di charleston),
    /// 3 house (charleston aperto in levare), 4 tamburello, 5 una presa vera (`mano::presa`).
    pub style: u8,
}

const fn dr(name: &'static str, genre: &'static str, desc: &'static str, kit: &'static str, kick: &'static [u8; 16], snare: &'static [u8; 16], swing: u8, clap: bool, style: u8) -> Drummer {
    Drummer { name, genre, desc, kit, kick, snare, swing, clap, style }
}

static DRUMMERS: [Drummer; 12] = [
    dr("Luca", "Pop rock", "Ritmi pop rock solidi e rullate generose.", "Batteria Studio", b"X.....x.X.o.....", b"....X.......X..g", 0, false, 0),
    dr("Giada", "Cantautore", "Tocco morbido, cerchietto e spazzole.", "Batteria Spazzole", b"X.......x.o.....", b"....x..g....x...", 10, false, 0),
    dr("Marco", "Rock alternativo", "Energico: piatti aperti e tanti tom.", "Batteria Studio", b"X.o...X.X.o...o.", b"....X.......X.g.", 0, false, 0),
    dr("Nina", "Hip hop", "Boom bap con swing e charleston veloci.", "Batteria Lo-fi", b"X.....X...X.o...", b"....X..g....X..g", 45, false, 0),
    dr("Theo", "Elettronica", "Cassa in quattro e battimani in levare.", "Batteria Elettronica", b"X...X...X...X..o", b"....X.......X...", 0, true, 0),
    dr("Sara", "Soul", "Suona dal vero: groove R&B pieno di note fantasma.", "Batteria Studio", b"X..o..X...X..o..", b"....X..g.g..X..g", 25, false, 5),
    dr("Bruno", "Jazz", "Spazzole e ride in swing, cassa leggera.", "Batteria Spazzole", b"X.......o.......", b"......g.....x..g", 62, false, 1),
    dr("Kai", "Trap", "808 profonda e rullate di charleston.", "Batteria 808", b"X......X..X.....", b"........X.......", 0, true, 2),
    dr("Elena", "House", "Quattro sulla cassa, charleston aperto in levare.", "Batteria 909", b"X...X...X...X...", b"....X.......X...", 0, true, 3),
    dr("Tony", "Funk", "Sedicesimi stretti e tanti colpi fantasma.", "Batteria Studio", b"X..x..X...X.x...", b"....X.gg.g..X.gg", 10, false, 0),
    dr("Rosa", "Mediterranea", "Tamburello e cassa che balla in levare.", "Batteria Studio", b"X.....X.X.....X.", b"....x.......x...", 15, false, 4),
    dr("Leo", "Lo-fi", "Pigro e polveroso, dietro il tempo.", "Batteria Lo-fi", b"X.......X.x.....", b"....X.......X...", 55, false, 0),
];

pub fn drummers() -> &'static [Drummer] {
    &DRUMMERS
}

/// Mescola un intero (variazioni deterministiche).
pub fn hash(x: u32) -> u32 {
    h(x)
}

/// Note della batteria (General MIDI) per `bars` battute da `bar` tick; `at0` è la prima
/// battuta nel brano (per frasi e rullate allineate).
pub fn groove(g: &Groove, bar: u32, bars: u32, at0: u32) -> Vec<Note> {
    let d = &DRUMMERS[g.who as usize % DRUMMERS.len()];
    let (x, y) = (g.x.min(100) as u32, g.y.min(100) as u32);
    if d.style == 5 {
        return dal_vero(g, bars, at0);
    }
    let steps = (bar / (6 * G)).max(1);
    let swing = (g.swing as u32).max(d.swing as u32);
    let mut v = Vec::new();
    let mut extra = Vec::new();
    let mut put = |b: u32, s: u32, key: u8, vel: u32| {
        let sw = if s % 2 == 1 { swing * 3 * G / 100 } else { 0 };
        let jitter = h(b * 977 + s * 31 + key as u32) % 7;
        v.push(Note::new((b * bar + s * 6 * G + sw) as i64, 5 * G as i64, key as i64, (vel + jitter).clamp(8, 127) as i64));
    };
    let base = 45 + y * 75 / 100;
    for b in 0..bars {
        let phrase = (at0 + b) % 4;
        let fill_bar = (phrase == 3 || b + 1 == bars) && g.fill as u32 > h(at0 + b) % 100 / 2;
        let fill_from = if fill_bar { steps - if g.fill > 70 { 8 } else { 4 }.min(steps) } else { steps };
        for s in 0..steps {
            let i = (s % 16) as usize;
            if s >= fill_from {
                // rullata: rullante e tom che scendono, più fitta se complessa
                if s % 2 == 0 || x > 50 {
                    let toms = [50u8, 48, 47, 45, 43, 41];
                    let k = if g.parts & TOMS != 0 { toms[((s - fill_from) as usize * 6 / (steps - fill_from).max(1) as usize).min(5)] } else { 38 };
                    put(b, s, k, base * (80 + (s - fill_from) * 20 / (steps - fill_from).max(1)) / 100);
                }
                continue;
            }
            if g.parts & KICK != 0 {
                let on = |c: u8| match c {
                    b'X' => Some(100),
                    b'x' => Some(85),
                    b'o' if x > 45 => Some(80),
                    b'g' if x > 60 => Some(35),
                    _ => None,
                };
                if let Some(p) = on(d.kick[i]) {
                    put(b, s, 36, base * p / 100);
                }
                if let Some(p) = on(d.snare[i]) {
                    let soft = y < 35 && d.snare[i] != b'g';
                    put(b, s, if d.clap && p > 50 { 39 } else if soft { 37 } else { 38 }, base * p / 100);
                }
                // più complesso: cassa in più sui sedicesimi, decisa dalla battuta
                if x > 80 && d.kick[i] == b'.' && s % 2 == 1 && h(b * 31 + s) % 100 < (x - 80) * 2 {
                    put(b, s, 36, base * 70 / 100);
                }
            }
            if g.parts & HATS != 0 {
                match d.style {
                    // ride jazz: "din, din-ga din" con il charleston col pedale sul 2 e 4
                    1 => {
                        if matches!(s % 16, 0 | 4 | 8 | 12) || (s % 8 == 6 && x > 30) {
                            put(b, s, 51, base * if s % 8 == 6 { 60 } else { 85 } / 100);
                        }
                        if s % 8 == 4 {
                            put(b, s, 44, base * 55 / 100);
                        }
                    }
                    // trap: ottavi con rullate in terzine o trentaduesimi
                    2 => {
                        if s % 2 == 0 {
                            put(b, s, 42, base * if s % 4 == 0 { 85 } else { 65 } / 100);
                        }
                        if x > 40 && s % 8 == 6 && h(b * 13 + s) % 3 != 0 {
                            for k in 0..3 {
                                extra.push(Note::new((b * bar + (s * 6 + k * 4) * G) as i64, 3 * G as i64, 42, (base * (55 + k * 12) / 100) as i64));
                            }
                        }
                    }
                    // house: charleston aperto in levare, chiuso sui sedicesimi se complesso
                    3 => {
                        if s % 4 == 2 {
                            put(b, s, 46, base * 80 / 100);
                        } else if x > 50 && s % 2 == 1 {
                            put(b, s, 42, base * 50 / 100);
                        }
                    }
                    // tamburello: ottavi con l'accento in levare
                    4 => {
                        if s % 2 == 0 || x > 60 {
                            put(b, s, 54, base * if s % 4 == 2 { 90 } else { 60 } / 100);
                        }
                        if s % 8 == 0 {
                            put(b, s, 42, base * 60 / 100);
                        }
                    }
                    _ => {
                        let div = if x < 30 { 4 } else if x < 70 { 2 } else { 1 };
                        if s % div == 0 {
                            let ride = y > 75 && !d.clap && d.swing < 30;
                            let open = d.clap && s % 4 == 2;
                            let key = if open { 46 } else if ride { 51 } else { 42 };
                            let acc = if s % 4 == 0 { 100 } else if s % 2 == 0 { 80 } else { 60 };
                            put(b, s, key, base * acc / 100 * if open { 90 } else { 80 } / 100);
                        }
                    }
                }
                if s == 0 && b == 0 && y > 40 {
                    put(b, s, 49, base);
                }
            }
            if g.parts & PERC != 0 {
                if (s % 8 == 4) && !d.clap {
                    put(b, s, 39, base * 70 / 100);
                }
                if s % 2 == 1 || x > 60 {
                    put(b, s, if d.style == 4 { 54 } else { 70 }, base * 45 / 100);
                }
            }
            if g.parts & TOMS != 0 && x > 85 && s % 8 == 7 && h(b + s) % 3 == 0 {
                put(b, s, 45, base * 75 / 100);
            }
        }
    }
    v.append(&mut extra);
    v.sort_by_key(|n| (n.at, n.key));
    v
}

/// Chi suona dal vero: le battute della sua presa, a frasi di otto come le ha suonate lui. Il piano XY gli
/// chiede quante note fantasma lasciare e quanta forza metterci; piano, il rullante diventa cerchietto.
fn dal_vero(g: &Groove, bars: u32, at0: u32) -> Vec<Note> {
    let (x, y) = (g.x.min(100), g.y.min(100) as u32);
    let mut v: Vec<Note> = (0..bars.div_ceil(8)).flat_map(|f| {
        super::mano::presa(at0 / 8 * 8 + f * 8 + super::mano::PRIMA, 8.min(bars - f * 8)).map(move |n| Note { at: n.at + f * 8 * BATTUTA, ..n })
    }).collect();
    v.retain_mut(|n| {
        let fantasma = n.key == 38 && n.vel < 60;
        let pezzo = match n.key {
            36 | 37 | 38 => KICK,
            42 | 44 | 46 | 49 | 51 => HATS,
            _ => TOMS,
        };
        if n.key == 38 && y < 35 {
            n.key = 37;
        }
        n.vel = (n.vel as u32 * (60 + y / 2) / 100).clamp(8, 127) as u8;
        g.parts & pezzo != 0 && !(fantasma && (y < 35 || n.vel as u32 + x as u32 / 2 < 30))
    });
    v
}

// ------------------------------------------------------------- loop

pub const GENRES: [&str; 8] = ["Hip hop", "Elettronica", "Pop", "Rock", "Jazz", "Cinematico", "Lo-fi", "Mediterranea"];
pub const INSTS: [&str; 9] = ["Batteria", "Basso", "Piano", "Synth", "Chitarra", "Archi", "Coro", "Fiati", "Percussioni"];
/// Descrittori a coppie, come i pulsanti del browser dei loop: il bit acceso sceglie il
/// secondo della coppia.
pub const DESCRIPTORS: [(&str, &str); 5] = [("Acustico", "Elettrico"), ("Pulito", "Distorto"), ("Rilassato", "Intenso"), ("Allegro", "Cupo"), ("Melodico", "Ritmico")];
const ADJ: [&str; 16] = ["Notturno", "Neon", "Vintage", "Sole", "Velluto", "Pioggia", "Città", "Marea", "Ambra", "Cristallo", "Polvere", "Aurora", "Limone", "Scirocco", "Vespa", "Tramonto"];
/// Strumenti di ciascun genere (indici in `INSTS`) e tempi.
const GENRE_INSTS: [&[u8]; 8] = [&[0, 1, 2, 3, 6, 7, 8], &[0, 1, 3, 2, 6, 8], &[0, 1, 2, 4, 5, 3, 7], &[0, 1, 4, 2, 5, 8], &[0, 1, 2, 4, 7, 8], &[0, 5, 2, 3, 6, 7, 8], &[0, 1, 2, 4, 3, 7], &[0, 1, 4, 2, 7, 8, 5]];
const TEMPOS: [(u32, u32); 8] = [(84, 96), (120, 128), (100, 118), (112, 140), (90, 130), (70, 90), (70, 88), (96, 132)];
/// Giri di accordi (gradi della scala) e modo dei generi.
const PROG: [[u8; 4]; 8] = [[0, 5, 2, 6], [0, 6, 5, 6], [0, 4, 5, 3], [0, 3, 4, 3], [1, 4, 0, 0], [0, 5, 3, 6], [1, 4, 0, 5], [0, 3, 4, 0]];
const MINOR: [bool; 8] = [true, true, false, false, false, true, false, true];
/// Varianti per strumento e genere: complessità (variante % 3) ed energia (variante / 3).
pub const VARS: u16 = 6;
/// Spazio degli identificatori: genere × 10 strumenti × varianti.
pub const LOOPS: usize = 8 * 10 * VARS as usize;

#[derive(Debug, Clone, PartialEq)]
pub struct Loop {
    pub id: u16,
    pub name: String,
    pub genre: u8,
    pub inst: u8,
    /// Tonica e modo (la batteria non ha tonalità), tempo originale, battute.
    pub key: Option<u8>,
    pub minor: bool,
    pub bpm: u32,
    pub bars: u32,
    /// Blu (audio) o verde (MIDI).
    pub audio: bool,
    pub patch: u16,
    /// Descrittori (`DESCRIPTORS`): bit acceso = secondo della coppia.
    pub tags: u8,
}

impl Loop {
    pub fn has(&self, d: usize, second: bool) -> bool {
        (self.tags >> d & 1 == 1) == second
    }
}

/// Il loop con quell'identificatore (gli identificatori fuori dai generi si ripiegano).
pub fn loop_at(id: u16) -> Loop {
    let id = id % LOOPS as u16;
    let g = id as usize / (10 * VARS as usize);
    let insts = GENRE_INSTS[g];
    let slot = (id as usize / VARS as usize % 10) % insts.len();
    let var = (id % VARS) as usize;
    let id = (g * 10 * VARS as usize + slot * VARS as usize + var) as u16;
    let inst = insts[slot];
    let r = h(id as u32 + 7);
    let (lo, hi) = TEMPOS[g];
    let audio = var % 2 == 1 && matches!(inst, 0 | 1 | 4 | 6 | 8);
    let patch_name = match (inst, g) {
        (0, 0) | (0, 6) => "Batteria Lo-fi",
        (0, 1) => if var < 3 { "Batteria Elettronica" } else { "Batteria 909" },
        (0, 4) => "Batteria Spazzole",
        (0, 5) => "Batteria Studio",
        (0, _) => if g == 0 && var >= 3 { "Batteria 808" } else { "Batteria Studio" },
        (1, 1) | (1, 5) => "Basso sintetico",
        (1, 0) => if var >= 3 { "Batteria 808" } else { "Basso sub" },
        (1, 4) | (1, 6) => "Basso elettrico",
        (1, 3) => "Basso col plettro",
        (1, _) => if var % 3 == 2 { "Basso slap" } else if var == 1 { "Basso amplificato" } else { "Basso elettrico" },
        (2, 0) | (2, 6) => "Piano elettrico vintage",
        (2, 4) => if var % 2 == 0 { "Pianoforte a coda" } else { "Organo jazz" },
        (2, 5) => "Pianoforte intimo",
        (2, 7) => "Flauto d'organo",
        (2, _) => if var % 3 == 0 { "Pianoforte pop" } else { "Piano elettrico" },
        (3, 1) => if var % 2 == 0 { "Pluck sintetico" } else { "Pad caldo" },
        (3, _) => if var % 2 == 0 { "Pad caldo" } else { "Solista sintetico" },
        (4, 3) => if var >= 3 { "Chitarra solista" } else { "Chitarra crunch" },
        (4, 4) => "Chitarra jazz",
        (4, 7) => "Chitarra classica",
        (4, _) => if var % 2 == 1 { "Chitarra pulita" } else { "Chitarra acustica" },
        (5, 4) => "Arpa",
        (5, 7) => "Archi pizzicato",
        (5, _) => if var % 3 == 2 { "Archi pizzicato" } else { "Archi" },
        (6, _) => if var % 2 == 0 { "Coro aah" } else { "Coro ooh" },
        (7, 4) | (7, 6) => if var % 2 == 0 { "Sax contralto" } else { "Flauto" },
        (7, 5) => "Corno",
        (7, 7) => if var % 2 == 0 { "Clarinetto" } else { "Flauto" },
        (7, _) => if var % 3 == 1 { "Trombone" } else { "Sezione fiati" },
        _ => if g == 1 { "Batteria 909" } else { "Batteria Studio" },
    };
    let pi = patch(patch_name);
    let pv = PATCHES[pi as usize].voice;
    let electric = matches!(pv, Voice::Analog(_) | Voice::Strings | Voice::Choir | Voice::EPiano) || matches!(patch_name, "Batteria Elettronica" | "Batteria 808" | "Batteria 909" | "Chitarra pulita" | "Chitarra crunch" | "Chitarra solista" | "Basso amplificato");
    let distorted = matches!(patch_name, "Chitarra crunch" | "Chitarra solista" | "Batteria Lo-fi") || (g == 3 && inst == 1);
    let intense = var >= 3 || g == 3;
    let dark = MINOR[g];
    let rhythmic = matches!(inst, 0 | 8) || (inst == 4 && g != 7 && var % 3 != 1) || (inst == 1 && var % 3 == 2);
    let tags = electric as u8 | (distorted as u8) << 1 | (intense as u8) << 2 | (dark as u8) << 3 | (rhythmic as u8) << 4;
    Loop {
        id,
        name: format!("{} {} {:02}", INSTS[inst as usize], ADJ[(g * 3 + var + inst as usize * 5) % 16], var + 1),
        genre: g as u8,
        inst,
        key: (!matches!(inst, 0 | 8)).then_some((r % 12) as u8),
        minor: MINOR[g],
        bpm: lo + r / 12 % (hi - lo + 1),
        bars: if matches!(inst, 0 | 8) { 2 } else { 4 },
        audio,
        patch: pi,
        tags,
    }
}

/// Tutti i loop della libreria (centinaia, generati da regole: nessun file).
pub fn loops() -> Vec<Loop> {
    let mut v = Vec::new();
    for (g, insts) in GENRE_INSTS.iter().enumerate() {
        for slot in 0..insts.len() {
            for var in 0..VARS {
                v.push(loop_at((g * 10 * VARS as usize + slot * VARS as usize) as u16 + var));
            }
        }
    }
    v
}

/// Scala del genere: la Mediterranea usa la minore armonica (la sensibile).
fn scale_of(g: usize, minor: bool) -> [u8; 7] {
    match (g, minor) {
        (7, true) => [0, 2, 3, 5, 7, 8, 11],
        (_, true) => [0, 2, 3, 5, 7, 8, 10],
        _ => [0, 2, 4, 5, 7, 9, 11],
    }
}

/// Accordo `deg` (grado della scala del genere `g`) in note MIDI da `base`, `n` voci per terze.
fn chord_in(g: usize, root: u8, minor: bool, deg: u8, base: u8, n: usize) -> Vec<u8> {
    let sc = scale_of(g, minor);
    (0..n).map(|i| {
        let d = deg as usize + i * 2;
        base + root % 12 + sc[d % 7] + 12 * (d / 7) as u8
    }).collect()
}

/// Le note di un accordo una dopo l'altra, nell'ordine in cui sono scritte: le corde sotto il
/// plettro, le dita sul pianoforte. Otto millesimi di secondo l'una dall'altra, a tempo medio.
pub fn sfasa(v: &mut [Note]) {
    let (mut da, mut i) = (u32::MAX, 0);
    for n in v {
        i = if n.at == da { i + 1 } else { 0 };
        da = n.at;
        n.at += i * TPQ / 75;
    }
}

/// Parte di uno strumento: genere, strumento, tonalità, battute (4/4), variante
/// (complessità = variante % 3, energia = variante / 3).
pub fn part(g: u8, inst: u8, root: u8, minor: bool, bars: u32, var: u8) -> Vec<Note> {
    let g = g as usize % 8;
    let (busy, hot) = (var % 3, var / 3);
    let mut v = Vec::new();
    let mut n = |at: u32, len: u32, key: u8, vel: u32| v.push(Note::new((at * G) as i64, (len * G) as i64, key as i64, (vel + hot as u32 * 12).min(127) as i64));
    let jazzy = matches!(g, 4 | 6);
    for b in 0..bars {
        let deg = PROG[g][b as usize % 4];
        let t = b * 96;
        let ch = chord_in(g, root, minor, deg, 48, if jazzy { 4 } else { 3 });
        let bass = chord_in(g, root, minor, deg, 36, 1)[0];
        let r = h(b * 13 + var as u32 * 101 + g as u32);
        match inst {
            1 => {
                let pat: &[(u32, u32, u8)] = match (g, busy) {
                    (_, 0) if g != 4 => &[(0, 44, 0), (48, 44, 0)],
                    (0, _) | (6, _) => &[(0, 30, 0), (36, 12, 0), (60, 30, 0)],
                    (1, _) => &[(12, 10, 0), (36, 10, 0), (60, 10, 0), (84, 10, 12)],
                    (3, _) => &[(0, 10, 0), (12, 10, 0), (24, 10, 0), (36, 10, 0), (48, 10, 7), (60, 10, 0), (72, 10, 0), (84, 10, 7)],
                    (4, _) => &[(0, 22, 0), (24, 22, 4), (48, 22, 7), (72, 22, 11)],
                    (5, _) => &[(0, 90, 0)],
                    (7, _) => &[(0, 16, 0), (24, 10, 7), (36, 10, 12), (48, 16, 0), (72, 10, 7), (84, 10, 5)],
                    _ if busy == 2 => &[(0, 10, 0), (18, 4, 12), (24, 10, 0), (42, 4, 12), (48, 10, 7), (60, 10, 0), (78, 4, 12), (84, 10, 10)],
                    _ => &[(0, 20, 0), (36, 10, 0), (48, 20, 7), (72, 20, 0)],
                };
                for &(at, len, iv) in pat {
                    let iv = if g == 4 { chord_in(g, root, minor, deg, 36, 4)[iv as usize / 4 % 4] - bass } else { iv };
                    n(t + at + (var % 2) as u32 * (at % 24 == 12) as u32 * 6, len, bass + iv, 92 + r % 12);
                }
            }
            2 | 5 | 6 => {
                // accordi: tenuti (archi, coro, cinematico) o battuti
                let held = inst != 2 || g == 5 || (g == 2 && busy == 0);
                let hits: &[(u32, u32)] = if held {
                    if inst == 5 && busy == 2 { &[(0, 10), (24, 10), (48, 10), (72, 10)] } else { &[(0, 94)] }
                } else {
                    match (g, busy) {
                        (0, _) | (6, _) => &[(0, 30), (42, 18), (72, 20)],
                        (4, _) => &[(12, 10), (42, 16), (66, 10)],
                        (7, _) => &[(0, 10), (12, 10), (24, 10), (48, 10), (60, 10), (72, 10)],
                        (_, 2) => &[(0, 10), (12, 10), (24, 10), (36, 10), (48, 10), (60, 10), (72, 10), (84, 10)],
                        _ => &[(0, 20), (24, 20), (48, 20), (72, 20)],
                    }
                };
                let top = if inst == 6 { 2 } else { ch.len() };
                for &(at, len) in hits {
                    for &k in ch.iter().take(top) {
                        n(t + at, len, k + 12 * (inst != 2) as u8, if inst == 2 { 78 } else { 68 } + r % 16);
                    }
                }
            }
            3 | 7 => {
                if (inst == 3 && (busy == 0 || g == 1)) || (inst == 7 && busy == 1) {
                    // arpeggio (synth) o stacchi dei fiati sugli accordi
                    let step: u32 = if g == 1 || busy == 2 { 6 } else { 12 };
                    let up = chord_in(g, root, minor, deg, 60, 4);
                    if inst == 7 {
                        for at in [12u32, 42, 66] {
                            for &k in up.iter().take(3) {
                                n(t + at, 8, k, 90 + r % 10);
                            }
                        }
                    } else {
                        for (i, s) in (0..96u32).step_by(step as usize).enumerate() {
                            let k = up[[0, 1, 2, 3, 2, 1][i % if var % 2 == 0 { 4 } else { 6 }] % 4];
                            n(t + s, step - 1, k, 70 + (i as u32 % 4 == 0) as u32 * 25);
                        }
                    }
                } else {
                    // melodia sulla scala, frasi di due battute (i fiati più lunghe)
                    let sc = chord_in(g, root, minor, 0, if inst == 7 { 67 } else { 72 }, 7);
                    let rhythm: &[u32] = if busy == 2 { &[0, 12, 18, 24, 36, 48, 60, 66, 72, 84] } else if inst == 7 { &[0, 24, 48, 72] } else { &[0, 18, 24, 48, 60, 72] };
                    for &s in rhythm {
                        let k = sc[(h(b * 7 + s + var as u32 * 3) % 5) as usize];
                        n(t + s, if s == 72 || inst == 7 { 22 } else { 10 }, k, 88);
                    }
                }
            }
            4 => {
                // chitarra: pennate su/giù (corde sfasate), power chord, mandolino a tremolo
                let pat: &[u8; 16] = match (g, busy) {
                    (3, _) => b"D.D.D.D.D.D.D.D.",
                    (7, _) => b"DUDUDUDUDUDUDUDU",
                    (_, 0) => b"D.......D.......",
                    (_, 2) => b"D.DUD.DU.UDUD.DU",
                    _ => b"D...D.U.U.D.D.U.",
                };
                for (s, &c) in pat.iter().enumerate() {
                    if c == b'.' {
                        continue;
                    }
                    let mut notes = chord_in(g, root, minor, deg, 48, if g == 3 { 2 } else { 4 });
                    if g == 3 {
                        notes = vec![bass + 12, bass + 19];
                    }
                    if g == 7 {
                        // mandolino: solo le due note acute, ribattute
                        notes = chord_in(g, root, minor, deg, 60, 3)[1..].to_vec();
                    }
                    if c == b'U' {
                        notes.reverse();
                    }
                    for k in notes {
                        n(t + s as u32 * 6, if g == 3 || g == 7 { 5 } else { 10 }, k, if c == b'D' { 92 } else { 70 });
                    }
                }
            }
            8 => {
                // percussioni: tamburello, battimani, campanaccio e tom come conga
                let pat: &[(u8, &[u8; 16])] = match g {
                    7 => &[(54, b"x.xxx.xxx.xxx.xx"), (45, b"X.....X.X.....X."), (39, b"....X.......X...")],
                    1 => &[(39, b"....X.......X..."), (54, b"..x...x...x...x."), (56, b"x..x..x..x..x...")],
                    _ => &[(54, b"..x...x...x...x."), (48, b"X..X..X...X..X.."), (47, b"..X.....X....X..")],
                };
                for &(key, p) in pat {
                    for (s, &c) in p.iter().enumerate() {
                        if c != b'.' && (busy > 0 || c == b'X' || s % 4 == 2) {
                            n(t + s as u32 * 6, 4, key, if c == b'X' { 100 } else { 70 });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if matches!(inst, 2 | 4) {
        sfasa(&mut v);
    }
    v.sort_by_key(|n| (n.at, n.key));
    v
}

/// Note di un loop nella sua tonalità.
pub fn loop_notes(l: &Loop) -> Vec<Note> {
    let var = (l.id % VARS) as u8;
    if l.inst == 0 {
        let who = [3, 4, 0, 2, 6, 1, 11, 10][l.genre as usize];
        let g = Groove { who, x: 25 + var % 3 * 30, y: 45 + var / 3 * 30, parts: KICK | HATS | if var % 3 == 2 { PERC } else { 0 }, fill: 0, swing: 0 };
        return groove(&g, BATTUTA, l.bars, 0);
    }
    part(l.genre, l.inst, l.key.unwrap_or(0), l.minor, l.bars, var)
}

/// Trasposizione più vicina (±6) dalla tonalità del loop a quella del brano.
fn conform(l: &Loop, song: &Song) -> i32 {
    l.key.map_or(0, |k| (song.key as i32 - k as i32 + 18).rem_euclid(12) - 6)
}

/// Regione blu: loop audio o file audio.
pub fn is_audio(r: &Region) -> bool {
    matches!(r.body, Body::Audio(_)) || matches!(r.body, Body::Loop(id) if loop_at(id).audio)
}

/// Note suonate da una regione, relative al suo inizio (ripetute fino alla sua fine).
pub fn notes(song: &Song, r: &Region) -> Vec<Note> {
    if r.skip == 0 {
        return intere(song, r);
    }
    let q = Region { at: r.at.saturating_sub(r.skip), len: r.len + r.skip, skip: 0, ..r.clone() };
    let v = intere(song, &q).into_iter().filter(|n| (r.skip..q.len).contains(&n.at));
    v.map(|n| Note { at: n.at - r.skip, ..n }).collect()
}

fn intere(song: &Song, r: &Region) -> Vec<Note> {
    match &r.body {
        Body::Midi(n) => n.clone(),
        Body::Drums(g) => groove(g, song.bar(), r.len.div_ceil(song.bar()), r.at / song.bar()),
        Body::Loop(id) => {
            let l = loop_at(*id);
            let (one, len) = (loop_notes(&l), l.bars * BATTUTA);
            let d = if l.inst == 0 { 0 } else { conform(&l, song) + r.shift as i32 };
            let mut v = Vec::new();
            for k in 0..r.len.div_ceil(len) {
                v.extend(one.iter().map(|n| Note { at: n.at + k * len, key: (n.key as i32 + d).clamp(0, 127) as u8, ..*n }).filter(|n| n.at < r.len));
            }
            v
        }
        Body::Session(p) => super::studio::session_notes(song, r, p),
        Body::Steps(st) => st.notes(r.len),
        Body::Audio(_) => Vec::new(),
    }
}

/// Un giro del loop audio suonato al tempo e nella tonalità del brano (stereo, `rate`).
pub fn loop_pcm(song: &Song, id: u16, shift: i8, rate: u32) -> Pcm {
    let l = loop_at(id);
    let mut s = Song { bpm: song.bpm, key: song.key, ..Song::default() };
    let kind = if l.inst == 0 { Kind::Drummer } else { Kind::Inst };
    let t = s.add_track(kind, Some(l.patch));
    s.tracks[t].fx.reverb = 0;
    let mut r = Region::new(0, l.bars * BATTUTA, "", Body::Loop(id));
    r.shift = shift;
    let n = notes(song, &r);
    s.tracks[t].regions.push(Region::new(0, l.bars * BATTUTA, "", Body::Midi(n)));
    let mut p = render_at(&s, rate);
    p.data.truncate((s.ms(l.bars * BATTUTA) * rate as u64 / 1000) as usize * 2);
    p
}

/// Picchi di un loop audio per disegnarne la forma d'onda: `n` valori 0..=255.
pub fn loop_peaks(song: &Song, id: u16, shift: i8, n: usize) -> Vec<u8> {
    let p = loop_pcm(song, id, shift, 6000);
    let fr = p.data.len() / 2;
    let m: Vec<u32> = (0..n).map(|i| {
        let (a, b) = (i * fr / n.max(1), ((i + 1) * fr / n.max(1)).max(i * fr / n.max(1) + 1).min(fr));
        (a..b).map(|f| p.data[2 * f].unsigned_abs().max(p.data[2 * f + 1].unsigned_abs()) as u32).max().unwrap_or(0)
    }).collect();
    // normalizzati al picco del loop, con margine: la forma resta leggibile
    let top = m.iter().copied().max().unwrap_or(0).max(1);
    m.iter().map(|&v| (v * 220 / top) as u8).collect()
}

// ------------------------------------------------------------- modelli

pub struct Template {
    pub name: &'static str,
    pub desc: &'static str,
    pub make: fn() -> Song,
}

fn base(bpm: u32, key: u8, minor: bool, sections: &[(&str, u32)]) -> Song {
    let mut s = Song { bpm, key, minor, ..Song::default() };
    let mut at = 0;
    for &(n, len) in sections {
        s.markers.push(Marker { at, len, name: n.into() });
        at += len;
    }
    s.cycle = (s.markers.get(1).map_or(0, |m| m.at), s.markers.get(1).map_or(4, |m| m.at + m.len.min(4)));
    s
}

/// Traccia con una regione per sezione: `body(sezione, battute)`; `skip` sezioni mute.
fn track(s: &mut Song, kind: Kind, p: &str, name: &str, skip: &[usize], body: impl Fn(usize, u32) -> Body) -> usize {
    let t = s.add_track(kind, Some(patch(p)));
    s.tracks[t].name = name.into();
    let bar = s.bar();
    for (i, m) in s.markers.clone().iter().enumerate().filter(|(i, _)| !skip.contains(i)) {
        let name = match kind {
            Kind::Drummer => DRUMMERS[match body(i, m.len) { Body::Drums(g) => g.who as usize, _ => 0 }].name.into(),
            _ => m.name.clone(),
        };
        let b = body(i, m.len);
        let name = match &b {
            Body::Loop(id) => loop_at(*id).name,
            _ => name,
        };
        s.tracks[t].regions.push(Region::new(m.at * bar, m.len * bar, &name, b));
    }
    t
}

fn drums(who: u8, x: u8, y: u8, parts: u8) -> Body {
    Body::Drums(Groove { who, x, y, parts, fill: 45, swing: 0 })
}

/// Indice del loop di un genere e strumento.
fn lp(genre: u8, inst: u8, var: u8) -> Body {
    let i = GENRE_INSTS[genre as usize].iter().position(|&x| x == inst).unwrap_or(0);
    Body::Loop(genre as u16 * 10 * VARS + i as u16 * VARS + var as u16)
}

pub static TEMPLATES: [Template; 7] = [
    Template { name: "Progetto vuoto", desc: "Una traccia strumento, pronta per suonare.", make: || {
        let mut s = Song::default();
        s.add_track(Kind::Inst, None);
        s
    } },
    Template { name: "Collezione tastiere", desc: "Piani, organi e synth in un giro pop.", make: || {
        let mut s = base(96, 0, false, &[("Intro", 4), ("Strofa", 8), ("Ritornello", 8)]);
        track(&mut s, Kind::Inst, "Piano elettrico", "Piano elettrico", &[], |i, b| Body::Midi(part(2, 2, 0, false, b, (i > 0) as u8)));
        track(&mut s, Kind::Inst, "Organo jazz", "Organo", &[0], |_, b| Body::Midi(part(5, 2, 0, false, b, 0)));
        track(&mut s, Kind::Inst, "Pad caldo", "Pad", &[1], |_, b| Body::Midi(part(5, 5, 0, false, b, 0)));
        track(&mut s, Kind::Inst, "Basso sintetico", "Basso", &[0], |_, b| Body::Midi(part(2, 1, 0, false, b, 0)));
        s
    } },
    Template { name: "Amp", desc: "Chitarre negli amplificatori, basso e batteria rock.", make: || {
        let mut s = base(126, 4, true, &[("Intro", 4), ("Strofa", 8), ("Ritornello", 8), ("Finale", 4)]);
        track(&mut s, Kind::Drummer, "Batteria Studio", "Batteria", &[], |i, _| drums(2, [30, 50, 80, 40][i], [50, 60, 85, 60][i], KICK | HATS | TOMS));
        track(&mut s, Kind::Inst, "Chitarra crunch", "Chitarra ritmica", &[], |_, b| Body::Midi(part(3, 4, 4, true, b, 0)));
        let t = track(&mut s, Kind::Inst, "Chitarra solista", "Chitarra solista", &[0, 1], |_, b| Body::Midi(part(3, 3, 4, true, b, 1).into_iter().map(|n| Note { key: n.key - 12, ..n }).collect()));
        s.tracks[t].pan = -20;
        track(&mut s, Kind::Inst, "Basso amplificato", "Basso", &[0], |_, b| Body::Midi(part(3, 1, 4, true, b, 0)));
        // pedaliera: overdrive sulla ritmica, overdrive ed eco sulla solista
        s.tracks[1].fxs = chain(&["drive on drive=35 tone=55 level=0"]);
        s.tracks[2].fxs = chain(&["drive on drive=60 tone=65 level=-2", "chorus on speed=0.7 depth=40 mix=30", "delay on time=3 feedback=35 mix=25 tone=4000"]);
        s
    } },
    Template { name: "Voce", desc: "Una traccia voce con coro, piano e batteria leggera.", make: || {
        let mut s = base(90, 5, false, &[("Intro", 4), ("Strofa", 8), ("Ritornello", 8)]);
        let v = track(&mut s, Kind::Audio, "Voce pulita", "Voce", &[0], |_, _| lp(5, 6, 0));
        s.tracks[v].fxs = chain(&["eq on lowcut=80 low=2 lowmid=-2 highmid=2 high=3 out=0", "comp on threshold=-20 ratio=3 attack=10 release=150 makeup=5"]);
        track(&mut s, Kind::Inst, "Piano elettrico", "Piano", &[], |_, b| Body::Midi(part(2, 2, 5, false, b, 0)));
        track(&mut s, Kind::Drummer, "Batteria Studio", "Batteria", &[0], |i, _| drums(1, 30, 30 + i as u8 * 15, KICK | HATS | PERC));
        s
    } },
    Template { name: "Hip hop", desc: "Boom bap: batterista, basso sub, piano e synth.", make: || {
        let mut s = base(88, 9, true, &[("Intro", 4), ("Strofa", 8), ("Ritornello", 8), ("Strofa", 8), ("Finale", 4)]);
        track(&mut s, Kind::Drummer, "Batteria Lo-fi", "Batteria", &[0], |i, _| drums(3, if i == 2 { 70 } else { 45 }, 60, KICK | HATS | if i == 2 { PERC } else { 0 }));
        track(&mut s, Kind::Audio, "Basso sub", "Basso", &[0, 4], |_, _| lp(0, 1, 1));
        track(&mut s, Kind::Inst, "Piano elettrico vintage", "Piano", &[], |i, b| Body::Midi(part(0, 2, 9, true, b, (i == 2) as u8)));
        let t = track(&mut s, Kind::Inst, "Pad caldo", "Synth", &[0, 1, 3], |_, b| Body::Midi(part(0, 3, 9, true, b, 0)));
        s.tracks[t].vol = 64;
        s
    } },
    Template { name: "Elettronica", desc: "Cassa dritta, arpeggi, basso e pad che si apre.", make: || {
        let mut s = base(124, 5, true, &[("Intro", 8), ("Strofa", 8), ("Ritornello", 8), ("Finale", 4)]);
        track(&mut s, Kind::Drummer, "Batteria Elettronica", "Batteria", &[0], |i, _| drums(4, if i == 2 { 75 } else { 40 }, if i == 2 { 85 } else { 60 }, KICK | HATS | PERC));
        track(&mut s, Kind::Inst, "Basso sintetico", "Basso", &[0], |_, b| Body::Midi(part(1, 1, 5, true, b, 0)));
        let p = track(&mut s, Kind::Inst, "Pluck sintetico", "Arpeggio", &[], |_, b| Body::Midi(part(1, 3, 5, true, b, 0)));
        s.tracks[p].fxs = chain(&["delay on time=3 feedback=40 mix=25 tone=5000", "stereo on width=150 gain=0"]);
        let t = track(&mut s, Kind::Inst, "Pad caldo", "Pad", &[1], |_, b| Body::Midi(part(5, 5, 5, true, b, 0)));
        // il pad entra piano nell'intro: automazione del volume
        s.tracks[t].auto_vol = vec![(0, 20), (8 * 96, 75)];
        s.tracks[t].show_auto = true;
        s.tracks[t].fx.reverb = 45;
        s
    } },
    Template { name: "Songwriter", desc: "Chitarra acustica, basso, archi e batteria morbida.", make: || {
        let mut s = base(100, 7, false, &[("Intro", 4), ("Strofa", 8), ("Ritornello", 8), ("Bridge", 4), ("Ritornello", 8)]);
        track(&mut s, Kind::Drummer, "Batteria Studio", "Batteria", &[0], |i, _| drums(1, if i % 2 == 0 { 60 } else { 35 }, if i % 2 == 0 { 70 } else { 45 }, KICK | HATS | PERC));
        track(&mut s, Kind::Inst, "Chitarra acustica", "Chitarra acustica", &[], |_, b| Body::Midi(part(2, 4, 7, false, b, 0)));
        track(&mut s, Kind::Inst, "Basso elettrico", "Basso", &[0], |_, b| Body::Midi(part(2, 1, 7, false, b, 0)));
        track(&mut s, Kind::Inst, "Archi", "Archi", &[0, 1], |_, b| Body::Midi(part(2, 5, 7, false, b, 0)));
        s
    } },
];

/// Catena di plugin dalle righe di testo (come nel `.diapason`).
fn chain(l: &[&str]) -> Vec<super::plugin::Slot> {
    l.iter().filter_map(|t| super::plugin::Slot::from_text(t)).collect()
}

/// Nuovo brano da un modello per nome (o vuoto).
pub fn template(name: &str) -> Song {
    let t = TEMPLATES.iter().find(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(&TEMPLATES[0]);
    (t.make)()
}

/// Suono della traccia adatto a un loop (verde → strumento, blu → audio).
pub fn loop_track(l: &Loop) -> Kind {
    match (l.audio, l.inst) {
        (true, _) => Kind::Audio,
        (_, 0) => Kind::Drummer,
        _ => Kind::Inst,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drummer_xy_and_parts() {
        let g = Groove::default();
        let a = groove(&g, BATTUTA, 4, 0);
        assert!(a.iter().any(|n| n.key == 36) && a.iter().any(|n| n.key == 38));
        assert_eq!(a, groove(&g, BATTUTA, 4, 0));
        let busy = groove(&Groove { x: 95, ..g }, BATTUTA, 4, 0);
        let calm = groove(&Groove { x: 5, ..g }, BATTUTA, 4, 0);
        assert!(busy.len() > calm.len() + 16, "{} {}", busy.len(), calm.len());
        let loud = groove(&Groove { y: 100, ..g }, BATTUTA, 1, 0);
        let soft = groove(&Groove { y: 0, ..g }, BATTUTA, 1, 0);
        let avg = |v: &[Note]| v.iter().map(|n| n.vel as u32).sum::<u32>() / v.len() as u32;
        assert!(avg(&loud) > avg(&soft) + 20);
        let only_hats = groove(&Groove { parts: HATS, fill: 0, ..g }, BATTUTA, 2, 1);
        assert!(only_hats.iter().all(|n| [42, 46, 51, 49].contains(&n.key)));
        // rullata alla fine della frase con i tom
        let fill = groove(&Groove { fill: 100, ..g }, BATTUTA, 4, 0);
        assert!(fill.iter().any(|n| n.at >= 3 * BATTUTA && [41, 43, 45, 47, 48, 50].contains(&n.key)));
    }

    #[test]
    fn loops_library_conforms_to_song() {
        let all = loops();
        assert!(all.len() > 300 && all.len() <= LOOPS, "{}", all.len());
        assert!(all.iter().any(|l| l.audio) && all.iter().any(|l| !l.audio));
        for l in &all {
            assert!(!loop_notes(l).is_empty(), "{}", l.name);
            assert!(l.bpm >= 70 && l.bpm <= 140);
        }
        let l = all.iter().find(|l| l.inst == 1 && !l.audio).unwrap();
        let mut s = Song { key: (l.key.unwrap() + 2) % 12, ..Song::default() };
        let r = Region::new(0, l.bars * BATTUTA * 2, "x", Body::Loop(l.id));
        let n = notes(&s, &r);
        assert_eq!(n.len(), loop_notes(l).len() * 2, "ripetuto sulla regione");
        assert_eq!(n[0].key as i32 - loop_notes(l)[0].key as i32, 2, "trasposto nella tonalità del brano");
        s.bpm = 100;
        let p = loop_pcm(&s, all.iter().find(|l| l.audio).unwrap().id, 0, 8000);
        assert!(p.data.iter().any(|x| x.abs() > 500));
        assert_eq!(loop_peaks(&s, 1, 0, 50).len(), 50);
    }

    #[test]
    fn templates_have_content() {
        for t in &TEMPLATES[1..] {
            let s = (t.make)();
            assert!(s.tracks.len() >= 3 && s.markers.len() >= 3, "{}", t.name);
            assert!(s.tracks.iter().all(|t| !t.regions.is_empty()), "{}", t.name);
            assert!(s.tracks.iter().flat_map(|t| &t.regions).all(|r| !notes(&s, r).is_empty()), "{}", t.name);
        }
    }
}
