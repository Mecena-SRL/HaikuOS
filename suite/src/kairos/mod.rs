//! Kairos: la libreria fotografica, alla Foto di Apple. Qui solo la logica, senza interfaccia:
//! le foto con i loro metadati (data, luogo, fotocamera, persone, parole chiave, stelle,
//! didascalia), i ritocchi veloci non distruttivi (applicati solo all'esportazione), album e
//! album smart a regole, eliminati di recente e nascosti. Le viste calcolate (anni, mesi,
//! giorni, ricordi, luoghi, persone, ricerca) stanno in `views`, gli strumenti MCP in `tools`.
//!
//! Le date sono numeri `AAAAMMGGhhmm` (si ordinano da sole e si leggono nel file di testo).
use alloc::{format, string::{String, ToString}, vec::Vec};
use prisma::image::ops;
use prisma::Image;

mod tools;
mod views;
pub use tools::{format_of, render, tools};
pub use views::*;

/// Filtri rapidi: gli stessi preset di Lumen (`lumen::PRESETS`), dopo «Originale».
pub const FILTERS: [&str; 15] = ["Originale", "Naturale", "Vivido", "Teal & Orange", "Caldo", "Freddo", "Portra", "Kodachrome", "Sbiadito", "Vintage", "Cromo", "B&N Neutro", "B&N Noir", "B&N Morbido", "Seppia"];
/// I filtri di prima (numeri nel file della libreria) con il nome che hanno ora.
const OLD_FILTERS: [&str; 11] = ["Originale", "Vivido", "Caldo", "Freddo", "Portra", "Cromo", "Sbiadito", "Vintage", "B&N Neutro", "B&N Noir", "Seppia"];

/// Ritagli rapidi: nome e proporzioni (0 = originale).
pub const CROPS: [(&str, u32, u32); 6] = [("Originale", 0, 0), ("Quadrato", 1, 1), ("4:3", 4, 3), ("3:2", 3, 2), ("16:9", 16, 9), ("4:5", 4, 5)];

/// Giorni in «Eliminati di recente» prima che il file vada nel cestino.
pub const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Photo {
    pub path: String,
    /// 0..=5
    pub stars: u8,
    /// Esposizione in centesimi di stop (-200..=200), saturazione e calore in % (-100..=100).
    pub exposure: i32,
    pub saturation: i32,
    pub warmth: i32,
    /// Quarti di giro in senso orario (0..=3).
    pub turns: u8,
    /// Indice in `CROPS` e in `FILTERS`.
    pub crop: u8,
    pub look: u8,
    /// Miglioramento automatico (livelli e colore).
    pub auto: bool,
    pub fav: bool,
    pub hidden: bool,
    pub video: bool,
    /// Quando è stata eliminata (0 = nella libreria).
    pub deleted: u64,
    /// Scatto e importazione.
    pub date: u64,
    pub import: u64,
    pub caption: String,
    pub place: String,
    /// Latitudine e longitudine in milionesimi di grado.
    pub gps: Option<(i32, i32)>,
    pub camera: String,
    /// Parole chiave.
    pub tags: Vec<String>,
    pub people: Vec<String>,
}

impl Photo {
    pub fn new(path: &str) -> Photo {
        Photo { path: path.into(), ..Default::default() }
    }

    /// Nome del file senza cartella né estensione.
    pub fn name(&self) -> &str {
        let f = self.path.rsplit('/').next().unwrap_or(&self.path);
        f.rsplit_once('.').map_or(f, |x| x.0)
    }

    /// Nella libreria: né nascosta né eliminata.
    pub fn visible(&self) -> bool {
        !self.hidden && self.deleted == 0
    }

    /// Ha ritocchi (per l'album smart «ritoccate» e il pulsante Ripristina).
    pub fn edited(&self) -> bool {
        self.exposure != 0 || self.saturation != 0 || self.warmth != 0 || self.turns != 0 || self.crop != 0 || self.look != 0 || self.auto
    }

    pub fn reset(&mut self) {
        (self.exposure, self.saturation, self.warmth, self.turns, self.crop, self.look, self.auto) = (0, 0, 0, 0, 0, 0, false);
    }

