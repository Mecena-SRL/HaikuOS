//! Biblioteca: libri e manuali, come Apple Books. Qui c'è tutto tranne il disegno:
//!  - `doc`: modello a blocchi comune e Markdown; `epub`: EPUB 2/3 (e Word/OpenDocument);
//!    `pdf`: testo e immagini dei PDF; `hyph`: sillabazione italiana;
//!  - `comics`: fumetti e manga (CBZ, cartelle di immagini, ordine di lettura, rifilo);
//!    `opds`: cataloghi in rete (OPDS, Komga, Kavita) e coda dei download;
//!  - i cataloghi (Libri, Documenti, Fumetti e Manga, Riviste, Manuali) con ordine e filtri;
//!  - lo scaffale (`Shelf`): libri, posizione, segnalibri, sottolineature con note, raccolte,
//!    preferenze di lettura; si salva a righe (`to_text`/`from_text`);
//!  - i libri compresi: i manuali di `docs/manuali/*.md` (sempre aggiornati: `include_str!`)
//!    e due esempi di pubblico dominio (un EPUB e un PDF);
//!  - gli strumenti MCP: tutto quello che si fa dalla finestra.
//!
//! Le posizioni sono caratteri del testo (`Doc::at`), non pagine: restano giuste a ogni
//! dimensione della finestra e del testo.
pub mod comics;
pub mod doc;
pub mod epub;
pub mod hyph;
pub mod opds;
pub mod pdf;
pub mod servers;

use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::{format, string::{String, ToString}, vec::Vec};
pub use doc::{Block, Doc, Kind, Span, Toc};

/// Prefisso dei libri compresi nel sistema.
pub const BUILTIN: &str = "biblioteca:";

/// Manuali di HaikuOS, dal sorgente: `docs/manuali/<nome>.md`. Il test `manuals_complete`
/// controlla che ci siano tutti.
pub const MANUALS: &[(&str, &str)] = &[
    ("haikuos", include_str!("../../../docs/manuali/haikuos.md")),
    ("biblioteca", include_str!("../../../docs/manuali/biblioteca.md")),
    ("kairos", include_str!("../../../docs/manuali/kairos.md")),
    ("lumen", include_str!("../../../docs/manuali/lumen.md")),
    ("musica", include_str!("../../../docs/manuali/musica.md")),
    ("diapason", include_str!("../../../docs/manuali/diapason.md")),
    ("moviola", include_str!("../../../docs/manuali/moviola.md")),
    ("proiettore", include_str!("../../../docs/manuali/proiettore.md")),
    ("prisma", include_str!("../../../docs/manuali/prisma.md")),
    ("mcp", include_str!("../../../docs/manuali/mcp.md")),
    ("README", include_str!("../../../docs/manuali/README.md")),
];

/// Libri d'esempio (pubblico dominio).
pub const SAMPLES: &[(&str, &[u8])] = &[("Le avventure di Pinocchio.epub", include_bytes!("demo/pinocchio.epub")), ("Cantico delle creature.pdf", include_bytes!("demo/cantico.pdf"))];

/// Percorsi dei libri compresi.
pub fn builtin() -> Vec<String> {
    MANUALS.iter().map(|m| format!("{BUILTIN}manuali/{}.md", m.0)).chain(SAMPLES.iter().map(|s| format!("{BUILTIN}{}", s.0))).collect()
}

/// Byte di un libro compreso.
pub fn builtin_bytes(path: &str) -> Option<&'static [u8]> {
    let p = path.strip_prefix(BUILTIN)?;
    match p.strip_prefix("manuali/").and_then(|m| m.strip_suffix(".md")) {
        Some(m) => MANUALS.iter().find(|x| x.0 == m).map(|x| x.1.as_bytes()),
        None => SAMPLES.iter().find(|x| x.0 == p).map(|x| x.1),
    }
}

pub fn is_manual(path: &str) -> bool {
    path.strip_prefix(BUILTIN).is_some_and(|p| p.starts_with("manuali/"))
}

pub fn is_pdf(path: &str) -> bool {
    ext(path).eq_ignore_ascii_case("pdf")
}

/// Estensione del file (senza punto).
pub fn ext(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path).rsplit_once('.').map_or("", |e| e.1)
}

/// Cataloghi della barra laterale, ognuno con la sua vista. Si riempiono da soli.
pub const CATALOGS: [&str; 5] = ["Libri", "Documenti", "Fumetti e Manga", "Riviste", "Manuali di HaikuOS"];

/// Catalogo di un file (indice in `CATALOGS`): manuali; tutto quello che sta in una cartella
/// di fumetti (Fumetti, Manga…) e gli archivi CBZ/CBR; i PDF in una cartella «Riviste»;
/// PDF, Word, OpenDocument e testi sono documenti; EPUB e Markdown libri.
pub fn catalog(path: &str) -> usize {
    let dirs = || path.split('/').rev().skip(1);
    if is_manual(path) {
        4
    } else if comics::is_comic(path) || dirs().any(|d| comics::ROOTS.contains(&d)) {
        2
    } else if dirs().any(|d| d == "Riviste" || d == "Magazine") {
        3
    } else if ["pdf", "docx", "odt", "txt"].iter().any(|e| e.eq_ignore_ascii_case(ext(path))) {
        1
    } else {
        0
    }
}

/// Ordini e filtri delle viste dei cataloghi.
pub const SORTS: [&str; 4] = ["Recenti", "Titolo", "Autore", "Avanzamento"];
pub const FILTERS: [&str; 4] = ["Tutti", "Da iniziare", "In corso", "Finiti"];

/// Il libro passa il filtro `f` (indice in `FILTERS`)?
pub fn keep(b: &Book, f: u8) -> bool {
    match f {
        1 => b.opened == 0 && !b.done,
        2 => b.opened > 0 && !b.done,
        3 => b.done,
        _ => true,
    }
}

/// Confronto per l'ordine `s` (indice in `SORTS`); a parità, il titolo in ordine naturale.
pub fn order(a: &Book, b: &Book, s: u8) -> core::cmp::Ordering {
    let t = || comics::natural(&a.title, &b.title);
    match s {
        1 => t(),
        2 => comics::natural(&a.author, &b.author).then_with(t),
        3 => b.progress().cmp(&a.progress()).then_with(t),
        _ => b.opened.cmp(&a.opened).then_with(t),
    }
}

/// Nome del file senza cartella né estensione.
pub fn stem(path: &str) -> &str {
    let n = path.rsplit('/').next().unwrap_or(path);
    let n = n.strip_prefix(BUILTIN).unwrap_or(n);
    n.rsplit_once('.').map_or(n, |(a, _)| a)
}

/// Apre un libro dai suoi byte: PDF, EPUB, Markdown o testo. `load` legge le immagini
/// del Markdown (percorsi relativi al libro).
pub fn open(path: &str, bytes: &[u8], load: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Result<Doc, String> {
    if comics::is_comic(path) {
        return Err("è un fumetto: si sfoglia a pagine (biblioteca_comic) / a comic".into());
    }
    let mut d = if bytes.starts_with(b"%PDF") {
        pdf::read(bytes)?
    } else if bytes.starts_with(b"PK") && matches!(ext(path), "docx" | "odt" | "DOCX" | "ODT") {
        epub::office(bytes)?
    } else if bytes.starts_with(b"PK") {
        epub::read(bytes)?
    } else {
        let t = core::str::from_utf8(bytes).map_err(|_| String::from("formato sconosciuto / unknown format"))?;
        if path.ends_with(".md") || t.trim_start().starts_with('#') {
            let dir = path.rsplit_once('/').map_or("", |d| d.0);
            doc::markdown(t, &mut |src| if src.contains("://") { None } else { load(&epub::join(dir, src)) })
        } else {
            doc::plain_text(t)
        }
    };
    if d.title.is_empty() {
        d.title = stem(path).into();
    }
    if is_manual(path) && d.author.is_empty() {
        d.author = "HaikuOS".into();
    }
    Ok(d)
}

/// Colori delle sottolineature: (RGB, nome).
pub const COLORS: [(u32, &str); 5] = [(0xFFD60A, "giallo"), (0x34C759, "verde"), (0x0A84FF, "blu"), (0xFF6482, "rosa"), (0xBF5AF2, "viola")];
/// Temi di lettura (come Apple Books).
pub const THEMES: [&str; 7] = ["Originale", "Quieto", "Carta", "Deciso", "Calmo", "Concentrato", "Notte"];
/// Caratteri del testo (quelli della scrivania con tutti i pesi).
pub const FONTS: [&str; 2] = ["Source Serif", "Inter"];
/// Corpi del testo (punti, a schermo normale).
pub const SIZES: [i32; 7] = [13, 15, 17, 19, 22, 26, 30];
pub const SPACINGS: [&str; 3] = ["Compatta", "Normale", "Ampia"];
/// Raccolte fisse: i cataloghi, «Da leggere» e «Finiti» (le altre le crea chi legge).
pub const COLLECTIONS: [&str; 7] = ["Libri", "Documenti", "Fumetti e Manga", "Riviste", "Manuali di HaikuOS", "Da leggere", "Finiti"];

/// Sottolineatura (con nota facoltativa) tra due posizioni.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Note {
    pub from: u32,
    pub to: u32,
    pub color: u8,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    pub path: String,
    pub title: String,
    pub author: String,
    /// Posizione di lettura e lunghezza (caratteri).
    pub pos: u32,
    pub len: u32,
    pub marks: Vec<u32>,
    pub notes: Vec<Note>,
    pub want: bool,
    pub done: bool,
    /// Ordine dell'ultima apertura (0 = mai aperto).
    pub opened: u32,
    /// Raccolte create da chi legge.
    pub colls: Vec<String>,
}

