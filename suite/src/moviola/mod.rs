//! Moviola: montaggio video alla maniera di iMovie, senza interfaccia (la disegna desk).
//!
//! Il progetto è una **trama principale** (clip una dopo l'altra, magnetica: niente buchi)
//! più gli elementi **collegati** a una clip, che la seguono quando si sposta o si accorcia:
//! video sovrapposti (stacco, immagine nell'immagine, schermo diviso, fianco a fianco,
//! schermo verde/blu), titoli animati ed effetti sonori. Sotto tutto, la musica di sottofondo.
//! Un progetto «Trailer» nasce da un modello (`trailer`) con le inquadrature da riempire.
//!
//! Sorgenti: un nome di file (cercato dal `render::Media` di chi disegna), oppure generate:
//! `gen:<nome>` (clip e sfondi), `shot:<tipo>` (segnaposto del trailer), `sfx:<nome>` ed
//! `music:<nome>` (suoni). Testo `.moviola`: righe a tabulazioni, vedi `to_text`.
pub mod export;
mod font;
pub mod gen;
pub mod grade;
pub mod mixer;
pub mod pro;
pub mod render;
mod tools;
pub mod trailer;

pub use tools::tools;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Nomi (per il file e gli agenti) ed etichette (per la finestra).
pub const TRANSITIONS: [(&str, &str); 8] = [
    ("none", "Nessuna"),
    ("dissolve", "Dissolvenza incrociata"),
    ("black", "Dissolvenza al nero"),
    ("white", "Dissolvenza al bianco"),
    ("slide", "Scorrimento"),
    ("wipe", "Tendina"),
    ("cube", "Cubo"),
    ("zoom", "Zoom"),
];
pub const MODES: [(&str, &str); 6] =
    [("cutaway", "Stacco"), ("pip", "Immagine nell'immagine"), ("split", "Schermo diviso"), ("side", "Fianco a fianco"), ("green", "Schermo verde"), ("blue", "Schermo blu")];
pub const STYLES: [(&str, &str); 10] = [
    ("center", "Centrato"),
    ("lower", "Terzo inferiore"),
    ("opening", "Apertura"),
    ("reveal", "Rivelazione"),
    ("typewriter", "Macchina da scrivere"),
    ("curtain", "Sipario"),
    ("drift", "Deriva"),
    ("zoom", "Zoom"),
    ("boxed", "Riquadro"),
    ("credits", "Titoli di coda"),
];
pub const FILTERS: [(&str, &str); 14] = [
    ("none", "Nessuno"),
    ("mono", "Bianco e nero"),
    ("noir", "Noir"),
    ("sepia", "Seppia"),
    ("vintage", "Vintage"),
    ("fade", "Sbiadito"),
    ("chrome", "Cromo"),
    ("vivid", "Vivido"),
    ("portra", "Pellicola"),
    ("warm", "Caldo"),
    ("cool", "Freddo"),
    ("dreamy", "Sogno"),
    ("blockbuster", "Blockbuster"),
    ("silent", "Film muto"),
];
pub const SOUNDS: [(&str, &str); 4] = [("audio", "Audio staccato"), ("music", "Musica"), ("sfx", "Effetto sonoro"), ("voice", "Voce fuori campo")];
/// Velocità proposte (percento; 0 = fermo immagine).
pub const SPEEDS: [u16; 7] = [10, 25, 50, 100, 200, 400, 800];

/// Colore: correzioni in centesimi (-100..=100), bilanciamento automatico, filtro.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    pub exp: i16,
    pub con: i16,
    pub sat: i16,
    pub temp: i16,
    pub tint: i16,
    pub auto: bool,
    pub filter: u8,
}

/// Rettangolo in millesimi della sorgente: x, y, larghezza, altezza.
pub type Frame4 = [u16; 4];
pub const FULL: Frame4 = [0, 0, 1000, 1000];

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Identità stabile: gli elementi collegati la usano come ancora.
    pub id: u32,
    pub src: String,
    /// Intervallo usato della sorgente, in ms.
    pub from: u32,
    pub to: u32,
    /// Velocità in percento (100 normale); 0 = fermo immagine sul primo fotogramma.
    pub speed: u16,
    pub rev: bool,
    /// Volume in percento, dissolvenze audio in ms, audio staccato o muto.
    pub vol: u16,
    pub fin: u16,
    pub fout: u16,
    pub mute: bool,
    /// Stabilizzazione (segnaposto: si ricorda, ma non cambia l'immagine).
    pub stab: bool,
    pub look: Look,
    /// Ken Burns: inquadratura iniziale e finale (uguali = ritaglio fisso).
    pub kb: Option<[Frame4; 2]>,
    /// Transizione dalla clip precedente: tipo e durata.
    pub tr: u8,
    pub trms: u16,
    /// Inquadratura del trailer (1 + indice in `trailer::SHOTS`), 0 se non è un trailer.
    pub shot: u8,
    /// Rampa di velocità: velocità alla fine (percento), 0 = costante.
    pub ramp: u16,
    /// Fotogrammi chiave (opacità, posizione, scala, rotazione, volume).
    pub keys: Vec<pro::Keyf>,
    /// Nodi di correzione colore, in serie (pagina Colore).
    pub grade: Vec<grade::Node>,
    /// Taglio J e L: l'audio comincia `ain` ms prima del video e finisce `aout` ms dopo.
    pub ain: u16,
    pub aout: u16,
    /// Multicamera: 1 + indice in `Project::multicams` (0 = no) e angolo in uso.
    pub mc: u8,
    pub angle: u8,
}

