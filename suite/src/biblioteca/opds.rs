//! Fonti in rete per i fumetti: cataloghi OPDS 1.2 (Atom), il formato aperto delle
//! biblioteche digitali, che parlano anche i server Komga e Kavita. Niente siti pirata né
//! «scraping»: solo cataloghi che chi legge sceglie di aggiungere.
//!  - `parse`: un feed Atom in voci con titolo, autori, trama, categorie e collegamenti
//!    (sottosezioni, file da scaricare, miniature, pagina dopo, ricerca);
//!  - `Source`: una fonte che dà feed e file; `Opds` per i cataloghi (anche Komga e Kavita,
//!    che espongono OPDS a indirizzi noti), `Demo` per il catalogo di prova senza rete;
//!  - `Queue`: la coda dei download, un file per passo.
use super::comics::{DEMO, DEMO_EXTRA};
use super::epub::{attr, entities, tokens, Tok};
use alloc::{boxed::Box, format, string::String, vec::Vec};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Link {
    pub rel: String,
    pub href: String,
    pub typ: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub updated: String,
    pub summary: String,
    pub categories: Vec<String>,
    pub links: Vec<Link>,
}

impl Entry {
    fn link(&self, f: impl Fn(&Link) -> bool) -> Option<&Link> {
        self.links.iter().find(|l| f(l))
    }
    /// Il file da scaricare (preferito il CBZ).
    pub fn acquisition(&self) -> Option<&Link> {
        let acq = |l: &Link| l.rel.starts_with("http://opds-spec.org/acquisition");
        self.link(|l| acq(l) && l.typ.contains("comicbook")).or_else(|| self.link(acq))
    }
    pub fn thumbnail(&self) -> Option<&Link> {
        self.link(|l| l.rel.ends_with("image/thumbnail")).or_else(|| self.link(|l| l.rel.ends_with("/image")))
    }
    /// Sottosezione del catalogo (altro feed).
    pub fn navigation(&self) -> Option<&Link> {
        self.link(|l| l.typ.contains("profile=opds-catalog") || l.rel == "subsection" || (l.typ.starts_with("application/atom+xml") && !l.rel.contains("acquisition")))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Feed {
    pub id: String,
    pub title: String,
    pub updated: String,
    pub entries: Vec<Entry>,
    pub links: Vec<Link>,
}

impl Feed {
    /// Pagina successiva.
    pub fn next(&self) -> Option<&str> {
        self.links.iter().find(|l| l.rel == "next").map(|l| l.href.as_str())
    }
    /// Indirizzo di ricerca (modello con `{searchTerms}`), se il catalogo lo dà.
    pub fn search(&self, q: &str) -> Option<String> {
        let l = self.links.iter().find(|l| l.rel == "search" && l.href.contains("{searchTerms}"))?;
        Some(l.href.replace("{searchTerms}", &encode(q)))
    }
}

/// Codifica per URL (percent-encoding) delle parole cercate.
pub fn encode(q: &str) -> String {
    q.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).into() } else { format!("%{b:02X}") }).collect()
}

/// Indirizzo `href` relativo al feed `base`.
pub fn resolve(base: &str, href: &str) -> String {
    if href.contains("://") || href.starts_with("demo:") {
        return href.into();
    }
    let scheme = base.find("://").map_or(0, |i| i + 3);
    if href.starts_with('/') {
        let host = base[scheme..].find('/').map_or(base.len(), |i| i + scheme);
        return format!("{}{href}", &base[..host]);
    }
    let dir = match base.rfind('/') {
        Some(i) if i >= scheme => &base[..i],
        _ if scheme > 0 => base,
        _ => "",
    };
    super::epub::join(dir, href).replacen(":/", "://", (scheme > 0) as usize)
}