    /// Data, luogo e fotocamera dai metadati EXIF di un JPEG (se ci sono).
    pub fn read_exif(&mut self, b: &[u8]) {
        let Some(e) = prisma::image::jpeg::exif(b) else { return };
        if let Some(d) = parse_exif_date(&e.date) {
            self.date = d;
        }
        if let Some((la, lo)) = e.gps {
            let g = ((la * 1e6) as i32, (lo * 1e6) as i32);
            self.gps = Some(g);
            self.place = place_name(g);
        }
        let cam = if e.model.starts_with(e.make.trim()) { String::from(e.model.trim()) } else { format!("{} {}", e.make.trim(), e.model.trim()) };
        self.camera = clean(cam.trim(), "");
    }

    /// Applica i ritocchi a una copia dell'immagine: rotazione, ritaglio, miglioramento
    /// automatico, luce e colore, filtro.
    pub fn develop(&self, img: &Image) -> Image {
        let mut o = match self.turns & 3 {
            1 => ops::rotate90(img),
            3 => ops::rotate270(img),
            t => {
                let mut o = img.clone();
                if t == 2 {
                    ops::rotate180(&mut o);
                }
                o
            }
        };
        if let Some(&(_, a, b)) = CROPS.get(self.crop as usize).filter(|c| c.1 > 0) {
            let (w, h) = if o.w * b > o.h * a { (o.h * a / b, o.h) } else { (o.w, o.w * b / a) };
            o = ops::crop(&o, (o.w - w) / 2, (o.h - h) / 2, w.max(1), h.max(1));
        }
        if self.auto {
            ops::auto_enhance(&mut o);
        }
        if self.exposure != 0 || self.saturation != 0 || self.warmth != 0 {
            let a = ops::Adjust { exposure: self.exposure as f32 / 100.0, saturation: self.saturation as f32 / 100.0, temperature: self.warmth as f32 / 100.0, ..Default::default() };
            ops::adjust(&mut o, &a);
        }
        if let Some(t) = FILTERS.get(self.look as usize).and_then(|n| crate::lumen::preset(n)).filter(|_| self.look > 0) {
            crate::lumen::tone(&mut o, &crate::lumen::Recipe::from_text(t).unwrap_or_default(), 1.0);
        }
        o
    }

    /// Una riga del file: `foto`, il percorso, poi `chiave=valore` solo per i campi usati.
    fn to_line(&self) -> String {
        let mut s = format!("foto\t{}", self.path);
        let mut kv = |k: &str, v: String, on: bool| {
            if on {
                s.push('\t');
                s.push_str(k);
                if !v.is_empty() {
                    s.push('=');
                    s.push_str(&v);
                }
            }
        };
        kv("data", format!("{}", self.date), self.date > 0);
        kv("importata", format!("{}", self.import), self.import > 0);
        kv("stelle", format!("{}", self.stars), self.stars > 0);
        kv("esposizione", format!("{}", self.exposure), self.exposure != 0);
        kv("saturazione", format!("{}", self.saturation), self.saturation != 0);
        kv("calore", format!("{}", self.warmth), self.warmth != 0);
        kv("giri", format!("{}", self.turns), self.turns != 0);
        kv("ritaglio", format!("{}", self.crop), self.crop != 0);
        kv("filtro", FILTERS[self.look as usize % FILTERS.len()].into(), self.look != 0);
        kv("auto", String::new(), self.auto);
        kv("preferita", String::new(), self.fav);
        kv("nascosta", String::new(), self.hidden);
        kv("video", String::new(), self.video);
        kv("eliminata", format!("{}", self.deleted), self.deleted > 0);
        kv("didascalia", self.caption.clone(), !self.caption.is_empty());
        kv("luogo", self.place.clone(), !self.place.is_empty());
        if let Some((a, b)) = self.gps {
            kv("gps", format!("{a},{b}"), true);
        }
        kv("fotocamera", self.camera.clone(), !self.camera.is_empty());
        kv("parole", self.tags.join(","), !self.tags.is_empty());
        kv("persone", self.people.join(","), !self.people.is_empty());
        s.push('\n');
        s
    }

