//! Modalità corsa: kart in finto 3D (Mode 7) su piste fatte di tile.
//!
//! Dati (`kart`, `track`, `cup` nel formato `.hgame`), fisica arcade in `f32` (accelerazione,
//! sterzata, derapata con mini-turbo, salti, urti tra kart e rimbalzo sui muri), avversari IA che
//! seguono la linea dei checkpoint, oggetti dalle lanterne (raffica, macchia d'inchiostro, gru di carta, ombrello), giri, posizioni,
//! tempi, classifica e campionato a punti. Il disegno sta in `racedraw.rs`.
//!
//! Pista: una mappa qualsiasi. La superficie viene dal disegno della tile: asfalto/sentiero/
//! pavimento/ponte/traguardo = strada, ghiaccio = strada che scivola, erba/fiori/neve/palude =
//! lenta, sabbia = più lenta, acqua/lava/vuoto = caduta, solida = muro, turbo, rampa, scatola.
//! I checkpoint (`check X Y`) sono la linea ideale, in ordine: il primo è il traguardo.

use crate::format::Line;
use crate::model::*;
use crate::play::{Key, Mode, Play, Rng};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::f32::consts::{PI, TAU};
use core::fmt::Write;
use haiku_engine::raster::{cos, sin, sqrt};

// ---------------------------------------------------------------- dati

/// Pilota e mezzo: statistiche da 1 a 10.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Kart {
    pub id: String,
    pub name: String,
    pub speed: u8,
    pub accel: u8,
    pub grip: u8,
    pub weight: u8,
    /// Aspetto del pilota (preset o `look`): tuta, casco, pelle.
    pub look: String,
    /// Colore della carrozzeria (0 = quello della tuta).
    pub color: u32,
}

/// Cielo della pista.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sky {
    #[default]
    Giorno,
    Tramonto,
    Notte,
}

pub const SKIES: [(&str, Sky); 3] = [("giorno", Sky::Giorno), ("tramonto", Sky::Tramonto), ("notte", Sky::Notte)];

/// Pista: mappa, giri, musica, cielo, griglia di partenza e checkpoint in ordine.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Circuit {
    pub id: String,
    pub name: String,
    pub map: String,
    pub laps: u8,
    pub music: String,
    pub sky: Sky,
    /// Posto della pole position (cella).
    pub start: (u16, u16),
    /// Verso di partenza in gradi (0 = su/nord, 90 = destra/est).
    pub dir: u16,
    pub checks: Vec<(u16, u16)>,
}

/// Coppa: piste in ordine, punti a ogni gara.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Cup {
    pub id: String,
    pub name: String,
    pub tracks: Vec<String>,
}

/// Database delle corse di un progetto.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct RaceDb {
    pub karts: Vec<Kart>,
    pub tracks: Vec<Circuit>,
    pub cups: Vec<Cup>,
}

impl Named for Kart {
    fn id(&self) -> &str {
        &self.id
    }
}
impl Named for Circuit {
    fn id(&self) -> &str {
        &self.id
    }
}
impl Named for Cup {
    fn id(&self) -> &str {
        &self.id
    }
}

impl RaceDb {
    pub fn is_empty(&self) -> bool {
        self.karts.is_empty() && self.tracks.is_empty() && self.cups.is_empty()
    }
    pub fn track(&self, id: &str) -> Option<&Circuit> {
        get(&self.tracks, id)
    }
    pub fn cup(&self, id: &str) -> Option<&Cup> {
        get(&self.cups, id)
    }
}

/// Punti per posizione in una coppa.
pub const POINTS: [u32; 8] = [15, 12, 10, 8, 6, 4, 2, 1];

// ---------------------------------------------------------------- formato

fn stat(l: &Line, k: &str) -> Result<u8, String> {
    Ok(l.n(k, 5)?.clamp(1, 10) as u8)
}

fn dir_deg(s: &str) -> Result<u16, String> {
    Ok(match s {
        "up" | "su" | "n" => 0,
        "right" | "destra" | "e" => 90,
        "down" | "giu" | "s" => 180,
        "left" | "sinistra" | "o" | "w" => 270,
        n => (n.parse::<i32>().map_err(|_| format!("dir: '{s}' (up, down, left, right o gradi)"))?).rem_euclid(360) as u16,
    })
}

fn dir_text(d: u16) -> String {
    match d {
        0 => "up".into(),
        90 => "right".into(),
        180 => "down".into(),
        270 => "left".into(),
        n => format!("{n}"),
    }
}

/// Voce `kart`, `track` o `cup`. `Some(i)` = si apre il blocco della pista `i`.
pub(crate) fn top(p: &mut Project, l: &Line) -> Result<Option<usize>, String> {
    let id = match l.pos.get(1) {
        Some(s) if !s.is_empty() => s.clone(),
        _ => return Err(format!("{}: manca l'identificatore", l.p(0))),
    };
    let name = l.pos.get(2).cloned().unwrap_or_else(|| id.clone());
    let db = &mut p.race;
    match l.p(0) {
        "kart" => {
            let color = match l.get("color") {
                Some(s) => crate::format::color(s)?,
                None => 0,
            };
            let k = Kart { id, name, speed: stat(l, "speed")?, accel: stat(l, "accel")?, grip: stat(l, "grip")?, weight: stat(l, "weight")?, look: l.s("look"), color };
            upsert(&mut db.karts, k);
            Ok(None)
        }
        "track" => {
            let sky = match l.get("sky") {
                None => Sky::Giorno,
                Some(s) => SKIES.iter().find(|x| x.0 == s).map(|x| x.1).ok_or_else(|| format!("sky: '{s}' (giorno, tramonto, notte)"))?,
            };
            let map = l.get("map").ok_or("track: manca map=")?.into();
            let c = Circuit { id, name, map, laps: l.n("laps", 3)?.clamp(1, 9) as u8, music: l.s("music"), sky, ..Default::default() };
            Ok(Some(upsert(&mut db.tracks, c)))
        }
        _ => {
            let c = Cup { id, name, tracks: l.list("tracks") };
            if c.tracks.is_empty() {
                return Err("cup: serve tracks=a,b,c".into());
            }
            upsert(&mut db.cups, c);
            Ok(None)
        }
    }
}

fn upsert<T: Named>(v: &mut Vec<T>, e: T) -> usize {
    match find(v, e.id()) {
        Some(i) => {
            v[i] = e;
            i
        }
        None => {
            v.push(e);
            v.len() - 1
        }
    }
}

/// Riga dentro un blocco `track`: `start X Y [dir=..]` o `check X Y`.
pub(crate) fn track_line(c: &mut Circuit, l: &Line) -> Result<(), String> {
    let xy = || -> Result<(u16, u16), String> {
        let x = l.p(1).parse().map_err(|_| format!("{}: x non valida", l.p(0)))?;
        let y = l.p(2).parse().map_err(|_| format!("{}: y non valida", l.p(0)))?;
        Ok((x, y))
    };
    match l.p(0) {
        "start" => {
            c.start = xy()?;
            c.dir = dir_deg(l.get("dir").unwrap_or("up"))?;
        }
        "check" => c.checks.push(xy()?),
        o => return Err(format!("track: riga '{o}' (start, check)")),
    }
    Ok(())
}

/// Fine del blocco `track`.
pub(crate) fn track_end(c: &Circuit) -> Result<(), String> {
    if c.checks.len() < 3 {
        return Err(format!("track {}: servono almeno 3 righe 'check X Y'", c.id));
    }
    Ok(())
}

fn hex(c: u32) -> String {
    format!("#{:06x}", c)
}

pub fn write_kart(o: &mut String, k: &Kart) {
    let _ = write!(o, "kart {} {} speed={} accel={} grip={} weight={}", k.id, crate::format::q(&k.name), k.speed, k.accel, k.grip, k.weight);
    if !k.look.is_empty() {
        let _ = write!(o, " look={}", k.look);
    }
    if k.color != 0 {
        let _ = write!(o, " color={}", hex(k.color));
    }
    o.push('\n');
}

pub fn write_track(o: &mut String, c: &Circuit) {
    let _ = write!(o, "track {} {} map={} laps={}", c.id, crate::format::q(&c.name), c.map, c.laps);
    if !c.music.is_empty() {
        let _ = write!(o, " music={}", c.music);
    }
    if c.sky != Sky::Giorno {
        let _ = write!(o, " sky={}", SKIES.iter().find(|x| x.1 == c.sky).map(|x| x.0).unwrap_or("giorno"));
    }
    let _ = writeln!(o, "\n  start {} {} dir={}", c.start.0, c.start.1, dir_text(c.dir));
    for (x, y) in &c.checks {
        let _ = writeln!(o, "  check {x} {y}");
    }
    o.push_str("end\n");
}

pub fn write_cup(o: &mut String, c: &Cup) {
    let _ = writeln!(o, "cup {} {} tracks={}", c.id, crate::format::q(&c.name), c.tracks.join(","));
}

