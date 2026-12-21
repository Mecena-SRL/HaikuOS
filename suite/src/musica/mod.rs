//! Musica: libreria (brani e video, album, artisti, generi, compositori, playlist e playlist
//! smart), coda «Prossimi» con casuale e ripetizione, opzioni di ascolto (dissolvenza,
//! senza pause, Sound Check, velocità, A-B, timer di spegnimento), sottotitoli SRT.
//! Il suono vero lo fa `engine`; desk disegna, `tools` espone tutto agli agenti.
pub mod engine;
mod tools;

pub use tools::tools;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use prisma::audio::math::Rng;

/// Un brano o un video della libreria. `path` è la chiave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub composer: String,
    pub year: u32,
    pub track: u32,
    /// Disco dell'album (0 = non indicato).
    pub disc: u32,
    pub ms: u32,
    pub video: bool,
    /// Minuti dal 1/1/2026: aggiunto e ultimo ascolto (0 = mai).
    pub added: u32,
    pub last: u32,
    pub plays: u32,
    pub loved: bool,
    /// 0..=5.
    pub stars: u8,
}

impl Song {
    pub fn new(path: &str) -> Song {
        let name = path.rsplit('/').next().unwrap_or(path);
        let title = name.rsplit_once('.').map_or(name, |x| x.0);
        // «03 Titolo» → traccia 3; «2-05 Titolo» → disco 2, traccia 5
        let (disc, track, title) = match title.split_once(' ') {
            Some((n, t)) if n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()) => (0, n.parse().unwrap_or(0), t),
            Some((n, t)) => match n.split_once('-') {
                Some((d, k)) if d.len() <= 2 && k.len() <= 3 && !k.is_empty() && (d.to_string() + k).bytes().all(|b| b.is_ascii_digit()) => (d.parse().unwrap_or(0), k.parse().unwrap_or(0), t),
                _ => (0, 0, title),
            },
            _ => (0, 0, title),
        };
        Song { path: path.into(), title: title.into(), track, disc, ..Default::default() }
    }

    /// Titolo, artista, album, anno, traccia e genere dai tag (ID3, commenti Vorbis), durata
    /// dal contenuto; vale anche per i video (titolo e artista dal contenitore).
    pub fn read(&mut self, b: &[u8]) {
        if let Some(i) = prisma::probe::probe(b) {
            self.ms = i.ms as u32;
            self.video = i.kind == prisma::probe::Kind::Video;
        }
        let t = prisma::audio::tags(b);
        let set = |d: &mut String, s: &str| {
            if !s.trim().is_empty() {
                *d = s.trim().into();
            }
        };
        set(&mut self.title, &t.title);
        set(&mut self.artist, &t.artist);
        set(&mut self.album, &t.album);
        set(&mut self.genre, &t.genre);
        self.year = if t.year > 0 { t.year } else { self.year };
        self.track = if t.track > 0 { t.track } else { self.track };
        self.disc = if t.disc > 0 { t.disc } else { self.disc };
        if self.video || prisma::audio::sniff(b).is_none() {
            // video e M4A: i tag stanno nel contenitore
            if let Ok(d) = prisma::container::demux(b) {
                set(&mut self.title, &d.meta.title);
                set(&mut self.artist, &d.meta.artist);
                set(&mut self.album, &d.meta.album);
                set(&mut self.genre, &d.meta.genre);
            }
        }
    }

    pub fn artist(&self) -> &str {
        match (self.artist.is_empty(), self.video) {
            (false, _) => &self.artist,
            (true, true) => "Video",
            _ => "Artista sconosciuto",
        }
    }
    pub fn album(&self) -> &str {
        match (self.album.is_empty(), self.video) {
            (false, _) => &self.album,
            (true, true) => "Video",
            _ => "Album sconosciuto",
        }
    }
}

/// Condizione di una playlist smart.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Genre(String),
    Artist(String),
    /// Testo in titolo, artista, album o compositore.
    Text(String),
    Loved,
    Video(bool),
    MinPlays(u32),
    MinStars(u8),
    /// Aggiunto / ascoltato negli ultimi N giorni.
    Added(u32),
    Played(u32),
}