    fn from_fields(path: &str, f: &[&str]) -> Result<Photo, String> {
        let mut p = Photo::new(path);
        let list = |v: &str| v.split(',').filter(|t| !t.is_empty()).map(String::from).collect();
        for x in f {
            let (k, v) = x.split_once('=').unwrap_or((x, ""));
            let n = || v.parse::<i64>().map_err(|_| format!("valore rotto / bad value: {x}"));
            match k {
                "data" => p.date = n()? as u64,
                "importata" => p.import = n()? as u64,
                "stelle" => p.stars = n()?.clamp(0, 5) as u8,
                "esposizione" => p.exposure = n()?.clamp(-200, 200) as i32,
                "saturazione" => p.saturation = n()?.clamp(-100, 100) as i32,
                "calore" => p.warmth = n()?.clamp(-100, 100) as i32,
                "giri" => p.turns = n()?.rem_euclid(4) as u8,
                "ritaglio" => p.crop = (n()? as usize).min(CROPS.len() - 1) as u8,
                "filtro" => {
                    let name = v.parse::<usize>().ok().map_or(v, |i| OLD_FILTERS[i.min(OLD_FILTERS.len() - 1)]);
                    p.look = FILTERS.iter().position(|f| *f == name).unwrap_or(0) as u8;
                }
                "auto" => p.auto = true,
                "preferita" => p.fav = true,
                "nascosta" => p.hidden = true,
                "video" => p.video = true,
                "eliminata" => p.deleted = n()? as u64,
                "didascalia" => p.caption = v.into(),
                "luogo" => p.place = v.into(),
                "gps" => {
                    let (a, b) = v.split_once(',').ok_or_else(|| format!("gps rotto / bad gps: {v}"))?;
                    p.gps = a.parse().ok().zip(b.parse().ok());
                }
                "fotocamera" => p.camera = v.into(),
                "parole" => p.tags = list(v),
                "persone" => p.people = list(v),
                _ => {} // campi di versioni future: si ignorano
            }
        }
        Ok(p)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Album {
    pub name: String,
    pub photos: Vec<String>,
}

/// Album smart: foto che rispettano tutte (o almeno una, `any`) le regole.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Smart {
    pub name: String,
    pub any: bool,
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub photos: Vec<Photo>,
    pub albums: Vec<Album>,
    pub smart: Vec<Smart>,
    /// Stile dei film dei ricordi, per titolo: transizione (`TRANSITIONS`) e musica.
    pub styles: Vec<(String, Style)>,
}

/// Transizioni dei film dei ricordi e delle presentazioni.
pub const TRANSITIONS: [&str; 4] = ["Ken Burns", "Dissolvenza", "Scorrimento", "Zoom"];

/// Come suona e scorre il film di un ricordo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Style {
    pub fx: u8,
    /// "" = tema di Kairos, "-" = senza musica, altrimenti il percorso del brano.
    pub song: String,
}

impl Library {
    pub fn find(&mut self, path: &str) -> Result<&mut Photo, String> {
        self.photos.iter_mut().find(|p| p.path == path).ok_or_else(|| format!("foto assente / not in library: {path}"))
    }
    pub fn index(&self, path: &str) -> Option<usize> {
        self.photos.iter().position(|p| p.path == path)
    }
    /// Aggiunge (o ritrova) una foto; ritorna l'indice.
    pub fn add(&mut self, p: Photo) -> usize {
        self.index(&p.path).unwrap_or_else(|| {
            self.photos.push(p);
            self.photos.len() - 1
        })
    }

    /// Toglie le foto dalla libreria (e dagli album). Ritorna i percorsi tolti.
    pub fn purge(&mut self, f: impl Fn(&Photo) -> bool) -> Vec<String> {
        let gone: Vec<String> = self.photos.iter().filter(|p| f(p)).map(|p| p.path.clone()).collect();
        self.photos.retain(|p| !f(p));
        for a in &mut self.albums {
            a.photos.retain(|p| !gone.contains(p));
        }
        gone
    }

    /// Eliminate da più di `KEEP_DAYS` giorni a `now`: fuori dalla libreria.
    pub fn expire(&mut self, now: u64) -> Vec<String> {
        self.purge(|p| p.deleted > 0 && days_between(p.deleted, now) >= KEEP_DAYS)
    }

    pub fn album(&mut self, name: &str) -> Result<&mut Album, String> {
        self.albums.iter_mut().find(|a| a.name == name).ok_or_else(|| format!("album assente / no such album: {name}"))
    }