impl Clip {
    pub fn new(src: &str, from: u32, to: u32) -> Clip {
        Clip {
            id: 0,
            src: src.into(),
            from,
            to: to.max(from + 1),
            speed: 100,
            rev: false,
            vol: 100,
            fin: 0,
            fout: 0,
            mute: false,
            stab: false,
            look: Look::default(),
            kb: None,
            tr: 0,
            trms: 1000,
            shot: 0,
            ramp: 0,
            keys: Vec::new(),
            grade: Vec::new(),
            ain: 0,
            aout: 0,
            mc: 0,
            angle: 0,
        }
    }
    /// Durata sulla linea del tempo (con la rampa: la velocità media).
    pub fn dur(&self) -> u32 {
        let len = self.to - self.from;
        match (self.speed, self.ramp) {
            (0, _) => len,
            (a, 0) => (len as u64 * 100 / a as u64).max(1) as u32,
            (a, b) => (len as u64 * 200 / (a as u64 + b as u64)).max(1) as u32,
        }
    }
    /// Ms di sorgente percorsi dopo `local` ms sulla linea del tempo.
    pub fn adv(&self, local: u32) -> u32 {
        match (self.speed, self.ramp) {
            (0, _) => 0,
            (a, 0) => (local as u64 * a as u64 / 100) as u32,
            (a, b) => {
                let (a, b, t, n) = (a as f64, b as f64, local as f64, self.dur().max(1) as f64);
                ((a * t + (b - a) * t * t / (2.0 * n)) / 100.0) as u32
            }
        }
    }
    /// Velocità (percento) a `local` ms: costante, o lungo la rampa.
    pub fn speed_at(&self, local: u32) -> u16 {
        match self.ramp {
            0 => self.speed,
            b => (self.speed as i64 + (b as i64 - self.speed as i64) * local as i64 / self.dur().max(1) as i64) as u16,
        }
    }
    /// Istante della sorgente a `local` ms dall'inizio della clip.
    pub fn src_ms(&self, local: u32) -> u32 {
        if self.speed == 0 {
            return self.from;
        }
        let d = self.adv(local).min(self.to - self.from - 1);
        if self.rev {
            self.to - 1 - d
        } else {
            self.from + d
        }
    }
    pub fn is_photo(&self) -> bool {
        self.kb.is_some()
    }
}