impl Rule {
    pub fn parse(s: &str) -> Option<Rule> {
        let n = |v: &str| v.trim().parse().ok();
        Some(match s.trim() {
            "preferiti" | "loved" => Rule::Loved,
            "video" => Rule::Video(true),
            "audio" => Rule::Video(false),
            s => {
                let (k, v) = s.split_once(['=', '>', '<'])?;
                let v = v.trim_start_matches('=');
                match k.trim() {
                    "genere" | "genre" => Rule::Genre(v.trim().into()),
                    "artista" | "artist" => Rule::Artist(v.trim().into()),
                    "testo" | "text" => Rule::Text(v.trim().into()),
                    "ascolti" | "plays" => Rule::MinPlays(n(v)?),
                    "stelle" | "stars" => Rule::MinStars(v.trim().parse().ok()?),
                    "aggiunti" | "added" => Rule::Added(n(v)?),
                    "ascoltati" | "played" => Rule::Played(n(v)?),
                    _ => return None,
                }
            }
        })
    }

    pub fn text(&self) -> String {
        match self {
            Rule::Genre(g) => format!("genere={g}"),
            Rule::Artist(a) => format!("artista={a}"),
            Rule::Text(t) => format!("testo={t}"),
            Rule::Loved => "preferiti".into(),
            Rule::Video(v) => (if *v { "video" } else { "audio" }).into(),
            Rule::MinPlays(n) => format!("ascolti>={n}"),
            Rule::MinStars(n) => format!("stelle>={n}"),
            Rule::Added(d) => format!("aggiunti<={d}"),
            Rule::Played(d) => format!("ascoltati<={d}"),
        }
    }

    fn test(&self, s: &Song, now: u32) -> bool {
        let has = |a: &str, b: &str| lower(a).contains(&lower(b));
        match self {
            Rule::Genre(g) => lower(&s.genre) == lower(g),
            Rule::Artist(a) => lower(&s.artist) == lower(a),
            Rule::Text(t) => [&s.title, &s.artist, &s.album, &s.composer].iter().any(|x| has(x, t)),
            Rule::Loved => s.loved,
            Rule::Video(v) => s.video == *v,
            Rule::MinPlays(n) => s.plays >= *n,
            Rule::MinStars(n) => s.stars >= *n,
            Rule::Added(d) => now.saturating_sub(s.added) <= d * 1440,
            Rule::Played(d) => s.last > 0 && now.saturating_sub(s.last) <= d * 1440,
        }
    }
}

/// Ordine dei risultati di una playlist smart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Title,
    Plays,
    Recent,
    Added,
}