impl Book {
    /// Avanzamento in percento.
    pub fn progress(&self) -> u32 {
        if self.done {
            100
        } else {
            (self.pos as u64 * 100 / self.len.max(1) as u64).min(100) as u32
        }
    }
    pub fn toggle_mark(&mut self, at: u32) -> bool {
        match self.marks.binary_search(&at) {
            Ok(i) => _ = self.marks.remove(i),
            Err(i) => self.marks.insert(i, at),
        }
        self.marks.contains(&at)
    }
    /// Aggiunge una sottolineatura; quelle sovrapposte dello stesso tratto si fondono.
    pub fn highlight(&mut self, from: u32, to: u32, color: u8) -> usize {
        let (from, to) = (from.min(to), from.max(to));
        if let Some(i) = self.notes.iter().position(|n| n.from < to && from < n.to) {
            let n = &mut self.notes[i];
            (n.from, n.to, n.color) = (n.from.min(from), n.to.max(to), color);
            return i;
        }
        let i = self.notes.partition_point(|n| n.from < from);
        self.notes.insert(i, Note { from, to, color: color.min(COLORS.len() as u8 - 1), text: String::new() });
        i
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prefs {
    pub theme: u8,
    pub font: u8,
    pub size: u8,
    pub spacing: u8,
    pub justify: bool,
    /// Voltapagina: arricciata invece che scorrimento.
    pub curl: bool,
    /// A capo con il trattino (sillabazione italiana).
    pub hyphen: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { theme: 0, font: 0, size: 2, spacing: 1, justify: false, curl: false, hyphen: true }
    }
}

/// Sfondi del lettore di fumetti.
pub const BACKGROUNDS: [(&str, u32); 3] = [("Nero", 0x000000), ("Grigio", 0x2C2C2E), ("Bianco", 0xFFFFFF)];

/// Preferenze del lettore di fumetti (valgono per tutte le serie che non ne hanno di proprie).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComicPrefs {
    /// Modo per i fumetti senza indicazioni (`comics::Mode`); i manga dichiarati vanno da destra
    /// e le strisce lunghe in webtoon da soli.
    pub mode: u8,
    pub fit: u8,
    /// Due pagine affiancate quando la finestra è larga.
    pub double: bool,
    /// A due pagine, la copertina da sola.
    pub cover: bool,
    /// Rifilo automatico dei margini bianchi.
    pub crop: bool,
    pub bg: u8,
    /// Le pagine doppie (larghe) a tutta altezza, da scorrere.
    pub zoom_wide: bool,
}

impl Default for ComicPrefs {
    fn default() -> ComicPrefs {
        ComicPrefs { mode: 1, fit: 0, double: true, cover: true, crop: true, bg: 0, zoom_wide: false }
    }
}

/// Una serie di fumetti (la cartella dei capitoli): modo di lettura proprio e categorie.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub key: String,
    /// Modo di lettura (`comics::Mode`), `None` = automatico.
    pub mode: Option<u8>,
    pub cats: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shelf {
    pub books: Vec<Book>,
    pub prefs: Prefs,
    /// Raccolte create da chi legge, in ordine.
    pub colls: Vec<String>,
    /// Contatore delle aperture (per «Continua a leggere»).
    pub clock: u32,
    pub comic: ComicPrefs,
    /// Categorie dei fumetti (come Komikku) e serie con le loro scelte.
    pub cats: Vec<String>,
    pub series: Vec<Series>,
    /// Fonti in rete: (tipo, nome, indirizzo) — vedi `opds::make`.
    pub sources: Vec<(String, String, String)>,
    /// Lingua del filtro delle sorgenti (italiano se non scelta).
    pub lang: Lang,
    /// Impostazioni delle sorgenti (`servers`), per id.
    pub servers: Vec<(String, servers::Settings)>,
    /// Serie seguite nelle sorgenti, per gli aggiornamenti.
    pub follows: Vec<servers::Follow>,
}

/// Lingua preferita per sorgenti e capitoli: «it» se non scelta, vuota = tutte.
#[derive(Debug, Clone, PartialEq)]
pub struct Lang(pub String);

impl Default for Lang {
    fn default() -> Lang {
        Lang("it".into())
    }
}

/// Scappa tabulazioni, a capo e barre inverse (testo delle note).
fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "")
}
fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        o.push(match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some(x) => x,
                None => break,
            },
            (c, _) => c,
        });
    }
    o
}

impl Shelf {
    /// Impostazioni di una sorgente (quelle predefinite, con la lingua scelta, se mai toccate).
    pub fn settings(&self, id: &str) -> servers::Settings {
        self.servers.iter().find(|s| s.0 == id).map(|s| s.1.clone()).unwrap_or_else(|| servers::Settings { lang: self.lang.0.clone(), ..Default::default() })
    }
    pub fn settings_mut(&mut self, id: &str) -> &mut servers::Settings {
        if !self.servers.iter().any(|s| s.0 == id) {
            let d = self.settings(id);
            self.servers.push((id.into(), d));
        }
        &mut self.servers.iter_mut().find(|s| s.0 == id).unwrap().1
    }
    /// Segue (o smette di seguire) una serie di una sorgente.
    pub fn follow(&mut self, server: &str, m: &servers::Manga, on: bool) {
        self.follows.retain(|f| !(f.server == server && f.id == m.id));
        if on {
            self.follows.push(servers::Follow { server: server.into(), id: m.id.clone(), title: m.title.clone(), cover: m.cover.clone(), ..Default::default() });
        }
    }
    pub fn follows(&self, server: &str, id: &str) -> bool {
        self.follows.iter().any(|f| f.server == server && f.id == id)
    }
    pub fn find(&mut self, path: &str) -> Result<&mut Book, String> {
        self.books.iter_mut().find(|b| b.path == path).ok_or_else(|| format!("libro assente / not on shelf: {path}"))
    }
    pub fn get(&self, path: &str) -> Option<&Book> {
        self.books.iter().find(|b| b.path == path)
    }
    /// Il libro sullo scaffale (aggiunto se manca) con titolo, autore e lunghezza aggiornati.
    pub fn ensure(&mut self, path: &str, d: &Doc) -> &mut Book {
        let i = match self.books.iter().position(|b| b.path == path) {
            Some(i) => i,
            None => {
                self.books.push(Book { path: path.into(), ..Default::default() });
                self.books.len() - 1
            }
        };
        let b = &mut self.books[i];
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        (b.title, b.author, b.len) = (clean(&d.title), clean(&d.author), d.len());
        b
    }
    /// Segna il libro come appena aperto.
    pub fn touch(&mut self, path: &str) {
        self.clock += 1;
        let c = self.clock;
        if let Ok(b) = self.find(path) {
            b.opened = c;
        }
    }
    /// La serie `key` (creata se manca).
    pub fn series_mut(&mut self, key: &str) -> &mut Series {
        match self.series.iter().position(|s| s.key == key) {
            Some(i) => &mut self.series[i],
            None => {
                self.series.push(Series { key: key.into(), ..Default::default() });
                self.series.last_mut().unwrap()
            }
        }
    }
    /// Mette o toglie una serie da una categoria (creata al volo).
    pub fn set_category(&mut self, key: &str, cat: &str, on: bool) -> Result<(), String> {
        field(cat, "|")?;
        if on && !self.cats.iter().any(|c| c == cat) {
            self.cats.push(cat.into());
        }
        let s = self.series_mut(key);
        s.cats.retain(|c| c != cat);
        if on {
            s.cats.push(cat.into());
        }
        Ok(())
    }
    /// Il libro è nella raccolta `name` (catalogo, fissa o creata da chi legge)?
    pub fn in_collection(b: &Book, name: &str) -> bool {
        if let Some(c) = CATALOGS.iter().position(|c| *c == name) {
            return catalog(&b.path) == c;
        }
        match name {
            "PDF" => is_pdf(&b.path),
            "Da leggere" => b.want,
            "Finiti" => b.done,
            n => b.colls.iter().any(|c| c == n),
        }
    }
    /// Mette o toglie un libro da una raccolta. Le raccolte create si creano al volo.
    pub fn set_collection(&mut self, path: &str, name: &str, on: bool) -> Result<(), String> {
        field(name, "|")?;
        if CATALOGS.contains(&name) || name == "PDF" {
            return Err(format!("«{name}» si riempie da sola / automatic collection"));
        }
        if !COLLECTIONS.contains(&name) && !self.colls.iter().any(|c| c == name) {
            self.colls.push(name.into());
        }
        let b = self.find(path)?;
        match name {
            "Da leggere" => b.want = on,
            "Finiti" => {
                b.done = on;
                if on {
                    b.want = false;
                }
            }
            n => {
                b.colls.retain(|c| c != n);
                if on {
                    b.colls.push(n.into());
                }
            }
        }
        Ok(())
    }