    /// Nome libero per un album nuovo («Nuovo album», «Nuovo album 2»...).
    pub fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.albums.iter().any(|a| a.name == n) || self.smart.iter().any(|a| a.name == n);
        (1..).map(|i| if i == 1 { String::from(base) } else { format!("{base} {i}") }).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Indici delle foto di un album, nell'ordine dell'album (solo quelle visibili).
    pub fn album_items(&self, a: &Album) -> Vec<usize> {
        a.photos.iter().filter_map(|p| self.index(p)).filter(|&i| self.photos[i].visible()).collect()
    }

    pub fn smart_items(&self, s: &Smart) -> Vec<usize> {
        self.matching(|p| {
            let mut r = s.rules.iter().map(|r| rule(p, r).unwrap_or(false));
            if s.any {
                r.any(|x| x)
            } else {
                r.all(|x| x)
            }
        })
    }

    /// Indici delle foto visibili che rispettano `f`, dalla più recente.
    pub fn matching(&self, f: impl Fn(&Photo) -> bool) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.photos.len()).filter(|&i| self.photos[i].visible() && f(&self.photos[i])).collect();
        v.sort_by(|&a, &b| self.photos[b].date.cmp(&self.photos[a].date));
        v
    }

    /// Stile del ricordo `title` (quello predefinito se non è mai stato scelto).
    pub fn style(&self, title: &str) -> Style {
        self.styles.iter().find(|s| s.0 == title).map(|s| s.1.clone()).unwrap_or_default()
    }
    pub fn set_style(&mut self, title: &str, st: Style) {
        self.styles.retain(|s| s.0 != title);
        if st != Style::default() {
            self.styles.push((clean(title, ""), Style { fx: st.fx.min(TRANSITIONS.len() as u8 - 1), song: clean(&st.song, "") }));
        }
    }

    /// File di testo: intestazione, una riga per foto, album e album smart.
    pub fn to_text(&self) -> String {
        let mut s = String::from("kairos 2\n");
        self.photos.iter().for_each(|p| s.push_str(&p.to_line()));
        for a in &self.albums {
            s.push_str(&format!("album\t{}", a.name));
            a.photos.iter().for_each(|p| s.push_str(&format!("\t{p}")));
            s.push('\n');
        }
        for a in &self.smart {
            s.push_str(&format!("smart\t{}\t{}", a.name, if a.any { "una" } else { "tutte" }));
            a.rules.iter().for_each(|p| s.push_str(&format!("\t{p}")));
            s.push('\n');
        }
        for (t, st) in &self.styles {
            s.push_str(&format!("ricordo\t{t}\t{}\t{}\n", TRANSITIONS[st.fx as usize % TRANSITIONS.len()], st.song));
        }
        s
    }

    /// Legge anche il formato di prima (percorso, stelle, esposizione, giri, etichette).
    pub fn from_text(s: &str) -> Result<Library, String> {
        let mut l = Library::default();
        for line in s.lines().filter(|l| !l.is_empty() && !l.starts_with("kairos ")) {
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || format!("riga rotta / bad line: {line}");
            match f[0] {
                "foto" => l.photos.push(Photo::from_fields(f.get(1).ok_or_else(bad)?, &f[2..])?),
                "album" => l.albums.push(Album { name: f.get(1).ok_or_else(bad)?.to_string(), photos: f[2..].iter().map(|x| String::from(*x)).collect() }),
                "ricordo" if f.len() >= 3 => {
                    let fx = TRANSITIONS.iter().position(|t| *t == f[2]).unwrap_or(0) as u8;
                    l.styles.push((f[1].into(), Style { fx, song: f.get(3).unwrap_or(&"").to_string() }));
                }
                "smart" if f.len() >= 3 => l.smart.push(Smart { name: f[1].into(), any: f[2] == "una", rules: f[3..].iter().map(|x| String::from(*x)).collect() }),
                _ => {
                    let n = |i: usize| f.get(i).and_then(|x| x.parse::<i32>().ok()).ok_or_else(bad);
                    let tags = f.get(4).map_or(Vec::new(), |t| t.split(',').filter(|t| !t.is_empty()).map(String::from).collect());
                    l.photos.push(Photo { path: f[0].into(), stars: n(1)?.clamp(0, 5) as u8, exposure: n(2)?.clamp(-200, 200), turns: n(3)?.rem_euclid(4) as u8, tags, ..Default::default() });
                }
            }
        }
        Ok(l)
    }
}