/// Elemento collegato a una clip della trama (`anchor` = id; 0 = inizio del progetto),
/// `off` ms dopo il suo inizio.
#[derive(Debug, Clone, PartialEq)]
pub struct Over {
    pub anchor: u32,
    pub off: u32,
    pub src: String,
    pub from: u32,
    pub to: u32,
    pub mode: u8,
    pub vol: u16,
    /// Immagine nell'immagine: x, y, larghezza in millesimi del quadro.
    pub pip: [u16; 3],
    /// Corsia (traccia V2 + `lane`) e fotogrammi chiave.
    pub lane: u8,
    pub keys: Vec<pro::Keyf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    pub anchor: u32,
    pub off: u32,
    pub len: u32,
    pub style: u8,
    pub text: String,
    pub sub: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub anchor: u32,
    pub off: u32,
    pub src: String,
    pub from: u32,
    pub to: u32,
    pub vol: u16,
    pub fin: u16,
    pub fout: u16,
    /// Abbassa tutto il resto mentre suona.
    pub duck: bool,
    pub kind: u8,
    /// Corsia (traccia A2 + `lane`).
    pub lane: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trailer {
    pub template: u8,
    /// Schema del trailer: uno per `trailer::FIELDS`.
    pub fields: Vec<String>,
}

/// Annulla/ripeti: istantanee testuali, fuori dal confronto tra progetti.
#[derive(Debug, Clone, Default)]
pub struct Hist {
    undo: Vec<String>,
    redo: Vec<String>,
}
impl PartialEq for Hist {
    fn eq(&self, _: &Hist) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub name: String,
    pub trailer: Option<Trailer>,
    pub clips: Vec<Clip>,
    pub overs: Vec<Over>,
    pub titles: Vec<Title>,
    pub sounds: Vec<Sound>,
    /// Musica di sottofondo (ripetuta sotto tutto il filmato) e il suo volume.
    pub music: String,
    pub music_vol: u16,
    /// Livello (percento) degli altri suoni mentre ne suona uno con `duck`.
    pub duck: u16,
    next: u32,
    pub hist: Hist,
    /// Pro: marcatori, catalogo dei media, raccoglitori, stato delle tracce (nome, bit),
    /// multicamera (nome, angoli), sequenze annidate, mixer.
    pub markers: Vec<pro::Marker>,
    pub assets: Vec<pro::Asset>,
    pub bins: Vec<String>,
    pub tracks: Vec<(String, u8)>,
    pub multicams: Vec<(String, Vec<String>)>,
    pub seqs: Vec<(String, Project)>,
    pub mixer: mixer::Mixer,
}

impl Default for Project {
    fn default() -> Project {
        Project {
            name: String::new(),
            trailer: None,
            clips: Vec::new(),
            overs: Vec::new(),
            titles: Vec::new(),
            sounds: Vec::new(),
            music: String::new(),
            music_vol: 60,
            duck: 25,
            next: 1,
            hist: Hist::default(),
            markers: Vec::new(),
            assets: Vec::new(),
            bins: Vec::new(),
            tracks: Vec::new(),
            multicams: Vec::new(),
            seqs: Vec::new(),
            mixer: mixer::Mixer::default(),
        }
    }
}

/// Indice di un nome (o di un'etichetta, o di un numero) in un elenco.
pub fn pick(list: &[(&str, &str)], v: &str) -> Result<u8, String> {
    list.iter()
        .position(|(k, l)| k.eq_ignore_ascii_case(v) || l.eq_ignore_ascii_case(v))
        .or_else(|| v.parse::<usize>().ok().filter(|&i| i < list.len()))
        .map(|i| i as u8)
        .ok_or_else(|| format!("valore sconosciuto / unknown value: {v}"))
}

fn num(k: &str, v: &str) -> Result<i64, String> {
    v.trim().parse().map_err(|_| format!("{k}: numero atteso / number expected: {v}"))
}
fn u16v(k: &str, v: &str, max: i64) -> Result<u16, String> {
    Ok(num(k, v)?.clamp(0, max) as u16)
}
fn i16v(k: &str, v: &str) -> Result<i16, String> {
    Ok(num(k, v)?.clamp(-100, 100) as i16)
}
fn flag(v: &str) -> bool {
    !matches!(v, "0" | "false" | "no" | "off")
}
fn frames(v: &str) -> Result<[Frame4; 2], String> {
    let n: Vec<u16> = v.split(',').map(|x| x.trim().parse::<u16>().map(|x| x.min(1000))).collect::<Result<_, _>>().map_err(|_| format!("kb: 8 numeri / 8 numbers: {v}"))?;
    match n[..] {
        [a, b, c, d, e, f, g, h] => Ok([[a, b, c.max(20), d.max(20)], [e, f, g.max(20), h.max(20)]]),
        [a, b, c, d] => Ok([[a, b, c.max(20), d.max(20)]; 2]),
        _ => Err(format!("kb: 4 o 8 numeri / 4 or 8 numbers: {v}")),
    }
}
/// Aggiunge `\tk=v` se il valore non è quello predefinito.
fn kv(o: &mut String, k: &str, v: impl core::fmt::Display, default: bool) {
    if !default {
        *o += &format!("\t{k}={v}");
    }
}

impl Look {
    pub fn set(&mut self, k: &str, v: &str) -> Result<bool, String> {
        match k {
            "exp" | "exposure" => self.exp = i16v(k, v)?,
            "con" | "contrast" => self.con = i16v(k, v)?,
            "sat" | "saturation" => self.sat = i16v(k, v)?,
            "temp" | "temperature" => self.temp = i16v(k, v)?,
            "tint" => self.tint = i16v(k, v)?,
            "auto" => self.auto = flag(v),
            "filter" => self.filter = pick(&FILTERS, v)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn attrs(&self, o: &mut String) {
        for (k, v) in [("exp", self.exp), ("con", self.con), ("sat", self.sat), ("temp", self.temp), ("tint", self.tint)] {
            kv(o, k, v, v == 0);
        }
        kv(o, "auto", 1, !self.auto);
        kv(o, "filter", FILTERS[self.filter as usize].0, self.filter == 0);
    }
    pub fn is_neutral(&self) -> bool {
        *self == Look::default()
    }
}

impl Clip {
    /// Cambia una proprietà per nome (le stesse chiavi del file `.moviola`).
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "from" => self.from = num(k, v)?.clamp(0, self.to as i64 - 1) as u32,
            "to" => self.to = num(k, v)?.max(self.from as i64 + 1).min(u32::MAX as i64) as u32,
            "speed" => self.speed = u16v(k, v, 2000)?,
            "freeze" => self.speed = if flag(v) { 0 } else { 100 },
            "rev" | "reverse" => self.rev = flag(v),
            "vol" | "volume" => self.vol = u16v(k, v, 400)?,
            "fin" | "fade_in" => self.fin = u16v(k, v, 10_000)?,
            "fout" | "fade_out" => self.fout = u16v(k, v, 10_000)?,
            "mute" => self.mute = flag(v),
            "stab" | "stabilize" => self.stab = flag(v),
            "kb" | "ken_burns" => self.kb = if v == "none" { None } else { Some(frames(v)?) },
            "tr" | "transition" => self.tr = pick(&TRANSITIONS, v)?,
            "trms" | "transition_ms" => self.trms = u16v(k, v, 4000)?.max(100),
            "shot" => self.shot = u16v(k, v, trailer::SHOTS.len() as i64)? as u8,
            "ramp" => self.ramp = u16v(k, v, 2000)?,
            "keys" => self.keys = pro::parse_keys(v)?,
            "node" => self.grade.push(grade::Node::parse(v)?),
            "grade" if v == "none" => self.grade.clear(),
            "ain" => self.ain = u16v(k, v, 10_000)?,
            "aout" => self.aout = u16v(k, v, 10_000)?,
            "mc" => self.mc = u16v(k, v, 255)? as u8,
            "angle" => self.angle = u16v(k, v, 255)? as u8,
            _ if self.look.set(k, v)? => {}
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }
    fn line(&self) -> String {
        let mut o = format!("clip\t{}\t{}\t{}", self.src, self.from, self.to);
        kv(&mut o, "speed", self.speed, self.speed == 100);
        kv(&mut o, "rev", 1, !self.rev);
        kv(&mut o, "vol", self.vol, self.vol == 100);
        kv(&mut o, "fin", self.fin, self.fin == 0);
        kv(&mut o, "fout", self.fout, self.fout == 0);
        kv(&mut o, "mute", 1, !self.mute);
        kv(&mut o, "stab", 1, !self.stab);
        self.look.attrs(&mut o);
        if let Some([a, b]) = self.kb {
            o += &format!("\tkb={},{},{},{},{},{},{},{}", a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]);
        }
        kv(&mut o, "tr", TRANSITIONS[self.tr as usize].0, self.tr == 0);
        kv(&mut o, "trms", self.trms, self.trms == 1000);
        kv(&mut o, "shot", self.shot, self.shot == 0);
        kv(&mut o, "ramp", self.ramp, self.ramp == 0);
        kv(&mut o, "ain", self.ain, self.ain == 0);
        kv(&mut o, "aout", self.aout, self.aout == 0);
        kv(&mut o, "mc", self.mc, self.mc == 0);
        kv(&mut o, "angle", self.angle, self.angle == 0);
        kv(&mut o, "keys", pro::keys_text(&self.keys), self.keys.is_empty());
        for n in &self.grade {
            o += &format!("\tnode={}", n.text());
        }
        o
    }
}

impl Over {
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "off" | "at" => self.off = num(k, v)?.max(0) as u32,
            "from" => self.from = num(k, v)?.clamp(0, self.to as i64 - 1) as u32,
            "to" => self.to = num(k, v)?.max(self.from as i64 + 1) as u32,
            "mode" => self.mode = pick(&MODES, v)?,
            "vol" | "volume" => self.vol = u16v(k, v, 400)?,
            "pip" => {
                let n: Vec<u16> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                let [x, y, w] = n[..] else {
                    return Err(format!("pip: x,y,w ({v})"));
                };
                self.pip = [x.min(1000), y.min(1000), w.clamp(100, 1000)];
            }
            "lane" => self.lane = u16v(k, v, 8)? as u8,
            "keys" => self.keys = pro::parse_keys(v)?,
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }
    pub fn dur(&self) -> u32 {
        self.to - self.from
    }
}

