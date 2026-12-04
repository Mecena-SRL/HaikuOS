//! Sorgenti di fumetti e manga, con l'architettura di Komikku rifatta a modo nostro (solo le
//! idee: niente codice GPL). Ogni sorgente implementa [`Server`]: sezioni (popolari, novità,
//! in italiano), ricerca, scheda del manga, capitoli, pagine, copertina; ha le sue
//! impostazioni ([`Settings`]: lingua, contenuti per adulti, risparmio dati, indirizzo e
//! credenziali dei server propri).
//!
//! Solo fornitori ufficiali o tuoi: MangaDex (API pubblica), Komga e Suwayomi sul tuo server,
//! cataloghi OPDS (Kavita, Project Gutenberg, i tuoi, quello di prova). Niente aggregatori né
//! siti di scan pirata.
//!
//! La rete passa da un [`Fetch`] astratto: nella scrivania è HTTPS vero, nei test risposte
//! registrate, senza rete il catalogo di prova (`demo:`).

use super::opds::{self, Source as _};
use crate::json::{self, Value};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};

/// Una richiesta GET con le sue intestazioni.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Get {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl Get {
    pub fn new(url: &str) -> Get {
        Get { url: url.into(), headers: Vec::new() }
    }
    fn auth(mut self, s: &Settings) -> Get {
        if !s.user.is_empty() {
            self.headers.push(("Authorization".into(), format!("Basic {}", base64(format!("{}:{}", s.user, s.pass).as_bytes()))));
        }
        if !s.key.is_empty() && s.user.is_empty() {
            self.headers.push(("X-API-Key".into(), s.key.clone()));
        }
        self
    }
}

/// Chi scarica: riceve la richiesta, dà i byte o l'errore.
pub type Fetch<'a> = &'a mut dyn FnMut(&Get) -> Result<Vec<u8>, String>;

/// Senza rete: risponde solo il catalogo di prova.
pub fn offline(g: &Get) -> Result<Vec<u8>, String> {
    if g.url.starts_with("demo:") {
        return opds::Demo.get(&g.url, &mut |_| Err(String::new()));
    }
    Err("Rete non disponibile.".into())
}

/// Identificazione verso le API (MangaDex chiede un User-Agent riconoscibile).
pub const AGENT: &str = "HaikuOS-Biblioteca/1.0";

// ---------------------------------------------------------------- dati

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Manga {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub cover: String,
    pub summary: String,
    pub genres: Vec<String>,
    /// In corso, Concluso, In pausa, Interrotto (o vuoto).
    pub status: String,
    pub nsfw: bool,
    /// Si legge da destra (manga giapponese).
    pub rtl: bool,
    /// Lingue in cui ci sono capitoli.
    pub langs: Vec<String>,
    /// Pagina web della scheda, per i crediti.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    /// Numero com'è scritto («12», «12.5»), vuoto se manca.
    pub number: String,
    pub volume: String,
    pub lang: String,
    /// Data AAAA-MM-GG.
    pub date: String,
    /// Gruppo di traduzione (crediti, come chiede MangaDex).
    pub group: String,
    pub pages: u32,
    /// Il capitolo sta solo sul sito dell'editore (MANGA Plus, ecc.): si apre lì.
    pub external: String,
    /// File intero da scaricare (OPDS), invece delle pagine.
    pub file: String,
}

impl Chapter {
    /// «Cap. 12 · Titolo» o il titolo.
    pub fn label(&self) -> String {
        match (self.number.is_empty(), self.title.is_empty()) {
            (false, false) => format!("Cap. {} · {}", self.number, self.title),
            (false, true) => format!("Capitolo {}", self.number),
            _ => self.title.clone(),
        }
    }
}

/// Sezioni della pagina di una sorgente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Capitoli tradotti in italiano.
    Italian,
    Popular,
    Latest,
}

pub const SECTIONS: [(Section, &str); 3] = [(Section::Italian, "In italiano"), (Section::Popular, "Popolari"), (Section::Latest, "Novità")];

/// Impostazioni di una sorgente.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Lingua dei capitoli («it», «en»…; vuota = tutte).
    pub lang: String,
    pub nsfw: bool,
    /// Immagini compresse (MangaDex «data saver»).
    pub saver: bool,
    pub url: String,
    pub user: String,
    pub pass: String,
    /// Chiave API (Kavita, Komga).
    pub key: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: true, lang: "it".into(), nsfw: false, saver: false, url: String::new(), user: String::new(), pass: String::new(), key: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Editore o archivio ufficiale con API pubblica.
    Official,
    /// Il tuo server (Komga, Kavita, Suwayomi).
    Mine,
    /// Catalogo OPDS: si sfoglia con le sue sezioni.
    Catalog,
    /// Catalogo di prova, senza rete.
    Demo,
}

/// Scheda di una sorgente.
#[derive(Debug, Clone, Copy)]
pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    /// Lingue offerte («multi» = molte).
    pub langs: &'static [&'static str],
    pub kind: Kind,
    /// Può avere contenuti per adulti (nascosti se non li chiedi).
    pub nsfw: bool,
    /// Chiede l'indirizzo del server.
    pub needs_url: bool,
    /// Libri invece di fumetti (finiscono in Libri).
    pub books: bool,
    pub about: &'static str,
    /// Millisecondi minimi tra due richieste (limiti dell'API).
    pub gap_ms: u32,
}

/// Una sorgente. Le sezioni senza senso per la sorgente danno quello che possono.
pub trait Server {
    fn info(&self) -> Info;
    fn browse(&self, s: &Settings, sec: Section, page: u32, f: Fetch) -> Result<Vec<Manga>, String>;
    fn search(&self, s: &Settings, q: &str, page: u32, f: Fetch) -> Result<Vec<Manga>, String>;
    fn details(&self, s: &Settings, id: &str, f: Fetch) -> Result<Manga, String>;
    fn chapters(&self, s: &Settings, id: &str, f: Fetch) -> Result<Vec<Chapter>, String>;
    /// Le richieste delle immagini del capitolo, in ordine.
    fn pages(&self, s: &Settings, manga: &str, c: &Chapter, f: Fetch) -> Result<Vec<Get>, String>;
    /// Richiesta della copertina.
    fn cover(&self, s: &Settings, m: &Manga) -> Option<Get> {
        (!m.cover.is_empty()).then(|| Get::new(&m.cover).auth(s))
    }
}

/// Le sorgenti, nell'ordine della lista.
pub const IDS: [&str; 7] = ["mangadex", "prova", "gutenberg", "komga", "kavita", "suwayomi", "opds"];

pub fn server(id: &str) -> Option<Box<dyn Server>> {
    Some(match id {
        "mangadex" => Box::new(MangaDex),
        "komga" => Box::new(Komga),
        "suwayomi" => Box::new(Suwayomi),
        "prova" => Box::new(Catalog(PROVA)),
        "gutenberg" => Box::new(Catalog(GUTENBERG)),
        "kavita" => Box::new(Catalog(KAVITA)),
        "opds" => Box::new(Catalog(OPDS)),
        _ => return None,
    })
}