impl Order {
    pub const ALL: [(Order, &'static str); 4] = [(Order::Title, "titolo"), (Order::Plays, "ascolti"), (Order::Recent, "recenti"), (Order::Added, "aggiunti")];
    pub fn name(self) -> &'static str {
        Order::ALL.iter().find(|x| x.0 == self).unwrap().1
    }
    pub fn parse(s: &str) -> Option<Order> {
        Order::ALL.iter().find(|x| x.1 == s).map(|x| x.0)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Smart {
    pub name: String,
    pub rules: Vec<Rule>,
    /// Tutte le regole (vero) o almeno una.
    pub all: bool,
    pub order: Order,
    /// 0 = senza limite.
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Playlist {
    pub name: String,
    pub songs: Vec<String>,
}

/// Gruppo di brani (album, artista, genere, compositore) con i loro indici.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    /// Artista dell'album (o il primo), anno più recente.
    pub artist: String,
    pub year: u32,
    pub songs: Vec<usize>,
}

impl Group {
    pub fn ms(&self, l: &Library) -> u64 {
        self.songs.iter().map(|&i| l.songs[i].ms as u64).sum()
    }
}

pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// «12 brani, 48 minuti» / «1 ora e 5 minuti».
pub fn summary(n: usize, ms: u64) -> String {
    let w = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let m = ms.div_ceil(60_000) as u32;
    let t = if m >= 60 { format!("{} e {}", w(m / 60, "ora", "ore"), w(m % 60, "minuto", "minuti")) } else { w(m, "minuto", "minuti") };
    format!("{}, {t}", w(n as u32, "brano", "brani"))
}

pub fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Library {
    pub songs: Vec<Song>,
    pub playlists: Vec<Playlist>,
    pub smart: Vec<Smart>,
}

impl Library {
    /// Libreria nuova con le playlist smart di serie.
    pub fn new() -> Library {
        let sm = |name: &str, rules: Vec<Rule>, order, limit| Smart { name: name.into(), rules, all: true, order, limit };
        Library {
            songs: Vec::new(),
            playlists: Vec::new(),
            smart: vec![
                sm("Più ascoltati", vec![Rule::MinPlays(1)], Order::Plays, 25),
                sm("Ascoltati di recente", vec![Rule::Played(14)], Order::Recent, 25),
                sm("Preferiti", vec![Rule::Loved], Order::Title, 0),
            ],
        }
    }

    pub fn find(&self, path: &str) -> Option<usize> {
        self.songs.iter().position(|s| s.path == path)
    }

    /// Aggiunge (o aggiorna i metadati di) un brano; tiene ascolti, preferiti e data.
    pub fn upsert(&mut self, s: Song) -> usize {
        match self.find(&s.path) {
            Some(i) => {
                let o = &self.songs[i];
                let s = Song { added: o.added, last: o.last, plays: o.plays, loved: o.loved, stars: o.stars, ..s };
                self.songs[i] = s;
                i
            }
            None => {
                self.songs.push(s);
                self.songs.len() - 1
            }
        }
    }

    /// Toglie i brani i cui percorsi non sono in `keep` (file spariti).
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.songs.retain(|s| keep(&s.path));
        for p in &mut self.playlists {
            p.songs.retain(|s| keep(s));
        }
    }

    pub fn played(&mut self, path: &str, now: u32) {
        if let Some(i) = self.find(path) {
            self.songs[i].plays += 1;
            self.songs[i].last = now.max(1);
        }
    }

    /// Brani (non video) per album, numero di traccia e titolo.
    pub fn music(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.songs.len()).filter(|&i| !self.songs[i].video).collect();
        v.sort_by(|&a, &b| {
            let (a, b) = (&self.songs[a], &self.songs[b]);
            lower(&a.title).cmp(&lower(&b.title)).then(a.path.cmp(&b.path))
        });
        v
    }

    pub fn videos(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.songs.len()).filter(|&i| self.songs[i].video).collect();
        v.sort_by_key(|&i| lower(&self.songs[i].title));
        v
    }

    /// Raggruppa i brani (non video) per chiave; dentro il gruppo per traccia e titolo.
    pub fn group(&self, key: impl Fn(&Song) -> &str) -> Vec<Group> {
        let mut g: Vec<Group> = Vec::new();
        for i in self.music() {
            let s = &self.songs[i];
            let k = key(s);
            if k.is_empty() {
                continue;
            }
            match g.iter_mut().find(|x| x.name == k) {
                Some(x) => {
                    x.songs.push(i);
                    x.year = x.year.max(s.year);
                }
                None => g.push(Group { name: k.into(), artist: s.artist().into(), year: s.year, songs: vec![i] }),
            }
        }
        for x in &mut g {
            x.songs.sort_by_key(|&i| (self.songs[i].disc, self.songs[i].track, lower(&self.songs[i].title)));
        }
        // gli sconosciuti in fondo
        g.sort_by_key(|x| (x.name.ends_with(" sconosciuto"), lower(&x.name)));
        g
    }

    pub fn albums(&self) -> Vec<Group> {
        self.group(|s| s.album())
    }
    pub fn artists(&self) -> Vec<Group> {
        self.group(|s| s.artist())
    }
    pub fn genres(&self) -> Vec<Group> {
        self.group(|s| &s.genre)
    }
    pub fn composers(&self) -> Vec<Group> {
        self.group(|s| &s.composer)
    }

    /// Album in ordine di aggiunta, i più nuovi prima.
    pub fn recent(&self) -> Vec<Group> {
        let mut a = self.albums();
        let at = |g: &Group| g.songs.iter().map(|&i| self.songs[i].added).max().unwrap_or(0);
        a.sort_by_key(|g| core::cmp::Reverse(at(g)));
        a
    }

