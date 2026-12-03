//! Biblioteca: libri e manuali. Documento: lo scaffale (libri, pagina corrente, segnalibri).
//! Si leggono testi e Markdown, impaginati a righe; PDF ed EPUB non ancora.
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::{format, string::String, vec::Vec};

/// Righe per pagina quando legge un agente (la scrivania impagina sull'altezza della finestra).
pub const LINES: usize = 30;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    pub path: String,
    pub title: String,
    /// Pagina corrente, da 0.
    pub page: u32,
    pub marks: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shelf {
    pub books: Vec<Book>,
}

/// Pagine di `per` righe ciascuna (almeno una, anche se il testo è vuoto).
pub fn pages(t: &str, per: usize) -> Vec<&str> {
    let mut v = Vec::new();
    let (mut start, mut n) = (0, 0);
    for (i, c) in t.char_indices() {
        if c == '\n' {
            n += 1;
            if n == per.max(1) {
                v.push(&t[start..=i]);
                (start, n) = (i + 1, 0);
            }
        }
    }
    if start < t.len() || v.is_empty() {
        v.push(&t[start..]);
    }
    v
}

/// Titolo: il primo titolo Markdown, altrimenti il nome del file senza estensione.
pub fn title(path: &str, t: &str) -> String {
    t.lines().find_map(|l| l.strip_prefix("# ")).map(String::from).unwrap_or_else(|| {
        let n = path.rsplit('/').next().unwrap_or(path);
        n.rsplit_once('.').map_or(n, |(a, _)| a).into()
    })
}

impl Shelf {
    pub fn find(&mut self, path: &str) -> Result<&mut Book, String> {
        self.books.iter_mut().find(|b| b.path == path).ok_or_else(|| format!("libro assente / not on shelf: {path}"))
    }
    /// Una riga per libro: percorso, titolo, pagina, segnalibri separati da virgole.
    pub fn to_text(&self) -> String {
        self.books.iter().map(|b| format!("{}\t{}\t{}\t{}\n", b.path, b.title, b.page, b.marks.iter().map(|m| format!("{m}")).collect::<Vec<_>>().join(","))).collect()
    }
    /// Le righe rotte si saltano: un libro illeggibile non deve costare tutto lo scaffale.
    pub fn from_text(s: &str) -> Shelf {
        let book = |l: &str| {
            let f: Vec<&str> = l.split('\t').collect();
            let [path, title, page, marks] = f[..] else { return None };
            let mut marks: Vec<u32> = marks.split(',').filter_map(|m| m.parse().ok()).collect();
            marks.sort_unstable();
            marks.dedup();
            Some(Book { path: path.into(), title: title.into(), page: page.parse().ok()?, marks })
        };
        Shelf { books: s.lines().filter_map(book).collect() }
    }
}

fn load(s: &State, path: &str) -> Result<String, String> {
    if path.ends_with(".pdf") || path.ends_with(".epub") {
        return Err("PDF ed EPUB non ancora supportati / not supported yet".into());
    }
    let b = (s.load)(path).ok_or_else(|| format!("file illeggibile / cannot read {path}"))?;
    String::from_utf8(b).map_err(|_| "non è testo UTF-8 / not UTF-8 text".into())
}

fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?;
    let t = load(s, path).unwrap_or_default();
    let title = a.get("title").str().map_or_else(|| title(path, &t), String::from).replace(['\t', '\n', '\r'], " ");
    if s.shelf.find(path).is_err() {
        s.shelf.books.push(Book { path: path.into(), title: title.clone(), ..Default::default() });
    }
    Ok(format!("{title}: {} pagine / pages", pages(&t, LINES).len()))
}

fn read(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let t = load(s, path)?;
    let p = pages(&t, LINES);
    let b = s.shelf.find(path)?;
    if let Some(n) = int(a, "page") {
        b.page = n.clamp(0, p.len() as i64 - 1) as u32;
    }
    b.page = b.page.min(p.len() as u32 - 1);
    Ok(format!("[{}/{}]\n{}", b.page + 1, p.len(), p[b.page as usize]))
}

fn mark(s: &mut State, a: &Value) -> Result<String, String> {
    let b = s.shelf.find(text(a, "path")?)?;
    let m = int(a, "page").map_or(b.page, |p| p.max(0) as u32);
    match b.marks.binary_search(&m) {
        Ok(i) => _ = b.marks.remove(i),
        Err(i) => b.marks.insert(i, m),
    }
    Ok(format!("segnalibri / bookmarks: {:?}", b.marks))
}

fn show(s: &mut State, _: &Value) -> Result<String, String> {
    Ok(if s.shelf.books.is_empty() { "scaffale vuoto / empty shelf".into() } else { s.shelf.books.iter().map(|b| format!("{}\t{}\tpag. {}\t{:?}\n", b.path, b.title, b.page + 1, b.marks)).collect() })
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "biblioteca_add", desc: "Mette un libro (testo o Markdown) sullo scaffale / Add a book", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"title":{"type":"string"}},"required":["path"]}"#, run: add },
        Tool { name: "biblioteca_read", desc: "Legge una pagina (da 0; senza 'page' la corrente) e la ricorda / Read a page", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"page":{"type":"integer"}},"required":["path"]}"#, run: read },
        Tool { name: "biblioteca_mark", desc: "Mette o toglie un segnalibro (senza 'page' sulla corrente) / Toggle a bookmark", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"page":{"type":"integer"}},"required":["path"]}"#, run: mark },
        Tool { name: "biblioteca_show", desc: "Mostra lo scaffale / Show the shelf", schema: r#"{"type":"object","properties":{}}"#, run: show },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn paging_and_marks() {
        assert_eq!(pages("a\nb\nc\n", 2), ["a\nb\n", "c\n"]);
        assert_eq!(pages("a\nb\n", 2), ["a\nb\n"]);
        assert_eq!(pages("", 5), [""]);
        assert_eq!(title("x/note.md", "testo\n# Titolo\n"), "Titolo");
        assert_eq!(title("x/note.md", ""), "note");
        let mut s = State::default();
        s.load = |_| Some("# Libro\n".repeat(70).into_bytes());
        assert!(add(&mut s, &parse(r#"{"path":"l.md"}"#).unwrap()).unwrap().contains("3 pagine"));
        assert!(read(&mut s, &parse(r#"{"path":"l.md","page":9}"#).unwrap()).unwrap().starts_with("[3/3]"));
        mark(&mut s, &parse(r#"{"path":"l.md"}"#).unwrap()).unwrap();
        mark(&mut s, &parse(r#"{"path":"l.md","page":0}"#).unwrap()).unwrap();
        assert_eq!(s.shelf.books[0].marks, [0, 2]);
        assert_eq!(Shelf::from_text(&s.shelf.to_text()), s.shelf);
        // righe rotte saltate, segnalibri riordinati
        let sh = Shelf::from_text("rotta\na.md\tA\t1\t5,2,5\n");
        assert_eq!((sh.books.len(), &sh.books[0].marks[..]), (1, &[2, 5][..]));
        assert!(add(&mut s, &parse(r#"{"path":"a\tb.md"}"#).unwrap()).is_err());
        assert!(read(&mut s, &parse(r#"{"path":"l.pdf"}"#).unwrap()).is_err());
    }
}