impl Title {
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "off" | "at" => self.off = num(k, v)?.max(0) as u32,
            "len" => self.len = num(k, v)?.clamp(300, 60_000) as u32,
            "style" => self.style = pick(&STYLES, v)?,
            "text" => self.text = crate::mcp::field(v, "")?.into(),
            "sub" => self.sub = crate::mcp::field(v, "")?.into(),
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }
}

impl Sound {
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "off" | "at" => self.off = num(k, v)?.max(0) as u32,
            "from" => self.from = num(k, v)?.clamp(0, self.to as i64 - 1) as u32,
            "to" => self.to = num(k, v)?.max(self.from as i64 + 1) as u32,
            "vol" | "volume" => self.vol = u16v(k, v, 400)?,
            "fin" | "fade_in" => self.fin = u16v(k, v, 10_000)?,
            "fout" | "fade_out" => self.fout = u16v(k, v, 10_000)?,
            "duck" => self.duck = flag(v),
            "kind" => self.kind = pick(&SOUNDS, v)?,
            "lane" => self.lane = u16v(k, v, 8)? as u8,
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }
    pub fn dur(&self) -> u32 {
        self.to - self.from
    }
}

/// Coppie `k=v` dopo i campi fissi di una riga.
fn attrs<'a>(f: &'a [&'a str]) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    f.iter().map(|a| a.split_once('=').unwrap_or((a, "1")))
}