/// Tutte le voci delle corse.
pub fn write_all(o: &mut String, db: &RaceDb) {
    if db.is_empty() {
        return;
    }
    o.push_str("\n# Corse\n");
    db.karts.iter().for_each(|k| write_kart(o, k));
    db.tracks.iter().for_each(|t| write_track(o, t));
    db.cups.iter().for_each(|c| write_cup(o, c));
}

/// Controllo: mappe, piste, checkpoint e griglia sulla strada, comandi `race`.
/// Ritorna (errore?, dove, messaggio).
pub fn check(p: &Project) -> Vec<(bool, String, String)> {
    let mut v = Vec::new();
    let db = &p.race;
    for k in &db.karts {
        if !k.look.is_empty() && get(&p.looks, &k.look).is_none() && crate::presets::look(&k.look).is_none() {
            v.push((true, format!("kart {}", k.id), format!("aspetto '{}' non esiste", k.look)));
        }
    }
    for t in &db.tracks {
        let w = format!("track {}", t.id);
        let Some(m) = p.map(&t.map) else {
            v.push((true, w, format!("la mappa '{}' non esiste", t.map)));
            continue;
        };
        for &(x, y) in core::iter::once(&t.start).chain(&t.checks) {
            match m.tile(x as i32, y as i32) {
                None => v.push((true, w.clone(), format!("{x},{y} è fuori dalla mappa '{}'", m.id))),
                Some(c) if matches!(surface(p.tile_def(c).0, p.tile_def(c).1), S_WALL | S_FALL) => {
                    v.push((false, w.clone(), format!("{x},{y} non è sulla strada")));
                }
                _ => {}
            }
        }
        if !t.music.is_empty() && p.song(&t.music).is_none() {
            v.push((false, w.clone(), format!("musica '{}' non esiste", t.music)));
        }
    }
    for c in &db.cups {
        for t in &c.tracks {
            if db.track(t).is_none() {
                v.push((true, format!("cup {}", c.id), format!("la pista '{t}' non esiste")));
            }
        }
    }
    let races = p.events.iter().chain(&p.cutscenes).flat_map(|s| s.cmds.iter()).filter_map(|c| if let Cmd::Race(id) = c { Some(id) } else { None });
    let mut any = false;
    for id in races {
        any = true;
        if db.track(id).is_none() && db.cup(id).is_none() {
            v.push((true, "race".into(), format!("'{id}' non è né una pista né una coppa")));
        }
    }
    if any && db.karts.is_empty() {
        v.push((true, "race".into(), "servono dei kart (voce 'kart')".into()));
    }
    v
}

/// Mappe usate dalla corsa `id` (pista o coppa), per la raggiungibilità.
pub fn maps_of<'a>(p: &'a Project, id: &str) -> Vec<&'a str> {
    let db = &p.race;
    let one = |t: &str| db.track(t).map(|c| c.map.as_str());
    match db.cup(id) {
        Some(c) => c.tracks.iter().filter_map(|t| one(t)).collect(),
        None => one(id).into_iter().collect(),
    }
}

// ---------------------------------------------------------------- superfici

pub const S_ROAD: u8 = 0;
pub const S_ICE: u8 = 1;
pub const S_SLOW: u8 = 2;
pub const S_SAND: u8 = 3;
pub const S_WALL: u8 = 4;
pub const S_FALL: u8 = 5;
pub const S_BOOST: u8 = 6;
pub const S_JUMP: u8 = 7;
pub const S_BOX: u8 = 8;

/// Superficie di una tile dal suo disegno.
pub fn surface(art: &str, solid: bool) -> u8 {
    match art {
        "acqua" | "lava" | "vuoto" => S_FALL,
        "turbo" => S_BOOST,
        "rampa" => S_JUMP,
        "scatola" => S_BOX,
        "ghiaccio" => S_ICE,
        _ if solid => S_WALL,
        "erba" | "fiori" | "neve" | "palude" => S_SLOW,
        "sabbia" => S_SAND,
        _ => S_ROAD,
    }
}

// ---------------------------------------------------------------- oggetti

/// Oggetti delle scatole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Power {
    /// Raffica: turbo istantaneo.
    Scintilla,
    /// Macchia d'inchiostro lasciata dietro: chi ci passa gira su sé stesso.
    Olio,
    /// Gru di carta che insegue il kart davanti.
    Razzo,
    /// Ombrello di carta che para un colpo.
    Scudo,
}

impl Power {
    pub fn name(self) -> &'static str {
        match self {
            Power::Scintilla => "Raffica",
            Power::Olio => "Macchia d'inchiostro",
            Power::Razzo => "Gru di carta",
            Power::Scudo => "Ombrello",
        }
    }
}

const POWERS: [Power; 4] = [Power::Scintilla, Power::Olio, Power::Razzo, Power::Scudo];

/// Oggetto in pista: olio a terra o razzo in volo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Obj {
    pub rocket: bool,
    pub x: f32,
    pub y: f32,
    pub ang: f32,
    pub owner: usize,
    /// Tick di vita rimasti.
    pub t: u16,
}

// ---------------------------------------------------------------- kart in gara