pub fn all() -> Vec<Box<dyn Server>> {
    IDS.iter().filter_map(|i| server(i)).collect()
}

/// Lingue del filtro della lista: codice e nome.
pub const LANGS: [(&str, &str); 8] = [("it", "Italiano"), ("", "Tutte"), ("en", "Inglese"), ("es", "Spagnolo"), ("fr", "Francese"), ("de", "Tedesco"), ("pt-br", "Portoghese"), ("ja", "Giapponese")];

/// La sorgente offre la lingua `lang` (vuota = tutte)?
pub fn speaks(i: &Info, lang: &str) -> bool {
    lang.is_empty() || i.langs.iter().any(|l| *l == lang || *l == "multi")
}

fn get_json(g: Get, f: Fetch) -> Result<Value, String> {
    let b = f(&g)?;
    json::parse(&String::from_utf8_lossy(&b)).map_err(|e| format!("Risposta non valida: {e}"))
}

fn st(v: &Value) -> String {
    v.str().unwrap_or("").into()
}

/// Numero JSON o testo, scritto senza «.0».
fn num_text(v: &Value) -> String {
    match v {
        Value::Num(n) if *n == (*n as i64) as f64 => format!("{}", *n as i64),
        Value::Num(n) => format!("{n}"),
        Value::Str(t) => t.clone(),
        _ => String::new(),
    }
}