impl Project {
    pub fn new(name: &str) -> Project {
        Project { name: name.into(), ..Default::default() }
    }

    /// Inizio di ogni clip della trama, più la fine del filmato.
    pub fn starts(&self) -> Vec<u32> {
        let mut v = Vec::with_capacity(self.clips.len() + 1);
        let mut t = 0;
        v.push(0);
        for c in &self.clips {
            t += c.dur();
            v.push(t);
        }
        v
    }
    pub fn ms(&self) -> u32 {
        self.clips.iter().map(Clip::dur).sum()
    }
    pub fn index(&self, id: u32) -> Option<usize> {
        self.clips.iter().position(|c| c.id == id)
    }
    /// Clip della trama sotto `t` e ms dal suo inizio.
    pub fn at(&self, t: u32) -> Option<(usize, u32)> {
        let mut a = 0;
        for (i, c) in self.clips.iter().enumerate() {
            if t < a + c.dur() {
                return Some((i, t - a));
            }
            a += c.dur();
        }
        None
    }
    /// Istante assoluto di un elemento collegato.
    pub fn abs(&self, anchor: u32, off: u32) -> u32 {
        let s = self.starts();
        self.index(anchor).map_or(0, |i| s[i]) + off
    }
    /// Ancora per un elemento che comincia a `t`: la clip sotto `t` e lo scarto.
    pub fn anchor(&self, t: u32) -> (u32, u32) {
        match self.at(t) {
            Some((i, l)) => (self.clips[i].id, l),
            None => (0, t),
        }
    }
    /// Testo del trailer con i campi dello schema al posto di `{titolo}`, `{studio}`...
    pub fn fill(&self, s: &str) -> String {
        let Some(tr) = &self.trailer else {
            return s.into();
        };
        let mut o = String::from(s);
        for (i, (k, _)) in trailer::FIELDS.iter().enumerate() {
            let pat = format!("{{{k}}}");
            if o.contains(&pat) {
                o = o.replace(&pat, tr.fields.get(i).map_or("", |s| s.as_str()));
            }
        }
        o
    }

    // ------------------------------------------------------------ modifiche

    /// Istantanea per annulla: da chiamare prima di ogni modifica.
    pub fn snap(&mut self) {
        let t = self.to_text();
        if self.hist.undo.last() != Some(&t) {
            self.hist.undo.push(t);
        }
        if self.hist.undo.len() > 200 {
            self.hist.undo.remove(0);
        }
        self.hist.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.hist.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.hist.redo.is_empty()
    }
    /// Annulla (`back`) o ripete; falso se non c'è niente.
    pub fn undo(&mut self, back: bool) -> bool {
        let s = if back { self.hist.undo.pop() } else { self.hist.redo.pop() };
        let Some(s) = s.and_then(|s| Project::from_text(&s).ok()) else {
            return false;
        };
        let mut h = core::mem::take(&mut self.hist);
        (if back { &mut h.redo } else { &mut h.undo }).push(self.to_text());
        *self = Project { hist: h, ..s };
        true
    }