    pub fn smart_songs(&self, sm: &Smart, now: u32) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.songs.len())
            .filter(|&i| {
                let s = &self.songs[i];
                sm.rules.is_empty() || if sm.all { sm.rules.iter().all(|r| r.test(s, now)) } else { sm.rules.iter().any(|r| r.test(s, now)) }
            })
            .collect();
        let s = &self.songs;
        match sm.order {
            Order::Title => v.sort_by_key(|&i| lower(&s[i].title)),
            Order::Plays => v.sort_by_key(|&i| (core::cmp::Reverse(s[i].plays), core::cmp::Reverse(s[i].last))),
            Order::Recent => v.sort_by_key(|&i| core::cmp::Reverse(s[i].last)),
            Order::Added => v.sort_by_key(|&i| core::cmp::Reverse(s[i].added)),
        }
        if sm.limit > 0 {
            v.truncate(sm.limit);
        }
        v
    }

    pub fn playlist_songs(&self, p: &Playlist) -> Vec<usize> {
        p.songs.iter().filter_map(|x| self.find(x)).collect()
    }

    /// Brani di una playlist (normale o smart) per nome.
    pub fn list(&self, name: &str, now: u32) -> Option<Vec<usize>> {
        let p = self.playlists.iter().find(|p| p.name == name).map(|p| self.playlist_songs(p));
        p.or_else(|| self.smart.iter().find(|p| p.name == name).map(|p| self.smart_songs(p, now)))
    }

    /// Ricerca: brani, album e artisti che contengono tutte le parole.
    pub fn search(&self, q: &str) -> Vec<usize> {
        let words: Vec<String> = lower(q).split_whitespace().map(String::from).collect();
        let mut v: Vec<usize> = (0..self.songs.len())
            .filter(|&i| {
                let s = &self.songs[i];
                let hay = lower(&format!("{} {} {} {} {}", s.title, s.artist, s.album, s.genre, s.composer));
                !words.is_empty() && words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        v.sort_by_key(|&i| lower(&self.songs[i].title));
        v
    }

    pub fn playlist_mut(&mut self, name: &str) -> Option<&mut Playlist> {
        self.playlists.iter_mut().find(|p| p.name == name)
    }

    /// Nome libero: «Playlist», «Playlist 2»...
    pub fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.playlists.iter().any(|p| p.name == n) || self.smart.iter().any(|p| p.name == n);
        (1..).map(|k| if k == 1 { base.to_string() } else { format!("{base} {k}") }).find(|n| !taken(n)).unwrap()
    }

    /// Testo: una riga per brano (campi separati da tabulazioni), poi playlist e smart.
    pub fn to_text(&self) -> String {
        let mut o = String::from("musica 1\n");
        for s in &self.songs {
            o += &format!(
                "S\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                s.path, s.title, s.artist, s.album, s.genre, s.composer, s.year, s.track, s.ms, s.video as u8, s.added, s.last, s.plays, s.loved as u8, s.stars, s.disc
            );
        }
        for p in &self.playlists {
            o += &format!("P\t{}\n", p.name);
            for s in &p.songs {
                o += &format!("+\t{s}\n");
            }
        }
        for p in &self.smart {
            let r: Vec<String> = p.rules.iter().map(Rule::text).collect();
            o += &format!("Q\t{}\t{}\t{}\t{}\t{}\n", p.name, if p.all { "tutte" } else { "una" }, p.order.name(), p.limit, r.join(";"));
        }
        o
    }

    pub fn from_text(t: &str) -> Result<Library, String> {
        let mut l = Library::default();
        let mut lines = t.lines();
        if lines.next().map(str::trim) != Some("musica 1") {
            return Err("non è una libreria di Musica / not a Musica library".into());
        }
        for (n, line) in lines.enumerate() {
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || format!("riga {} non valida / bad line", n + 2);
            let num = |i: usize| f.get(i).and_then(|x| x.parse::<u32>().ok()).ok_or_else(bad);
            match f[0] {
                "S" if f.len() >= 16 => l.songs.push(Song {
                    path: f[1].into(),
                    title: f[2].into(),
                    artist: f[3].into(),
                    album: f[4].into(),
                    genre: f[5].into(),
                    composer: f[6].into(),
                    year: num(7)?,
                    track: num(8)?,
                    ms: num(9)?,
                    video: num(10)? == 1,
                    added: num(11)?,
                    last: num(12)?,
                    plays: num(13)?,
                    loved: num(14)? == 1,
                    stars: num(15)?.min(5) as u8,
                    disc: num(16).unwrap_or(0),
                }),
                "P" if f.len() >= 2 => l.playlists.push(Playlist { name: f[1].into(), songs: Vec::new() }),
                "+" if f.len() >= 2 => l.playlists.last_mut().ok_or_else(bad)?.songs.push(f[1].into()),
                "Q" if f.len() >= 6 => l.smart.push(Smart {
                    name: f[1].into(),
                    all: f[2] != "una",
                    order: Order::parse(f[3]).unwrap_or_default(),
                    limit: num(4)? as usize,
                    rules: f[5].split(';').filter(|r| !r.is_empty()).map(|r| Rule::parse(r).ok_or_else(bad)).collect::<Result<_, _>>()?,
                }),
                "" => {}
                _ => return Err(bad()),
            }
        }
        Ok(l)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Repeat::Off => "no",
            Repeat::All => "tutto",
            Repeat::One => "uno",
        }
    }
}