/// Testo sicuro per un campo del file: niente tabulazioni né a capo (né i caratteri `extra`).
pub fn clean(s: &str, extra: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') || extra.contains(c) { ' ' } else { c }).collect::<String>().trim().into()
}

/// Regola di un album smart: `campo op valore` oppure un'etichetta sola.
/// Campi: stelle, anno, mese, luogo, persona, parola, fotocamera, testo; op `=`, `~` (contiene),
/// `>=`, `<=`. Etichette: preferita, video, ritoccata, didascalia. `None` se non è valida.
pub fn rule(p: &Photo, r: &str) -> Option<bool> {
    let r = r.trim();
    let flag = match r {
        "preferita" => Some(p.fav),
        "video" => Some(p.video),
        "foto" => Some(!p.video),
        "ritoccata" => Some(p.edited()),
        "didascalia" => Some(!p.caption.is_empty()),
        _ => None,
    };
    if flag.is_some() {
        return flag;
    }
    let i = r.find(['=', '~', '>', '<'])?;
    let (k, rest) = r.split_at(i);
    let (op, v) = if rest.starts_with(">=") || rest.starts_with("<=") { rest.split_at(2) } else { rest.split_at(1) };
    let (k, v) = (k.trim(), v.trim());
    let num = |x: i64| -> Option<bool> {
        let n: i64 = v.parse().ok()?;
        match op {
            ">=" => Some(x >= n),
            "<=" => Some(x <= n),
            "=" => Some(x == n),
            _ => None,
        }
    };
    let txt = |x: &str| -> Option<bool> {
        match op {
            "=" => Some(x.eq_ignore_ascii_case(v)),
            "~" => Some(has(x, v)),
            _ => None,
        }
    };
    let any = |l: &[String]| -> Option<bool> {
        match op {
            "=" | "~" => Some(l.iter().any(|x| txt(x) == Some(true))),
            _ => None,
        }
    };
    match k {
        "stelle" => num(p.stars as i64),
        "anno" => num((p.date / 100_000_000) as i64),
        "mese" => num((p.date / 1_000_000 % 100) as i64),
        "luogo" => txt(&p.place),
        "fotocamera" => txt(&p.camera),
        "persona" => any(&p.people),
        "parola" => any(&p.tags),
        "testo" => txt(&p.caption).map(|b| b || has(p.name(), v)),
        _ => None,
    }
}

/// `t` contiene `q` senza distinguere maiuscole (ASCII) e accenti più comuni.
pub fn has(t: &str, q: &str) -> bool {
    let low = |s: &str| -> String { s.chars().map(|c| fold(c)).collect() };
    q.is_empty() || low(t).contains(&*low(q))
}

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'À' => 'a',
        'è' | 'é' | 'È' | 'É' => 'e',
        'ì' | 'í' => 'i',
        'ò' | 'ó' => 'o',
        'ù' | 'ú' => 'u',
        c => c.to_ascii_lowercase(),
    }
}

// ------------------------------------------------------------------------- date

pub const MESI: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];

/// Data da anno, mese (1..=12), giorno, ora e minuti.
pub const fn stamp(y: u32, mo: u32, d: u32, h: u32, mi: u32) -> u64 {
    (((y as u64 * 100 + mo as u64) * 100 + d as u64) * 100 + h as u64) * 100 + mi as u64
}

/// (anno, mese 1..=12, giorno, ora, minuti)
pub const fn parts(d: u64) -> (u32, u32, u32, u32, u32) {
    ((d / 100_000_000) as u32, (d / 1_000_000 % 100) as u32, (d / 10_000 % 100) as u32, (d / 100 % 100) as u32, (d % 100) as u32)
}

/// "AAAA:MM:GG hh:mm:ss" dell'EXIF.
pub fn parse_exif_date(s: &str) -> Option<u64> {
    let n: Vec<u32> = s.split([':', ' ', '-', 'T']).take(5).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    (n.len() == 5 && n[0] > 1800 && (1..=12).contains(&n[1]) && (1..=31).contains(&n[2])).then(|| stamp(n[0], n[1], n[2], n[3].min(23), n[4].min(59)))
}