/// Legge un feed OPDS (Atom). `base` risolve i collegamenti relativi.
pub fn parse(xml: &str, base: &str) -> Result<Feed, String> {
    let mut f = Feed::default();
    let (mut entry, mut field, mut author, mut seen) = (None::<Entry>, "", false, false);
    for t in tokens(xml) {
        match t {
            Tok::Open("feed", ..) => seen = true,
            Tok::Open("entry", _, false) => entry = Some(Entry::default()),
            Tok::Close("entry") => f.entries.extend(entry.take()),
            Tok::Open("author", _, false) => author = true,
            Tok::Close("author") => author = false,
            Tok::Open("link", a, _) => {
                let l = Link { rel: attr(a, "rel").unwrap_or_default(), href: resolve(base, &attr(a, "href").unwrap_or_default()), typ: attr(a, "type").unwrap_or_default(), title: attr(a, "title").unwrap_or_default() };
                match &mut entry {
                    Some(e) => e.links.push(l),
                    None => f.links.push(l),
                }
            }
            Tok::Open("category", a, _) => {
                if let (Some(e), Some(c)) = (&mut entry, attr(a, "label").or_else(|| attr(a, "term"))) {
                    e.categories.push(c);
                }
            }
            Tok::Open(n, _, false) => field = n,
            Tok::Close(_) => field = "",
            Tok::Text(x) => {
                let v = entities(x.trim());
                if v.is_empty() {
                    continue;
                }
                match (&mut entry, field) {
                    (Some(e), "name") if author => e.authors.push(v),
                    (Some(e), "title") => e.title = v,
                    (Some(e), "id") => e.id = v,
                    (Some(e), "updated") => e.updated = v,
                    (Some(e), "summary" | "content") if e.summary.is_empty() => e.summary = v,
                    (None, "title") => f.title = v,
                    (None, "id") => f.id = v,
                    (None, "updated") => f.updated = v,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if !seen {
        return Err("non è un catalogo OPDS (manca <feed>) / not an OPDS feed".into());
    }
    Ok(f)
}

// ---------------------------------------------------------------- fonti

/// Accesso alla rete: indirizzo → byte. Sulla scrivania senza rete risponde con un errore.
pub type Net<'a> = &'a mut dyn FnMut(&str) -> Result<Vec<u8>, String>;

/// Una fonte di fumetti. Per aggiungerne un tipo basta implementare questi tre metodi.
pub trait Source {
    fn name(&self) -> &str;
    /// Indirizzo del feed iniziale.
    fn start(&self) -> String;
    /// Byte di un feed o di un file.
    fn get(&self, url: &str, net: Net) -> Result<Vec<u8>, String>;
    fn feed(&self, url: &str, net: Net) -> Result<Feed, String> {
        let b = self.get(url, net)?;
        parse(&String::from_utf8_lossy(&b), url)
    }
}

/// Catalogo OPDS in rete.
pub struct Opds {
    pub name: String,
    pub url: String,
}

impl Opds {
    /// Server Komga: il catalogo OPDS sta in `/opds/v1.2/catalog` (chiede utente e password,
    /// che qui non si gestiscono ancora: il server deve permettere la lettura anonima).
    pub fn komga(name: &str, server: &str) -> Opds {
        Opds { name: name.into(), url: format!("{}/opds/v1.2/catalog", server.trim_end_matches('/')) }
    }
    /// Server Kavita: il catalogo OPDS sta in `/api/opds/<chiave>` (la chiave è nel profilo).
    pub fn kavita(name: &str, server: &str, key: &str) -> Opds {
        Opds { name: name.into(), url: format!("{}/api/opds/{key}", server.trim_end_matches('/')) }
    }
}

impl Source for Opds {
    fn name(&self) -> &str {
        &self.name
    }
    fn start(&self) -> String {
        self.url.clone()
    }
    fn get(&self, url: &str, net: Net) -> Result<Vec<u8>, String> {
        net(url)
    }
}

/// Catalogo di prova, tutto in memoria: indirizzi `demo:`.
pub struct Demo;

pub const DEMO_URL: &str = "demo:catalogo.xml";
const DEMO_FEED: &str = include_str!("demo/catalogo.xml");

impl Source for Demo {
    fn name(&self) -> &str {
        "Catalogo di prova"
    }
    fn start(&self) -> String {
        DEMO_URL.into()
    }
    fn get(&self, url: &str, _: Net) -> Result<Vec<u8>, String> {
        let p = url.strip_prefix("demo:").ok_or("indirizzo fuori dal catalogo di prova / not a demo URL")?;
        let p = p.split('?').next().unwrap_or(p);
        if let Some(q) = url.split_once("?q=").map(|q| q.1) {
            return Ok(search_demo(q).into_bytes());
        }
        if p == "catalogo.xml" {
            return Ok(DEMO_FEED.as_bytes().into());
        }
        if let Some(s) = p.strip_prefix("sezione/") {
            return Ok(section(s).into_bytes());
        }
        let (cover, p) = match p.strip_prefix("copertina/") {
            Some(c) => (true, c),
            None => (false, p.strip_prefix("fumetti/").unwrap_or(p)),
        };
        let p = p.replace("%20", " ");
        let b = DEMO.iter().map(|d| (d.0.strip_prefix("Fumetti/").unwrap_or(d.0), d.1)).chain(DEMO_EXTRA.iter().copied()).find(|d| d.0 == p).map(|d| d.1).ok_or_else(|| format!("{p}: non c'è / not found"))?;
        match cover {
            // miniatura: la prima pagina del fumetto
            true => super::comics::open(&p, b)?.pages.into_iter().next().ok_or_else(|| "senza pagine".into()),
            false => Ok(b.to_vec()),
        }
    }
}

/// Le voci del catalogo di prova stanno tutte in `catalogo.xml`: le sezioni ne sono filtri per
/// categoria, la ricerca un filtro sul titolo.
fn filtered(title: &str, keep: impl Fn(&Entry) -> bool) -> String {
    let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    let all = parse(DEMO_FEED, DEMO_URL).unwrap_or_default();
    let mut s = format!("<feed xmlns=\"http://www.w3.org/2005/Atom\"><id>demo:{title}</id><title>{title}</title>");
    for e in all.entries.iter().filter(|e| e.acquisition().is_some() && keep(e)) {
        s += &format!("<entry><id>{}</id><title>{}</title><updated>{}</updated><author><name>{}</name></author><summary>{}</summary>", x(&e.id), x(&e.title), e.updated, x(&e.authors.join(", ")), x(&e.summary));
        for c in &e.categories {
            s += &format!("<category term=\"{}\"/>", x(c));
        }
        for l in &e.links {
            s += &format!("<link rel=\"{}\" href=\"{}\" type=\"{}\"/>", l.rel, x(&l.href), l.typ);
        }
        s += "</entry>";
    }
    s + "</feed>"
}
fn section(name: &str) -> String {
    let name = name.replace("%20", " ");
    filtered(&name, |e| e.categories.iter().any(|c| *c == name))
}
fn search_demo(q: &str) -> String {
    let q = q.replace("%20", " ").to_lowercase();
    filtered("Ricerca", |e| e.title.to_lowercase().contains(&q))
}

/// Tipi di fonte che si sanno creare: (nome, spiegazione).
pub const KINDS: [(&str, &str); 4] = [("OPDS", "indirizzo del catalogo"), ("Komga", "indirizzo del server"), ("Kavita", "server e chiave OPDS"), ("Prova", "catalogo senza rete")];

/// Una fonte da tipo, nome e indirizzo (per Kavita: `server chiave`).
pub fn make(kind: &str, name: &str, url: &str) -> Box<dyn Source> {
    match kind {
        "Komga" => Box::new(Opds::komga(name, url)),
        "Kavita" => {
            let (s, k) = url.split_once(' ').unwrap_or((url, ""));
            Box::new(Opds::kavita(name, s, k))
        }
        "Prova" => Box::new(Demo),
        _ => Box::new(Opds { name: name.into(), url: url.into() }),
    }
}

/// Dove salvare un file scaricato, sotto la cartella dei fumetti: la cartella del file nel
/// catalogo diventa la serie («…/Gatto Nebbia/Capitolo 3.cbz»), altrimenti «Scaricati».
pub fn destination(url: &str) -> String {
    let p = url.split(['?', '#']).next().unwrap_or(url);
    // il percorso, senza schema e server
    let p = match p.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |x| x.1),
        None => p.split_once(':').map_or(p, |x| x.1),
    };
    let mut parts = p.rsplit('/');
    let file = parts.next().unwrap_or("fumetto.cbz").replace("%20", " ");
    let dir = parts.next().filter(|d| !d.is_empty() && *d != "fumetti").map_or("Scaricati".into(), |d| d.replace("%20", " "));
    format!("{dir}/{file}")
}

// ---------------------------------------------------------------- download

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Waiting,
    Done(u32),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub title: String,
    pub url: String,
    /// Percorso relativo alla cartella dei fumetti.
    pub dest: String,
    pub state: State,
}

/// Coda dei download: uno per passo, così la finestra resta viva e si vede avanzare.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    pub items: Vec<Download>,
}