    /// Righe con tabulazioni: `prefs`, `coll`, `book` seguito dalle sue `note`.
    pub fn to_text(&self) -> String {
        let p = &self.prefs;
        let mut s = format!("prefs\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", p.theme, p.font, p.size, p.spacing, p.justify as u8, p.curl as u8, self.clock, p.hyphen as u8);
        let c = &self.comic;
        s += &format!("comic\t{}\t{}\t{}\t{}\n", c.mode, c.fit, c.double as u8 | (c.cover as u8) << 1 | (c.crop as u8) << 2 | (c.zoom_wide as u8) << 3, c.bg);
        for c in &self.colls {
            s += &format!("coll\t{c}\n");
        }
        for c in &self.cats {
            s += &format!("cat\t{c}\n");
        }
        for x in &self.series {
            s += &format!("serie\t{}\t{}\t{}\n", x.key, x.mode.map_or("-".into(), |m| format!("{m}")), x.cats.join("|"));
        }
        for (k, n, u) in &self.sources {
            s += &format!("source\t{k}\t{n}\t{u}\n");
        }
        if self.lang != Lang::default() {
            s += &format!("lingua\t{}\n", self.lang.0);
        }
        for (id, x) in &self.servers {
            s += &format!("server\t{id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", x.on as u8, esc(&x.lang), x.nsfw as u8, x.saver as u8, esc(&x.url), esc(&x.user), esc(&x.pass), esc(&x.key));
        }
        for f in &self.follows {
            let seen: Vec<String> = f.seen.iter().map(|x| esc(x).replace('|', "\\p")).collect();
            s += &format!("follow\t{}\t{}\t{}\t{}\t{}\n", f.server, esc(&f.id), esc(&f.title), esc(&f.cover), seen.join("|"));
        }
        for b in &self.books {
            let marks: Vec<String> = b.marks.iter().map(|m| format!("{m}")).collect();
            s += &format!("book\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", b.path, b.title, b.author, b.pos, b.len, b.want as u8 | (b.done as u8) << 1, b.opened, marks.join(","), b.colls.join("|"));
            for n in &b.notes {
                s += &format!("note\t{}\t{}\t{}\t{}\n", n.from, n.to, n.color, esc(&n.text));
            }
        }
        s
    }
    /// Le righe rotte si saltano: un libro illeggibile non deve costare tutto lo scaffale.
    pub fn from_text(s: &str) -> Shelf {
        let mut sh = Shelf::default();
        let n = |v: &str| v.parse::<u32>().ok();
        for l in s.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            match f[..] {
                ["prefs", t, fo, si, sp, j, c, clock, ref more @ ..] => {
                    let b = |v: &str, max: usize| n(v).map_or(0, |x| x.min(max as u32 - 1) as u8);
                    sh.prefs = Prefs { theme: b(t, THEMES.len()), font: b(fo, FONTS.len()), size: b(si, SIZES.len()), spacing: b(sp, SPACINGS.len()), justify: j == "1", curl: c == "1", hyphen: more.first() != Some(&"0") };
                    sh.clock = n(clock).unwrap_or(0);
                }
                ["comic", m, f, fl, bg] => {
                    let fl = n(fl).unwrap_or(7);
                    sh.comic = ComicPrefs { mode: n(m).unwrap_or(1).min(3) as u8, fit: n(f).unwrap_or(0).min(3) as u8, double: fl & 1 != 0, cover: fl & 2 != 0, crop: fl & 4 != 0, zoom_wide: fl & 8 != 0, bg: n(bg).unwrap_or(0).min(BACKGROUNDS.len() as u32 - 1) as u8 };
                }
                ["coll", c] if !c.is_empty() => sh.colls.push(c.into()),
                ["cat", c] if !c.is_empty() => sh.cats.push(c.into()),
                ["serie", key, m, cats] => sh.series.push(Series { key: key.into(), mode: n(m).map(|m| m.min(3) as u8), cats: cats.split('|').filter(|c| !c.is_empty()).map(String::from).collect() }),
                ["source", k, nm, u] => sh.sources.push((k.into(), nm.into(), u.into())),
                ["lingua", l] => sh.lang = Lang(l.into()),
                ["server", id, on, lang, nsfw, saver, url, user, pass, key] => sh.servers.push((id.into(), servers::Settings { on: on != "0", lang: unesc(lang), nsfw: nsfw == "1", saver: saver == "1", url: unesc(url), user: unesc(user), pass: unesc(pass), key: unesc(key) })),
                ["follow", sv, id, title, cover, seen] => sh.follows.push(servers::Follow { server: sv.into(), id: unesc(id), title: unesc(title), cover: unesc(cover), seen: seen.split('|').filter(|x| !x.is_empty()).map(|x| unesc(&x.replace("\\p", "|"))).collect(), fresh: Vec::new() }),
                ["book", path, title, author, pos, len, flags, opened, marks, colls] => {
                    let (Some(pos), Some(len), Some(fl), Some(opened)) = (n(pos), n(len), n(flags), n(opened)) else { continue };
                    let mut marks: Vec<u32> = marks.split(',').filter_map(n).collect();
                    marks.sort_unstable();
                    marks.dedup();
                    let colls = colls.split('|').filter(|c| !c.is_empty()).map(String::from).collect();
                    sh.books.push(Book { path: path.into(), title: title.into(), author: author.into(), pos, len, marks, notes: Vec::new(), want: fl & 1 != 0, done: fl & 2 != 0, opened, colls });
                }
                ["note", a, b, c, ref t @ ..] => {
                    if let (Some(from), Some(to), Some(color), Some(bk)) = (n(a), n(b), n(c), sh.books.last_mut()) {
                        bk.notes.push(Note { from, to, color: color.min(COLORS.len() as u32 - 1) as u8, text: unesc(&t.join("\t")) });
                    }
                }
                _ => {}
            }
        }
        sh
    }
}

// ---- strumenti MCP ----

fn load(s: &State, path: &str) -> Result<Doc, String> {
    let bytes = match builtin_bytes(path) {
        Some(b) => b.to_vec(),
        None => (s.load)(path).ok_or_else(|| format!("file illeggibile / cannot read {path}"))?,
    };
    let ld = s.load;
    open(path, &bytes, &mut |p| ld(p))
}

/// Il libro con il documento; lo mette sullo scaffale se manca.
fn book<'a>(s: &'a mut State, a: &Value) -> Result<(Doc, &'a mut Book), String> {
    let path = field(text(a, "path")?, "")?;
    let d = load(s, path)?;
    let b = s.shelf.ensure(path, &d);
    Ok((d, b))
}

/// Blocchi in pagine per gli agenti: circa 1800 caratteri, nuova pagina a ogni pagina PDF.
pub fn agent_pages(d: &Doc) -> Vec<usize> {
    let mut v = alloc::vec![0];
    let mut n = 0;
    for (i, b) in d.blocks.iter().enumerate() {
        if i > 0 && (n > 1800 || matches!(b.kind, Kind::Page(_)) && n > 0) {
            v.push(i);
            n = 0;
        }
        n += b.chars();
    }
    v
}

/// Un blocco come Markdown (per gli agenti).
fn md(b: &Block) -> String {
    let t = b.text();
    match b.kind {
        Kind::H(l) => format!("{} {t}", "#".repeat(l as usize)),
        Kind::Item(d, 0) => format!("{}- {t}", "  ".repeat(d as usize)),
        Kind::Item(d, n) => format!("{}{n}. {t}", "  ".repeat(d as usize)),
        Kind::Quote => format!("> {t}"),
        Kind::Code => format!("```\n{t}\n```"),
        Kind::Row(_) => {
            let mut s = String::from("|");
            for sp in &b.spans {
                if sp.st & doc::CELL != 0 && s.len() > 1 {
                    s += " |";
                }
                s += " ";
                s += &sp.text;
            }
            s + " |"
        }
        Kind::Image(_) => format!("[immagine: {t}]"),
        Kind::Rule => "---".into(),
        Kind::Page(n) => format!("— pagina {n} —"),
        Kind::P => t,
    }
}

fn list(s: &mut State, a: &Value) -> Result<String, String> {
    let coll = a.get("collection").str();
    let pick = |k: &str, names: &[&str]| -> Result<u8, String> {
        match a.get(k).str() {
            None => Ok(0),
            Some(v) => names.iter().position(|n| n.eq_ignore_ascii_case(v)).map(|i| i as u8).ok_or_else(|| format!("{k}: {}", names.join(", "))),
        }
    };
    let (sort, filter) = (pick("sort", &SORTS)?, pick("filter", &FILTERS)?);
    let paths = builtin().into_iter().chain(s.shelf.books.iter().map(|b| b.path.clone())).collect::<Vec<_>>();
    for p in &paths {
        if s.shelf.get(p).is_none() {
            if let Ok(d) = load(s, p) {
                s.shelf.ensure(p, &d);
            }
        }
    }
    let mut books: Vec<&Book> = s.shelf.books.iter().filter(|b| coll.is_none_or(|c| Shelf::in_collection(b, c)) && keep(b, filter)).collect();
    books.sort_by(|x, y| order(x, y, sort));
    let mut out = String::new();
    for b in books {
        let fl = [(b.want, " · da leggere"), (b.done, " · finito")].iter().filter(|f| f.0).map(|f| f.1).collect::<String>();
        out += &format!("{}\t{} — {}\t{}%{fl}\t{}\n", b.path, b.title, b.author, b.progress(), CATALOGS[catalog(&b.path)]);
    }
    let colls: Vec<&str> = COLLECTIONS.iter().copied().chain(s.shelf.colls.iter().map(|c| c.as_str())).collect();
    Ok(format!("{}raccolte / collections: {}", if out.is_empty() { "nessun libro / no books\n".into() } else { out }, colls.join(", ")))
}

fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let (d, b) = book(s, a)?;
    if let Some(t) = a.get("title").str() {
        b.title = t.replace(['\t', '\n', '\r'], " ");
    }
    if let Some(t) = a.get("author").str() {
        b.author = t.replace(['\t', '\n', '\r'], " ");
    }
    Ok(format!("{} — {}: {} pagine, {} min / pages, minutes", b.title, b.author, agent_pages(&d).len(), d.minutes(0, d.len())))
}

fn remove(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let n = s.shelf.books.len();
    s.shelf.books.retain(|b| b.path != path);
    if n == s.shelf.books.len() {
        return Err(format!("libro assente / not on shelf: {path}"));
    }
    Ok("tolto / removed".into())
}