/// Giorni dal 1/1/1970 (calendario gregoriano).
pub fn day_num(d: u64) -> i64 {
    let (y, m, dd, _, _) = parts(d);
    let y = y as i64 - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + dd as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn days_between(a: u64, b: u64) -> i64 {
    day_num(b) - day_num(a)
}

/// "14 agosto 2026"
pub fn fmt_day(d: u64) -> String {
    let (y, m, dd, _, _) = parts(d);
    format!("{dd} {} {y}", MESI[(m as usize).clamp(1, 12) - 1])
}

/// "Agosto 2026"
pub fn fmt_month(d: u64) -> String {
    let (y, m, _, _, _) = parts(d);
    let n = MESI[(m as usize).clamp(1, 12) - 1];
    format!("{}{} {y}", n[..1].to_uppercase(), &n[1..])
}

/// Intervallo leggibile: "12–15 ottobre 2026", "28 settembre – 3 ottobre 2026".
pub fn fmt_span(a: u64, b: u64) -> String {
    let ((ya, ma, da, _, _), (yb, mb, db, _, _)) = (parts(a), parts(b));
    let mn = |m: u32| MESI[(m as usize).clamp(1, 12) - 1];
    if (ya, ma, da) == (yb, mb, db) {
        fmt_day(a)
    } else if (ya, ma) == (yb, mb) {
        format!("{da}–{db} {} {ya}", mn(ma))
    } else if ya == yb {
        format!("{da} {} – {db} {} {ya}", mn(ma), mn(mb))
    } else {
        format!("{} – {}", fmt_day(a), fmt_day(b))
    }
}

// ------------------------------------------------------------------------- luoghi

/// Piccolo dizionario geografico: luoghi noti per dare un nome alle coordinate GPS.
pub const PLACES: [(&str, f32, f32); 40] = [
    ("Milano", 45.464, 9.190),
    ("Roma", 41.903, 12.496),
    ("Napoli", 40.852, 14.268),
    ("Torino", 45.070, 7.687),
    ("Firenze", 43.770, 11.256),
    ("Venezia", 45.441, 12.316),
    ("Bologna", 44.494, 11.343),
    ("Genova", 44.405, 8.946),
    ("Palermo", 38.116, 13.362),
    ("Bari", 41.117, 16.872),
    ("Trieste", 45.650, 13.777),
    ("Verona", 45.438, 10.992),
    ("Cagliari", 39.224, 9.122),
    ("Bolzano", 46.498, 11.354),
    ("Cortina d'Ampezzo", 46.537, 12.136),
    ("Portofino", 44.304, 9.210),
    ("Cinque Terre", 44.127, 9.710),
    ("Lago di Como", 45.987, 9.256),
    ("Lago di Garda", 45.600, 10.636),
    ("Amalfi", 40.634, 14.603),
    ("Capri", 40.551, 14.243),
    ("Taormina", 37.852, 15.288),
    ("Polignano a Mare", 40.996, 17.219),
    ("Matera", 40.666, 16.604),
    ("Siena", 43.318, 11.331),
    ("Villasimius", 39.141, 9.520),
    ("Piscinas", 39.540, 8.453),
    ("Foreste Casentinesi", 43.850, 11.800),
    ("Castelluccio", 42.829, 13.208),
    ("Livigno", 46.538, 10.135),
    ("Parigi", 48.857, 2.352),
    ("Londra", 51.507, -0.128),
    ("Berlino", 52.520, 13.405),
    ("Madrid", 40.417, -3.704),
    ("Barcellona", 41.385, 2.173),
    ("Vienna", 48.208, 16.373),
    ("Zurigo", 47.377, 8.542),
    ("Amsterdam", 52.368, 4.904),
    ("New York", 40.713, -74.006),
    ("Tokyo", 35.690, 139.692),
];

/// Nome del luogo più vicino entro 35 km, altrimenti le coordinate.
pub fn place_name((la, lo): (i32, i32)) -> String {
    let (la, lo) = (la as f32 / 1e6, lo as f32 / 1e6);
    let k = prisma::audio::math::cos(la * core::f32::consts::PI / 180.0);
    let d2 = |p: &(&str, f32, f32)| {
        let (dy, dx) = ((p.1 - la) * 111.0, (p.2 - lo) * 111.0 * k);
        dx * dx + dy * dy
    };
    match PLACES.iter().min_by(|a, b| d2(a).partial_cmp(&d2(b)).unwrap_or(core::cmp::Ordering::Equal)) {
        Some(p) if d2(p) < 35.0 * 35.0 => p.0.into(),
        _ => format!("{:.2}° {}, {:.2}° {}", la.abs(), if la < 0.0 { 'S' } else { 'N' }, lo.abs(), if lo < 0.0 { 'O' } else { 'E' }),
    }
}

/// Coordinate di un luogo del dizionario (per le foto con il solo nome del luogo).
pub fn place_gps(name: &str) -> Option<(i32, i32)> {
    PLACES.iter().find(|p| p.0.eq_ignore_ascii_case(name)).map(|p| ((p.1 * 1e6) as i32, (p.2 * 1e6) as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library {
        let mut l = Library::default();
        for (i, (place, day)) in [("Cortina d'Ampezzo", 12), ("Cortina d'Ampezzo", 13), ("Cortina d'Ampezzo", 14), ("Milano", 20), ("Milano", 2)].iter().enumerate() {
            let mut p = Photo::new(&format!("/foto/{i}.jpg"));
            p.date = stamp(2026, if i == 4 { 11 } else { 10 }, *day, 9 + i as u32, 0);
            p.place = (*place).into();
            p.stars = i as u8;
            if i == 1 {
                p.people.push("Anna".into());
                p.tags.push("neve".into());
            }
            l.add(p);
        }
        l
    }

    #[test]
    fn text_roundtrip_and_legacy() {
        let mut l = lib();
        let p = &mut l.photos[0];
        (p.fav, p.hidden, p.caption, p.gps, p.camera, p.look, p.crop, p.auto, p.exposure) = (true, true, "Rifugio, all'alba".into(), Some((46_537_000, 12_136_000)), "Fujifilm X-T5".into(), 3, 1, true, -40);
        l.albums.push(Album { name: "Viaggi".into(), photos: alloc::vec!["/foto/1.jpg".into()] });
        l.smart.push(Smart { name: "Belle".into(), any: false, rules: alloc::vec!["stelle>=3".into()] });
        let t = l.to_text();
        assert_eq!(Library::from_text(&t).unwrap(), l);
        assert!(t.contains("\tfiltro=Teal & Orange"));
        l.set_style("Cortina", Style { fx: 3, song: "-".into() });
        l.set_style("Mare", Style::default());
        let t2 = l.to_text();
        assert!(t2.ends_with("ricordo\tCortina\tZoom\t-\n"));
        assert_eq!(Library::from_text(&t2).unwrap(), l);
        assert_eq!(l.style("Mare"), Style::default());
        // i filtri di prima erano numeri: «8» era Mono
        assert_eq!(Library::from_text("foto\tx\tfiltro=8\n").unwrap().photos[0].look, 11);
        for (i, f) in FILTERS.iter().enumerate().skip(1) {
            assert_eq!(crate::lumen::PRESETS[i - 1].1, *f);
        }
        let old = Library::from_text("a.png\t4\t100\t1\tmare\n").unwrap();
        assert_eq!((old.photos[0].stars, old.photos[0].turns, old.photos[0].tags.len()), (4, 1, 1));
        assert!(Library::from_text("foto\tx\tstelle=tre\n").is_err());
    }

    #[test]
    fn rules_dates_and_places() {
        let l = lib();
        let s = |r: &[&str], any| l.smart_items(&Smart { name: "x".into(), any, rules: r.iter().map(|x| String::from(*x)).collect() }).len();
        assert_eq!(s(&["stelle>=3"], false), 2);
        assert_eq!(s(&["luogo~cortina", "stelle>=2"], false), 1);
        assert_eq!(s(&["persona=anna", "mese=11"], true), 2);
        assert_eq!(s(&["parola=neve"], false), 1);
        assert!(rule(&l.photos[0], "boh").is_none());
        assert_eq!(parse_exif_date("2024:05:06 07:08:09"), Some(202405060708));
        assert_eq!(days_between(stamp(2026, 2, 27, 0, 0), stamp(2026, 3, 2, 0, 0)), 3);
        assert_eq!(fmt_span(stamp(2026, 10, 12, 0, 0), stamp(2026, 10, 15, 0, 0)), "12–15 ottobre 2026");
        assert_eq!(fmt_month(stamp(2026, 8, 1, 0, 0)), "Agosto 2026");
        assert_eq!(place_name((46_540_000, 12_130_000)), "Cortina d'Ampezzo");
        assert!(place_name((45_500_000, -9_260_000)).contains("° O"));
    }

    #[test]
    fn exif_and_develop() {
        let jpg = include_bytes!("../../../prisma/tests/data/exif.jpg");
        let mut p = Photo::new("exif.jpg");
        p.read_exif(jpg);
        assert_eq!((p.date, p.camera.as_str()), (202405060708, "Canon EOS 5D"));
        assert!(p.gps.is_some() && !p.place.is_empty());
        let mut img = Image::new(8, 4);
        img.px.iter_mut().for_each(|x| *x = 0xFF40_4040);
        (p.turns, p.crop, p.exposure, p.look) = (1, 1, 100, 11);
        let o = p.develop(&img);
        assert_eq!((o.w, o.h), (4, 4));
        let c = o.px[5];
        assert!(c & 0xFF > 0x40 && (c >> 16) & 0xFF == c & 0xFF, "più chiara e grigia");
        // fuori dalla libreria dopo trenta giorni
        let mut l = lib();
        l.photos[2].deleted = stamp(2026, 10, 1, 0, 0);
        l.albums.push(Album { name: "a".into(), photos: alloc::vec![l.photos[2].path.clone()] });
        assert!(l.expire(stamp(2026, 10, 30, 0, 0)).is_empty());
        assert_eq!(l.expire(stamp(2026, 11, 1, 0, 0)).len(), 1);
        assert!(l.albums[0].photos.is_empty());
    }
}

/// Colonna sonora dei ricordi quando non si sceglie un brano di Musica: piano elettrico in
/// arpeggio su La min – Fa – Do – Sol, `secs` secondi in stereo.
pub fn soundtrack(rate: u32, secs: u32) -> prisma::Pcm {
    use prisma::audio::mix::Source;
    use prisma::audio::synth::{epiano, Note, Part};
    let beat = rate as u64 * 60 / 76 / 2; // crome a 76 bpm
    let chords: [[u8; 4]; 4] = [[57, 60, 64, 69], [53, 57, 60, 65], [48, 55, 60, 64], [55, 59, 62, 67]];
    let mut notes = Vec::new();
    let mut t = 0;
    let end = rate as u64 * secs as u64;
    for bar in 0.. {
        let c = chords[bar % 4];
        notes.push(Note { pitch: c[0] - 12, vel: 70, start: t, len: beat * 8 });
        for (k, &i) in [0usize, 1, 2, 3, 2, 1, 2, 3].iter().enumerate() {
            notes.push(Note { pitch: c[i] + 12 * (k as u8 / 4), vel: 52 + (k as u8 % 3) * 8, start: t + k as u64 * beat, len: beat * 3 / 2 });
        }
        t += beat * 8;
        if t >= end {
            break;
        }
    }
    let mut part = Part::new(alloc::boxed::Box::new(epiano(rate as f32)), notes);
    let mut data = Vec::with_capacity(end as usize * 2);
    let (mut l, mut r) = ([0f32; 512], [0f32; 512]);
    let mut pos = 0;
    while pos < end {
        let n = (end - pos).min(512) as usize;
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        part.render(pos, &mut l[..n], &mut r[..n]);
        // dissolvenza d'uscita negli ultimi due secondi
        for i in 0..n {
            let g = 0.35 * ((end - pos - i as u64) as f32 / (2 * rate) as f32).min(1.0);
            data.push((l[i] * g * 32767.0).clamp(-32768.0, 32767.0) as i16);
            data.push((r[i] * g * 32767.0).clamp(-32768.0, 32767.0) as i16);
        }
        pos += n as u64;
    }
    prisma::Pcm { rate, channels: 2, data }
}

#[cfg(test)]
mod music_tests {
    #[test]
    fn soundtrack_plays_and_fades() {
        let p = super::soundtrack(8000, 3);
        assert_eq!(p.data.len(), 8000 * 3 * 2);
        let loud = p.data[..16000].iter().map(|x| x.unsigned_abs() as u32).max().unwrap();
        assert!(loud > 1000, "si sente: {loud}");
        assert!(p.data[p.data.len() - 2..].iter().all(|x| x.unsigned_abs() < 200), "sfuma");
    }
}