impl Queue {
    /// Mette in coda (una volta sola per indirizzo, se non è già scaricato).
    pub fn push(&mut self, title: &str, url: &str) -> bool {
        if self.items.iter().any(|d| d.url == url && !matches!(d.state, State::Failed(_))) {
            return false;
        }
        self.items.retain(|d| d.url != url);
        self.items.push(Download { title: title.into(), url: url.into(), dest: destination(url), state: State::Waiting });
        true
    }
    pub fn waiting(&self) -> usize {
        self.items.iter().filter(|d| d.state == State::Waiting).count()
    }
    /// Scarica il primo in attesa e lo salva con `save(dest, byte)`. Falso se non c'era niente.
    pub fn step(&mut self, src: &dyn Source, net: Net, save: &mut dyn FnMut(&str, &[u8]) -> bool) -> bool {
        let Some(d) = self.items.iter_mut().find(|d| d.state == State::Waiting) else { return false };
        d.state = match src.get(&d.url, net) {
            Ok(b) if b.is_empty() => State::Failed("file vuoto".into()),
            Ok(b) if save(&d.dest, &b) => State::Done(b.len() as u32),
            Ok(_) => State::Failed("non si salva".into()),
            Err(e) => State::Failed(e),
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog">
  <id>urn:uuid:1</id><title>Biblioteca &amp; Co.</title><updated>2026-11-30T10:00:00Z</updated>
  <link rel="self" href="/opds/root.xml" type="application/atom+xml;profile=opds-catalog;kind=navigation"/>
  <link rel="search" href="cerca?q={searchTerms}" type="application/atom+xml"/>
  <link rel="next" href="root.xml?page=2" type="application/atom+xml;profile=opds-catalog"/>
  <entry>
    <title>Manga</title><id>urn:manga</id><updated>2026-11-29T10:00:00Z</updated>
    <content type="text">Da destra a sinistra</content>
    <link rel="subsection" href="manga.xml" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  </entry>
  <entry>
    <title>Il faro</title><id>urn:faro</id><updated>2026-11-28T09:00:00Z</updated>
    <author><name>Marta</name></author><author><name>Ivan</name></author>
    <summary>Una notte di tempesta.</summary>
    <category term="avv" label="Avventura"/><category term="Mare"/>
    <link rel="http://opds-spec.org/image/thumbnail" href="/img/faro-t.jpg" type="image/jpeg"/>
    <link rel="http://opds-spec.org/acquisition" href="/file/faro.epub" type="application/epub+zip"/>
    <link rel="http://opds-spec.org/acquisition/open-access" href="../file/Il%20faro.cbz" type="application/vnd.comicbook+zip"/>
  </entry>
</feed>"#;

    #[test]
    fn opds_parse() {
        let f = parse(FEED, "https://libri.example/opds/root.xml").unwrap();
        assert_eq!((f.title.as_str(), f.id.as_str(), f.entries.len()), ("Biblioteca & Co.", "urn:uuid:1", 2));
        assert_eq!(f.next(), Some("https://libri.example/opds/root.xml?page=2"));
        assert_eq!(f.search("gatto nero").as_deref(), Some("https://libri.example/opds/cerca?q=gatto%20nero"));
        let m = &f.entries[0];
        assert_eq!(m.navigation().unwrap().href, "https://libri.example/opds/manga.xml");
        assert!(m.acquisition().is_none());
        assert_eq!(m.summary, "Da destra a sinistra");
        let e = &f.entries[1];
        assert_eq!(e.authors, ["Marta", "Ivan"]);
        assert_eq!(e.categories, ["Avventura", "Mare"]);
        assert_eq!(e.thumbnail().unwrap().href, "https://libri.example/img/faro-t.jpg");
        // il CBZ prima dell'EPUB, e la sua cartella risolta
        assert_eq!(e.acquisition().unwrap().href, "https://libri.example/file/Il%20faro.cbz");
        assert!(e.navigation().is_none());
        assert_eq!(destination(&e.acquisition().unwrap().href), "file/Il faro.cbz");
        assert_eq!(destination("https://x.org/get?id=3"), "Scaricati/get");
        assert!(parse("<html><body>no</body></html>", "").is_err());
        for bad in ["", "<feed", "<feed><entry><link href=", "<feed><entry></feed>"] {
            let _ = parse(bad, "x");
        }
    }

    #[test]
    fn sources_and_queue() {
        assert_eq!(Opds::komga("k", "http://nas:25600/").start(), "http://nas:25600/opds/v1.2/catalog");
        assert_eq!(make("Kavita", "k", "http://nas:5000 abc").start(), "http://nas:5000/api/opds/abc");
        let mut offline = |_: &str| -> Result<Vec<u8>, String> { Err("rete assente".into()) };
        assert!(make("OPDS", "x", "http://x/opds").feed("http://x/opds", &mut offline).unwrap_err().contains("rete"));
        // catalogo di prova: sezioni, ricerca, file
        let d = Demo;
        let root = d.feed(&d.start(), &mut offline).unwrap();
        assert!(root.entries.iter().any(|e| e.navigation().is_some()));
        let nav = root.entries.iter().find_map(|e| e.navigation()).unwrap().href.clone();
        let sec = d.feed(&nav, &mut offline).unwrap();
        assert!(!sec.entries.is_empty() && sec.entries.iter().all(|e| e.acquisition().is_some()));
        let found = d.feed(&root.search("nebbia").unwrap(), &mut offline).unwrap();
        assert!(found.entries.iter().all(|e| e.title.contains("Nebbia")) && !found.entries.is_empty());
        let mut q = Queue::default();
        for e in &found.entries {
            q.push(&e.title, &e.acquisition().unwrap().href);
        }
        assert!(!q.push(&found.entries[0].title, &found.entries[0].acquisition().unwrap().href));
        q.push("rotto", "demo:fumetti/nessuno.cbz");
        let mut saved = Vec::new();
        while q.step(&d, &mut offline, &mut |p, b| {
            saved.push((String::from(p), b.len()));
            true
        }) {}
        assert_eq!(q.waiting(), 0);
        assert!(matches!(q.items.last().unwrap().state, State::Failed(_)));
        assert!(saved.iter().any(|s| s.0 == "Gatto Nebbia/Capitolo 3.cbz" && s.1 > 1000), "{saved:?}");
        assert!(super::super::comics::open("c.cbz", &d.get("demo:fumetti/Gatto Nebbia/Capitolo 3.cbz", &mut offline).unwrap()).is_ok());
    }
}