/// Coda di riproduzione: `items[idx]` suona, dopo vengono i «Prossimi». Con il casuale
/// l'ordine originale resta in `orig` e torna quando lo si spegne.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queue<T> {
    pub items: Vec<T>,
    pub idx: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Già ascoltati, il più recente in fondo.
    pub history: Vec<T>,
    orig: Vec<T>,
    seed: u32,
}

impl<T: Clone + PartialEq> Queue<T> {
    pub fn current(&self) -> Option<&T> {
        self.items.get(self.idx)
    }
    pub fn upcoming(&self) -> &[T] {
        self.items.get(self.idx + 1..).unwrap_or(&[])
    }

    fn mix(&mut self, from: usize) {
        self.seed = self.seed.wrapping_mul(747796405).wrapping_add(2891336453) | 1;
        let mut r = Rng(self.seed);
        let k = from.min(self.items.len());
        let tail = &mut self.items[k..];
        for i in (1..tail.len()).rev() {
            tail.swap(i, r.bits() as usize % (i + 1));
        }
    }

    /// Suona `list` da `start`; con il casuale `start` va in testa e il resto si mescola.
    pub fn play(&mut self, list: Vec<T>, start: usize) {
        self.orig = list.clone();
        self.items = list;
        self.idx = start.min(self.items.len().saturating_sub(1));
        if self.shuffle && !self.items.is_empty() {
            self.items.swap(0, self.idx);
            self.idx = 0;
            self.mix(1);
        }
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.orig = self.items.clone();
            self.mix(self.idx + 1);
        } else if let Some(c) = self.current().cloned() {
            // si torna all'ordine di prima, tenendo le aggiunte fatte nel frattempo
            let extra: Vec<T> = self.items.iter().filter(|x| !self.orig.contains(x)).cloned().collect();
            self.items = core::mem::take(&mut self.orig);
            self.items.extend(extra);
            self.idx = self.items.iter().position(|x| *x == c).unwrap_or(0);
        }
    }

    /// Avanza. `auto`: fine naturale del brano (ripeti uno lo rifà). `None`: coda finita.
    pub fn next(&mut self, auto: bool) -> Option<T> {
        let c = self.current()?.clone();
        if auto && self.repeat == Repeat::One {
            return Some(c);
        }
        self.history.push(c);
        if self.history.len() > 100 {
            self.history.remove(0);
        }
        if self.idx + 1 < self.items.len() {
            self.idx += 1;
        } else if self.repeat != Repeat::Off {
            self.idx = 0;
            if self.shuffle {
                self.mix(0);
            }
        } else {
            return None;
        }
        self.current().cloned()
    }

    /// Il brano che verrebbe dopo, senza muoversi (per precaricarlo).
    pub fn peek(&self) -> Option<&T> {
        match self.repeat {
            Repeat::One => self.current(),
            _ if self.idx + 1 < self.items.len() => self.items.get(self.idx + 1),
            Repeat::All if !self.shuffle => self.items.first(),
            _ => None,
        }
    }

    pub fn prev(&mut self) -> Option<T> {
        if self.idx > 0 {
            self.idx -= 1;
        } else if self.repeat == Repeat::All && !self.items.is_empty() {
            self.idx = self.items.len() - 1;
        }
        self.current().cloned()
    }

    /// Salta all'elemento `k` dei prossimi.
    pub fn jump(&mut self, k: usize) {
        if self.idx + 1 + k < self.items.len() {
            if let Some(c) = self.current().cloned() {
                self.history.push(c);
            }
            self.idx += 1 + k;
        }
    }

    pub fn play_next(&mut self, t: T) {
        let at = (self.idx + 1).min(self.items.len());
        self.items.insert(at, t);
    }
    pub fn play_later(&mut self, t: T) {
        self.items.push(t);
    }
    /// Toglie l'elemento `k` dei prossimi.
    pub fn remove(&mut self, k: usize) -> Option<T> {
        let i = self.idx + 1 + k;
        (i < self.items.len()).then(|| self.items.remove(i))
    }
    /// Sposta l'elemento `from` dei prossimi in posizione `to`.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        let n = self.upcoming().len();
        if from >= n || to >= n {
            return false;
        }
        let t = self.items.remove(self.idx + 1 + from);
        self.items.insert(self.idx + 1 + to, t);
        true
    }
    pub fn clear_upcoming(&mut self) {
        self.items.truncate(self.idx + 1);
    }
}