/// Comandi di un kart in un tick.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Input {
    pub gas: bool,
    pub brake: bool,
    /// -1 sinistra .. 1 destra.
    pub steer: f32,
    /// Salto per iniziare la derapata (fronte).
    pub hop: bool,
    /// Usa l'oggetto (fronte).
    pub fire: bool,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Ai {
    /// 0.85..1.05: velocità e precisione.
    pub skill: f32,
    /// Ampiezza degli errori di guida.
    pub err: f32,
    /// Corsia preferita (tile dalla linea ideale).
    pub lane: f32,
    /// Tick di distrazione rimasti (molla l'acceleratore).
    pub slip: u16,
    /// Tick prima di usare l'oggetto.
    pub wait: u16,
    /// Tick quasi fermo e retromarcia in corso (per uscire da un muro).
    pub stuck: u16,
    pub back: u16,
    pub tries: u8,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Car {
    /// Indice in `RaceDb::karts`.
    pub kart: usize,
    pub x: f32,
    pub y: f32,
    /// Verso in radianti (0 = nord, orario).
    pub ang: f32,
    pub vx: f32,
    pub vy: f32,
    /// Quota (salti e cadute).
    pub z: f32,
    pub vz: f32,
    pub spin: u16,
    pub boost: u16,
    /// Derapata: -1 sinistra, 1 destra, 0 niente.
    pub drift: i8,
    pub charge: u16,
    pub shield: u16,
    pub item: Option<Power>,
    /// Ruota degli oggetti in corso (tick).
    pub roll: u16,
    pub lap: u8,
    pub seg: usize,
    /// Progresso totale in tile (giri compresi).
    pub prog: f32,
    /// Tempo d'arrivo in tick.
    pub done: Option<u32>,
    pub fall: u16,
    /// Sterzo attuale (si muove verso quello chiesto).
    pub steer: f32,
    pub ai: Ai,
    pub inp: Input,
    /// Tick dall'ultimo urto (suoni).
    pub bump: u16,
}

impl Car {
    pub fn fwd(&self) -> (f32, f32) {
        (sin(self.ang), -cos(self.ang))
    }
    /// Velocità lungo il muso.
    pub fn speed(&self) -> f32 {
        let (fx, fy) = self.fwd();
        self.vx * fx + self.vy * fy
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Conto alla rovescia: tick rimasti.
    Count(u16),
    Run,
    /// Il giocatore è arrivato: si aspetta gli altri per altri N tick.
    Finish(u16),
    /// Ordine d'arrivo.
    Results,
    /// Classifica della coppa.
    Standings,
    Done,
}

/// Tick del conto alla rovescia (3, 2, 1, VIA).
pub const COUNT: u16 = 200;
/// Tenuta simulata di un tasto senza rilascio (tastiera PS/2 del kernel: arrivano solo le
/// ripetizioni automatiche, ~500 ms di ritardo poi ~11 al secondo): la prima pressione copre
/// il ritardo, ogni ripetizione rinnova la tenuta.
const FIRST_HOLD: u16 = 32;
const REPEAT_HOLD: u16 = 9;

/// Una corsa (pista singola o coppa) in corso.
#[derive(Clone, Debug)]
pub struct Race {
    /// Pista o coppa richiesta da `race`.
    pub id: String,
    pub title: String,
    pub cup: bool,
    /// Piste (indici in `RaceDb::tracks`) e gara corrente.
    pub tracks: Vec<usize>,
    pub round: usize,
    /// Partecipanti (kart): il primo è il giocatore.
    pub entrants: Vec<usize>,
    pub points: Vec<u32>,
    /// Pista corrente.
    pub track: usize,
    /// Mappa corrente (indice in `proj.maps`).
    pub map: usize,
    pub w: i32,
    pub h: i32,
    pub surf: Vec<u8>,
    /// Linea ideale (centri dei checkpoint), lunghezze cumulate, lunghezza del giro.
    pub pts: Vec<(f32, f32)>,
    pub cum: Vec<f32>,
    pub len: f32,
    pub laps: u8,
    pub sky: Sky,
    pub music: String,
    /// Kart in gara, nell'ordine di `entrants`.
    pub cars: Vec<Car>,
    pub objs: Vec<Obj>,
    /// Scatole: cella e tick alla ricomparsa (0 = pronta).
    pub boxes: Vec<(u16, u16, u16)>,
    pub phase: Phase,
    /// Tick dal VIA.
    pub t: u32,
    pub frame: u32,
    /// Ordine attuale (indici in `cars`).
    pub order: Vec<usize>,
    /// Ordine d'arrivo della gara finita.
    pub result: Vec<usize>,
    /// Tempi sul giro del giocatore.
    pub lap_times: Vec<u32>,
    lap_start: u32,
    /// Tenuta dei tasti (tick rimasti, `u16::MAX` = fino al rilascio).
    pub hold: [u16; 7],
    /// L'host manda i rilasci: niente acceleratore automatico.
    pub exact: bool,
    /// Il giocatore guida da solo (bot, playtest).
    pub auto: bool,
    hop_edge: bool,
    fire_edge: bool,
    /// Acceleratore premuto alla partenza (partenza a razzo).
    rev: u16,
    pub level: u8,
    rng: Rng,
    /// Effetti sonori da suonare (id), svuotati da `Play`.
    pub sfx: Vec<&'static str>,
    /// Avviso breve in sovrimpressione e tick rimasti.
    pub note: (String, u16),
    /// Verso della telecamera (insegue il kart del giocatore).
    pub cam: f32,
    /// Statistiche dei kart in gara (velocità, accelerazione, aderenza, peso).
    pub stats: Vec<(f32, f32, f32, f32)>,
    /// Ok sulle schermate finali.
    next: bool,
    /// Prossima gara della coppa da caricare.
    reload: bool,
    /// Musica di prima, da rimettere alla fine.
    prev_music: String,
}

fn key_ix(k: Key) -> usize {
    match k {
        Key::Up => 0,
        Key::Down => 1,
        Key::Left => 2,
        Key::Right => 3,
        Key::Ok => 4,
        Key::Cancel => 5,
        Key::Menu => 6,
    }
}

/// Angolo in [-π, π].
pub fn wrap(a: f32) -> f32 {
    let mut a = a % TAU;
    if a > PI {
        a -= TAU;
    } else if a < -PI {
        a += TAU;
    }
    a
}

/// atan2 approssimato (errore < 0,005 rad).
pub fn atan2(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    if ax < 1e-9 && ay < 1e-9 {
        return 0.0;
    }
    let a = ax.min(ay) / ax.max(ay);
    let s = a * a;
    let mut r = ((-0.046_496_47 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    if ay > ax {
        r = PI / 2.0 - r;
    }
    if x < 0.0 {
        r = PI - r;
    }
    if y < 0.0 {
        -r
    } else {
        r
    }
}

/// Angolo (0 = nord, orario) del vettore (dx, dy).
pub fn heading(dx: f32, dy: f32) -> f32 {
    atan2(dx, -dy)
}

/// Resto sempre positivo.
fn md(a: f32, m: f32) -> f32 {
    let r = a % m;
    if r < 0.0 {
        r + m
    } else {
        r
    }
}

fn floor(v: f32) -> i32 {
    let i = v as i32;
    if (i as f32) > v {
        i - 1
    } else {
        i
    }
}

impl Race {
    /// Nuova corsa `id` (pista o coppa) col kart `player` (indice). `level` 1..3.
    pub fn new(p: &Project, id: &str, player: usize, level: u8, seed: u32) -> Option<Race> {
        let db = &p.race;
        if db.karts.is_empty() {
            return None;
        }
        let (title, cup, tracks): (String, bool, Vec<usize>) = match db.cup(id) {
            Some(c) => (c.name.clone(), true, c.tracks.iter().filter_map(|t| find(&db.tracks, t)).collect()),
            None => {
                let i = find(&db.tracks, id)?;
                (db.tracks[i].name.clone(), false, alloc::vec![i])
            }
        };
        let tracks: Vec<usize> = tracks.into_iter().filter(|&i| p.map(&db.tracks[i].map).is_some() && db.tracks[i].checks.len() >= 3).collect();
        if tracks.is_empty() {
            return None;
        }
        let player = player.min(db.karts.len() - 1);
        let mut entrants = alloc::vec![player];
        entrants.extend((0..db.karts.len()).filter(|&k| k != player).take(7));
        let n = entrants.len();
        let mut r = Race {
            id: id.into(),
            title,
            cup,
            tracks,
            round: 0,
            points: alloc::vec![0; n],
            entrants,
            track: 0,
            map: 0,
            w: 0,
            h: 0,
            surf: Vec::new(),
            pts: Vec::new(),
            cum: Vec::new(),
            len: 1.0,
            laps: 3,
            sky: Sky::Giorno,
            music: String::new(),
            cars: Vec::new(),
            objs: Vec::new(),
            boxes: Vec::new(),
            phase: Phase::Count(COUNT),
            t: 0,
            frame: 0,
            order: Vec::new(),
            result: Vec::new(),
            lap_times: Vec::new(),
            lap_start: 0,
            hold: [0; 7],
            exact: false,
            auto: false,
            hop_edge: false,
            fire_edge: false,
            rev: 0,
            level: level.clamp(1, 3),
            rng: Rng::new(seed),
            sfx: Vec::new(),
            note: (String::new(), 0),
            cam: 0.0,
            stats: Vec::new(),
            next: false,
            reload: false,
            prev_music: String::new(),
        };
        r.load(p);
        Some(r)
    }

    /// Carica la pista della gara `round`: superfici, linea ideale, griglia.
    fn load(&mut self, p: &Project) {
        let c = &p.race.tracks[self.tracks[self.round]];
        self.track = self.tracks[self.round];
        self.map = find(&p.maps, &c.map).unwrap_or(0);
        let m = &p.maps[self.map];
        (self.w, self.h) = (m.w as i32, m.h as i32);
        let mut lut = [u8::MAX; 256];
        self.surf = m
            .tiles
            .iter()
            .map(|&ch| {
                if lut[ch as usize] == u8::MAX {
                    let (art, solid, _) = p.tile_def(ch);
                    lut[ch as usize] = surface(art, solid);
                }
                lut[ch as usize]
            })
            .collect();
        self.boxes = (0..self.surf.len()).filter(|&i| self.surf[i] == S_BOX).map(|i| ((i as i32 % self.w) as u16, (i as i32 / self.w) as u16, 0)).collect();
        self.pts = c.checks.iter().map(|&(x, y)| (x as f32 + 0.5, y as f32 + 0.5)).collect();
        self.cum = Vec::with_capacity(self.pts.len() + 1);
        let mut acc = 0.0;
        for i in 0..self.pts.len() {
            self.cum.push(acc);
            let (a, b) = (self.pts[i], self.pts[(i + 1) % self.pts.len()]);
            acc += sqrt((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1));
        }
        self.cum.push(acc);
        self.len = acc.max(1.0);
        self.laps = c.laps.max(1);
        self.sky = c.sky;
        self.music = c.music.clone();
        // Griglia: alla prima gara il giocatore parte ultimo; poi in ordine di classifica.
        let n = self.entrants.len();
        let mut grid: Vec<usize> = if self.round == 0 { (1..n).chain(core::iter::once(0)).collect() } else { self.standings() };
        if self.round > 0 {
            grid.reverse(); // chi è dietro in classifica parte davanti
        }
        let a = c.dir as f32 * PI / 180.0;
        let (fx, fy) = (sin(a), -cos(a));
        let (rx, ry) = (-fy, fx);
        let (sx, sy) = (c.start.0 as f32 + 0.5, c.start.1 as f32 + 0.5);
        self.cars = alloc::vec![Car::default(); n];
        for (slot, &e) in grid.iter().enumerate() {
            let (row, col) = ((slot / 2) as f32, (slot % 2) as f32);
            let back = row * 1.7 + col * 0.8;
            let side = if col == 0.0 { -0.75 } else { 0.75 };
            let ai_rank = e.saturating_sub(1) as f32;
            let base = [0.0, 0.88, 0.935, 0.975][self.level as usize];
            let skill = base - ai_rank * 0.009;
            let mut car = Car { kart: self.entrants[e], x: sx - fx * back + rx * side, y: sy - fy * back + ry * side, ang: a, ..Default::default() };
            car.ai = Ai { skill, err: (1.04 - skill) * 5.0, lane: side * 0.5, ..Default::default() };
            self.cars[e] = car;
        }
        self.stats = self.cars.iter().map(|c| kart_stats(&p.race.karts[c.kart])).collect();
        for i in 0..n {
            let (s, t) = self.locate(self.cars[i].x, self.cars[i].y, None);
            let along = self.cum[s] + t * (self.cum[s + 1] - self.cum[s]);
            let c = &mut self.cars[i];
            c.seg = s;
            // Dietro il traguardo (seconda metà del giro) = giro 0; già oltre = giro 1.
            c.lap = if along > self.len * 0.5 { 0 } else { 1 };
        }
        for i in 0..n {
            self.cars[i].prog = self.progress(i);
        }
        self.cam = a;
        self.objs.clear();
        self.phase = Phase::Count(COUNT);
        self.t = 0;
        self.lap_times.clear();
        self.lap_start = 0;
        self.result.clear();
        self.rev = 0;
        self.rank();
    }

    /// Tratto della linea ideale più vicino a (x, y) e parametro sul tratto. Con `near` cerca solo
    /// attorno a quel tratto.
    fn locate(&self, x: f32, y: f32, near: Option<usize>) -> (usize, f32) {
        let n = self.pts.len();
        let mut best = (0usize, 0.0f32, f32::MAX);
        let mut test = |i: usize| {
            let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / l2).clamp(0.0, 1.0);
            let (px, py) = (a.0 + dx * t, a.1 + dy * t);
            let d = (x - px) * (x - px) + (y - py) * (y - py);
            if d < best.2 {
                best = (i, t, d);
            }
        };
        match near {
            Some(s) => {
                for k in [n - 1, 0, 1, 2] {
                    test((s + k) % n);
                }
            }
            None => (0..n).for_each(&mut test),
        }
        (best.0, best.1)
    }

    /// Progresso in tile del kart `i` (giri compresi).
    fn progress(&self, i: usize) -> f32 {
        let c = &self.cars[i];
        let (s, t) = self.locate(c.x, c.y, Some(c.seg));
        let s = if s == c.seg { s } else { c.seg };
        let t = if s == c.seg { t } else { 0.0 };
        let seg_len = self.cum[s + 1] - self.cum[s];
        c.lap as f32 * self.len + self.cum[s] + t * seg_len - self.len
    }

    /// Punto della linea ideale a `d` tile dal traguardo e verso del tratto.
    pub fn point_at(&self, d: f32) -> (f32, f32, f32) {
        let n = self.pts.len();
        let d = md(d, self.len);
        let mut s = 0;
        while s + 1 < n && self.cum[s + 1] <= d {
            s += 1;
        }
        let (a, b) = (self.pts[s], self.pts[(s + 1) % n]);
        let l = (self.cum[s + 1] - self.cum[s]).max(1e-6);
        let t = (d - self.cum[s]) / l;
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, heading(b.0 - a.0, b.1 - a.1))
    }

    pub fn surf_at(&self, x: f32, y: f32) -> u8 {
        let (tx, ty) = (floor(x), floor(y));
        if tx < 0 || ty < 0 || tx >= self.w || ty >= self.h {
            return S_WALL;
        }
        self.surf[(ty * self.w + tx) as usize]
    }

    /// Ordine attuale: arrivati per tempo, poi per progresso.
    fn rank(&mut self) {
        let mut o: Vec<usize> = (0..self.cars.len()).collect();
        let cars = &self.cars;
        o.sort_by(|&a, &b| {
            let (ca, cb) = (&cars[a], &cars[b]);
            match (ca.done, cb.done) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => core::cmp::Ordering::Less,
                (None, Some(_)) => core::cmp::Ordering::Greater,
                _ => cb.prog.partial_cmp(&ca.prog).unwrap_or(core::cmp::Ordering::Equal),
            }
        });
        self.order = o;
    }

    /// Posizione (da 1) del kart `i`.
    pub fn place(&self, i: usize) -> usize {
        self.order.iter().position(|&x| x == i).map(|p| p + 1).unwrap_or(self.cars.len())
    }

    /// Partecipanti in ordine di punti (a pari punti conta l'ultimo arrivo).
    pub fn standings(&self) -> Vec<usize> {
        let mut o: Vec<usize> = (0..self.entrants.len()).collect();
        let last = |e: usize| self.result.iter().position(|&x| x == e).unwrap_or(usize::MAX);
        o.sort_by(|&a, &b| self.points[b].cmp(&self.points[a]).then(last(a).cmp(&last(b))));
        o
    }

    fn sound(&mut self, s: &'static str) {
        if self.sfx.len() < 16 {
            self.sfx.push(s);
        }
    }

    fn say(&mut self, s: String) {
        self.note = (s, 90);
    }

    // ------------------------------------------------------------ tasti

    /// Tasto premuto (o ripetuto dall'host).
    pub fn press(&mut self, k: Key) {
        let i = key_ix(k);
        if matches!(self.phase, Phase::Results | Phase::Standings) {
            if matches!(k, Key::Ok | Key::Cancel) {
                self.next = true;
            }
            return;
        }
        let first = self.hold[i] == 0;
        self.hold[i] = if self.exact { u16::MAX } else if first { FIRST_HOLD } else { self.hold[i].max(REPEAT_HOLD) };
        if first {
            match k {
                Key::Down | Key::Cancel => self.hop_edge = true,
                Key::Menu => self.fire_edge = true,
                _ => {}
            }
        }
    }

    /// Tasto rilasciato: da qui in poi l'host è "esatto" (niente tenute simulate).
    pub fn release(&mut self, k: Key) {
        self.exact = true;
        self.hold[key_ix(k)] = 0;
    }

    fn held(&self, k: Key) -> bool {
        self.hold[key_ix(k)] > 0
    }

    /// Comandi del giocatore dai tasti.
    fn player_input(&mut self) -> Input {
        let steer = (self.held(Key::Right) as i32 - self.held(Key::Left) as i32) as f32;
        let brake = self.held(Key::Down) || self.held(Key::Cancel);
        // Senza rilasci (tastiera PS/2 a ripetizione) si accelera da soli: due tasti tenuti
        // insieme non si ripetono entrambi.
        let gas = if self.exact { self.held(Key::Up) || self.held(Key::Ok) } else { !brake || self.cars[0].drift != 0 };
        let inp = Input { gas, brake, steer, hop: self.hop_edge && steer != 0.0, fire: self.fire_edge };
        self.hop_edge = false;
        self.fire_edge = false;
        inp
    }

    // ------------------------------------------------------------ intelligenza

    /// Comandi dell'IA per il kart `i`.
    fn ai_input(&mut self, i: usize, perfect: bool) -> Input {
        let c = self.cars[i];
        let k = &c.ai;
        let v = c.speed();
        let look = 2.4 + v.max(0.0) * 16.0;
        let along = md(c.prog, self.len);
        let (tx, ty, dir) = self.point_at(along + look);
        let (lx, ly) = (cos(dir), sin(dir));
        let lane = if perfect { 0.0 } else { k.lane + sin(self.frame as f32 * 0.013 + i as f32) * 0.5 };
        let (tx, ty) = (tx + lx * lane, ty + ly * lane);
        let mut d = wrap(heading(tx - c.x, ty - c.y) - c.ang);
        if !perfect {
            d += sin(self.frame as f32 * 0.07 + i as f32 * 1.7) * k.err * 0.06;
        }
        let steer = (d * 2.6).clamp(-1.0, 1.0);
        // Curva in arrivo: angolo tra il tratto attuale e quello più avanti.
        let (_, _, far) = self.point_at(along + look + 5.0);
        let bend = wrap(far - c.ang).abs();
        let slip = c.ai.slip > 0;
        // Velocità giusta per la curva che arriva.
        let top = top_speed(self.stats[i].0);
        let vt = top * (1.0 - 0.45 * ((bend - 0.5) / 1.2).clamp(0.0, 1.0));
        // Rampa in arrivo: a tutto gas.
        let (fx, fy) = c.fwd();
        let ramp = (1..4).any(|k| self.surf_at(c.x + fx * k as f32, c.y + fy * k as f32) == S_JUMP);
        let gas = ramp || (!slip && !(d.abs() > 1.1 && v > 0.06) && (v < vt || c.boost > 0));
        let brake = !ramp && ((d.abs() > 1.3 && v > 0.08) || v > vt + 0.03);
        let hop = c.drift == 0 && bend > 0.55 && d.abs() > 0.2 && v > 0.1 && (perfect || k.skill > 0.92);
        let mut fire = false;
        if let Some(it) = c.item {
            if c.ai.wait == 0 {
                fire = match it {
                    Power::Scintilla => d.abs() < 0.15 && bend < 0.3 && self.surf_at(c.x, c.y) != S_SLOW,
                    Power::Scudo => true,
                    Power::Olio => self.cars.iter().enumerate().any(|(j, o)| j != i && o.prog < c.prog && c.prog - o.prog < 6.0) || self.frame % 600 == 0,
                    Power::Razzo => self.order.first() != Some(&i),
                };
            }
        }
        // Derapata: si lascia (mini-turbo) quando la curva finisce.
        let steer = if c.drift != 0 && d.abs() < 0.08 { 0.0 } else { steer };
        // Fermo contro un muro: retromarcia girando dall'altra parte.
        let a = &mut self.cars[i].ai;
        if a.back > 0 {
            a.back -= 1;
            let side = if a.tries % 2 == 0 { -steer.signum() } else { steer.signum() };
            return Input { gas: false, brake: true, steer: side, hop: false, fire: false };
        }
        if v > 0.08 {
            a.tries = 0;
        }
        if v.abs() < 0.02 && c.fall == 0 && c.spin == 0 {
            a.stuck += 1;
            if a.stuck > 40 {
                a.stuck = 0;
                a.back = 45;
                a.tries += 1;
                if a.tries > 2 {
                    // Bloccato davvero: il carro attrezzi lo rimette in pista.
                    a.tries = 0;
                    a.back = 0;
                    self.cars[i].fall = 40;
                }
            }
        } else {
            a.stuck = 0;
        }
        Input { gas, brake, steer, hop, fire }
    }

    // ------------------------------------------------------------ tempo

    /// Un tick a 60 Hz.
    pub fn tick(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if !self.exact {
            for h in &mut self.hold {
                *h = h.saturating_sub(1);
            }
        }
        if self.note.1 > 0 {
            self.note.1 -= 1;
        }
        match self.phase {
            Phase::Count(n) => {
                if self.held(Key::Up) || self.held(Key::Ok) || self.auto {
                    self.rev += 1;
                } else {
                    self.rev = 0;
                }
                if n % 50 == 0 && n > 0 {
                    self.sound("conto");
                }
                if n <= 1 {
                    self.phase = Phase::Run;
                    self.sound("via");
                    // Partenza a razzo: acceleratore premuto nell'ultimo secondo, non prima.
                    if self.rev > 0 && self.rev < 70 {
                        self.cars[0].boost = 50;
                        self.say("Partenza a razzo!".into());
                    }
                    for i in 1..self.cars.len() {
                        if self.rng.below(100) < (self.cars[i].ai.skill * 60.0) as u32 {
                            self.cars[i].boost = 30;
                        }
                    }
                } else {
                    self.phase = Phase::Count(n - 1);
                }
                self.follow();
            }
            Phase::Run | Phase::Finish(_) => {
                self.t += 1;
                self.step();
                self.follow();
                if let Phase::Finish(n) = self.phase {
                    if n == 0 || self.cars.iter().all(|c| c.done.is_some()) {
                        self.finish();
                    } else {
                        self.phase = Phase::Finish(n - 1);
                    }
                } else if self.cars[0].done.is_some() {
                    self.phase = Phase::Finish(360);
                } else if self.t > 60 * 60 * 15 {
                    self.finish(); // 15 minuti: si chiude comunque
                }
            }
            Phase::Results | Phase::Standings => {
                if self.next {
                    self.next = false;
                    self.advance_screen();
                }
            }
            Phase::Done => {}
        }
    }

    /// Telecamera: insegue il verso del giocatore con un po' di ritardo.
    fn follow(&mut self) {
        let c = &self.cars[0];
        let target = if c.spin > 0 { self.cam } else { c.ang };
        self.cam = wrap(self.cam + wrap(target - self.cam) * 0.12);
    }

    /// Fine della gara: ordine d'arrivo, punti.
    fn finish(&mut self) {
        self.rank();
        self.result = self.order.clone();
        for (pos, &e) in self.result.iter().enumerate() {
            self.points[e] += POINTS.get(pos).copied().unwrap_or(0);
        }
        self.phase = Phase::Results;
        self.sound("arrivo");
    }

    /// Ok sulle schermate finali.
    fn advance_screen(&mut self) {
        match self.phase {
            Phase::Results if self.cup => self.phase = Phase::Standings,
            Phase::Results => self.phase = Phase::Done,
            Phase::Standings if self.round + 1 < self.tracks.len() => {
                self.round += 1;
                self.phase = Phase::Done; // `Play` ricarica la pista (serve il progetto)
                self.reload = true;
            }
            Phase::Standings => self.phase = Phase::Done,
            _ => {}
        }
    }

    /// Posizione finale del giocatore (classifica della coppa o ordine d'arrivo).
    pub fn final_place(&self) -> usize {
        let o = if self.cup { self.standings() } else { self.result.clone() };
        o.iter().position(|&e| e == 0).map(|p| p + 1).unwrap_or(self.entrants.len())
    }

    // ------------------------------------------------------------ fisica

    fn step(&mut self) {
        let n = self.cars.len();
        let leader = self.order.first().copied().unwrap_or(0);
        let lead_prog = self.cars[leader].prog;
        let me_prog = self.cars[0].prog;
        for i in 0..n {
            let inp = if self.cars[i].done.is_some() || (i == 0 && self.auto) {
                self.ai_input(i, true)
            } else if i == 0 {
                self.player_input()
            } else {
                self.ai_input(i, false)
            };
            self.cars[i].inp = inp;
            // Distrazioni dell'IA ed elastico.
            let mut band = 1.0;
            if i > 0 {
                let a = &mut self.cars[i].ai;
                a.wait = a.wait.saturating_sub(1);
                a.slip = a.slip.saturating_sub(1);
                if a.slip == 0 && self.rng.below(10_000) < ((1.0 - a.skill).max(0.0) * 60.0) as u32 {
                    a.slip = 15 + self.rng.below(20) as u16;
                }
                let gap = me_prog - self.cars[i].prog;
                band = if gap > 0.0 { 1.0 + (gap / 80.0).min(0.05) } else { 1.0 - (-gap / 90.0).min(0.06) };
                band *= self.cars[i].ai.skill;
            } else if self.cars[0].done.is_none() {
                // Un aiutino al giocatore se resta molto indietro.
                let gap = lead_prog - me_prog;
                band = 1.0 + (gap / 120.0).clamp(0.0, 0.04);
            }
            self.drive(i, band);
        }
        self.collide();
        self.objects();
        for b in &mut self.boxes {
            b.2 = b.2.saturating_sub(1);
        }
        for i in 0..n {
            self.laps_of(i);
        }
        self.rank();
    }

    /// Muove il kart `i` con i suoi comandi; `band` scala la velocità massima.
    fn drive(&mut self, i: usize, band: f32) {
        let st = self.stats[i];
        let mut c = self.cars[i];
        let inp = c.inp;
        c.bump = c.bump.saturating_add(1);
        if c.fall > 0 {
            c.fall -= 1;
            c.z -= 0.05;
            if c.fall == 0 {
                self.respawn(&mut c);
            }
            self.cars[i] = c;
            return;
        }
        // Ruota degli oggetti.
        if c.roll > 0 {
            c.roll -= 1;
            if c.roll == 0 {
                c.item = Some(self.pick(i));
                c.ai.wait = 30 + self.rng.below(150) as u16;
                if i == 0 {
                    self.sound("oggetto");
                }
            }
        }
        if inp.fire && c.spin == 0 {
            if let Some(it) = c.item.take() {
                self.use_item(i, &mut c, it);
            }
        }
        let air = c.z > 0.0;
        let surf = if air { S_ROAD } else { self.surf_at(c.x, c.y) };
        let (vmax_s, keep_s) = match surf {
            S_SLOW => (0.55, 0.0),
            S_SAND => (0.45, 0.0),
            S_ICE => (1.0, 0.45),
            _ => (1.0, 0.0),
        };
        let mut vmax = top_speed(st.0) * vmax_s * band;
        if c.boost > 0 {
            c.boost -= 1;
            vmax = vmax.max(top_speed(st.0)) * 1.38;
        }
        c.shield = c.shield.saturating_sub(1);
        let (fx, fy) = c.fwd();
        let (rx, ry) = (-fy, fx);
        let mut fwd = c.vx * fx + c.vy * fy;
        let mut lat = c.vx * rx + c.vy * ry;
        if c.spin > 0 {
            c.spin -= 1;
            c.ang = wrap(c.ang + 0.28);
            fwd *= 0.95;
            lat *= 0.9;
            c.drift = 0;
            c.charge = 0;
        } else {
            let acc = 0.0012 + st.1 * 0.0004;
            if c.boost > 0 && fwd < vmax {
                fwd = (fwd + acc * 2.5).min(vmax);
            } else if inp.gas && !air && fwd < vmax {
                fwd = (fwd + acc * (1.0 - 0.5 * (fwd / vmax).clamp(0.0, 1.0))).min(vmax);
            } else if inp.gas && !air {
            } else if inp.brake && c.drift == 0 && !air {
                fwd -= 0.006;
                fwd = fwd.max(-vmax * 0.35);
            } else if !air {
                fwd *= 0.988;
            }
            if fwd > vmax {
                fwd -= (fwd - vmax) * if air { 0.0 } else { 0.08 };
            }
            // Derapata: salto con il freno mentre si sterza a buona velocità.
            if inp.hop && c.drift == 0 && !air && fwd > vmax * 0.45 {
                c.drift = if inp.steer > 0.0 { 1 } else { -1 };
                c.z = 0.001;
                c.vz = 0.035;
                c.charge = 0;
            }
            // Sterzo morbido.
            let want = inp.steer.clamp(-1.0, 1.0);
            c.steer += (want - c.steer).clamp(-0.2, 0.2);
            let sp = (fwd.abs() / 0.06).min(1.0) * if fwd < 0.0 { -1.0 } else { 1.0 };
            let base = (0.040 + st.2 * 0.0016) * (1.0 - 0.25 * (fwd / vmax).clamp(0.0, 1.0));
            if c.drift != 0 {
                let d = c.drift as f32;
                let into = (c.steer * d).max(-0.6);
                c.ang = wrap(c.ang + d * base * (0.75 + 0.45 * into) * sp);
                c.charge = c.charge.saturating_add(1 + (into > 0.5) as u16);
                let over = c.steer * d <= 0.0 || fwd < vmax * 0.35 || surf == S_SLOW || surf == S_SAND;
                if over {
                    if c.charge > 110 {
                        c.boost = c.boost.max(65);
                        if i == 0 {
                            self.sound("turbo");
                        }
                    } else if c.charge > 50 {
                        c.boost = c.boost.max(35);
                        if i == 0 {
                            self.sound("turbo");
                        }
                    }
                    c.drift = 0;
                    c.charge = 0;
                }
            } else {
                c.ang = wrap(c.ang + c.steer * base * sp * if air { 0.4 } else { 1.0 });
            }
        }
        // Aderenza: la velocità laterale si smorza (meno sul ghiaccio e in derapata).
        let keep = if air {
            1.0
        } else if c.drift != 0 {
            0.86
        } else {
            (0.32 + (10.0 - st.2) * 0.025 + keep_s).min(0.96)
        };
        lat *= keep;
        let (fx, fy) = c.fwd();
        let (rx, ry) = (-fy, fx);
        // Nuovo muso: la velocità lungo il vecchio muso segue il nuovo.
        c.vx = fx * fwd + rx * lat;
        c.vy = fy * fwd + ry * lat;
        // Movimento asse per asse con rimbalzo sui muri.
        const R: f32 = 0.28;
        let nx = c.x + c.vx;
        let sx = if c.vx > 0.0 { R } else { -R };
        if self.surf_at(nx + sx, c.y) == S_WALL && !(air && c.z > 0.6) {
            c.vx = -c.vx * 0.45;
            self.bumped(i, &mut c);
        } else {
            c.x = nx;
        }
        let ny = c.y + c.vy;
        let sy = if c.vy > 0.0 { R } else { -R };
        if self.surf_at(c.x, ny + sy) == S_WALL && !(air && c.z > 0.6) {
            c.vy = -c.vy * 0.45;
            self.bumped(i, &mut c);
        } else {
            c.y = ny;
        }
        // Quota.
        if c.z > 0.0 {
            c.z += c.vz;
            c.vz -= 0.008;
            if c.z <= 0.0 {
                c.z = 0.0;
                c.vz = 0.0;
            }
        }
        if c.z <= 0.0 {
            match self.surf_at(c.x, c.y) {
                S_FALL => {
                    c.fall = 60;
                    c.drift = 0;
                    c.charge = 0;
                    c.boost = 0;
                    if i == 0 {
                        self.sound("caduta");
                    }
                }
                S_BOOST => {
                    if c.boost < 40 && i == 0 {
                        self.sound("turbo");
                    }
                    c.boost = c.boost.max(45);
                }
                S_JUMP if c.speed() > 0.05 => {
                    c.z = 0.001;
                    c.vz = 0.13;
                    c.boost = c.boost.max(20);
                    c.drift = 0;
                    if i == 0 {
                        self.sound("salto");
                    }
                }
                S_BOX => {
                    let (bx, by) = (floor(c.x) as u16, floor(c.y) as u16);
                    if let Some(b) = self.boxes.iter_mut().find(|b| b.0 == bx && b.1 == by && b.2 == 0) {
                        b.2 = 150;
                        if c.item.is_none() && c.roll == 0 {
                            c.roll = 50;
                        }
                        if i == 0 {
                            self.sound("scatola");
                        }
                    }
                }
                _ => {}
            }
        }
        self.cars[i] = c;
    }

    fn bumped(&mut self, i: usize, c: &mut Car) {
        c.drift = 0;
        c.charge = 0;
        if i == 0 && c.bump > 12 {
            self.sound("urto");
        }
        c.bump = 0;
    }

    /// Dopo una caduta: di nuovo sulla linea ideale, un po' indietro, fermo.
    fn respawn(&mut self, c: &mut Car) {
        let mut pick = self.point_at(md(c.prog - 1.5, self.len));
        // Un punto su strada con 6 tile di strada davanti (niente salti a freddo).
        for k in 0..24 {
            let p = self.point_at(md(c.prog - 2.5 - k as f32, self.len));
            let ok = (0..7).all(|j| matches!(self.surf_at(p.0 + sin(p.2) * j as f32, p.1 - cos(p.2) * j as f32), S_ROAD | S_ICE | S_BOX | S_BOOST));
            if ok {
                pick = p;
                break;
            }
        }
        let (x, y, a) = pick;
        (c.x, c.y, c.ang, c.vx, c.vy, c.z, c.vz, c.spin) = (x, y, a, 0.0, 0.0, 0.0, 0.0, 0);
    }

    /// Oggetto dalla scatola: chi è davanti riceve difese, chi è dietro armi e turbo.
    fn pick(&mut self, i: usize) -> Power {
        let n = self.cars.len().max(2);
        let pos = self.place(i);
        let weights: [u32; 4] = if pos == 1 {
            [10, 50, 5, 35]
        } else if pos * 3 > n * 2 {
            [45, 5, 40, 10]
        } else {
            [30, 25, 30, 15]
        };
        let tot: u32 = weights.iter().sum();
        let mut r = self.rng.below(tot);
        for (k, w) in weights.iter().enumerate() {
            if r < *w {
                return POWERS[k];
            }
            r -= w;
        }
        Power::Scintilla
    }

    fn use_item(&mut self, i: usize, c: &mut Car, it: Power) {
        let (fx, fy) = c.fwd();
        match it {
            Power::Scintilla => {
                c.boost = c.boost.max(80);
                if i == 0 {
                    self.sound("turbo");
                }
            }
            Power::Scudo => c.shield = 600,
            Power::Olio => {
                if self.objs.len() < 24 {
                    self.objs.push(Obj { rocket: false, x: c.x - fx * 0.9, y: c.y - fy * 0.9, ang: 0.0, owner: i, t: 60 * 40 });
                }
            }
            Power::Razzo => {
                if self.objs.len() < 24 {
                    self.objs.push(Obj { rocket: true, x: c.x + fx * 0.8, y: c.y + fy * 0.8, ang: c.ang, owner: i, t: 300 });
                }
                if i == 0 {
                    self.sound("razzo");
                }
            }
        }
    }

    /// Colpo (olio o razzo) al kart `j`: lo scudo lo para.
    fn hit(&mut self, j: usize, hard: bool) {
        let c = &mut self.cars[j];
        if c.fall > 0 || c.spin > 0 {
            return;
        }
        if c.shield > 0 {
            c.shield = 0;
            return;
        }
        c.spin = if hard { 60 } else { 45 };
        if hard {
            c.vx *= 0.2;
            c.vy *= 0.2;
            c.z = 0.001;
            c.vz = 0.06;
        }
        c.item = None;
        c.roll = 0;
        if j == 0 {
            self.sound("colpito");
        }
    }

    /// Olio e razzi: durata, volo, urti.
    fn objects(&mut self) {
        let mut k = 0;
        while k < self.objs.len() {
            let mut o = self.objs[k];
            o.t = o.t.saturating_sub(1);
            let mut gone = o.t == 0;
            if o.rocket && !gone {
                // Insegue il kart subito davanti al lanciatore.
                let pos = self.place(o.owner);
                if pos > 1 {
                    let tgt = self.order[pos - 2];
                    let c = &self.cars[tgt];
                    let d = wrap(heading(c.x - o.x, c.y - o.y) - o.ang);
                    o.ang = wrap(o.ang + d.clamp(-0.07, 0.07));
                }
                o.x += sin(o.ang) * 0.3;
                o.y -= cos(o.ang) * 0.3;
                if self.surf_at(o.x, o.y) == S_WALL {
                    gone = true;
                }
            }
            if !gone {
                let age = if o.rocket { 300 - o.t } else { 60 * 40 - o.t };
                for j in 0..self.cars.len() {
                    if j == o.owner && age < 40 {
                        continue;
                    }
                    let c = &self.cars[j];
                    let (dx, dy) = (c.x - o.x, c.y - o.y);
                    if dx * dx + dy * dy < if o.rocket { 0.36 } else { 0.25 } && c.z < 0.3 && c.fall == 0 {
                        self.hit(j, o.rocket);
                        gone = true;
                        break;
                    }
                }
            }
            if gone {
                self.objs.swap_remove(k);
            } else {
                self.objs[k] = o;
                k += 1;
            }
        }
    }

    /// Urti tra kart: si separano e si scambiano velocità secondo il peso.
    fn collide(&mut self) {
        let n = self.cars.len();
        for a in 0..n {
            for b in a + 1..n {
                let (ca, cb) = (self.cars[a], self.cars[b]);
                if ca.fall > 0 || cb.fall > 0 || (ca.z - cb.z).abs() > 0.4 {
                    continue;
                }
                let (dx, dy) = (cb.x - ca.x, cb.y - ca.y);
                let d2 = dx * dx + dy * dy;
                const D: f32 = 0.6;
                if d2 >= D * D || d2 < 1e-8 {
                    continue;
                }
                let d = sqrt(d2);
                let (nx, ny) = (dx / d, dy / d);
                let (ma, mb) = (1.0 + self.stats[a].3 * 0.15, 1.0 + self.stats[b].3 * 0.15);
                let push = (D - d) / (ma + mb);
                let rel = (cb.vx - ca.vx) * nx + (cb.vy - ca.vy) * ny;
                let (mut ca, mut cb) = (ca, cb);
                ca.x -= nx * push * mb;
                ca.y -= ny * push * mb;
                cb.x += nx * push * ma;
                cb.y += ny * push * ma;
                if rel < 0.0 {
                    let j = -1.6 * rel / (ma + mb);
                    ca.vx -= nx * j * mb;
                    ca.vy -= ny * j * mb;
                    cb.vx += nx * j * ma;
                    cb.vy += ny * j * ma;
                    if (a == 0 || b == 0) && ca.bump.min(cb.bump) > 12 {
                        self.sound("urto");
                    }
                    ca.bump = 0;
                    cb.bump = 0;
                }
                // Un muro non si attraversa a spinte.
                if self.surf_at(ca.x, ca.y) == S_WALL {
                    (ca.x, ca.y) = (self.cars[a].x, self.cars[a].y);
                }
                if self.surf_at(cb.x, cb.y) == S_WALL {
                    (cb.x, cb.y) = (self.cars[b].x, self.cars[b].y);
                }
                self.cars[a] = ca;
                self.cars[b] = cb;
            }
        }
    }

    /// Tratti, giri, arrivo del kart `i`.
    fn laps_of(&mut self, i: usize) {
        let n = self.pts.len();
        let c = self.cars[i];
        let (s, t) = self.locate(c.x, c.y, Some(c.seg));
        let mut c = c;
        if s != c.seg {
            let fwd = s == (c.seg + 1) % n || s == (c.seg + 2) % n;
            let back = (s + 1) % n == c.seg;
            if fwd {
                if s < c.seg {
                    self.new_lap(i, &mut c);
                }
                c.seg = s;
            } else if back {
                if s > c.seg {
                    c.lap = c.lap.saturating_sub(1);
                }
                c.seg = s;
            }
        }
        let _ = t;
        self.cars[i] = c;
        self.cars[i].prog = self.progress(i);
    }

    fn new_lap(&mut self, i: usize, c: &mut Car) {
        c.lap += 1;
        if c.lap > self.laps && c.done.is_none() {
            c.done = Some(self.t);
            if i == 0 {
                self.lap_times.push(self.t - self.lap_start);
                self.sound("arrivo");
            }
        } else if i == 0 && c.lap >= 2 {
            self.lap_times.push(self.t - self.lap_start);
            self.lap_start = self.t;
            if c.lap == self.laps {
                self.say("Ultimo giro!".into());
                self.sound("giro");
            } else {
                self.say(format!("Giro {}", c.lap));
                self.sound("giro");
            }
        } else if i == 0 {
            self.lap_start = self.t;
        }
    }

    // ------------------------------------------------------------ testo

    /// Stato leggibile (per `describe` e MCP).
    pub fn describe(&self, p: &Project) -> String {
        let mut o = String::new();
        let name = |e: usize| p.race.karts.get(self.entrants[e]).map(|k| k.name.as_str()).unwrap_or("?");
        let c = &self.cars[0];
        let tr = &p.race.tracks[self.track];
        let fase = match self.phase {
            Phase::Count(_) => "partenza",
            Phase::Run => "in gara",
            Phase::Finish(_) => "arrivato",
            Phase::Results => "ordine d'arrivo",
            Phase::Standings => "classifica",
            Phase::Done => "finita",
        };
        let _ = writeln!(o, "corsa: {} ({}), gara {}/{} pista {} \"{}\", fase {fase}", self.id, self.title, self.round + 1, self.tracks.len(), tr.id, tr.name);
        let _ = writeln!(
            o,
            "giocatore: {} giro {}/{} posizione {}/{} tempo {} oggetto {}",
            name(0),
            c.lap.clamp(1, self.laps),
            self.laps,
            self.place(0),
            self.cars.len(),
            time_text(c.done.unwrap_or(self.t)),
            c.item.map(|i| i.name()).unwrap_or("-")
        );
        let o2: Vec<String> = self.order.iter().map(|&e| String::from(name(e))).collect();
        let _ = writeln!(o, "ordine: {}", o2.join(", "));
        if self.cup && !self.result.is_empty() {
            let s: Vec<String> = self.standings().iter().map(|&e| format!("{} {}", name(e), self.points[e])).collect();
            let _ = writeln!(o, "punti: {}", s.join(", "));
        }
        o
    }
}

/// Tempo `m:ss.cc` da tick a 60 Hz.
pub fn time_text(t: u32) -> String {
    let cs = t * 100 / 60;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

// ---------------------------------------------------------------- agganci a Play

/// Variabile con il numero (da 1) del kart scelto dal giocatore.
pub const VAR_KART: &str = "pilota";
/// Variabile con la difficoltà 1..3 (0 = 2).
pub const VAR_LEVEL: &str = "difficolta";

impl Play {
    /// Comando `race ID`: pista o coppa col kart della variabile `pilota`.
    pub fn start_race(&mut self, id: &str) {
        let kart = (self.var(VAR_KART) - 1).max(0) as usize;
        let level = match self.var(VAR_LEVEL) {
            1 => 1,
            3 => 3,
            _ => 2,
        };
        let seed = self.rng.roll();
        if let Some(mut r) = Race::new(&self.proj, id, kart, level, seed) {
            r.prev_music = core::mem::take(&mut self.music);
            self.music = r.music.clone();
            self.mode = Mode::Race(Box::new(r));
        }
    }

    /// Tick della corsa (chiamato da `Play::tick`).
    pub fn race_tick(&mut self) {
        let Mode::Race(r) = &mut self.mode else { return };
        r.tick();
        for s in r.sfx.drain(..) {
            if self.proj.sound(s).is_some() {
                self.sfx.push(s.into());
            }
        }
        if r.phase != Phase::Done {
            return;
        }
        if r.reload {
            r.reload = false;
            let proj = &self.proj;
            r.load(proj);
            self.music = r.music.clone();
            return;
        }
        let place = r.final_place() as i32;
        let pts = r.points[0] as i32;
        let music = core::mem::take(&mut r.prev_music);
        self.set_var("posizione", place);
        self.set_var("punti", pts);
        self.music = music;
        self.mode = Mode::Walk;
        self.run();
    }
}

/// Velocità massima su strada (tile per tick) per la statistica `speed`.
fn top_speed(speed: f32) -> f32 {
    0.116 + speed * 0.0045
}

/// Statistiche (velocità, accelerazione, aderenza, peso) in `f32`.
fn kart_stats(k: &Kart) -> (f32, f32, f32, f32) {
    (k.speed as f32, k.accel as f32, k.grip as f32, k.weight as f32)
}

/// Il bot guida la corsa fino in fondo (Ok sulle schermate). `false` se non finisce.
pub fn autodrive(p: &mut Play) -> bool {
    for _ in 0..60 * 60 * 40 {
        let Mode::Race(r) = &mut p.mode else { return true };
        r.auto = true;
        if matches!(r.phase, Phase::Results | Phase::Standings) && r.frame % 30 == 0 {
            p.key(Key::Ok);
        }
        p.tick();
    }
    false
}

/// Fa guidare il bot per `n` tick (passo `drive N` del playtest).
pub fn drive(p: &mut Play, n: u32) {
    for _ in 0..n {
        if let Mode::Race(r) = &mut p.mode {
            r.auto = true;
            if matches!(r.phase, Phase::Results | Phase::Standings) && r.frame % 30 == 0 {
                p.key(Key::Ok);
            }
        }
        p.tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{parse, write};

    /// Anello 24x16 con strada larga 4, scatole, turbo e rampa; due piste e una coppa.
    pub const RING: &str = r#"game "Prova kart" start=box:1,0 style=16bit party=lia
class pilota "Pilota" hp=10
actor lia "Lia" class=pilota look=eroina
end
kart rossa "Rossa" speed=6 accel=5 grip=5 weight=4 look=eroina color=#e04040
kart blu "Blu" speed=5 accel=6 grip=6 weight=5 look=eroe
kart verde "Verde" speed=7 accel=3 grip=4 weight=8 look=goblin
kart gialla "Gialla" speed=4 accel=8 grip=7 weight=2 look=bambino
map box "Box"
  |...
  npc 2 0 look=vecchio name="Giudice" event=gara
end
map anello "Anello"
  |########################
  |#......................#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aa?aaaaaaaaaaaaa>aaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aaaa............aaaa.#
  |#.FFFF....~~~~....aaaa.#
  |#.aaaa....~~~~....aaaa.#
  |#.aaaa............aaaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#.aaaaaaaaaaaaaaaaaaaa.#
  |#......................#
  |########################
end
track anello "Anello" map=anello laps=2 sky=notte
  start 3 10 dir=up
  check 3 7
  check 4 3
  check 19 3
  check 20 12
  check 4 12
end
track anello2 "Anello al contrario" map=anello laps=1
  start 20 6 dir=down
  check 20 8
  check 19 12
  check 4 12
  check 4 3
  check 19 3
end
cup prova "Coppa Prova" tracks=anello,anello2
event gara
  var pilota = 2
  race prova
  if var posizione <= 3
    set podio on
    win
  end
end
event corsa
  race anello
end
"#;

    #[test]
    fn roundtrip() {
        let p = parse(RING).unwrap();
        assert_eq!(p.race.karts.len(), 4);
        assert_eq!(p.race.karts[0].color, 0xE04040);
        let t = &p.race.tracks[0];
        assert_eq!((t.start, t.dir, t.checks.len(), t.laps, t.sky), ((3, 10), 0, 5, 2, Sky::Notte));
        assert_eq!(p.race.tracks[1].dir, 180);
        assert_eq!(p.race.cups[0].tracks, ["anello", "anello2"]);
        assert_eq!(p.events[0].cmds[1], Cmd::Race("prova".into()));
        let w = write(&p);
        let p2 = parse(&w).unwrap();
        assert_eq!(p, p2, "{w}");
        assert_eq!(write(&p2), w);
        assert!(crate::format::entry(&p, "track", "anello").unwrap().contains("check 19 3"));
        assert!(crate::format::entry(&p, "kart", "blu").is_some() && crate::format::entry(&p, "cup", "prova").is_some());
        assert!(parse("track t map=m\n  check 1 1\nend\n").is_err(), "servono 3 checkpoint");
        assert!(parse("cup c \"C\"").is_err());
        let issues = crate::check::check(&p);
        assert!(!issues.iter().any(|i| i.is_error()), "{issues:?}");
        assert!(!issues.iter().any(|i| i.where_ == "map anello"), "la pista è raggiungibile con race");
    }

    #[test]
    fn math() {
        for k in 0..32 {
            let a = k as f32 * TAU / 32.0 - PI + 0.01;
            let (x, y) = (cos(a), sin(a));
            assert!((atan2(y, x) - a).abs() < 0.01, "{a}");
        }
        assert!((heading(1.0, 0.0) - PI / 2.0).abs() < 0.01);
        assert_eq!(floor(-0.5), -1);
        assert_eq!(time_text(60 * 75 + 30), "1:15.50");
    }

    fn race(p: &mut Play) -> &mut Race {
        match &mut p.mode {
            Mode::Race(r) => r,
            _ => panic!("non in corsa"),
        }
    }

    #[test]
    fn single_race_with_keys() {
        let proj = parse(RING).unwrap();
        let mut p = Play::at(&proj, Loc { map: "box".into(), x: 1, y: 0 });
        p.start_event("corsa", None);
        p.run();
        assert!(matches!(p.mode, Mode::Race(_)));
        // Il giocatore (kart 1, Rossa) parte ultimo.
        assert_eq!(race(&mut p).place(0), 4);
        for _ in 0..COUNT {
            p.tick();
        }
        assert_eq!(race(&mut p).phase, Phase::Run);
        // Accelera da solo (tastiera senza rilasci): va avanti dritto.
        let y0 = race(&mut p).cars[0].y;
        for _ in 0..60 {
            p.key(Key::Up);
            p.tick();
        }
        let c = race(&mut p).cars[0];
        assert!(c.y < y0 - 2.0 && c.speed() > 0.05, "{c:?}");
        // Sterzata: con la tenuta simulata il verso cambia e poi si ferma.
        let a0 = c.ang;
        p.key(Key::Right);
        for _ in 0..10 {
            p.tick();
        }
        let a1 = race(&mut p).cars[0].ang;
        assert!(a1 > a0 + 0.1, "{a0} {a1}");
        for _ in 0..30 {
            p.tick();
        }
        let a2 = race(&mut p).cars[0].ang;
        for _ in 0..10 {
            p.tick();
        }
        assert!((race(&mut p).cars[0].ang - a2).abs() < 0.02, "rilasciato dopo il timeout");
        // Fine gara col bot.
        assert!(autodrive(&mut p));
        assert!(matches!(p.mode, Mode::Walk));
        let pos = p.var("posizione");
        assert!((1..=4).contains(&pos), "{pos}");
    }

    #[test]
    fn cup_with_bot() {
        let proj = parse(RING).unwrap();
        let mut p = Play::at(&proj, Loc { map: "box".into(), x: 1, y: 0 });
        p.start_event("gara", None);
        p.run();
        assert_eq!(race(&mut p).entrants[0], 1, "pilota = 2 → kart Blu");
        assert!(autodrive(&mut p));
        assert!(p.var("posizione") <= 3, "il bot sale sul podio: {}\n{}", p.var("posizione"), p.describe());
        assert!(p.var("punti") >= 20);
        assert!(p.switch("podio"));
    }

    /// La mappa modello `pista` (con la sua voce track) si corre fino in fondo.
    #[test]
    fn pista_template() {
        let mut proj = parse(RING).unwrap();
        crate::format::merge(&mut proj, &crate::presets::map_template("pista", "circuito").unwrap()).unwrap();
        let mut r = Race::new(&proj, "circuito", 0, 2, 3).unwrap();
        r.auto = true;
        for _ in 0..60 * 60 * 6 {
            if matches!(r.phase, Phase::Results | Phase::Standings) {
                r.next = true;
            }
            r.tick();
            if r.phase == Phase::Done {
                break;
            }
        }
        assert_eq!(r.phase, Phase::Done, "{}", r.describe(&proj));
    }

    #[test]
    fn items_and_surfaces() {
        let proj = parse(RING).unwrap();
        let mut r = Race::new(&proj, "anello", 0, 2, 7).unwrap();
        assert_eq!(r.boxes.len(), 1);
        assert_eq!(r.surf_at(18.5, 4.5), S_BOOST);
        assert_eq!(r.surf_at(11.5, 7.5), S_FALL);
        assert_eq!(r.surf_at(0.5, 0.5), S_WALL);
        assert_eq!(r.surf_at(-3.0, 4.0), S_WALL);
        r.phase = Phase::Run;
        // Razzo contro il kart davanti: lo fa girare; lo scudo para il colpo successivo.
        let (x, y) = (r.cars[0].x, r.cars[0].y);
        for k in 2..4 {
            r.cars[k].x = 20.5;
            r.cars[k].y = 12.0 - k as f32;
        }
        r.cars[1].x = x;
        r.cars[1].y = y - 3.0;
        r.cars[1].ang = 0.0;
        r.cars[0].ang = 0.0;
        r.rank();
        r.cars[0].item = Some(Power::Razzo);
        r.fire_edge = true;
        r.exact = true;
        for _ in 0..40 {
            r.tick();
            if r.cars[1].spin > 0 {
                break;
            }
        }
        assert!(r.cars[1].spin > 0, "razzo a segno");
        r.cars[2].shield = 100;
        r.hit(2, true);
        assert_eq!((r.cars[2].spin, r.cars[2].shield), (0, 0));
        // Caduta in acqua e ritorno in pista.
        r.cars[3].x = 11.5;
        r.cars[3].y = 7.5;
        for _ in 0..70 {
            r.tick();
        }
        let c = r.cars[3];
        assert!(r.surf_at(c.x, c.y) != S_FALL, "{c:?}");
    }
}