fn read(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?.to_string();
    let (d, b) = book(s, a)?;
    let pages = agent_pages(&d);
    let mut pos = b.pos;
    if let Some(n) = int(a, "page") {
        pos = d.at(pages[n.clamp(0, pages.len() as i64 - 1) as usize]);
    } else if let Some(p) = a.get("percent").num() {
        pos = (d.len() as f64 * p.clamp(0.0, 100.0) / 100.0) as u32;
    } else if let Some(c) = int(a, "chapter") {
        let t = d.toc.get(c.max(0) as usize).ok_or("capitolo assente / no such chapter")?;
        pos = d.at(t.block as usize);
    }
    let pg = pages.partition_point(|&p| d.at(p) <= pos).saturating_sub(1);
    let end = pages.get(pg + 1).copied().unwrap_or(d.blocks.len());
    b.pos = d.at(pages[pg]);
    if pg + 1 == pages.len() {
        b.done = true;
        b.want = false;
    }
    let (pct, chap) = (b.progress(), d.chapter(b.pos).map_or(String::new(), |c| format!(" · {}", d.toc[c].title)));
    let left = d.minutes(b.pos, d.len());
    s.shelf.touch(&path);
    let body: Vec<String> = d.blocks[pages[pg]..end].iter().map(md).collect();
    Ok(format!("[{}/{} · {pct}%{chap} · {left} min alla fine]\n{}", pg + 1, pages.len(), body.join("\n\n")))
}

fn toc(s: &mut State, a: &Value) -> Result<String, String> {
    let (d, _) = book(s, a)?;
    let pages = agent_pages(&d);
    Ok(d.toc.iter().enumerate().map(|(i, t)| format!("{i}\t{}{}\tpag. {}\n", "  ".repeat(t.level.saturating_sub(1) as usize), t.title, pages.partition_point(|&p| p <= t.block as usize))).collect::<String>() + if d.toc.is_empty() { "nessun indice / no table of contents" } else { "" })
}

fn search(s: &mut State, a: &Value) -> Result<String, String> {
    let q = text(a, "query")?.to_string();
    let (d, _) = book(s, a)?;
    let pages = agent_pages(&d);
    let r = d.find(&q, int(a, "max").unwrap_or(20).clamp(1, 200) as usize);
    if r.is_empty() {
        return Ok(format!("«{q}»: nessun risultato / no results"));
    }
    Ok(r.iter().map(|(at, ctx)| format!("@{at}\tpag. {}\t{ctx}\n", pages.partition_point(|&p| d.at(p) <= *at))).collect())
}

fn mark(s: &mut State, a: &Value) -> Result<String, String> {
    let (_, b) = book(s, a)?;
    let at = int(a, "at").map_or(b.pos, |p| p.clamp(0, b.len as i64) as u32);
    let on = b.toggle_mark(at);
    Ok(format!("segnalibro {} @{at} / bookmark; segnalibri: {:?}", if on { "messo" } else { "tolto" }, b.marks))
}

fn color(a: &Value) -> Result<u8, String> {
    match a.get("color").str() {
        None => Ok(0),
        Some(c) => COLORS.iter().position(|k| k.1 == c).map(|i| i as u8).ok_or_else(|| format!("colore: {} / color", COLORS.map(|k| k.1).join(", "))),
    }
}

fn highlight(s: &mut State, a: &Value) -> Result<String, String> {
    let col = color(a)?;
    let (d, b) = book(s, a)?;
    let (from, to) = match (a.get("quote").str(), int(a, "from"), int(a, "to")) {
        (Some(q), _, _) => {
            let at = d.find(q, 1).first().ok_or_else(|| format!("«{q}» non c'è / not found"))?.0;
            (at, at + q.chars().count() as u32)
        }
        (None, Some(f), Some(t)) if t > f && f >= 0 => (f as u32, (t as u32).min(d.len())),
        _ => return Err("serve 'quote' oppure 'from' e 'to' / need quote or from+to".into()),
    };
    let i = b.highlight(from, to, col);
    if let Some(n) = a.get("note").str() {
        b.notes[i].text = n.into();
    }
    Ok(format!("sottolineatura {i} ({}): «{}»", COLORS[col as usize].1, d.slice(from, to)))
}

fn unhighlight(s: &mut State, a: &Value) -> Result<String, String> {
    let i = int(a, "index").ok_or("manca 'index' / missing 'index'")?;
    let (_, b) = book(s, a)?;
    if !(0..b.notes.len() as i64).contains(&i) {
        return Err(format!("sottolineatura {i} assente / no highlight {i}"));
    }
    b.notes.remove(i as usize);
    Ok("tolta / removed".into())
}

fn notes(s: &mut State, a: &Value) -> Result<String, String> {
    let (d, b) = book(s, a)?;
    let mut o = format!("segnalibri / bookmarks: {}\n", b.marks.iter().map(|m| format!("@{m} ({}%)", *m as u64 * 100 / d.len().max(1) as u64)).collect::<Vec<_>>().join(", "));
    for (i, n) in b.notes.iter().enumerate() {
        o += &format!("{i}\t{}\t@{}\t«{}»{}\n", COLORS[n.color as usize].1, n.from, d.slice(n.from, n.to), if n.text.is_empty() { String::new() } else { format!("\tnota: {}", n.text) });
    }
    Ok(o)
}

fn collection(s: &mut State, a: &Value) -> Result<String, String> {
    let name = field(text(a, "name")?, "|")?.to_string();
    let on = !matches!(a.get("on"), Value::Bool(false));
    match a.get("path").str() {
        Some(_) => {
            let path = book(s, a)?.1.path.clone();
            s.shelf.set_collection(&path, &name, on)?;
            Ok(format!("{path}: {} «{name}»", if on { "aggiunto a" } else { "tolto da" }))
        }
        None if on => {
            if COLLECTIONS.contains(&name.as_str()) || s.shelf.colls.contains(&name) {
                return Err(format!("«{name}» esiste già / exists"));
            }
            s.shelf.colls.push(name.clone());
            Ok(format!("raccolta «{name}» creata / created"))
        }
        None => {
            s.shelf.colls.retain(|c| *c != name);
            for b in &mut s.shelf.books {
                b.colls.retain(|c| *c != name);
            }
            Ok(format!("raccolta «{name}» eliminata / deleted"))
        }
    }
}

fn prefs(s: &mut State, a: &Value) -> Result<String, String> {
    let p = &mut s.shelf.prefs;
    let pick = |k: &str, names: &[&str]| -> Result<Option<u8>, String> {
        match a.get(k).str() {
            None => Ok(None),
            Some(v) => names.iter().position(|n| n.eq_ignore_ascii_case(v)).map(|i| Some(i as u8)).ok_or_else(|| format!("{k}: {}", names.join(", "))),
        }
    };
    p.theme = pick("theme", &THEMES)?.unwrap_or(p.theme);
    p.font = pick("font", &FONTS)?.unwrap_or(p.font);
    p.spacing = pick("spacing", &SPACINGS)?.unwrap_or(p.spacing);
    if let Some(n) = int(a, "size") {
        p.size = n.clamp(0, SIZES.len() as i64 - 1) as u8;
    }
    if let Value::Bool(j) = a.get("justify") {
        p.justify = *j;
    }
    if let Some(t) = pick("turn", &["scorri", "arriccia"])? {
        p.curl = t == 1;
    }
    if let Value::Bool(h) = a.get("hyphenate") {
        p.hyphen = *h;
    }
    Ok(format!("tema {}, carattere {}, corpo {} ({} pt), interlinea {}, giustificato {}, voltapagina {}, sillabazione {}", THEMES[p.theme as usize], FONTS[p.font as usize], p.size, SIZES[p.size as usize], SPACINGS[p.spacing as usize], p.justify, if p.curl { "arriccia" } else { "scorri" }, p.hyphen))
}

// ---- fumetti

fn comic_of(s: &State, path: &str) -> Result<comics::Comic, String> {
    let b = (s.load)(path).ok_or_else(|| format!("file illeggibile / cannot read {path}"))?;
    comics::open(path, &b)
}

/// Modo di lettura di un fumetto: della serie, dichiarato (manga), webtoon se le pagine sono
/// strisce lunghe, altrimenti quello predefinito.
pub fn mode_for(sh: &Shelf, path: &str, c: &comics::Comic) -> comics::Mode {
    let key = comics::series_key(path);
    if let Some(m) = sh.series.iter().find(|x| x.key == key).and_then(|x| x.mode) {
        return comics::Mode::from(m);
    }
    let tall = c.pages.iter().take(4).filter_map(|p| comics::dims(p)).filter(|d| d.1 > d.0 * 2).count();
    match c.rtl {
        Some(true) => comics::Mode::Rtl,
        _ if tall >= 2 || (tall == 1 && c.pages.len() == 1) => comics::Mode::Webtoon,
        Some(false) => comics::Mode::Ltr,
        None => comics::Mode::from(sh.comic.mode),
    }
}

fn comic(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?.to_string();
    let c = comic_of(s, &path)?;
    let n = c.pages.len() as u32;
    if let Some(m) = a.get("mode").str() {
        let i = comics::MODES.iter().position(|x| x.eq_ignore_ascii_case(m)).ok_or_else(|| format!("mode: {}", comics::MODES.join(", ")))?;
        s.shelf.series_mut(&comics::series_key(&path)).mode = Some(i as u8);
    }
    let mode = mode_for(&s.shelf, &path, &c);
    let d = Doc::named(&c.title, &c.writer);
    s.shelf.ensure(&path, &d);
    s.shelf.touch(&path);
    let b = s.shelf.find(&path)?;
    b.len = n;
    if let Some(p) = int(a, "page") {
        b.pos = p.clamp(0, n as i64 - 1) as u32;
    }
    if matches!(a.get("mark"), Value::Bool(true)) {
        let at = b.pos;
        b.toggle_mark(at);
    }
    b.pos = b.pos.min(n - 1);
    if b.pos + 1 == n {
        (b.done, b.want) = (true, false);
    }
    let pg = b.pos as usize;
    let wide: Vec<bool> = c.pages.iter().map(|p| comics::dims(p).is_some_and(|d| d.0 > d.1)).collect();
    let sp = comics::spreads(&wide, s.shelf.comic.double && mode.paged(), s.shelf.comic.cover);
    let group = &sp[comics::spread_of(&sp, pg)];
    let (w, h) = comics::dims(&c.pages[pg]).unwrap_or((0, 0));
    let marks: Vec<String> = s.shelf.get(&path).map(|b| b.marks.iter().map(|m| format!("{}", m + 1)).collect()).unwrap_or_default();
    Ok(format!(
        "{}\npagina {}/{n} ({w}×{h}{}) · modo {} · a schermo {:?} (da sinistra) · segnalibri: {}",
        comics::describe(&c),
        pg + 1,
        if wide[pg] { ", doppia" } else { "" },
        comics::MODES[mode as usize],
        comics::on_screen(group, mode).iter().map(|p| p + 1).collect::<Vec<_>>(),
        if marks.is_empty() { "nessuno".into() } else { marks.join(", ") }
    ))
}