/// Opzioni di ascolto.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Dissolvenza incrociata tra i brani in secondi (0 = spenta).
    pub crossfade: u32,
    pub gapless: bool,
    pub sound_check: bool,
    /// Velocità 0.5..=2 (senza cambiare l'intonazione).
    pub speed: f32,
    pub eq_on: bool,
    pub eq: [f32; 10],
    pub preamp: f32,
    /// Spegnimento: minuti scelti (0 = no) e se a fine brano.
    pub sleep: u32,
    pub sleep_end: bool,
    /// Ripetizione A-B in ms.
    pub a: Option<u32>,
    pub b: Option<u32>,
}

impl Default for Options {
    fn default() -> Options {
        Options { crossfade: 0, gapless: true, sound_check: false, speed: 1.0, eq_on: false, eq: [0.0; 10], preamp: 0.0, sleep: 0, sleep_end: false, a: None, b: None }
    }
}

pub const SPEEDS: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
pub const SLEEPS: [u32; 5] = [0, 15, 30, 45, 60];

impl Options {
    /// Imposta un preset dell'equalizzatore per nome.
    pub fn preset(&mut self, name: &str) -> bool {
        let Some((_, g)) = prisma::audio::dsp::PRESETS.iter().find(|p| lower(p.0) == lower(name)) else { return false };
        self.eq = g.map(|x| x as f32);
        self.eq_on = true;
        true
    }
    /// Nome del preset che corrisponde alle bande, se c'è.
    pub fn preset_name(&self) -> Option<&'static str> {
        prisma::audio::dsp::PRESETS.iter().find(|p| p.1.iter().zip(&self.eq).all(|(a, b)| *a as f32 == *b)).map(|p| p.0)
    }
    /// A-B: primo tocco fissa A, il secondo B, il terzo toglie.
    pub fn ab_mark(&mut self, pos: u32) {
        match (self.a, self.b) {
            (None, _) => self.a = Some(pos),
            (Some(a), None) if pos > a + 200 => self.b = Some(pos),
            (Some(_), None) => {}
            _ => (self.a, self.b) = (None, None),
        }
    }
    /// Dove saltare se la posizione ha superato B.
    pub fn ab_jump(&self, pos: u32) -> Option<u32> {
        match (self.a, self.b) {
            (Some(a), Some(b)) if pos >= b => Some(a),
            _ => None,
        }
    }
}

/// Stato completo dell'app senza interfaccia (per l'MCP): libreria, coda, opzioni.
#[derive(Clone, Debug, Default)]
pub struct Musica {
    pub lib: Library,
    pub queue: Queue<String>,
    pub opt: Options,
    pub playing: bool,
    pub pos: u32,
}

/// Sottotitolo SRT: inizio e fine in ms, testo (anche su più righe).
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub from: u32,
    pub to: u32,
    pub text: String,
}

/// Legge un file SRT (tollera BOM, CRLF, virgola o punto nei millisecondi, tag <i>).
pub fn srt(t: &str) -> Vec<Cue> {
    let t = t.trim_start_matches('\u{feff}').replace('\r', "");
    let time = |s: &str| -> Option<u32> {
        let s = s.trim().replace(',', ".");
        let (hms, ms) = s.split_once('.').unwrap_or((&s, "0"));
        let mut v = hms.split(':').map(|x| x.trim().parse::<u32>().ok());
        let (h, m, s) = (v.next()??, v.next()??, v.next()??);
        Some((h * 3600 + m * 60 + s) * 1000 + format!("{ms:0<3}")[..3].parse::<u32>().ok()?)
    };
    let mut out = Vec::new();
    for block in t.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = lines.next().and_then(|l| l.split_once("-->")) else { continue };
        let (Some(from), Some(to)) = (time(a), time(b.split_whitespace().next().unwrap_or(""))) else { continue };
        let text: Vec<String> = lines.map(|l| l.replace("<i>", "").replace("</i>", "").replace("<b>", "").replace("</b>", "")).collect();
        out.push(Cue { from, to, text: text.join("\n") });
    }
    out
}

