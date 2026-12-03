//! Biblioteca: libri e manuali, come Apple Books. Qui c'è tutto tranne il disegno:
//!  - `doc`: modello a blocchi comune e Markdown; `epub`: EPUB 2/3; `pdf`: testo dei PDF;
//!  - lo scaffale (`Shelf`): libri, posizione, segnalibri, sottolineature con note, raccolte,
//!    preferenze di lettura; si salva a righe (`to_text`/`from_text`);
//!  - i libri compresi: i manuali di `docs/manuali/*.md` (sempre aggiornati: `include_str!`)
//!    e due esempi di pubblico dominio (un EPUB e un PDF);
//!  - gli strumenti MCP: tutto quello che si fa dalla finestra.
//!
//! Le posizioni sono caratteri del testo (`Doc::at`), non pagine: restano giuste a ogni
//! dimensione della finestra e del testo.
pub mod doc;
pub mod epub;
pub mod pdf;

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
    path.len() > 4 && path[path.len() - 4..].eq_ignore_ascii_case(".pdf")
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
    let mut d = if bytes.starts_with(b"%PDF") {
        pdf::read(bytes)?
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
pub const FONTS: [&str; 2] = ["Inter", "JetBrains Mono"];
/// Corpi del testo (punti, a schermo normale).
pub const SIZES: [i32; 7] = [13, 15, 17, 19, 22, 26, 30];
pub const SPACINGS: [&str; 3] = ["Compatta", "Normale", "Ampia"];
/// Raccolte fisse (le altre le crea chi legge).
pub const COLLECTIONS: [&str; 5] = ["Manuali di HaikuOS", "Libri", "PDF", "Da leggere", "Finiti"];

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
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { theme: 0, font: 0, size: 2, spacing: 1, justify: false, curl: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shelf {
    pub books: Vec<Book>,
    pub prefs: Prefs,
    /// Raccolte create da chi legge, in ordine.
    pub colls: Vec<String>,
    /// Contatore delle aperture (per «Continua a leggere»).
    pub clock: u32,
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
    /// Il libro è nella raccolta `name` (fissa o creata da chi legge)?
    pub fn in_collection(b: &Book, name: &str) -> bool {
        match name {
            "Manuali di HaikuOS" => is_manual(&b.path),
            "Libri" => !is_pdf(&b.path) && !is_manual(&b.path),
            "PDF" => is_pdf(&b.path),
            "Da leggere" => b.want,
            "Finiti" => b.done,
            n => b.colls.iter().any(|c| c == n),
        }
    }
    /// Mette o toglie un libro da una raccolta. Le raccolte create si creano al volo.
    pub fn set_collection(&mut self, path: &str, name: &str, on: bool) -> Result<(), String> {
        field(name, "|")?;
        if matches!(name, "Manuali di HaikuOS" | "Libri" | "PDF") {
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
        let mut s = format!("prefs\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", p.theme, p.font, p.size, p.spacing, p.justify as u8, p.curl as u8, self.clock);
        for c in &self.colls {
            s += &format!("coll\t{c}\n");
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
                ["prefs", t, fo, si, sp, j, c, clock] => {
                    let b = |v: &str, max: usize| n(v).map_or(0, |x| x.min(max as u32 - 1) as u8);
                    sh.prefs = Prefs { theme: b(t, THEMES.len()), font: b(fo, FONTS.len()), size: b(si, SIZES.len()), spacing: b(sp, SPACINGS.len()), justify: j == "1", curl: c == "1" };
                    sh.clock = n(clock).unwrap_or(0);
                }
                ["coll", c] if !c.is_empty() => sh.colls.push(c.into()),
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
    let mut out = String::new();
    let paths = builtin().into_iter().chain(s.shelf.books.iter().map(|b| b.path.clone())).collect::<Vec<_>>();
    for p in paths {
        if s.shelf.get(&p).is_none() {
            if let Ok(d) = load(s, &p) {
                s.shelf.ensure(&p, &d);
            }
        }
        let Some(b) = s.shelf.get(&p) else { continue };
        if out.contains(&format!("{}\t", b.path)) || coll.is_some_and(|c| !Shelf::in_collection(b, c)) {
            continue;
        }
        let fl = [(b.want, " · da leggere"), (b.done, " · finito")].iter().filter(|f| f.0).map(|f| f.1).collect::<String>();
        out += &format!("{}\t{} — {}\t{}%{fl}\n", b.path, b.title, b.author, b.progress());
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
    Ok(format!("tema {}, carattere {}, corpo {} ({} pt), interlinea {}, giustificato {}, voltapagina {}", THEMES[p.theme as usize], FONTS[p.font as usize], p.size, SIZES[p.size as usize], SPACINGS[p.spacing as usize], p.justify, if p.curl { "arriccia" } else { "scorri" }))
}

macro_rules! schema {
    ($($extra:literal),*) => { concat!(r#"{"type":"object","properties":{"path":{"type":"string"}"#, $(",", $extra,)* r#"},"required":["path"]}"#) };
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "biblioteca_list", desc: "Libri (compresi manuali ed esempi) con avanzamento e raccolte; 'collection' filtra / List books", schema: r#"{"type":"object","properties":{"collection":{"type":"string"}}}"#, run: list },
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
        Tool { name: "biblioteca_prefs", desc: "Aspetto della lettura: theme (Originale, Quieto, Carta, Deciso, Calmo, Concentrato, Notte), font, size 0-6, spacing (Compatta, Normale, Ampia), justify, turn (scorri, arriccia) / Reading appearance", schema: r#"{"type":"object","properties":{"theme":{"type":"string"},"font":{"type":"string"},"size":{"type":"integer"},"spacing":{"type":"string"},"justify":{"type":"boolean"},"turn":{"type":"string"}}}"#, run: prefs },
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
        sh.prefs = Prefs { theme: 2, font: 1, size: 4, spacing: 2, justify: true, curl: true };
        sh.colls.push("Estate".into());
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