fn series(s: &mut State, a: &Value) -> Result<String, String> {
    if let (Some(k), Some(c)) = (a.get("series").str(), a.get("category").str()) {
        s.shelf.set_category(k, c, !matches!(a.get("on"), Value::Bool(false)))?;
    }
    let mut keys: Vec<String> = s.shelf.books.iter().filter(|b| catalog(&b.path) == 2).map(|b| comics::series_key(&b.path)).collect();
    keys.extend(s.shelf.series.iter().map(|x| x.key.clone()));
    keys.sort_by(|a, b| comics::natural(a, b));
    keys.dedup();
    let mut o = String::new();
    for k in keys {
        let ch: Vec<&Book> = s.shelf.books.iter().filter(|b| catalog(&b.path) == 2 && comics::series_key(&b.path) == k).collect();
        let cats = s.shelf.series.iter().find(|x| x.key == k).map_or(String::new(), |x| x.cats.join(", "));
        o += &format!("{k}\t{} capitoli, {} da leggere\t{cats}\n", ch.len(), ch.iter().filter(|b| !b.done).count());
        for b in ch {
            o += &format!("  {}\t{}\t{}\n", b.path, b.title, if b.done { "letto".into() } else { format!("pag. {}/{}", b.pos + 1, b.len) });
        }
    }
    Ok(o + &format!("categorie / categories: {}", s.shelf.cats.join(", ")))
}

fn source_of(s: &State, a: &Value) -> alloc::boxed::Box<dyn opds::Source> {
    let kind = a.get("source").str().unwrap_or("Prova");
    match s.shelf.sources.iter().find(|x| x.1 == kind) {
        Some((k, n, u)) => opds::make(k, n, u),
        None => opds::make(kind, kind, a.get("server").str().unwrap_or("")),
    }
}

/// Il server MCP non va in rete: risponde solo il catalogo di prova.
fn no_net(url: &str) -> Result<Vec<u8>, String> {
    Err(format!("rete non disponibile da qui: {url} / no network"))
}

fn opds_browse(s: &mut State, a: &Value) -> Result<String, String> {
    let src = source_of(s, a);
    let mut url = a.get("url").str().map_or_else(|| src.start(), String::from);
    let mut net = no_net;
    if let Some(q) = a.get("query").str() {
        url = src.feed(&url, &mut net)?.search(q).ok_or("il catalogo non ha la ricerca / no search")?;
    }
    let f = src.feed(&url, &mut net)?;
    let mut o = format!("{} — {} voci\n", f.title, f.entries.len());
    for e in &f.entries {
        let what = match (e.acquisition(), e.navigation()) {
            (Some(l), _) => format!("scarica: {}", l.href),
            (None, Some(l)) => format!("apri: {}", l.href),
            _ => String::new(),
        };
        o += &format!("{}{}\t{}\t{what}\n", e.title, if e.authors.is_empty() { String::new() } else { format!(" — {}", e.authors.join(", ")) }, e.categories.join(", "));
    }
    Ok(o + &f.next().map_or(String::new(), |n| format!("pagina dopo: {n}")))
}

fn download(s: &mut State, a: &Value) -> Result<String, String> {
    let url = text(a, "url")?.to_string();
    let src = source_of(s, a);
    let dir = a.get("dir").str().unwrap_or("Fumetti").trim_end_matches('/').to_string();
    let mut q = opds::Queue::default();
    q.push(&url, &url);
    let (save, mut path) = (s.save, String::new());
    q.step(&*src, &mut no_net, &mut |p, b| {
        path = format!("{dir}/{p}");
        save(&path, b)
    });
    match &q.items[0].state {
        opds::State::Done(n) => {
            let c = comic_of(s, &path).ok();
            let d = Doc::named(&c.as_ref().map_or_else(|| stem(&path).into(), |c| c.title.clone()), "");
            s.shelf.ensure(&path, &d).len = c.map_or(0, |c| c.pages.len() as u32);
            Ok(format!("scaricato in {path} ({} kB)", n / 1024))
        }
        opds::State::Failed(e) => Err(e.clone()),
        opds::State::Waiting => Err("non partito".into()),
    }
}

// ---- sorgenti (servers) ----

fn server_of(a: &Value) -> Result<alloc::boxed::Box<dyn servers::Server>, String> {
    let id = a.get("server").str().unwrap_or("prova").to_lowercase();
    servers::server(&id).ok_or_else(|| format!("sorgenti / sources: {}", servers::IDS.join(", ")))
}

fn manga_lines(o: &mut String, list: &[servers::Manga]) {
    for m in list {
        *o += &format!("{}\t{}{}\t{}\n", m.id, m.title, if m.authors.is_empty() { String::new() } else { format!(" — {}", m.authors.join(", ")) }, m.genres.join(", "));
    }
}

fn sources(s: &mut State, a: &Value) -> Result<String, String> {
    if let Some(l) = a.get("lang").str() {
        s.shelf.lang = Lang(l.into());
    }
    let lang = s.shelf.lang.0.clone();
    let mut o = format!("lingua / language: {}\n", if lang.is_empty() { "tutte" } else { lang.as_str() });
    for srv in servers::all() {
        let i = srv.info();
        if !servers::speaks(&i, &lang) {
            continue;
        }
        let st = s.shelf.settings(i.id);
        let kind = match i.kind {
            servers::Kind::Official => "ufficiale",
            servers::Kind::Mine => "tuo server",
            servers::Kind::Catalog => "catalogo OPDS",
            servers::Kind::Demo => "prova",
        };
        o += &format!("{}\t{}\t{kind}\t{}\t{}{}{}\n", i.id, i.name, if st.on { "attiva" } else { "spenta" }, i.about, if i.needs_url { format!(" [indirizzo: {}]", if st.url.is_empty() { "da scrivere" } else { st.url.as_str() }) } else { String::new() }, if i.nsfw && st.nsfw { " [anche per adulti]" } else { "" });
    }
    Ok(o)
}

fn source_settings(s: &mut State, a: &Value) -> Result<String, String> {
    let i = server_of(a)?.info();
    let st = s.shelf.settings_mut(i.id);
    if let Value::Bool(b) = a.get("on") {
        st.on = *b;
    }
    if let Value::Bool(b) = a.get("nsfw") {
        st.nsfw = *b;
    }
    if let Value::Bool(b) = a.get("data_saver") {
        st.saver = *b;
    }
    for (k, f) in [("lang", &mut st.lang), ("url", &mut st.url), ("user", &mut st.user), ("password", &mut st.pass), ("key", &mut st.key)] {
        if let Some(v) = a.get(k).str() {
            *f = v.replace(['\t', '\n'], "");
        }
    }
    Ok(format!("{}: {}, lingua {}, adulti {}, risparmio dati {}{}", i.name, if st.on { "attiva" } else { "spenta" }, if st.lang.is_empty() { "tutte" } else { st.lang.as_str() }, st.nsfw, st.saver, if st.url.is_empty() { String::new() } else { format!(", {}", st.url) }))
}

fn source_browse(s: &mut State, a: &Value) -> Result<String, String> {
    let srv = server_of(a)?;
    let st = s.shelf.settings(srv.info().id);
    let page = a.get("page").num().unwrap_or(0.0) as u32;
    let fetch = s.fetch;
    let mut f = |g: &servers::Get| fetch(g);
    let (what, list) = match a.get("query").str() {
        Some(q) => (format!("«{q}»"), srv.search(&st, q, page, &mut f)?),
        None => {
            let name = a.get("section").str().unwrap_or("In italiano");
            let sec = servers::SECTIONS.iter().find(|x| x.1.eq_ignore_ascii_case(name)).ok_or("section: In italiano, Popolari, Novità")?;
            (String::from(sec.1), srv.browse(&st, sec.0, page, &mut f)?)
        }
    };
    let mut o = format!("{} — {what}: {}\n", srv.info().name, list.len());
    manga_lines(&mut o, &list);
    Ok(o)
}

fn source_manga(s: &mut State, a: &Value) -> Result<String, String> {
    let srv = server_of(a)?;
    let i = srv.info();
    let id = text(a, "id")?;
    let st = s.shelf.settings(i.id);
    let fetch = s.fetch;
    let mut f = |g: &servers::Get| fetch(g);
    let m = srv.details(&st, id, &mut f)?;
    let ch = srv.chapters(&st, id, &mut f)?;
    if let Value::Bool(on) = a.get("follow") {
        s.shelf.follow(i.id, &m, *on);
        if *on {
            if let Some(fw) = s.shelf.follows.last_mut() {
                fw.update(&ch);
            }
        }
    }
    let mut o = format!("{}\n{}\n{} {}\n{}\n{} capitoli{}\n", m.title, m.authors.join(", "), m.status, m.genres.join(", "), m.summary, ch.len(), if st.lang.is_empty() { String::new() } else { format!(" in {}", st.lang) });
    for c in &ch {
        o += &format!("{}\t{}\t{}\t{}{}\n", c.id, c.label(), c.date, c.group, if c.external.is_empty() { String::new() } else { format!(" (sul sito dell'editore: {})", c.external) });
    }
    if s.shelf.follows(i.id, id) {
        o += "seguito: gli aggiornamenti arrivano nelle Novità\n";
    }
    Ok(o)
}