/// Testo sincronizzato LRC: righe `[mm:ss.cc]testo` (anche più tempi per riga), `[offset:±ms]`;
/// le altre etichette (`[ar:...]`) si ignorano. Ogni riga dura fino alla successiva.
pub fn lrc(t: &str) -> Vec<Cue> {
    let mut v: Vec<(u32, String)> = Vec::new();
    let mut off = 0i64;
    for line in t.trim_start_matches('\u{feff}').lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some(end) = rest.strip_prefix('[').and_then(|r| r.find(']')) {
            let tag = &rest[1..end + 1];
            rest = rest[end + 2..].trim_start();
            if let Some(o) = tag.strip_prefix("offset:") {
                off = o.trim().parse().unwrap_or(0);
            } else if let Some((m, s)) = tag.split_once(':') {
                let (s, c) = s.split_once(['.', ':']).unwrap_or((s, "0"));
                if let (Ok(m), Ok(s)) = (m.parse::<u32>(), s.parse::<u32>()) {
                    times.push(m * 60_000 + s * 1000 + format!("{c:0<3}")[..3].parse::<u32>().unwrap_or(0));
                }
            }
        }
        for t in times {
            v.push(((t as i64 - off).max(0) as u32, rest.into()));
        }
    }
    v.sort_by_key(|x| x.0);
    let n = v.len();
    (0..n).map(|i| Cue { from: v[i].0, to: v.get(i + 1).map_or(v[i].0 + 6000, |x| x.0), text: v[i].1.clone() }).filter(|c| !c.text.is_empty()).collect()
}

/// Sottotitolo visibile al tempo `ms`.
pub fn cue_at(c: &[Cue], ms: u32) -> Option<&Cue> {
    c.iter().find(|c| (c.from..c.to).contains(&ms))
}

/// Formati di conversione: audio (codificatori di prisma) e video (cambio di contenitore).
pub const AUDIO_OUT: [&str; 3] = ["flac", "wav", "aiff"];
pub const VIDEO_OUT: [&str; 4] = ["mkv", "mp4", "avi", "ogg"];