fn base(s: &Settings) -> Result<String, String> {
    let u = s.url.trim().trim_end_matches('/');
    if u.is_empty() {
        return Err("Scrivi l'indirizzo del server nelle impostazioni della sorgente.".into());
    }
    Ok(if u.contains("://") { u.into() } else { format!("http://{u}") })
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            o.push(if k <= c.len() { T[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

// ---------------------------------------------------------------- MangaDex

/// MangaDex: API pubblica (api.mangadex.org), immagini dai server MangaDex@Home. Regole
/// rispettate: User-Agent riconoscibile, al massimo ~4 richieste al secondo, solo su tua
/// richiesta, crediti a MangaDex e ai gruppi di traduzione, niente pubblicità.
pub struct MangaDex;

const MD: &str = "https://api.mangadex.org";

fn md_get(url: String) -> Get {
    Get { url, headers: vec![("User-Agent".into(), AGENT.into())] }
}

fn md_ratings(s: &Settings) -> &'static str {
    if s.nsfw {
        "&contentRating%5B%5D=safe&contentRating%5B%5D=suggestive&contentRating%5B%5D=erotica&contentRating%5B%5D=pornographic"
    } else {
        "&contentRating%5B%5D=safe&contentRating%5B%5D=suggestive"
    }
}

/// Testo nella lingua preferita da una mappa {lingua: testo}.
fn md_text(v: &Value, lang: &str) -> String {
    let Value::Obj(kv) = v else { return String::new() };
    for want in [lang, "it", "en", "ja-ro", "ja"] {
        if let Some((_, t)) = kv.iter().find(|(k, _)| k == want) {
            return st(t);
        }
    }
    kv.first().map(|(_, t)| st(t)).unwrap_or_default()
}

fn md_manga(v: &Value, lang: &str) -> Manga {
    let a = v.get("attributes");
    let id = st(v.get("id"));
    // titolo: quello italiano tra gli alternativi, se c'è
    let mut title = md_text(a.get("title"), lang);
    if !lang.is_empty() {
        if let Some(t) = a.get("altTitles").arr().unwrap_or(&[]).iter().find_map(|m| m.get(lang).str()) {
            title = t.into();
        }
    }
    let rels = v.get("relationships").arr().unwrap_or(&[]);
    let mut authors = Vec::new();
    let mut cover = String::new();
    for r in rels {
        match r.get("type").str() {
            Some("author" | "artist") => {
                let n = st(r.get("attributes").get("name"));
                if !n.is_empty() && !authors.contains(&n) {
                    authors.push(n);
                }
            }
            Some("cover_art") => {
                if let Some(file) = r.get("attributes").get("fileName").str() {
                    cover = format!("https://uploads.mangadex.org/covers/{id}/{file}.256.jpg");
                }
            }
            _ => {}
        }
    }
    let genres = a.get("tags").arr().unwrap_or(&[]).iter().map(|t| md_text(t.get("attributes").get("name"), "en")).filter(|t| !t.is_empty()).collect();
    let status = match a.get("status").str() {
        Some("ongoing") => "In corso",
        Some("completed") => "Concluso",
        Some("hiatus") => "In pausa",
        Some("cancelled") => "Interrotto",
        _ => "",
    };
    Manga {
        title,
        authors,
        cover,
        summary: md_text(a.get("description"), lang),
        genres,
        status: status.into(),
        nsfw: matches!(a.get("contentRating").str(), Some("erotica" | "pornographic")),
        rtl: a.get("originalLanguage").str() == Some("ja"),
        langs: a.get("availableTranslatedLanguages").arr().unwrap_or(&[]).iter().filter_map(|l| l.str().map(String::from)).collect(),
        url: format!("https://mangadex.org/title/{id}"),
        id,
    }
}

fn md_list(v: &Value, lang: &str) -> Result<Vec<Manga>, String> {
    if v.get("result").str() == Some("error") {
        let e = v.get("errors").arr().and_then(|e| e.first()).map(|e| st(e.get("detail"))).unwrap_or_default();
        return Err(format!("MangaDex: {e}"));
    }
    Ok(v.get("data").arr().unwrap_or(&[]).iter().map(|m| md_manga(m, lang)).collect())
}

impl Server for MangaDex {
    fn info(&self) -> Info {
        Info { id: "mangadex", name: "MangaDex", langs: &["multi"], kind: Kind::Official, nsfw: true, needs_url: false, books: false, about: "Manga tradotti dalla comunità, anche in italiano. API pubblica.", gap_ms: 250 }
    }
    fn browse(&self, s: &Settings, sec: Section, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let lang = if sec == Section::Italian { "it" } else { s.lang.as_str() };
        let order = if sec == Section::Latest { "latestUploadedChapter" } else { "followedCount" };
        let tl = if lang.is_empty() { String::new() } else { format!("&availableTranslatedLanguage%5B%5D={lang}") };
        let url = format!("{MD}/manga?limit=24&offset={}&includes%5B%5D=cover_art&includes%5B%5D=author&order%5B{order}%5D=desc&hasAvailableChapters=true{tl}{}", page * 24, md_ratings(s));
        md_list(&get_json(md_get(url), f)?, lang)
    }
    fn search(&self, s: &Settings, q: &str, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let tl = if s.lang.is_empty() { String::new() } else { format!("&availableTranslatedLanguage%5B%5D={}", s.lang) };
        let url = format!("{MD}/manga?limit=24&offset={}&title={}&includes%5B%5D=cover_art&includes%5B%5D=author&order%5Brelevance%5D=desc{tl}{}", page * 24, opds::encode(q), md_ratings(s));
        md_list(&get_json(md_get(url), f)?, &s.lang)
    }
    fn details(&self, s: &Settings, id: &str, f: Fetch) -> Result<Manga, String> {
        let v = get_json(md_get(format!("{MD}/manga/{id}?includes%5B%5D=cover_art&includes%5B%5D=author&includes%5B%5D=artist")), f)?;
        if v.get("result").str() == Some("error") {
            return Err("MangaDex: manga non trovato".into());
        }
        Ok(md_manga(v.get("data"), &s.lang))
    }
    fn chapters(&self, s: &Settings, id: &str, f: Fetch) -> Result<Vec<Chapter>, String> {
        let tl = if s.lang.is_empty() { String::new() } else { format!("&translatedLanguage%5B%5D={}", s.lang) };
        let mut out = Vec::new();
        // a pagine da 500, fino a 2000 capitoli
        for k in 0..4 {
            let url = format!("{MD}/manga/{id}/feed?limit=500&offset={}&order%5Bvolume%5D=asc&order%5Bchapter%5D=asc&includes%5B%5D=scanlation_group{tl}{}", k * 500, md_ratings(s));
            let v = get_json(md_get(url), f)?;
            let data = v.get("data").arr().unwrap_or(&[]);
            for c in data {
                let a = c.get("attributes");
                let group = c.get("relationships").arr().unwrap_or(&[]).iter().find(|r| r.get("type").str() == Some("scanlation_group")).map(|r| st(r.get("attributes").get("name"))).unwrap_or_default();
                out.push(Chapter {
                    id: st(c.get("id")),
                    title: st(a.get("title")),
                    number: num_text(a.get("chapter")),
                    volume: num_text(a.get("volume")),
                    lang: st(a.get("translatedLanguage")),
                    date: st(a.get("publishAt")).chars().take(10).collect(),
                    group,
                    pages: a.get("pages").num().unwrap_or(0.0) as u32,
                    external: st(a.get("externalUrl")),
                    file: String::new(),
                });
            }
            if (v.get("total").num().unwrap_or(0.0) as usize) <= (k + 1) * 500 || data.is_empty() {
                break;
            }
        }
        Ok(out)
    }
    fn pages(&self, s: &Settings, _: &str, c: &Chapter, f: Fetch) -> Result<Vec<Get>, String> {
        if !c.external.is_empty() {
            return Err(format!("Questo capitolo si legge sul sito dell'editore: {}", c.external));
        }
        let v = get_json(md_get(format!("{MD}/at-home/server/{}", c.id)), f)?;
        let base = s_or(v.get("baseUrl"))?;
        let ch = v.get("chapter");
        let hash = st(ch.get("hash"));
        let (dir, list) = if s.saver { ("data-saver", ch.get("dataSaver")) } else { ("data", ch.get("data")) };
        Ok(list.arr().unwrap_or(&[]).iter().filter_map(|p| p.str()).map(|p| Get::new(&format!("{base}/{dir}/{hash}/{p}"))).collect())
    }
}

fn s_or(v: &Value) -> Result<String, String> {
    v.str().map(String::from).ok_or_else(|| String::from("Risposta incompleta"))
}

// ---------------------------------------------------------------- Komga

/// Komga, il tuo server di fumetti: API REST (`/api/v1`), con utente e password o chiave.
pub struct Komga;

fn komga_series(v: &Value, base: &str) -> Manga {
    let m = v.get("metadata");
    let b = v.get("booksMetadata");
    let id = st(v.get("id"));
    let title = if m.get("title").str().is_some_and(|t| !t.is_empty()) { st(m.get("title")) } else { st(v.get("name")) };
    Manga {
        title,
        authors: b.get("authors").arr().unwrap_or(&[]).iter().map(|a| st(a.get("name"))).fold(Vec::new(), |mut v, a| {
            if !v.contains(&a) {
                v.push(a);
            }
            v
        }),
        cover: format!("{base}/api/v1/series/{id}/thumbnail"),
        summary: if m.get("summary").str().is_some_and(|t| !t.is_empty()) { st(m.get("summary")) } else { st(b.get("summary")) },
        genres: m.get("genres").arr().unwrap_or(&[]).iter().filter_map(|g| g.str().map(String::from)).collect(),
        status: match m.get("status").str() {
            Some("ONGOING") => "In corso",
            Some("ENDED") => "Concluso",
            Some("HIATUS") => "In pausa",
            Some("ABANDONED") => "Interrotto",
            _ => "",
        }
        .into(),
        rtl: m.get("readingDirection").str() == Some("RIGHT_TO_LEFT"),
        url: format!("{base}/series/{id}"),
        id,
        ..Default::default()
    }
}

impl Server for Komga {
    fn info(&self) -> Info {
        Info { id: "komga", name: "Komga", langs: &["multi"], kind: Kind::Mine, nsfw: false, needs_url: true, books: false, about: "Il tuo server Komga: serie, libri e pagine.", gap_ms: 0 }
    }
    fn browse(&self, s: &Settings, sec: Section, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let b = base(s)?;
        let url = match sec {
            Section::Latest => format!("{b}/api/v1/series/latest?page={page}&size=24"),
            _ => format!("{b}/api/v1/series?page={page}&size=24&sort=metadata.titleSort,asc"),
        };
        let v = get_json(Get::new(&url).auth(s), f)?;
        Ok(v.get("content").arr().unwrap_or(&[]).iter().map(|m| komga_series(m, &b)).collect())
    }
    fn search(&self, s: &Settings, q: &str, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let b = base(s)?;
        let v = get_json(Get::new(&format!("{b}/api/v1/series?search={}&page={page}&size=24", opds::encode(q))).auth(s), f)?;
        Ok(v.get("content").arr().unwrap_or(&[]).iter().map(|m| komga_series(m, &b)).collect())
    }
    fn details(&self, s: &Settings, id: &str, f: Fetch) -> Result<Manga, String> {
        let b = base(s)?;
        Ok(komga_series(&get_json(Get::new(&format!("{b}/api/v1/series/{id}")).auth(s), f)?, &b))
    }
    fn chapters(&self, s: &Settings, id: &str, f: Fetch) -> Result<Vec<Chapter>, String> {
        let b = base(s)?;
        let v = get_json(Get::new(&format!("{b}/api/v1/series/{id}/books?unpaged=true&sort=metadata.numberSort,asc")).auth(s), f)?;
        Ok(v.get("content")
            .arr()
            .unwrap_or(&[])
            .iter()
            .map(|c| {
                let m = c.get("metadata");
                Chapter {
                    id: st(c.get("id")),
                    title: if m.get("title").str().is_some_and(|t| !t.is_empty()) { st(m.get("title")) } else { st(c.get("name")) },
                    number: st(m.get("number")),
                    date: st(m.get("releaseDate")),
                    pages: c.get("media").get("pagesCount").num().unwrap_or(0.0) as u32,
                    ..Default::default()
                }
            })
            .collect())
    }
    fn pages(&self, s: &Settings, _: &str, c: &Chapter, _: Fetch) -> Result<Vec<Get>, String> {
        let b = base(s)?;
        Ok((1..=c.pages).map(|n| Get::new(&format!("{b}/api/v1/books/{}/pages/{n}", c.id)).auth(s)).collect())
    }
}

// ---------------------------------------------------------------- Suwayomi

/// Suwayomi (Tachidesk), il tuo server: solo la tua libreria, non le estensioni che ospita.
pub struct Suwayomi;

fn suwa_manga(v: &Value, base: &str) -> Manga {
    let id = num_text(v.get("id"));
    let mut authors: Vec<String> = Vec::new();
    for k in ["author", "artist"] {
        let a = st(v.get(k));
        if !a.is_empty() && !authors.contains(&a) {
            authors.push(a);
        }
    }
    let thumb = st(v.get("thumbnailUrl"));
    Manga {
        title: st(v.get("title")),
        authors,
        cover: if thumb.is_empty() { String::new() } else { opds::resolve(&format!("{base}/"), &thumb) },
        summary: st(v.get("description")),
        genres: v.get("genre").arr().unwrap_or(&[]).iter().filter_map(|g| g.str().map(String::from)).collect(),
        status: match v.get("status").str() {
            Some("ONGOING") => "In corso",
            Some("COMPLETED") => "Concluso",
            Some("ON_HIATUS") => "In pausa",
            Some("CANCELLED") => "Interrotto",
            _ => "",
        }
        .into(),
        url: format!("{base}/manga/{id}"),
        id,
        ..Default::default()
    }
}

impl Server for Suwayomi {
    fn info(&self) -> Info {
        Info { id: "suwayomi", name: "Suwayomi", langs: &["multi"], kind: Kind::Mine, nsfw: false, needs_url: true, books: false, about: "La libreria del tuo server Suwayomi.", gap_ms: 0 }
    }
    fn browse(&self, s: &Settings, _: Section, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        if page > 0 {
            return Ok(Vec::new());
        }
        let b = base(s)?;
        let v = get_json(Get::new(&format!("{b}/api/v1/category/0")).auth(s), f)?;
        Ok(v.arr().unwrap_or(&[]).iter().map(|m| suwa_manga(m, &b)).collect())
    }
    fn search(&self, s: &Settings, q: &str, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let q = q.to_lowercase();
        Ok(self.browse(s, Section::Popular, page, f)?.into_iter().filter(|m| m.title.to_lowercase().contains(&q)).collect())
    }
    fn details(&self, s: &Settings, id: &str, f: Fetch) -> Result<Manga, String> {
        let b = base(s)?;
        Ok(suwa_manga(&get_json(Get::new(&format!("{b}/api/v1/manga/{id}/")).auth(s), f)?, &b))
    }
    fn chapters(&self, s: &Settings, id: &str, f: Fetch) -> Result<Vec<Chapter>, String> {
        let b = base(s)?;
        let v = get_json(Get::new(&format!("{b}/api/v1/manga/{id}/chapters")).auth(s), f)?;
        let mut out: Vec<Chapter> = v
            .arr()
            .unwrap_or(&[])
            .iter()
            .map(|c| Chapter {
                id: format!("{id}/{}", num_text(c.get("index"))),
                title: st(c.get("name")),
                number: num_text(c.get("chapterNumber")),
                group: st(c.get("scanlator")),
                date: date_ms(c.get("uploadDate").num().unwrap_or(0.0)),
                pages: c.get("pageCount").num().unwrap_or(0.0).max(0.0) as u32,
                ..Default::default()
            })
            .collect();
        out.sort_by(|a, b| a.number.parse::<f64>().unwrap_or(0.0).total_cmp(&b.number.parse::<f64>().unwrap_or(0.0)));
        Ok(out)
    }
    fn pages(&self, s: &Settings, _: &str, c: &Chapter, f: Fetch) -> Result<Vec<Get>, String> {
        let b = base(s)?;
        let mut n = c.pages;
        if n == 0 {
            // il server conta le pagine quando apri il capitolo
            n = get_json(Get::new(&format!("{b}/api/v1/manga/{}", c.id.replacen('/', "/chapter/", 1))).auth(s), f)?.get("pageCount").num().unwrap_or(0.0) as u32;
        }
        Ok((0..n).map(|k| Get::new(&format!("{b}/api/v1/manga/{}/page/{k}", c.id.replacen('/', "/chapter/", 1))).auth(s)).collect())
    }
}

/// Millisecondi Unix → AAAA-MM-GG.
pub fn date_ms(ms: f64) -> String {
    if ms <= 0.0 {
        return String::new();
    }
    let days = (ms / 86_400_000.0) as i64;
    // da giorni a data civile (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------------------------------------------------------------- cataloghi OPDS

/// Un catalogo OPDS come sorgente: i manga sono le voci, i «capitoli» i file da scaricare.
pub struct Catalog(pub Info);

pub const PROVA: Info = Info { id: "prova", name: "Catalogo di prova", langs: &["it"], kind: Kind::Demo, nsfw: false, needs_url: false, books: false, about: "Funziona senza rete: per provare sezioni, ricerca e download.", gap_ms: 0 };
pub const GUTENBERG: Info = Info { id: "gutenberg", name: "Project Gutenberg", langs: &["multi"], kind: Kind::Catalog, nsfw: false, needs_url: false, books: true, about: "Libri di pubblico dominio in EPUB, anche in italiano (catalogo OPDS).", gap_ms: 1000 };
pub const KAVITA: Info = Info { id: "kavita", name: "Kavita", langs: &["multi"], kind: Kind::Mine, nsfw: false, needs_url: true, books: false, about: "Il tuo server Kavita, dal suo catalogo OPDS (serve la chiave API).", gap_ms: 0 };
pub const OPDS: Info = Info { id: "opds", name: "Catalogo OPDS", langs: &["multi"], kind: Kind::Catalog, nsfw: false, needs_url: true, books: false, about: "Qualsiasi catalogo OPDS: scrivi l'indirizzo del feed.", gap_ms: 0 };

impl Catalog {
    /// Feed iniziale (e quello di una sezione).
    pub fn start(&self, s: &Settings, sec: Section) -> Result<String, String> {
        let lang = if sec == Section::Italian { "it" } else { s.lang.as_str() };
        Ok(match self.0.id {
            "prova" => opds::DEMO_URL.into(),
            "gutenberg" => {
                let l = if lang.is_empty() { String::new() } else { format!("l.{lang}") };
                let order = if sec == Section::Latest { "release_date" } else { "downloads" };
                format!("https://www.gutenberg.org/ebooks/search.opds/?sort_order={order}&query={l}")
            }
            "kavita" => {
                if s.key.is_empty() {
                    return Err("Scrivi la chiave API di Kavita nelle impostazioni (Profilo → Chiave API).".into());
                }
                format!("{}/api/opds/{}", base(s)?, s.key)
            }
            _ => base(s)?,
        })
    }
    fn feed(&self, s: &Settings, url: &str, f: Fetch) -> Result<opds::Feed, String> {
        let b = f(&Get::new(url).auth(s))?;
        opds::parse(&String::from_utf8_lossy(&b), url)
    }
    fn entries(&self, s: &Settings, url: &str, f: Fetch) -> Result<Vec<Manga>, String> {
        let feed = self.feed(s, url, f)?;
        Ok(feed.entries.iter().map(|e| entry_manga(e, url)).collect())
    }
}

/// Una voce OPDS come manga: l'id è l'indirizzo della voce (sottosezione) o del file.
fn entry_manga(e: &opds::Entry, base: &str) -> Manga {
    // una sottosezione si apre; un file da solo è un «manga» di un capitolo (`file:`)
    let id = match (e.navigation(), e.acquisition()) {
        (Some(l), _) => opds::resolve(base, &l.href),
        (None, Some(l)) => format!("file:{}", opds::resolve(base, &l.href)),
        _ => String::new(),
    };
    Manga {
        id,
        title: e.title.clone(),
        authors: e.authors.clone(),
        cover: e.thumbnail().map(|l| opds::resolve(base, &l.href)).unwrap_or_default(),
        summary: e.summary.clone(),
        genres: e.categories.clone(),
        ..Default::default()
    }
}

impl Server for Catalog {
    fn info(&self) -> Info {
        self.0
    }
    fn browse(&self, s: &Settings, sec: Section, page: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let mut url = self.start(s, sec)?;
        // le pagine dopo seguono il collegamento «next»
        for _ in 0..page {
            match self.feed(s, &url, f)?.next() {
                Some(n) => url = opds::resolve(&url, n),
                None => return Ok(Vec::new()),
            }
        }
        self.entries(s, &url, f)
    }
    fn search(&self, s: &Settings, q: &str, _: u32, f: Fetch) -> Result<Vec<Manga>, String> {
        let url = if self.0.id == "gutenberg" {
            let l = if s.lang.is_empty() { String::new() } else { format!("l.{}+", s.lang) };
            format!("https://www.gutenberg.org/ebooks/search.opds/?query={l}{}", opds::encode(q))
        } else {
            let start = self.start(s, Section::Popular)?;
            self.feed(s, &start, f)?.search(q).ok_or("Questo catalogo non ha la ricerca.")?
        };
        self.entries(s, &url, f)
    }
    fn details(&self, s: &Settings, id: &str, f: Fetch) -> Result<Manga, String> {
        if id.starts_with("file:") {
            return Ok(Manga { id: id.into(), ..Default::default() });
        }
        // la voce è una sottosezione: il suo feed dà titolo e copertina
        let feed = self.feed(s, id, f)?;
        let first = feed.entries.first().map(|e| entry_manga(e, id)).unwrap_or_default();
        Ok(Manga { id: id.into(), title: if feed.title.is_empty() { first.title } else { feed.title }, cover: first.cover, authors: first.authors, summary: first.summary, ..Default::default() })
    }
    fn chapters(&self, s: &Settings, id: &str, f: Fetch) -> Result<Vec<Chapter>, String> {
        if let Some(file) = id.strip_prefix("file:") {
            let name = file.rsplit('/').next().unwrap_or(file);
            return Ok(vec![Chapter { id: id.into(), title: name.rsplit_once('.').map_or(name, |x| x.0).into(), file: file.into(), ..Default::default() }]);
        }
        let feed = self.feed(s, id, f)?;
        Ok(feed
            .entries
            .iter()
            .filter_map(|e| {
                let l = e.acquisition()?;
                Some(Chapter { id: e.id.clone(), title: e.title.clone(), date: e.updated.chars().take(10).collect(), file: opds::resolve(id, &l.href), ..Default::default() })
            })
            .collect())
    }
    fn pages(&self, _: &Settings, _: &str, _: &Chapter, _: Fetch) -> Result<Vec<Get>, String> {
        Err("Nei cataloghi OPDS si scarica il file intero.".into())
    }
}

// ---------------------------------------------------------------- download dei capitoli

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    /// In coda; poi pagine scaricate su totale.
    Waiting,
    Pages(u32, u32),
    Done(u32),
    Failed(String),
}

/// Un capitolo da scaricare, una richiesta per passo.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub server: String,
    pub manga: Manga,
    pub chapter: Chapter,
    pub state: JobState,
    /// Percorso del file dentro la cartella dei fumetti (o dei libri).
    pub dest: String,
    pages: Vec<Get>,
    got: Vec<(String, Vec<u8>)>,
    /// Quando si può fare la prossima richiesta (ms).
    next_ms: u64,
}

fn clean(name: &str) -> String {
    let t: String = name.chars().map(|c| if "/\\:*?\"<>|\t\n".contains(c) { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(80).collect()
}

/// Dove finisce il capitolo: «Serie/012 Titolo.cbz» (i libri: «Titolo.epub»).
pub fn dest_for(m: &Manga, c: &Chapter, books: bool) -> String {
    if books || !c.file.is_empty() {
        let ext = c.file.rsplit('.').next().filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or(if books { "epub" } else { "cbz" });
        let name = if c.title.is_empty() { &m.title } else { &c.title };
        return if books { format!("{}.{ext}", clean(name)) } else { format!("{}/{}.{ext}", clean(&m.title), clean(name)) };
    }
    let n = c.number.parse::<f64>().map(|n| if n == (n as u32) as f64 { format!("{:03}", n as u32) } else { format!("{n:05.1}") }).unwrap_or_default();
    let name = match (n.is_empty(), c.title.is_empty()) {
        (false, false) => format!("{n} {}", c.title),
        (false, true) => format!("Capitolo {n}"),
        _ => c.title.clone(),
    };
    let lang = if c.lang.is_empty() || c.lang == "it" { String::new() } else { format!(" [{}]", c.lang) };
    format!("{}/{}{lang}.cbz", clean(&m.title), clean(&name))
}

/// ComicInfo.xml del capitolo scaricato: serie, numero, crediti, verso di lettura.
pub fn comic_info(m: &Manga, c: &Chapter, source: &str) -> String {
    let x = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let credits = if c.group.is_empty() { format!("Da {source}") } else { format!("Da {source}, traduzione di {}", c.group) };
    format!(
        "<?xml version=\"1.0\"?>\n<ComicInfo>\n  <Title>{}</Title>\n  <Series>{}</Series>\n  <Number>{}</Number>\n  <Writer>{}</Writer>\n  <Summary>{}</Summary>\n  <Genre>{}</Genre>\n  <LanguageISO>{}</LanguageISO>\n  <Notes>{}</Notes>\n  <Web>{}</Web>\n  <Manga>{}</Manga>\n</ComicInfo>\n",
        x(&c.label()),
        x(&m.title),
        x(&c.number),
        x(&m.authors.join(", ")),
        x(&m.summary),
        x(&m.genres.join(", ")),
        x(&c.lang),
        x(&credits),
        x(&m.url),
        if m.rtl { "YesAndRightToLeft" } else { "No" }
    )
}

impl Job {
    pub fn new(server: &str, manga: &Manga, chapter: &Chapter, books: bool) -> Job {
        Job { server: server.into(), manga: manga.clone(), chapter: chapter.clone(), state: JobState::Waiting, dest: dest_for(manga, chapter, books), pages: Vec::new(), got: Vec::new(), next_ms: 0 }
    }
    pub fn active(&self) -> bool {
        matches!(self.state, JobState::Waiting | JobState::Pages(..))
    }
}

/// Coda dei capitoli: una richiesta per passo, con la pausa che la sorgente chiede.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Jobs {
    pub items: Vec<Job>,
}

impl Jobs {
    /// In coda una volta sola (se non è già scaricato o in corso).
    pub fn push(&mut self, j: Job) -> bool {
        if self.items.iter().any(|x| x.server == j.server && x.chapter.id == j.chapter.id && !matches!(x.state, JobState::Failed(_))) {
            return false;
        }
        self.items.retain(|x| !(x.server == j.server && x.chapter.id == j.chapter.id));
        self.items.push(j);
        true
    }
    pub fn waiting(&self) -> usize {
        self.items.iter().filter(|j| j.active()).count()
    }
    /// Un passo: elenco delle pagine, una pagina o il salvataggio. `settings` dà le
    /// impostazioni della sorgente, `save(dest, byte)` scrive il file. Falso se non c'era niente.
    pub fn step(&mut self, now_ms: u64, settings: &dyn Fn(&str) -> Settings, f: Fetch, save: &mut dyn FnMut(&Job, &[u8]) -> bool) -> bool {
        let Some(j) = self.items.iter_mut().find(|j| j.active()) else { return false };
        if now_ms < j.next_ms {
            return true;
        }
        let Some(srv) = server(&j.server) else {
            j.state = JobState::Failed("Sorgente sconosciuta".into());
            return true;
        };
        let info = srv.info();
        let s = settings(&j.server);
        j.next_ms = now_ms + info.gap_ms as u64;
        // file intero (cataloghi OPDS)
        if !j.chapter.file.is_empty() {
            j.state = match f(&Get::new(&j.chapter.file).auth(&s)) {
                Ok(b) if b.is_empty() => JobState::Failed("file vuoto".into()),
                Ok(b) if save(j, &b) => JobState::Done(b.len() as u32),
                Ok(_) => JobState::Failed("non si salva".into()),
                Err(e) => JobState::Failed(e),
            };
            return true;
        }
        if j.state == JobState::Waiting {
            j.state = match srv.pages(&s, &j.manga.id, &j.chapter, f) {
                Ok(p) if p.is_empty() => JobState::Failed("Capitolo senza pagine".into()),
                Ok(p) => {
                    let n = p.len() as u32;
                    j.pages = p;
                    JobState::Pages(0, n)
                }
                Err(e) => JobState::Failed(e),
            };
            return true;
        }
        let k = j.got.len();
        if let Some(g) = j.pages.get(k).cloned() {
            match f(&g) {
                Ok(b) => {
                    let ext = g.url.rsplit('.').next().filter(|e| matches!(*e, "jpg" | "jpeg" | "png" | "gif" | "webp")).unwrap_or("jpg");
                    j.got.push((format!("{:03}.{ext}", k + 1), b));
                    j.state = JobState::Pages(j.got.len() as u32, j.pages.len() as u32);
                }
                Err(e) => j.state = JobState::Failed(format!("Pagina {}: {e}", k + 1)),
            }
            if j.got.len() < j.pages.len() {
                return true;
            }
        }
        // tutte le pagine: un CBZ con ComicInfo
        let info_xml = comic_info(&j.manga, &j.chapter, info.name);
        let mut files: Vec<(&str, &[u8])> = vec![("ComicInfo.xml", info_xml.as_bytes())];
        files.extend(j.got.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
        let cbz = super::comics::write_cbz(&files);
        j.state = if save(j, &cbz) { JobState::Done(cbz.len() as u32) } else { JobState::Failed("non si salva".into()) };
        j.got.clear();
        j.pages.clear();
        true
    }
}

// ---------------------------------------------------------------- aggiornamenti

/// Una serie seguita da una sorgente: i capitoli già visti, per contare i nuovi.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Follow {
    pub server: String,
    pub id: String,
    pub title: String,
    pub cover: String,
    pub seen: Vec<String>,
    /// Capitoli nuovi dall'ultimo controllo (non salvati).
    pub fresh: Vec<Chapter>,
}

impl Follow {
    /// Confronta l'elenco dei capitoli con quelli visti: tiene i nuovi in `fresh`.
    pub fn update(&mut self, chapters: &[Chapter]) -> usize {
        let first = self.seen.is_empty();
        self.fresh = chapters.iter().filter(|c| !self.seen.contains(&c.id)).cloned().collect();
        if first {
            // la prima volta tutto è «visto»: le novità arrivano dopo
            self.fresh.clear();
        }
        for c in chapters {
            if !self.seen.contains(&c.id) {
                self.seen.push(c.id.clone());
            }
        }
        self.fresh.len()
    }
}

// ---------------------------------------------------------------- risposte registrate

const POP: &str = include_str!("fixtures/mangadex-manga.json");
const FEED: &str = include_str!("fixtures/mangadex-feed.json");
const HOME: &str = include_str!("fixtures/mangadex-athome.json");
#[cfg(test)]
const KOMGA_SERIES: &str = include_str!("fixtures/komga-series.json");
#[cfg(test)]
const KOMGA_BOOKS: &str = include_str!("fixtures/komga-books.json");
#[cfg(test)]
const SUWA_LIB: &str = include_str!("fixtures/suwayomi-library.json");
#[cfg(test)]
const SUWA_CH: &str = include_str!("fixtures/suwayomi-chapters.json");

/// Risposte registrate di MangaDex (forma vera dell'API, contenuti nostri) con le immagini
/// dei fumetti di prova: per le anteprime e per provare l'interfaccia senza rete.
pub fn recorded(g: &Get) -> Result<Vec<u8>, String> {
    let u = g.url.as_str();
    let page = |k: usize, which: usize| -> Result<Vec<u8>, String> {
        let (_, b) = super::comics::DEMO[which];
        let c = super::comics::open("x.cbz", b)?;
        c.pages.get(k.min(c.pages.len() - 1)).cloned().ok_or_else(|| String::from("pagina"))
    };
    if u.starts_with("demo:") {
        return offline(g);
    }
    if let Some(rest) = u.strip_prefix("https://api.mangadex.org/manga/") {
        let id = rest.split(['/', '?']).next().unwrap_or("");
        if rest.contains("/feed") {
            return Ok(FEED.as_bytes().to_vec());
        }
        let list = json::parse(POP).map_err(|e| format!("{e}"))?;
        let one = list.get("data").arr().unwrap_or(&[]).iter().find(|m| m.get("id").str() == Some(id)).cloned().ok_or("404")?;
        let mut o = String::from("{\"result\":\"ok\",\"data\":");
        json::write_value(&mut o, &one);
        o.push('}');
        return Ok(o.into_bytes());
    }
    if u.starts_with("https://api.mangadex.org/manga?") {
        return Ok(POP.as_bytes().to_vec());
    }
    if u.starts_with("https://api.mangadex.org/at-home/") {
        return Ok(HOME.as_bytes().to_vec());
    }
    if let Some(f) = u.strip_prefix("https://cdn.example.org/") {
        return page(f.rsplit('/').next().and_then(|n| n[..1].parse::<usize>().ok()).unwrap_or(1), 0);
    }
    if let Some(c) = u.strip_prefix("https://uploads.mangadex.org/covers/") {
        return page(0, if c.starts_with("a1b2") { 0 } else { 2 });
    }
    Err(format!("Nessuna risposta registrata per {u}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;

    /// Rete registrata: risposte per prefisso dell'indirizzo; ricorda le richieste.
    struct Rec {
        map: BTreeMap<&'static str, &'static [u8]>,
        log: Vec<Get>,
    }
    impl Rec {
        fn new(pairs: &[(&'static str, &'static [u8])]) -> Rec {
            Rec { map: pairs.iter().copied().collect(), log: Vec::new() }
        }
        fn get(&mut self, g: &Get) -> Result<Vec<u8>, String> {
            self.log.push(g.clone());
            self.map.iter().filter(|(k, _)| g.url.starts_with(**k)).max_by_key(|(k, _)| k.len()).map(|(_, v)| v.to_vec()).ok_or_else(|| format!("404 {}", g.url))
        }
    }

    #[test]
    fn mangadex_italiano() {
        let mut r = Rec::new(&[("https://api.mangadex.org/manga?", POP.as_bytes()), ("https://api.mangadex.org/manga/", FEED.as_bytes()), ("https://api.mangadex.org/at-home/", HOME.as_bytes()), ("https://cdn.example.org/", b"\xFF\xD8img")]);
        let md = MangaDex;
        let s = Settings::default();
        assert_eq!(s.lang, "it", "l'italiano è la lingua predefinita");
        let list = md.browse(&s, Section::Italian, 0, &mut |g| r.get(g)).unwrap();
        let q = &r.log[0];
        assert!(q.url.contains("availableTranslatedLanguage%5B%5D=it") && q.url.contains("contentRating%5B%5D=safe") && !q.url.contains("pornographic"), "{}", q.url);
        assert!(q.headers.iter().any(|(k, v)| k == "User-Agent" && v == AGENT));
        assert_eq!(list.len(), 2);
        let m = &list[0];
        assert_eq!(m.title, "Il gatto della nebbia", "il titolo italiano tra gli alternativi");
        assert_eq!(m.authors, ["Studio Haiku"]);
        assert_eq!(m.cover, "https://uploads.mangadex.org/covers/a1b2/cover-1.jpg.256.jpg");
        assert!(m.rtl && m.status == "In corso" && m.genres.contains(&"Adventure".into()) && m.langs.contains(&"it".into()));
        assert!(m.summary.starts_with("Una gatta"));
        // con i contenuti per adulti accesi le classificazioni si allargano
        let mut nsfw = s.clone();
        nsfw.nsfw = true;
        md.search(&nsfw, "gatto nebbia", 0, &mut |g| r.get(g)).unwrap();
        assert!(r.log.last().unwrap().url.contains("title=gatto%20nebbia") && r.log.last().unwrap().url.contains("pornographic"));
        // capitoli: solo italiano, crediti del gruppo, esterni riconosciuti
        let ch = md.chapters(&s, "a1b2", &mut |g| r.get(g)).unwrap();
        assert!(r.log.last().unwrap().url.contains("translatedLanguage%5B%5D=it"));
        assert_eq!(ch.len(), 3);
        assert_eq!((ch[0].number.as_str(), ch[0].group.as_str(), ch[0].date.as_str(), ch[0].pages), ("1", "Nebbia Scans Italia", "2026-11-20", 3));
        assert_eq!(ch[1].label(), "Cap. 1.5 · Extra");
        assert!(!ch[2].external.is_empty());
        assert!(md.pages(&s, "a1b2", &ch[2], &mut |g| r.get(g)).unwrap_err().contains("editore"));
        // pagine dal server MangaDex@Home, anche in risparmio dati
        let p = md.pages(&s, "a1b2", &ch[0], &mut |g| r.get(g)).unwrap();
        assert_eq!(p[0].url, "https://cdn.example.org/data/h4sh/1-a.jpg");
        let mut saver = s.clone();
        saver.saver = true;
        assert_eq!(md.pages(&saver, "a1b2", &ch[0], &mut |g| r.get(g)).unwrap()[2].url, "https://cdn.example.org/data-saver/h4sh/3-c.jpg");
    }

    #[test]
    fn download_capitolo_cbz() {
        let mut r = Rec::new(&[("https://api.mangadex.org/manga/", FEED.as_bytes()), ("https://api.mangadex.org/at-home/", HOME.as_bytes()), ("https://cdn.example.org/", b"\xFF\xD8img")]);
        let s = Settings::default();
        let ch = MangaDex.chapters(&s, "a1b2", &mut |g| r.get(g)).unwrap();
        let m = Manga { id: "a1b2".into(), title: "Il gatto: della nebbia".into(), rtl: true, authors: vec!["Studio Haiku".into()], ..Default::default() };
        let mut q = Jobs::default();
        assert!(q.push(Job::new("mangadex", &m, &ch[0], false)));
        assert!(!q.push(Job::new("mangadex", &m, &ch[0], false)), "una volta sola");
        assert_eq!(q.items[0].dest, "Il gatto  della nebbia/001 Il messaggio.cbz".replace("  ", " "));
        let mut saved: Vec<(String, Vec<u8>)> = Vec::new();
        let mut now = 0;
        let before = r.log.len();
        // la pausa tra le richieste rispetta il limite di MangaDex
        while q.waiting() > 0 {
            q.step(now, &|_| Settings::default(), &mut |g| r.get(g), &mut |j, b| {
                saved.push((j.dest.clone(), b.to_vec()));
                true
            });
            now += 100;
        }
        assert_eq!(r.log.len() - before, 1 + 3, "elenco delle pagine e tre immagini");
        assert!(now >= 4 * 250);
        assert!(matches!(q.items[0].state, JobState::Done(_)));
        let c = crate::biblioteca::comics::open("x.cbz", &saved[0].1).unwrap();
        assert_eq!(c.pages.len(), 3);
        assert!(c.rtl == Some(true) && c.series == "Il gatto: della nebbia" && c.number == Some(1.0));
        // un capitolo esterno fallisce con il motivo
        q.push(Job::new("mangadex", &m, &ch[2], false));
        while q.waiting() > 0 {
            q.step(now, &|_| Settings::default(), &mut |g| r.get(g), &mut |_, _| true);
            now += 300;
        }
        assert!(matches!(&q.items[1].state, JobState::Failed(e) if e.contains("editore")));
    }

    #[test]
    fn komga_e_suwayomi() {
        let mut r = Rec::new(&[("http://nas:25600/api/v1/series?", KOMGA_SERIES.as_bytes()), ("http://nas:25600/api/v1/series/s1/books", KOMGA_BOOKS.as_bytes()), ("http://pi:4567/api/v1/category/0", SUWA_LIB.as_bytes()), ("http://pi:4567/api/v1/manga/7/chapters", SUWA_CH.as_bytes())]);
        let mut s = Settings { url: "nas:25600/".into(), user: "ivan".into(), pass: "segreto".into(), ..Default::default() };
        assert!(Komga.browse(&Settings::default(), Section::Popular, 0, &mut |g| r.get(g)).unwrap_err().contains("indirizzo"));
        let l = Komga.browse(&s, Section::Popular, 0, &mut |g| r.get(g)).unwrap();
        assert_eq!(r.log[0].headers, [("Authorization".into(), format!("Basic {}", base64(b"ivan:segreto")))]);
        assert_eq!((l[0].title.as_str(), l[0].cover.as_str(), l[0].rtl), ("Gatto Nebbia", "http://nas:25600/api/v1/series/s1/thumbnail", true));
        assert_eq!(l[0].authors, ["Marta"]);
        let ch = Komga.chapters(&s, "s1", &mut |g| r.get(g)).unwrap();
        assert_eq!((ch[1].title.as_str(), ch[1].pages), ("Il porto vecchio", 4));
        let p = Komga.pages(&s, "s1", &ch[1], &mut |g| r.get(g)).unwrap();
        assert_eq!((p.len(), p[3].url.as_str()), (4, "http://nas:25600/api/v1/books/b2/pages/4"));
        s = Settings { url: "http://pi:4567".into(), ..Default::default() };
        let l = Suwayomi.browse(&s, Section::Popular, 0, &mut |g| r.get(g)).unwrap();
        assert_eq!((l[0].id.as_str(), l[0].cover.as_str(), l[0].status.as_str()), ("7", "http://pi:4567/api/v1/manga/7/thumbnail", "In corso"));
        assert_eq!(Suwayomi.search(&s, "TORRE", 0, &mut |g| r.get(g)).unwrap().len(), 1);
        let ch = Suwayomi.chapters(&s, "7", &mut |g| r.get(g)).unwrap();
        assert_eq!((ch[0].number.as_str(), ch[0].date.as_str(), ch[0].id.as_str()), ("1", "2025-11-28", "7/1"));
        assert_eq!(Suwayomi.pages(&s, "7", &ch[0], &mut |g| r.get(g)).unwrap()[1].url, "http://pi:4567/api/v1/manga/7/chapter/1/page/1");
    }

    #[test]
    fn cataloghi_e_lingue() {
        // il catalogo di prova funziona senza rete, con le stesse chiamate
        let s = Settings::default();
        let p = server("prova").unwrap();
        let l = p.browse(&s, Section::Popular, 0, &mut offline).unwrap();
        assert!(l.iter().any(|m| m.title == "Manga"));
        let manga = l.iter().find(|m| m.title == "Manga").unwrap();
        let ch = p.chapters(&s, &manga.id, &mut offline).unwrap();
        assert!(!ch.is_empty() && ch.iter().all(|c| c.file.starts_with("demo:fumetti/")));
        assert!(p.search(&s, "capitolo 3", 0, &mut offline).unwrap().len() == 1);
        let mut q = Jobs::default();
        q.push(Job::new("prova", manga, &ch[0], false));
        let mut out = String::new();
        q.step(0, &|_| Settings::default(), &mut offline, &mut |j, b| {
            out = format!("{} {}", j.dest, b.len());
            b.starts_with(b"PK")
        });
        assert!(out.starts_with("Manga/") && out.contains(".cbz"), "{out}");
        // Gutenberg: libri in italiano per lingua
        let g = Catalog(GUTENBERG);
        assert!(g.start(&s, Section::Italian).unwrap().contains("query=l.it"));
        assert!(Job::new("gutenberg", &Manga { title: "I promessi sposi".into(), ..Default::default() }, &Chapter { file: "https://www.gutenberg.org/ebooks/45334.epub3.images".into(), ..Default::default() }, true).dest.ends_with(".epub"));
        // senza rete gli altri dicono perché
        assert!(server("mangadex").unwrap().browse(&s, Section::Popular, 0, &mut offline).unwrap_err().contains("Rete"));
        // filtro per lingua della lista
        assert!(all().iter().all(|x| speaks(&x.info(), "it")));
        assert!(speaks(&MangaDex.info(), "ja") && !speaks(&PROVA, "en"));
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(date_ms(1_764_288_000_000.0), "2025-11-28");
    }

    #[test]
    fn registrate() {
        let s = Settings::default();
        let l = MangaDex.browse(&s, Section::Italian, 0, &mut recorded).unwrap();
        let m = MangaDex.details(&s, &l[1].id, &mut recorded).unwrap();
        assert_eq!(m.title, l[1].title);
        let cover = recorded(&MangaDex.cover(&s, &m).unwrap()).unwrap();
        assert!(prisma::image::decode(&cover).is_ok());
        let ch = MangaDex.chapters(&s, &m.id, &mut recorded).unwrap();
        let p = MangaDex.pages(&s, &m.id, &ch[0], &mut recorded).unwrap();
        assert!(prisma::image::decode(&recorded(&p[2]).unwrap()).is_ok());
    }

    #[test]
    fn aggiornamenti() {
        let c = |id: &str| Chapter { id: id.into(), ..Default::default() };
        let mut f = Follow::default();
        assert_eq!(f.update(&[c("1"), c("2")]), 0, "la prima volta niente novità");
        assert_eq!(f.update(&[c("1"), c("2"), c("3")]), 1);
        assert_eq!(f.fresh[0].id, "3");
        assert_eq!(f.update(&[c("1"), c("2"), c("3")]), 0);
    }
}