/// Scarica un capitolo da una sorgente, pagina per pagina, con le pause chieste dall'API.
fn source_download(s: &mut State, a: &Value) -> Result<String, String> {
    let srv = server_of(a)?;
    let i = srv.info();
    let (id, cid) = (text(a, "manga")?, text(a, "chapter")?);
    let st = s.shelf.settings(i.id);
    let (fetch, wait, save) = (s.fetch, s.wait, s.save);
    let mut f = |g: &servers::Get| fetch(g);
    let m = srv.details(&st, id, &mut f)?;
    let ch = srv.chapters(&st, id, &mut f)?;
    let c = ch.iter().find(|c| c.id == cid || c.number == cid).ok_or("capitolo non trovato / chapter not found")?;
    let mut q = servers::Jobs::default();
    q.push(servers::Job::new(i.id, &m, c, i.books));
    let dir = if i.books { "Libri" } else { "Fumetti" };
    let shelf = s.shelf.clone();
    let (mut now, mut path) = (0u64, String::new());
    while q.waiting() > 0 {
        q.step(now, &|id| shelf.settings(id), &mut f, &mut |j, b| {
            path = format!("{dir}/{}", j.dest);
            save(&path, b)
        });
        wait(i.gap_ms as u64);
        now += i.gap_ms as u64;
    }
    match &q.items[0].state {
        servers::JobState::Done(n) => {
            let d = Doc::named(&c.label(), &m.authors.join(", "));
            s.shelf.ensure(&path, &d).len = c.pages;
            Ok(format!("scaricato in {path} ({} kB)", n / 1024))
        }
        servers::JobState::Failed(e) => Err(e.clone()),
        _ => Err("non finito".into()),
    }
}

fn comic_prefs(s: &mut State, a: &Value) -> Result<String, String> {
    let c = &mut s.shelf.comic;
    let pick = |k: &str, names: &[&str]| -> Result<Option<u8>, String> {
        match a.get(k).str() {
            None => Ok(None),
            Some(v) => names.iter().position(|n| n.eq_ignore_ascii_case(v)).map(|i| Some(i as u8)).ok_or_else(|| format!("{k}: {}", names.join(", "))),
        }
    };
    c.mode = pick("mode", &comics::MODES)?.unwrap_or(c.mode);
    c.fit = pick("fit", &comics::FITS)?.unwrap_or(c.fit);
    c.bg = pick("background", &BACKGROUNDS.map(|b| b.0))?.unwrap_or(c.bg);
    for (k, v) in [("double", &mut c.double), ("cover_alone", &mut c.cover), ("crop", &mut c.crop), ("landscape_zoom", &mut c.zoom_wide)] {
        if let Value::Bool(b) = a.get(k) {
            *v = *b;
        }
    }
    Ok(format!("modo {}, adatta a {}, due pagine {}, copertina sola {}, rifilo margini {}, sfondo {}, pagine larghe a tutta altezza {}", comics::MODES[c.mode as usize], comics::FITS[c.fit as usize], c.double, c.cover, c.crop, BACKGROUNDS[c.bg as usize].0, c.zoom_wide))
}