    /// Mette una clip nella trama alla posizione `at` (in fondo se oltre); ritorna l'indice.
    pub fn insert(&mut self, at: usize, mut c: Clip) -> usize {
        c.id = self.next;
        self.next += 1;
        let at = at.min(self.clips.len());
        self.clips.insert(at, c);
        at
    }
    pub fn push(&mut self, c: Clip) -> usize {
        self.insert(usize::MAX, c)
    }
    /// Toglie una clip della trama con tutto ciò che vi è collegato.
    pub fn remove(&mut self, i: usize) -> Clip {
        let c = self.clips.remove(i);
        self.overs.retain(|o| o.anchor != c.id);
        self.titles.retain(|o| o.anchor != c.id);
        self.sounds.retain(|o| o.anchor != c.id);
        c
    }
    pub fn move_clip(&mut self, i: usize, to: usize) {
        let c = self.clips.remove(i);
        self.clips.insert(to.min(self.clips.len()), c);
    }
    /// Divide la clip sotto `t`; gli elementi collegati dopo il taglio passano alla seconda metà.
    pub fn split(&mut self, t: u32) -> Result<usize, String> {
        let (i, local) = self.at(t).ok_or("niente da dividere qui / nothing to split")?;
        let c = &self.clips[i];
        if local < 100 || c.dur() - local < 100 {
            return Err("troppo vicino al bordo / too close to an edge".into());
        }
        let mut b = c.clone();
        let d = c.adv(local);
        let cut = if c.rev { c.to - d } else { c.from + d };
        let (old, mut a) = (c.id, c.clone());
        if c.ramp > 0 {
            // la rampa continua: la prima metà finisce alla velocità del taglio, la seconda parte da lì
            let v = c.speed_at(local).max(1);
            (a.ramp, b.speed) = (v, v);
        }
        (a.keys, b.keys) = pro::split_keys(&c.keys, local);
        (a.aout, b.ain) = (0, 0);
        match (c.speed, c.rev) {
            (0, _) => (a.to, b.to) = (a.from + local, b.from + (c.dur() - local)),
            (_, false) => (a.to, b.from) = (cut, cut),
            (_, true) => (a.from, b.to) = (cut, cut),
        }
        if let Some([s, e]) = c.kb {
            // il Ken Burns continua dove si è fermato
            let mid = lerp4(s, e, local, c.dur());
            (a.kb, b.kb) = (Some([s, mid]), Some([mid, e]));
        }
        (a.fout, b.fin, b.tr) = (0, 0, 0);
        self.clips[i] = a;
        let j = self.insert(i + 1, b);
        let new = self.clips[j].id;
        for (an, off) in self
            .overs
            .iter_mut()
            .map(|o| (&mut o.anchor, &mut o.off))
            .chain(self.titles.iter_mut().map(|o| (&mut o.anchor, &mut o.off)))
            .chain(self.sounds.iter_mut().map(|o| (&mut o.anchor, &mut o.off)))
        {
            if *an == old && *off >= local {
                (*an, *off) = (new, *off - local);
            }
        }
        Ok(j)
    }
    /// Stacca l'audio di una clip: diventa un suono collegato, la clip resta muta.
    pub fn detach(&mut self, i: usize) -> Result<usize, String> {
        let c = &self.clips[i];
        if c.mute || c.is_photo() || c.speed != 100 || c.rev {
            return Err("niente audio da staccare / no audio to detach".into());
        }
        let s = Sound { anchor: c.id, off: 0, src: c.src.clone(), from: c.from, to: c.to, vol: c.vol, fin: c.fin, fout: c.fout, duck: false, kind: 0, lane: 0 };
        self.clips[i].mute = true;
        self.sounds.push(s);
        Ok(self.sounds.len() - 1)
    }
    pub fn connect(&mut self, t: u32, src: &str, from: u32, to: u32, mode: u8) -> usize {
        let (anchor, off) = self.anchor(t);
        self.overs.push(Over { anchor, off, src: src.into(), from, to: to.max(from + 1), mode, vol: if mode == 0 { 100 } else { 0 }, pip: [620, 60, 340], lane: 0, keys: Vec::new() });
        self.overs.len() - 1
    }
    pub fn title(&mut self, t: u32, len: u32, style: u8, text: &str, sub: &str) -> usize {
        let (anchor, off) = self.anchor(t);
        self.titles.push(Title { anchor, off, len: len.max(300), style, text: text.into(), sub: sub.into() });
        self.titles.len() - 1
    }
    pub fn sound(&mut self, t: u32, src: &str, from: u32, to: u32, kind: u8) -> usize {
        let (anchor, off) = self.anchor(t);
        self.sounds.push(Sound { anchor, off, src: src.into(), from, to: to.max(from + 1), vol: 100, fin: 0, fout: 0, duck: kind == 3, kind, lane: 0 });
        self.sounds.len() - 1
    }
    /// Proprietà del progetto (stesse chiavi del file).
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "name" => self.name = crate::mcp::field(v, "")?.into(),
            "music" => self.music = if v == "none" { String::new() } else { crate::mcp::field(v, "")?.into() },
            "music_vol" => self.music_vol = u16v(k, v, 200)?,
            "duck" => self.duck = u16v(k, v, 100)?,
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }

    // ------------------------------------------------------------ testo

    /// `moviola 3`, poi una riga per elemento (le righe Pro in fondo, vedi `pro`); le ancore sono il numero della clip (da 1).
    pub fn to_text(&self) -> String {
        let mut o = String::from("moviola 3\n");
        if !self.name.is_empty() {
            o += &format!("name\t{}\n", self.name);
        }
        if let Some(t) = &self.trailer {
            o += &format!("trailer\t{}", trailer::TEMPLATES[t.template as usize].key);
            for f in &t.fields {
                o += &format!("\t{f}");
            }
            o += "\n";
        }
        if !self.music.is_empty() {
            o += &format!("music\t{}\t{}\n", self.music, self.music_vol);
        }
        if self.duck != 25 {
            o += &format!("duck\t{}\n", self.duck);
        }
        for c in &self.clips {
            o += &c.line();
            o += "\n";
        }
        let anc = |a: u32| self.index(a).map_or(0, |i| i + 1);
        for v in &self.overs {
            o += &format!("over\t{}\t{}\t{}\t{}\t{}\tmode={}", anc(v.anchor), v.off, v.src, v.from, v.to, MODES[v.mode as usize].0);
            kv(&mut o, "vol", v.vol, false);
            kv(&mut o, "pip", format!("{},{},{}", v.pip[0], v.pip[1], v.pip[2]), v.mode != 1);
            kv(&mut o, "lane", v.lane, v.lane == 0);
            kv(&mut o, "keys", pro::keys_text(&v.keys), v.keys.is_empty());
            o += "\n";
        }
        for t in &self.titles {
            o += &format!("title\t{}\t{}\t{}\t{}\ttext={}", anc(t.anchor), t.off, t.len, STYLES[t.style as usize].0, t.text);
            kv(&mut o, "sub", &t.sub, t.sub.is_empty());
            o += "\n";
        }
        for s in &self.sounds {
            o += &format!("sound\t{}\t{}\t{}\t{}\t{}\tkind={}", anc(s.anchor), s.off, s.src, s.from, s.to, SOUNDS[s.kind as usize].0);
            kv(&mut o, "vol", s.vol, s.vol == 100);
            kv(&mut o, "fin", s.fin, s.fin == 0);
            kv(&mut o, "fout", s.fout, s.fout == 0);
            kv(&mut o, "duck", 1, !s.duck);
            kv(&mut o, "lane", s.lane, s.lane == 0);
            o += "\n";
        }
        self.pro_text(&mut o);
        o
    }

    /// Legge anche il formato vecchio: `file⇥inizio⇥fine` per riga.
    pub fn from_text(s: &str) -> Result<Project, String> {
        let mut p = Project::default();
        let lines: Vec<&str> = s.lines().collect();
        let mut li = 0;
        while li < lines.len() {
            let l = lines[li];
            li += 1;
            if l.trim().is_empty() || l.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = l.split('\t').collect();
            let bad = || format!("riga rotta / bad line: {l}");
            let n = |i: usize| f.get(i).and_then(|x| x.parse::<u32>().ok()).ok_or_else(bad);
            let id = |i: usize| -> Result<u32, String> {
                Ok(match n(i)? as usize {
                    0 => 0,
                    k => p.clips.get(k - 1).ok_or_else(bad)?.id,
                })
            };
            match f[0] {
                _ if l.starts_with("moviola ") => {}
                "name" => p.name = f.get(1).unwrap_or(&"").to_string(),
                "trailer" => p.trailer = Some(Trailer { template: trailer::find(f.get(1).ok_or_else(bad)?).ok_or_else(bad)?, fields: f[2..].iter().map(|s| s.to_string()).collect() }),
                "music" => (p.music, p.music_vol) = (f.get(1).ok_or_else(bad)?.to_string(), n(2).unwrap_or(60).min(200) as u16),
                "duck" => p.duck = n(1)?.min(100) as u16,
                "clip" => {
                    let mut c = Clip::new(f.get(1).ok_or_else(bad)?, n(2)?, n(3)?);
                    for (k, v) in attrs(&f[4..]) {
                        c.set(k, v)?;
                    }
                    p.push(c);
                }
                "over" => {
                    let mut v = Over { anchor: id(1)?, off: n(2)?, src: f.get(3).ok_or_else(bad)?.to_string(), from: n(4)?, to: n(5)?.max(n(4)? + 1), mode: 0, vol: 100, pip: [620, 60, 340], lane: 0, keys: Vec::new() };
                    for (k, x) in attrs(&f[6..]) {
                        v.set(k, x)?;
                    }
                    p.overs.push(v);
                }
                "title" => {
                    let mut t = Title { anchor: id(1)?, off: n(2)?, len: n(3)?.max(300), style: pick(&STYLES, f.get(4).ok_or_else(bad)?)?, text: String::new(), sub: String::new() };
                    for (k, x) in attrs(&f[5..]) {
                        t.set(k, x)?;
                    }
                    p.titles.push(t);
                }
                "sound" => {
                    let mut v =
                        Sound { anchor: id(1)?, off: n(2)?, src: f.get(3).ok_or_else(bad)?.to_string(), from: n(4)?, to: n(5)?.max(n(4)? + 1), vol: 100, fin: 0, fout: 0, duck: false, kind: 0, lane: 0 };
                    for (k, x) in attrs(&f[6..]) {
                        v.set(k, x)?;
                    }
                    p.sounds.push(v);
                }
                "seq" => {
                    let k = n(2)? as usize;
                    let body = lines.get(li..li + k).ok_or_else(bad)?.join("\n");
                    li += k;
                    p.seqs.push((f[1].to_string(), Project::from_text(&body)?));
                }
                _ if p.pro_line(&f)? => {}
                // formato 1: file, inizio, fine
                _ if f.len() == 3 => _ = p.push(Clip::new(f[0], n(1)?, n(2)?)),
                _ => return Err(bad()),
            }
        }
        Ok(p)
    }
}