/// Converte un file: audio in FLAC/WAV/AIFF (decodifica e ricodifica), video in un altro
/// contenitore senza ricodificare. Ritorna i byte nuovi.
pub fn convert(b: &[u8], to: &str) -> Result<Vec<u8>, String> {
    use prisma::{audio, container as c};
    let err = |e: prisma::Error| format!("conversione non riuscita / conversion failed: {e:?}");
    if let Some(f) = [("flac", audio::Format::Flac), ("wav", audio::Format::Wav), ("aiff", audio::Format::Aiff)].iter().find(|x| x.0 == to) {
        let p = audio::decode(b).or_else(|_| engine::video_pcm(b).ok_or(prisma::Error::Unsupported)).map_err(err)?;
        return audio::encode(&p, f.1).map_err(err);
    }
    let d = c::demux(b).map_err(err)?;
    match to {
        "mkv" | "webm" => c::mux_mkv(&d.tracks, &d.packets, &d.meta),
        "mp4" => c::mux_mp4(&d.tracks, &d.packets, &d.meta),
        "avi" => c::mux_avi(&d.tracks, &d.packets, &d.meta),
        "ogg" => c::mux_ogg(&d.tracks, &d.packets, &d.meta),
        _ => return Err(format!("formato sconosciuto / unknown format: {to}")),
    }
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library {
        let mut l = Library::new();
        for (i, (t, a, al, g)) in [("Uno", "A", "Primo", "Jazz"), ("Due", "A", "Primo", "Jazz"), ("Tre", "B", "Secondo", "Rock")].iter().enumerate() {
            let mut s = Song::new(&format!("/m/{t}.flac"));
            (s.artist, s.album, s.genre, s.ms, s.track, s.added, s.disc) = (a.to_string(), al.to_string(), g.to_string(), 60_000, i as u32 + 1, i as u32 * 100, (i == 1) as u32);
            l.upsert(s);
        }
        l
    }

    #[test]
    fn groups_and_smart() {
        let mut l = lib();
        assert_eq!(l.albums().len(), 2);
        assert_eq!(l.artists()[0].songs.len(), 2);
        assert_eq!(l.genres()[0].name, "Jazz");
        assert_eq!(l.recent()[0].name, "Secondo");
        l.played("/m/Tre.flac", 500);
        l.played("/m/Tre.flac", 600);
        l.played("/m/Uno.flac", 700);
        let top = l.list("Più ascoltati", 700).unwrap();
        assert_eq!(top, vec![2, 0]);
        l.songs[1].loved = true;
        assert_eq!(l.list("Preferiti", 0).unwrap(), vec![1]);
        assert_eq!(l.search("primo du"), vec![1]);
        assert_eq!(summary(2, 125 * 60_000), "2 brani, 2 ore e 5 minuti");
        assert_eq!(summary(1, 2000), "1 brano, 1 minuto");
    }

    #[test]
    fn text_roundtrip() {
        let mut l = lib();
        l.playlists.push(Playlist { name: "Sera".into(), songs: vec!["/m/Due.flac".into()] });
        l.smart.push(Smart { name: "Jazz".into(), rules: vec![Rule::Genre("Jazz".into()), Rule::MinStars(3)], all: false, order: Order::Added, limit: 5 });
        l.songs[0].loved = true;
        let t = l.to_text();
        assert_eq!(Library::from_text(&t).unwrap(), l);
        assert!(Library::from_text("ciao").is_err());
        // un ri-import tiene ascolti e preferiti
        let mut s = Song::new("/m/Uno.flac");
        s.title = "Uno (nuovo)".into();
        l.upsert(s);
        assert!(l.songs[0].loved && l.songs[0].title == "Uno (nuovo)");
    }

    #[test]
    fn queue() {
        let mut q = Queue::<u32>::default();
        q.play((0..10).collect(), 3);
        assert_eq!(q.current(), Some(&3));
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(&3));
        let mut up = q.upcoming().to_vec();
        up.sort();
        assert_eq!(up, vec![4, 5, 6, 7, 8, 9]);
        q.set_shuffle(false);
        assert_eq!(q.upcoming(), &[4, 5, 6, 7, 8, 9]);
        q.play_next(42);
        q.play_later(43);
        assert_eq!(q.peek(), Some(&42));
        assert!(q.move_item(0, 2));
        assert_eq!(&q.upcoming()[..3], &[4, 5, 42]);
        assert_eq!(q.remove(2), Some(42));
        q.repeat = Repeat::One;
        assert_eq!(q.next(true), Some(3));
        q.repeat = Repeat::Off;
        q.jump(6);
        assert_eq!(q.current(), Some(&43));
        assert_eq!(q.next(true), None);
        q.repeat = Repeat::All;
        assert_eq!(q.next(true), Some(0));
        assert_eq!(q.history.last(), Some(&43));
    }

    #[test]
    fn options_and_srt() {
        let mut o = Options::default();
        assert!(o.preset("rock") && o.eq_on && o.preset_name() == Some("Rock"));
        o.ab_mark(1000);
        o.ab_mark(1100);
        assert_eq!(o.b, None);
        o.ab_mark(5000);
        assert_eq!(o.ab_jump(5200), Some(1000));
        o.ab_mark(0);
        assert_eq!((o.a, o.b), (None, None));
        let c = srt("\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Ciao</i>\r\nmondo\r\n\r\n2\r\n00:01:00.25 --> 00:01:02,000\r\nDopo\r\n");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Cue { from: 1500, to: 3000, text: "Ciao\nmondo".into() });
        assert_eq!(c[1].from, 60_250);
        assert_eq!(cue_at(&c, 2000).unwrap().text, "Ciao\nmondo");
        assert!(cue_at(&c, 3000).is_none());
        let l = lrc("[ar:Trio]\n[offset:+200]\n[00:01.50][00:20.00]Neve\n[00:05.1]sul lago\n[00:09.00]\n");
        assert_eq!(l.len(), 3);
        assert_eq!(l[0], Cue { from: 1300, to: 4900, text: "Neve".into() });
        assert_eq!((l[1].to, l[2].from, l[2].text.as_str()), (8800, 19800, "Neve"));
        let s = Song::new("/m/2-05 Canone.flac");
        assert_eq!((s.disc, s.track, s.title.as_str()), (2, 5, "Canone"));
        assert_eq!(Song::new("/m/A-ha live.mp3").title, "A-ha live");
    }
}