macro_rules! schema {
    ($($extra:literal),*) => { concat!(r#"{"type":"object","properties":{"path":{"type":"string"}"#, $(",", $extra,)* r#"},"required":["path"]}"#) };
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "biblioteca_list", desc: "Libri (compresi manuali ed esempi) con avanzamento e catalogo; 'collection' filtra per catalogo (Libri, Documenti, Fumetti e Manga, Riviste, Manuali di HaikuOS) o raccolta, 'sort' (Recenti, Titolo, Autore, Avanzamento), 'filter' (Tutti, Da iniziare, In corso, Finiti) / List books", schema: r#"{"type":"object","properties":{"collection":{"type":"string"},"sort":{"type":"string"},"filter":{"type":"string"}}}"#, run: list },
        Tool { name: "biblioteca_add", desc: "Mette un libro (EPUB, PDF, Markdown, testo) sullo scaffale / Add a book", schema: schema!(r#""title":{"type":"string"}"#, r#""author":{"type":"string"}"#), run: add },
        Tool { name: "biblioteca_remove", desc: "Toglie un libro dallo scaffale (il file resta) / Remove a book", schema: schema!(), run: remove },
        Tool { name: "biblioteca_read", desc: "Legge una pagina (da 0), una percentuale o un capitolo dell'indice e ricorda la posizione; senza argomenti la pagina corrente / Read", schema: schema!(r#""page":{"type":"integer"}"#, r#""percent":{"type":"number"}"#, r#""chapter":{"type":"integer"}"#), run: read },
        Tool { name: "biblioteca_toc", desc: "Indice del libro con il numero di pagina / Table of contents", schema: schema!(), run: toc },
        Tool { name: "biblioteca_search", desc: "Cerca nel libro: posizione (@n), pagina e contesto / Search in book", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"query":{"type":"string"},"max":{"type":"integer"}},"required":["path","query"]}"#, run: search },
        Tool { name: "biblioteca_mark", desc: "Mette o toglie un segnalibro (alla posizione 'at' o a quella corrente) / Toggle bookmark", schema: schema!(r#""at":{"type":"integer"}"#), run: mark },
        Tool { name: "biblioteca_highlight", desc: "Sottolinea una frase ('quote') o un tratto ('from','to'), con colore (giallo, verde, blu, rosa, viola) e nota / Highlight", schema: schema!(r#""quote":{"type":"string"}"#, r#""from":{"type":"integer"}"#, r#""to":{"type":"integer"}"#, r#""color":{"type":"string"}"#, r#""note":{"type":"string"}"#), run: highlight },
        Tool { name: "biblioteca_unhighlight", desc: "Toglie la sottolineatura numero 'index' / Remove highlight", schema: schema!(r#""index":{"type":"integer"}"#), run: unhighlight },
        Tool { name: "biblioteca_notes", desc: "Segnalibri, sottolineature e note del libro / Bookmarks, highlights, notes", schema: schema!(), run: notes },
        Tool { name: "biblioteca_collection", desc: "Raccolte: con 'path' mette/toglie il libro ('on'), senza crea/elimina la raccolta. Da leggere e Finiti comprese / Collections", schema: r#"{"type":"object","properties":{"name":{"type":"string"},"path":{"type":"string"},"on":{"type":"boolean"}},"required":["name"]}"#, run: collection },
        Tool { name: "biblioteca_comic", desc: "Apre un fumetto (CBZ, EPUB a immagini, PDF di scansioni): titolo, serie, pagine, modo di lettura e pagine a schermo; 'page' (da 0) sposta e ricorda, 'mode' (Da destra a sinistra, Da sinistra a destra, Verticale, Webtoon) vale per la serie, 'mark' mette/toglie il segnalibro / Open a comic", schema: schema!(r#""page":{"type":"integer"}"#, r#""mode":{"type":"string"}"#, r#""mark":{"type":"boolean"}"#), run: comic },
        Tool { name: "biblioteca_series", desc: "Serie di fumetti con capitoli letti e da leggere e categorie; con 'series' e 'category' mette (o toglie con on=false) la serie nella categoria / Comic series", schema: r#"{"type":"object","properties":{"series":{"type":"string"},"category":{"type":"string"},"on":{"type":"boolean"}}}"#, run: series },
        Tool { name: "biblioteca_opds", desc: "Sfoglia un catalogo OPDS: 'source' (Prova = catalogo di prova senza rete, OPDS, Komga, Kavita o il nome di una fonte salvata), 'url' del feed, 'query' per cercare. Niente siti pirata / Browse an OPDS catalog", schema: r#"{"type":"object","properties":{"source":{"type":"string"},"server":{"type":"string"},"url":{"type":"string"},"query":{"type":"string"}}}"#, run: opds_browse },
        Tool { name: "biblioteca_download", desc: "Scarica un fumetto da un catalogo ('url' di acquisizione) nella cartella 'dir' (predefinita Fumetti), dentro la cartella della sua serie / Download", schema: r#"{"type":"object","properties":{"url":{"type":"string"},"source":{"type":"string"},"dir":{"type":"string"}},"required":["url"]}"#, run: download },
        Tool { name: "biblioteca_comic_prefs", desc: "Lettore di fumetti: mode predefinito, fit (Schermo, Larghezza, Altezza, Originale), background (Nero, Grigio, Bianco), double, cover_alone, crop (rifilo dei margini), landscape_zoom / Comic reader prefs", schema: r#"{"type":"object","properties":{"mode":{"type":"string"},"fit":{"type":"string"},"background":{"type":"string"},"double":{"type":"boolean"},"cover_alone":{"type":"boolean"},"crop":{"type":"boolean"},"landscape_zoom":{"type":"boolean"}}}"#, run: comic_prefs },
        Tool { name: "biblioteca_sources", desc: "Sorgenti di fumetti e manga (MangaDex, Komga, Kavita, Suwayomi, Project Gutenberg, OPDS, catalogo di prova) filtrate per lingua; 'lang' cambia il filtro (it predefinito, vuoto = tutte). Solo fornitori ufficiali o tuoi / Comic sources", schema: r#"{"type":"object","properties":{"lang":{"type":"string"}}}"#, run: sources },
        Tool { name: "biblioteca_source_settings", desc: "Impostazioni di una sorgente: on, lang (lingua dei capitoli), nsfw, data_saver, url, user, password, key / Source settings", schema: r#"{"type":"object","properties":{"server":{"type":"string"},"on":{"type":"boolean"},"lang":{"type":"string"},"nsfw":{"type":"boolean"},"data_saver":{"type":"boolean"},"url":{"type":"string"},"user":{"type":"string"},"password":{"type":"string"},"key":{"type":"string"}},"required":["server"]}"#, run: source_settings },
        Tool { name: "biblioteca_source_browse", desc: "Sfoglia una sorgente: 'section' (In italiano, Popolari, Novità) o 'query'; 'page' da 0. Dà id e titoli / Browse a source", schema: r#"{"type":"object","properties":{"server":{"type":"string"},"section":{"type":"string"},"query":{"type":"string"},"page":{"type":"integer"}},"required":["server"]}"#, run: source_browse },
        Tool { name: "biblioteca_source_manga", desc: "Scheda di un manga di una sorgente con i capitoli nella lingua scelta; 'follow' lo segue per gli aggiornamenti / Manga details and chapters", schema: r#"{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"string"},"follow":{"type":"boolean"}},"required":["server","id"]}"#, run: source_manga },
        Tool { name: "biblioteca_source_download", desc: "Scarica un capitolo ('chapter': id o numero) di un manga in un CBZ nella cartella Fumetti/<serie> (i libri in Libri), rispettando i limiti della sorgente / Download a chapter", schema: r#"{"type":"object","properties":{"server":{"type":"string"},"manga":{"type":"string"},"chapter":{"type":"string"}},"required":["server","manga","chapter"]}"#, run: source_download },
        Tool { name: "biblioteca_prefs", desc: "Aspetto della lettura (hyphenate = a capo con il trattino): theme (Originale, Quieto, Carta, Deciso, Calmo, Concentrato, Notte), font, size 0-6, spacing (Compatta, Normale, Ampia), justify, turn (scorri, arriccia) / Reading appearance", schema: r#"{"type":"object","properties":{"theme":{"type":"string"},"font":{"type":"string"},"size":{"type":"integer"},"spacing":{"type":"string"},"justify":{"type":"boolean"},"turn":{"type":"string"},"hyphenate":{"type":"boolean"}}}"#, run: prefs },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn call(s: &mut State, name: &str, args: &str) -> Result<String, String> {
        (tools().iter().find(|t| t.name == name).unwrap().run)(s, &parse(args).unwrap())
    }

    #[test]
    fn manuals_complete() {
        extern crate std;
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/manuali");
        for e in std::fs::read_dir(dir).unwrap() {
            let n = e.unwrap().file_name().into_string().unwrap();
            if let Some(m) = n.strip_suffix(".md") {
                assert!(MANUALS.iter().any(|x| x.0 == m), "manca {n} in biblioteca::MANUALS");
            }
        }
        for p in builtin() {
            let d = open(&p, builtin_bytes(&p).unwrap(), &mut |_| None).unwrap();
            assert!(!d.title.is_empty() && d.len() > 50, "{p}");
        }
    }

    #[test]
    fn epub_sample() {
        let d = open("x.epub", SAMPLES[0].1, &mut |_| None).unwrap();
        assert_eq!((d.title.as_str(), d.author.as_str()), ("Le avventure di Pinocchio", "Carlo Collodi"));
        assert!(d.cover.is_some() && d.images.len() == 2);
        let t: Vec<&str> = d.toc.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(t, ["I. Il pezzo di legno", "II. Geppetto", "Nota a questa edizione"]);
        assert_eq!(d.blocks[d.toc[0].block as usize].kind, Kind::H(1));
        assert!(d.blocks.iter().any(|b| matches!(b.kind, Kind::Image(1))));
        assert!(d.blocks.iter().any(|b| b.kind == Kind::Quote));
        assert!(d.blocks.iter().any(|b| matches!(b.kind, Kind::Item(0, 0))));
        assert!(d.blocks.iter().any(|b| b.kind == Kind::Row(true)));
        assert!(d.plain().contains("C’era una volta un pezzo di legno."));
        // collegamento interno risolto a un'ancora
        let link = d.blocks.iter().flat_map(|b| &b.spans).find(|s| !s.link.is_empty()).unwrap();
        assert_eq!(d.anchors.get(&link.link), Some(&d.toc[0].block));
        assert!(d.minutes(0, d.len()) >= 5);
    }

    #[test]
    fn pdf_sample() {
        let d = open("x.pdf", SAMPLES[1].1, &mut |_| None).unwrap();
        assert_eq!(d.title, "Cantico delle creature");
        let k: Vec<Kind> = d.blocks.iter().take(5).map(|b| b.kind).collect();
        assert_eq!(k, [Kind::Page(1), Kind::H(1), Kind::P, Kind::P, Kind::H(2)]);
        assert!(d.blocks[3].text().starts_with("Il Cantico delle creature è uno dei primi") && !d.blocks[3].text().contains('\n'));
        // i versi restano a capo, le strofe sono paragrafi
        let v = d.blocks.iter().find(|b| b.text().starts_with("Altissimu")).unwrap().text();
        assert_eq!(v.lines().count(), 4);
        assert!(d.blocks.iter().any(|b| b.kind == Kind::Page(2)));
        assert_eq!(d.toc.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Cantico delle creature", "Il testo", "Nota"]);
    }

    #[test]
    fn shelf_roundtrip() {
        let mut sh = Shelf::default();
        sh.prefs = Prefs { theme: 2, font: 1, size: 4, spacing: 2, justify: true, curl: true, hyphen: false };
        sh.comic = ComicPrefs { mode: 3, fit: 1, double: false, cover: true, crop: false, bg: 2, zoom_wide: true };
        sh.set_category("/F/Nebbia", "Preferiti", true).unwrap();
        sh.series_mut("/F/Nebbia").mode = Some(0);
        sh.series_mut("/F/Pixel");
        sh.sources.push(("Komga".into(), "Casa".into(), "http://nas:25600".into()));
        sh.colls.push("Estate".into());
        assert_eq!(sh.settings("mangadex").lang, "it", "italiano se non scelto");
        sh.lang = Lang("en".into());
        sh.settings_mut("komga").url = "http://nas:25600".into();
        sh.settings_mut("komga").pass = "a\tb".into();
        sh.settings_mut("mangadex").nsfw = true;
        assert_eq!(sh.settings("mangadex").lang, "en");
        sh.follow("mangadex", &servers::Manga { id: "a1b2".into(), title: "Il gatto".into(), ..Default::default() }, true);
        sh.follows[0].seen = alloc::vec!["c1".into(), "x|y".into()];
        sh.books.push(Book { path: "a.md".into(), title: "A".into(), author: "Io".into(), pos: 5, len: 100, marks: alloc::vec![3, 9], want: true, opened: 4, colls: alloc::vec!["Estate".into()], ..Default::default() });
        sh.books[0].highlight(10, 20, 1);
        sh.books[0].notes[0].text = "riga\tcon\\ tab\ne a capo".into();
        sh.books[0].highlight(15, 30, 3); // si fonde
        sh.books[0].highlight(40, 45, 0);
        assert_eq!(sh.books[0].notes.len(), 2);
        assert_eq!((sh.books[0].notes[0].from, sh.books[0].notes[0].to, sh.books[0].notes[0].color), (10, 30, 3));
        assert_eq!(Shelf::from_text(&sh.to_text()), sh);
        let r = Shelf::from_text("rotta\nbook\tx\n");
        assert!(r.books.is_empty());
        assert!(Shelf::in_collection(&sh.books[0], "Estate") && Shelf::in_collection(&sh.books[0], "Da leggere") && Shelf::in_collection(&sh.books[0], "Libri"));
        assert!(sh.set_collection("a.md", "PDF", true).is_err());
        sh.set_collection("a.md", "Finiti", true).unwrap();
        assert!(sh.books[0].done && !sh.books[0].want && sh.books[0].progress() == 100);
        // le righe vecchie (senza sillabazione) si leggono ancora
        assert!(Shelf::from_text("prefs\t0\t0\t2\t1\t0\t0\t7\n").prefs.hyphen);
    }

    #[test]
    fn source_tools() {
        let mut s = State::default();
        let r = call(&mut s, "biblioteca_sources", "{}").unwrap();
        assert!(r.starts_with("lingua / language: it") && r.contains("mangadex") && r.contains("prova"));
        let r = call(&mut s, "biblioteca_source_browse", r#"{"server":"prova","section":"Popolari"}"#).unwrap();
        assert!(r.contains("Manga"), "{r}");
        assert!(call(&mut s, "biblioteca_source_browse", r#"{"server":"mangadex"}"#).unwrap_err().contains("Rete"));
        let r = call(&mut s, "biblioteca_source_settings", r#"{"server":"komga","url":"http://nas:25600","user":"io","password":"x"}"#).unwrap();
        assert!(r.contains("nas") && !r.contains("x,"));
        assert_eq!(s.shelf.settings("komga").user, "io");
        let manga = opds::resolve(opds::DEMO_URL, "demo:sezione/Manga");
        let r = call(&mut s, "biblioteca_source_manga", &format!(r#"{{"server":"prova","id":"{manga}","follow":true}}"#)).unwrap();
        assert!(r.contains("seguito") && s.shelf.follows.len() == 1 && !s.shelf.follows[0].seen.is_empty());
        let saved = |p: &str, b: &[u8]| p.starts_with("Fumetti/") && b.starts_with(b"PK");
        s.save = saved;
        let first = r.lines().nth(5).unwrap().split('\t').next().unwrap().to_string();
        let r = call(&mut s, "biblioteca_source_download", &format!(r#"{{"server":"prova","manga":"{manga}","chapter":"{first}"}}"#)).unwrap();
        assert!(r.starts_with("scaricato in Fumetti/"), "{r}");
    }

    #[test]
    fn catalogs_sort_filter() {
        for (p, c) in [
            ("biblioteca:manuali/kairos.md", 4),
            ("/Inizio/Documenti/Fumetti/Gatto Nebbia/Capitolo 1.cbz", 2),
            ("/Inizio/Scaricati/x.CBR", 2),
            ("/Inizio/Documenti/Fumetti/Torre", 2),
            ("/Inizio/Documenti/Manga/vol.pdf", 2),
            ("/Inizio/Documenti/Riviste/Haiku 1.pdf", 3),
            ("/Inizio/Scaricati/manuale.pdf", 1),
            ("/Inizio/Documenti/Verbale.docx", 1),
            ("/Inizio/Documenti/Leggimi.txt", 1),
            ("/Inizio/Documenti/Il quaderno.md", 0),
            ("biblioteca:Le avventure di Pinocchio.epub", 0),
        ] {
            assert_eq!(catalog(p), c, "{p}");
        }
        let b = |t: &str, a: &str, pos, opened, done| Book { path: t.into(), title: t.into(), author: a.into(), pos, len: 100, opened, done, ..Default::default() };
        let v = [b("Cap 10", "B", 50, 3, false), b("Cap 2", "A", 0, 0, false), b("Zeta", "C", 100, 9, true)];
        let names = |s: u8, f: u8| {
            let mut x: Vec<&Book> = v.iter().filter(|b| keep(b, f)).collect();
            x.sort_by(|a, b| order(a, b, s));
            x.iter().map(|b| b.title.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(names(0, 0), ["Zeta", "Cap 10", "Cap 2"]);
        assert_eq!(names(1, 0), ["Cap 2", "Cap 10", "Zeta"]);
        assert_eq!(names(2, 0), ["Cap 2", "Cap 10", "Zeta"]);
        assert_eq!(names(3, 0), ["Zeta", "Cap 10", "Cap 2"]);
        assert_eq!((names(0, 1), names(0, 2), names(0, 3)), (alloc::vec!["Cap 2"], alloc::vec!["Cap 10"], alloc::vec!["Zeta"]));
    }

    #[test]
    fn office_documents() {
        let docx = br#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Verbale</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Presenti: </w:t></w:r><w:r><w:t>Ivan &amp; Marta</w:t></w:r></w:p></w:body></w:document>"#;
        let d = open("Verbale.docx", &comics::write_cbz(&[("word/document.xml", docx)]), &mut |_| None).unwrap();
        assert_eq!((d.blocks[0].kind, d.blocks[1].text().as_str(), d.title.as_str()), (Kind::H(1), "Presenti: Ivan & Marta", "Verbale"));
        let odt = br#"<office:document-content><office:body><office:text><text:h text:outline-level="2">Spesa</text:h><text:p>pane<text:s/>e <text:span>latte</text:span></text:p></office:text></office:body></office:document-content>"#;
        let d = open("spesa.odt", &comics::write_cbz(&[("content.xml", odt)]), &mut |_| None).unwrap();
        assert_eq!((d.blocks[0].kind, d.blocks[1].text().as_str()), (Kind::H(2), "pane e latte"));
        assert!(open("x.odt", b"PK", &mut |_| None).is_err());
        assert!(open("x.cbz", b"PK", &mut |_| None).unwrap_err().contains("fumetto"));
    }

    #[test]
    fn comic_tools() {
        let mut s = State::default();
        s.load = |p| comics::DEMO.iter().chain(comics::DEMO_EXTRA).find(|d| p.ends_with(d.0.trim_start_matches("Fumetti/"))).map(|d| d.1.to_vec());
        s.save = |p, b| p == "Fumetti/Gatto Nebbia/Capitolo 3.cbz" && b.starts_with(b"PK");
        let p = r#"{"path":"/I/Fumetti/Gatto Nebbia/Capitolo 1.cbz"#;
        let r = call(&mut s, "biblioteca_comic", &format!("{p}\"}}")).unwrap();
        assert!(r.contains("Gatto Nebbia") && r.contains("pagina 1/5") && r.contains("Da destra a sinistra"), "{r}");
        // a due pagine, manga: la seconda a sinistra della prima
        let r = call(&mut s, "biblioteca_comic", &format!("{p}\",\"page\":1,\"mark\":true}}")).unwrap();
        assert!(r.contains("[3, 2]") && r.contains("segnalibri: 2"), "{r}");
        let r = call(&mut s, "biblioteca_comic", &format!("{p}\",\"page\":99}}")).unwrap();
        assert!(r.contains("pagina 5/5"));
        assert!(s.shelf.get("/I/Fumetti/Gatto Nebbia/Capitolo 1.cbz").unwrap().done);
        // la serie, il modo proprio, le categorie
        call(&mut s, "biblioteca_comic", r#"{"path":"/I/Fumetti/Gatto Nebbia/Capitolo 2.cbz","mode":"Webtoon"}"#).unwrap();
        assert_eq!(s.shelf.series[0].mode, Some(3));
        call(&mut s, "biblioteca_series", r#"{"series":"/I/Fumetti/Gatto Nebbia","category":"Preferiti"}"#).unwrap();
        let r = call(&mut s, "biblioteca_series", "{}").unwrap();
        assert!(r.contains("2 capitoli, 1 da leggere") && r.contains("Preferiti"), "{r}");
        // catalogo di prova, ricerca, download
        let r = call(&mut s, "biblioteca_opds", "{}").unwrap();
        assert!(r.contains("Novità") && r.contains("apri: demo:sezione"), "{r}");
        let r = call(&mut s, "biblioteca_opds", r#"{"query":"capitolo 3"}"#).unwrap();
        assert!(r.contains("scarica: demo:fumetti/Gatto Nebbia/Capitolo 3.cbz"), "{r}");
        assert!(call(&mut s, "biblioteca_opds", r#"{"source":"Komga","server":"http://nas"}"#).unwrap_err().contains("rete"));
        let r = call(&mut s, "biblioteca_download", r#"{"url":"demo:fumetti/Gatto Nebbia/Capitolo 3.cbz"}"#).unwrap();
        assert!(r.contains("Fumetti/Gatto Nebbia/Capitolo 3.cbz"), "{r}");
        assert!(call(&mut s, "biblioteca_download", r#"{"url":"demo:fumetti/niente.cbz"}"#).is_err());
        let r = call(&mut s, "biblioteca_comic_prefs", r#"{"fit":"larghezza","crop":false,"background":"Bianco"}"#).unwrap();
        assert!(r.contains("Larghezza") && !s.shelf.comic.crop && s.shelf.comic.bg == 2, "{r}");
        let r = call(&mut s, "biblioteca_list", r#"{"collection":"Fumetti e Manga","sort":"Titolo","filter":"Finiti"}"#).unwrap();
        assert!(r.contains("Capitolo 1") && !r.contains("Capitolo 2"), "{r}");
    }

    #[test]
    fn tools_cover_reading() {
        let mut s = State::default();
        s.load = |p| (p == "q.md").then(|| "# Quaderno\n\nPrima riga.\n\n## Due\n\nSeconda parte con una frase speciale.\n".as_bytes().to_vec());
        assert!(call(&mut s, "biblioteca_add", r#"{"path":"q.md"}"#).unwrap().starts_with("Quaderno"));
        let l = call(&mut s, "biblioteca_list", "{}").unwrap();
        assert!(l.contains("q.md") && l.contains("biblioteca:manuali/haikuos.md") && l.contains("Pinocchio"));
        assert!(call(&mut s, "biblioteca_list", r#"{"collection":"PDF"}"#).unwrap().contains("Cantico"));
        assert!(call(&mut s, "biblioteca_toc", r#"{"path":"q.md"}"#).unwrap().contains("Due"));
        let r = call(&mut s, "biblioteca_read", r#"{"path":"q.md","chapter":1}"#).unwrap();
        assert!(r.contains("# Quaderno") && r.contains("## Due"), "{r}");
        assert!(call(&mut s, "biblioteca_search", r#"{"path":"q.md","query":"SPECIALE"}"#).unwrap().contains("frase speciale"));
        assert!(call(&mut s, "biblioteca_highlight", r#"{"path":"q.md","quote":"frase speciale","color":"verde","note":"bella"}"#).unwrap().contains("«frase speciale»"));
        assert!(call(&mut s, "biblioteca_highlight", r#"{"path":"q.md","quote":"x","color":"oro"}"#).is_err());
        call(&mut s, "biblioteca_mark", r#"{"path":"q.md","at":3}"#).unwrap();
        let n = call(&mut s, "biblioteca_notes", r#"{"path":"q.md"}"#).unwrap();
        assert!(n.contains("@3") && n.contains("verde") && n.contains("nota: bella"), "{n}");
        call(&mut s, "biblioteca_unhighlight", r#"{"path":"q.md","index":0}"#).unwrap();
        call(&mut s, "biblioteca_collection", r#"{"name":"Estate"}"#).unwrap();
        call(&mut s, "biblioteca_collection", r#"{"name":"Estate","path":"q.md"}"#).unwrap();
        assert!(call(&mut s, "biblioteca_list", r#"{"collection":"Estate"}"#).unwrap().contains("q.md"));
        assert!(call(&mut s, "biblioteca_prefs", r#"{"theme":"carta","size":5,"turn":"arriccia"}"#).unwrap().contains("Carta"));
        assert!(s.shelf.prefs.curl && s.shelf.prefs.size == 5);
        let r = call(&mut s, "biblioteca_read", r#"{"path":"biblioteca:Le avventure di Pinocchio.epub","percent":50}"#).unwrap();
        assert!(r.contains("%"), "{r}");
        assert!(call(&mut s, "biblioteca_read", r#"{"path":"nessuno.pdf"}"#).is_err());
        call(&mut s, "biblioteca_remove", r#"{"path":"q.md"}"#).unwrap();
        assert!(s.shelf.get("q.md").is_none());
    }
}