/// Interpola due inquadrature (Ken Burns) a `t` su `n`.
pub fn lerp4(a: Frame4, b: Frame4, t: u32, n: u32) -> Frame4 {
    let n = n.max(1) as i64;
    let t = (t as i64).min(n);
    core::array::from_fn(|i| (a[i] as i64 + (b[i] as i64 - a[i] as i64) * t / n) as u16)
}

/// `m:ss` di una durata in ms.
pub fn mmss(ms: u32) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Project {
        let mut p = Project::new("Prova");
        p.push(Clip::new("a.mp4", 0, 3000));
        p.push(Clip::new("b.mp4", 500, 1500));
        p
    }

    #[test]
    fn text_round_trip() {
        let mut p = demo();
        p.clips[1].set("speed", "50").unwrap();
        p.clips[1].set("filter", "Seppia").unwrap();
        p.clips[1].set("kb", "0,0,1000,1000,100,100,800,800").unwrap();
        p.clips[1].set("tr", "dissolve").unwrap();
        p.title(3100, 2000, 1, "Ciao = mondo", "sotto");
        p.connect(500, "gen:verde", 0, 2000, 4);
        p.sound(0, "sfx:ding", 0, 800, 2);
        p.music = "music:sereno".into();
        p.trailer = Some(Trailer { template: 1, fields: alloc::vec!["Titolo".into(), "Studio".into()] });
        let q = Project::from_text(&p.to_text()).unwrap();
        assert_eq!(q, p, "{}", p.to_text());
        assert_eq!(q.titles[0].anchor, q.clips[1].id);
        assert_eq!(p.ms(), 3000 + 2000);
        // formato vecchio
        let old = Project::from_text("Onde.mp4\t2000\t14000\nx.mp4\t0\t9000\n").unwrap();
        assert_eq!((old.clips.len(), old.ms()), (2, 21000));
        assert!(Project::from_text("clip\ta\t1").is_err());
        assert!(Project::from_text("clip\ta\t0\t10\tboh=1").is_err());
    }

    #[test]
    fn split_keeps_attached_and_speed() {
        let mut p = demo();
        p.title(2500, 400, 0, "dopo", "");
        p.title(100, 400, 0, "prima", "");
        let j = p.split(2000).unwrap();
        assert_eq!((p.clips[0].to, p.clips[j].from, p.ms()), (2000, 2000, 4000));
        assert_eq!(p.abs(p.titles[0].anchor, p.titles[0].off), 2500);
        assert_eq!(p.titles[0].anchor, p.clips[1].id);
        assert_eq!(p.titles[1].anchor, p.clips[0].id);
        // al contrario e al doppio: il taglio cade nel punto giusto della sorgente
        let mut q = Project::default();
        q.push(Clip::new("a", 0, 4000));
        q.clips[0].set("speed", "200").unwrap();
        q.clips[0].set("rev", "1").unwrap();
        assert_eq!(q.ms(), 2000);
        q.split(500).unwrap();
        assert_eq!((q.clips[0].from, q.clips[0].to, q.clips[1].from, q.clips[1].to), (3000, 4000, 0, 3000));
        assert_eq!(q.clips[0].src_ms(0), 3999);
        // togliere una clip toglie i suoi titoli
        p.remove(1);
        assert_eq!(p.titles.len(), 1);
    }

    #[test]
    fn undo_redo_and_detach() {
        let mut p = demo();
        p.snap();
        p.detach(0).unwrap();
        assert!(p.clips[0].mute && p.sounds.len() == 1);
        assert!(p.detach(0).is_err());
        assert!(p.undo(true));
        assert!(!p.clips[0].mute && p.sounds.is_empty());
        assert!(p.undo(false));
        assert!(p.clips[0].mute);
        assert!(!p.undo(false));
    }
}
