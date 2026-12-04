//! EPUB 2 e 3: archivio zip (inflate di prisma), `META-INF/container.xml`, OPF (metadati,
//! manifest, spine, copertina), indice da `nav` (EPUB 3) o NCX (EPUB 2), capitoli XHTML in
//! blocchi del modello comune. CSS ignorato; niente DRM.
use super::doc::{Block, Doc, Kind, Span, Toc, BOLD, CELL, CODE, ITALIC, SUP};
use alloc::{format, string::String, vec::Vec};
use prisma::image::zlib;

/// Limite di un file estratto (difesa dalle bombe zip).
const MAX: usize = 16 << 20;

fn u16le(b: &[u8], i: usize) -> usize {
    b.get(i..i + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]) as usize)
}
fn u32le(b: &[u8], i: usize) -> usize {
    b.get(i..i + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// Archivio zip: nome → (metodo, posizione dei dati, dimensione compressa).
pub struct Zip<'a> {
    data: &'a [u8],
    pub names: Vec<(String, u16, usize, usize)>,
}

impl<'a> Zip<'a> {
    pub fn open(data: &'a [u8]) -> Option<Zip<'a>> {
        let eocd = (0..data.len().saturating_sub(21)).rev().take(70_000).find(|&i| data[i..].starts_with(b"PK\x05\x06"))?;
        let (n, mut p) = (u16le(data, eocd + 10), u32le(data, eocd + 16));
        let mut names = Vec::new();
        for _ in 0..n {
            if !data.get(p..)?.starts_with(b"PK\x01\x02") {
                break;
            }
            let (m, csize, nl, el, cl, lho) = (u16le(data, p + 10) as u16, u32le(data, p + 20), u16le(data, p + 28), u16le(data, p + 30), u16le(data, p + 32), u32le(data, p + 42));
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nl)?).into_owned();
            // dati dopo l'intestazione locale (nome e campo extra locali possono differire)
            let off = lho + 30 + u16le(data, lho + 26) + u16le(data, lho + 28);
            names.push((name, m, off, csize));
            p += 46 + nl + el + cl;
        }
        Some(Zip { data, names })
    }
    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let (_, m, off, len) = self.names.iter().find(|e| e.0 == name || e.0.eq_ignore_ascii_case(name))?;
        let raw = self.data.get(*off..off.checked_add(*len)?)?;
        match m {
            0 => Some(raw.to_vec()),
            8 => zlib::inflate(raw, MAX).ok(),
            _ => None,
        }
    }
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(|b| String::from_utf8_lossy(&b).into_owned())
    }
}

/// Token XML: tag (nome, attributi, chiusura, autochiuso) o testo.
#[derive(Debug)]
pub enum Tok<'a> {
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(&'a str),
}

/// Scorre i token di un XML/XHTML (commenti, CDATA, dichiarazioni saltati).
pub fn tokens(s: &str) -> impl Iterator<Item = Tok<'_>> {
    let mut i = 0;
    core::iter::from_fn(move || loop {
        let r = s.get(i..)?;
        if r.is_empty() {
            return None;
        }
        if let Some(t) = r.strip_prefix("<!--") {
            i += 4 + t.find("-->").map_or(t.len(), |e| e + 3);
            continue;
        }
        if r.starts_with("<!") || r.starts_with("<?") {
            i += r.find('>').map_or(r.len(), |e| e + 1);
            continue;
        }
        if r.starts_with('<') {
            let e = r.find('>').unwrap_or(r.len());
            i += (e + 1).min(r.len());
            let body = &r[1..e];
            if let Some(n) = body.strip_prefix('/') {
                return Some(Tok::Close(local(n.trim())));
            }
            let selfc = body.ends_with('/');
            let body = body.trim_end_matches('/');
            let (name, attrs) = body.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((body, ""));
            return Some(Tok::Open(local(name), attrs, selfc));
        }
        let e = r.find('<').unwrap_or(r.len());
        i += e;
        return Some(Tok::Text(&r[..e]));
    })
}

/// Nome senza prefisso di spazio dei nomi (`dc:title` → `title`).
fn local(n: &str) -> &str {
    n.rsplit(':').next().unwrap_or(n)
}

/// Valore di un attributo (con o senza prefisso), entità risolte.
pub fn attr(attrs: &str, k: &str) -> Option<String> {
    let mut r = attrs;
    while let Some(eq) = r.find('=') {
        let name = local(r[..eq].trim());
        let v = r[eq + 1..].trim_start();
        let q = v.chars().next()?;
        let end = v[1..].find(q)? + 1;
        if name == k {
            return Some(entities(&v[1..end]));
        }
        r = &v[end + 1..];
    }
    None
}

/// Entità XML/HTML più comuni e numeriche.
pub fn entities(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let mut o = String::new();
    let mut r = s;
    while let Some(a) = r.find('&') {
        o.push_str(&r[..a]);
        r = &r[a..];
        let Some(e) = r.find(';').filter(|&e| e < 10) else {
            o.push('&');
            r = &r[1..];
            continue;
        };
        let n = &r[1..e];
        let c = match n {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "rsquo" => Some('’'),
            "lsquo" => Some('‘'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "nbsp" => Some('\u{a0}'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "egrave" => Some('è'),
            "eacute" => Some('é'),
            "agrave" => Some('à'),
            "igrave" => Some('ì'),
            "ograve" => Some('ò'),
            "ugrave" => Some('ù'),
            "Egrave" => Some('È'),
            "copy" => Some('©'),
            _ => n.strip_prefix("#x").or(n.strip_prefix("#X")).map_or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32),
        };
        match c {
            Some(c) => o.push(c),
            None => o.push_str(&r[..=e]),
        }
        r = &r[e + 1..];
    }
    o.push_str(r);
    o
}

/// Percorso relativo a una cartella, con `..` risolti e senza `#frammento` se `frag` è falso.
pub fn join(dir: &str, href: &str) -> String {
    let mut parts: Vec<&str> = if href.starts_with('/') { Vec::new() } else { dir.split('/').filter(|p| !p.is_empty()).collect() };
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => _ = parts.pop(),
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn dir_of(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |d| d.0)
}

/// XHTML di un capitolo → blocchi aggiunti a `d`. `file` è il percorso nell'archivio (ancore).
fn xhtml(d: &mut Doc, z: &Zip, file: &str) {
    let Some(src) = z.text(file) else { return };
    let dir = dir_of(file);
    d.anchors.insert(file.into(), d.blocks.len() as u32);
    let (mut st, mut link, mut kind) = (0u8, String::new(), Kind::P);
    let (mut lists, mut pre, mut skip, mut row_head) = (Vec::<u32>::new(), 0u32, 0u32, false);
    let mut cur: Vec<Span> = Vec::new();
    let mut quote = 0u32;
    let close = |d: &mut Doc, cur: &mut Vec<Span>, kind: Kind| {
        if cur.iter().any(|s| !s.text.trim().is_empty()) || matches!(kind, Kind::Row(_)) {
            // spazi in testa e in coda tolti (non nel codice)
            if kind != Kind::Code {
                if let Some(f) = cur.first_mut() {
                    f.text = f.text.trim_start().into();
                }
                if let Some(l) = cur.last_mut() {
                    l.text = l.text.trim_end().into();
                }
            }
            // didascalia uguale al testo alternativo dell'immagine appena messa: una basta
            let dup = d.blocks.last().is_some_and(|l| matches!(l.kind, Kind::Image(_)) && l.text().trim() == cur.iter().map(|s| s.text.as_str()).collect::<String>().trim());
            if !dup {
                d.blocks.push(Block { kind, spans: core::mem::take(cur) });
            }
        }
        cur.clear();
    };
    for t in tokens(&src) {
        match t {
            Tok::Open(n, a, selfc) => {
                if let Some(id) = attr(a, "id") {
                    d.anchors.insert(format!("{file}#{id}"), d.blocks.len() as u32 + !cur.is_empty() as u32);
                }
                match n {
                    "head" | "style" | "script" | "title" if !selfc => skip += 1,
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        close(d, &mut cur, kind);
                        kind = Kind::H(n.as_bytes()[1] - b'0');
                    }
                    "p" | "div" | "section" | "figcaption" | "dt" | "dd" => {
                        if !matches!(kind, Kind::Item(..)) || n != "p" || cur.iter().any(|s| !s.text.trim().is_empty()) {
                            close(d, &mut cur, kind);
                            kind = if quote > 0 { Kind::Quote } else { Kind::P };
                        }
                    }
                    "blockquote" => {
                        close(d, &mut cur, kind);
                        quote += 1;
                        kind = Kind::Quote;
                    }
                    "pre" => {
                        close(d, &mut cur, kind);
                        (kind, pre) = (Kind::Code, pre + 1);
                    }
                    "ul" | "ol" => {
                        close(d, &mut cur, kind);
                        lists.push(if n == "ol" { attr(a, "start").and_then(|s| s.parse().ok()).unwrap_or(1) } else { 0 });
                    }
                    "li" => {
                        close(d, &mut cur, kind);
                        let depth = lists.len().saturating_sub(1) as u8;
                        let n = lists.last_mut().map_or(0, |k| if *k > 0 { (*k, *k += 1).0 } else { 0 });
                        kind = Kind::Item(depth, n);
                    }
                    "tr" => {
                        close(d, &mut cur, kind);
                        kind = Kind::Row(false);
                        row_head = false;
                    }
                    "td" | "th" => {
                        row_head |= n == "th";
                        kind = Kind::Row(row_head);
                        cur.push(Span { text: String::new(), st: st | CELL | if n == "th" { BOLD } else { 0 }, link: String::new() });
                    }
                    "hr" => {
                        close(d, &mut cur, kind);
                        d.blocks.push(Block { kind: Kind::Rule, spans: Vec::new() });
                    }
                    "br" => cur.push(Span { text: "\n".into(), st, link: link.clone() }),
                    "b" | "strong" => st |= BOLD,
                    "i" | "em" | "cite" => st |= ITALIC,
                    "sup" => st |= SUP,
                    "code" | "tt" | "kbd" => st |= CODE,
                    "a" if !selfc => {
                        link = attr(a, "href").map_or_else(String::new, |h| if h.contains("://") || h.starts_with("mailto:") { h } else if let Some(f) = h.strip_prefix('#') { format!("{file}#{f}") } else { join(dir, &h) });
                    }
                    "img" | "image" => {
                        let href = attr(a, "src").or_else(|| attr(a, "href"));
                        if let Some(im) = href.and_then(|h| z.get(&join(dir, &h))).and_then(|b| prisma::image::decode(&b).ok()) {
                            close(d, &mut cur, kind);
                            d.images.push(im);
                            let alt = attr(a, "alt").unwrap_or_default();
                            d.blocks.push(Block { kind: Kind::Image(d.images.len() as u32 - 1), spans: alloc::vec![Span { text: alt, st: ITALIC, link: String::new() }] });
                        }
                    }
                    _ => {}
                }
            }
            Tok::Close(n) => match n {
                "head" | "style" | "script" | "title" => skip = skip.saturating_sub(1),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "li" | "tr" | "figcaption" | "dt" | "dd" => {
                    close(d, &mut cur, kind);
                    kind = if quote > 0 { Kind::Quote } else { Kind::P };
                    if n == "li" || (n == "p" && !lists.is_empty()) {
                        kind = Kind::P;
                    }
                }
                "blockquote" => {
                    close(d, &mut cur, kind);
                    quote = quote.saturating_sub(1);
                    kind = if quote > 0 { Kind::Quote } else { Kind::P };
                }
                "pre" => {
                    close(d, &mut cur, kind);
                    (pre, kind) = (pre.saturating_sub(1), Kind::P);
                }
                "ul" | "ol" => {
                    close(d, &mut cur, kind);
                    lists.pop();
                }
                "b" | "strong" => st &= !BOLD,
                "i" | "em" | "cite" => st &= !ITALIC,
                "sup" => st &= !SUP,
                "code" | "tt" | "kbd" => st &= !CODE,
                "a" => link.clear(),
                _ => {}
            },
            Tok::Text(x) if skip == 0 => {
                let mut t = entities(x);
                if pre == 0 {
                    // spazi HTML: tutto collassa in uno spazio
                    let lead = t.starts_with(|c: char| c.is_whitespace());
                    let trail = t.ends_with(|c: char| c.is_whitespace());
                    let mut w: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    let prev_space = cur.last().map_or(true, |s| s.text.is_empty() || s.text.ends_with([' ', '\n']));
                    if lead && !prev_space && !w.is_empty() {
                        w.insert(0, ' ');
                    }
                    if trail && !w.is_empty() {
                        w.push(' ');
                    }
                    if w.is_empty() && (lead || trail) && !prev_space {
                        w.push(' ');
                    }
                    t = w;
                }
                if t.is_empty() {
                    continue;
                }
                let st = if pre > 0 { st | CODE } else { st };
                match cur.last_mut() {
                    Some(l) if l.st & !CELL == st && l.link == link => l.text.push_str(&t),
                    _ => cur.push(Span { text: t, st, link: link.clone() }),
                }
            }
            _ => {}
        }
    }
    close(d, &mut cur, kind);
}

/// Indice dal `nav` di EPUB 3 o dall'NCX di EPUB 2: (livello, titolo, href).
fn toc(z: &Zip, file: &str, ncx: bool) -> Vec<(u8, String, String)> {
    let Some(src) = z.text(file) else { return Vec::new() };
    let dir = dir_of(file);
    let (mut out, mut depth, mut in_toc, mut label) = (Vec::new(), 0u8, ncx, None::<String>);
    let mut href = String::new();
    for t in tokens(&src) {
        match t {
            Tok::Open("nav", a, _) if !ncx => in_toc = attr(a, "type").is_some_and(|t| t == "toc"),
            Tok::Close("nav") if !ncx => in_toc = false,
            Tok::Open("ol" | "navPoint", _, false) if in_toc => depth += 1,
            Tok::Close("ol" | "navPoint") if in_toc => depth = depth.saturating_sub(1),
            Tok::Open("a", a, _) if in_toc && !ncx => {
                href = attr(a, "href").unwrap_or_default();
                label = Some(String::new());
            }
            Tok::Open("text", _, _) if ncx => label = Some(String::new()),
            Tok::Open("content", a, _) if ncx => {
                if let Some(l) = label.take() {
                    out.push((depth, l.trim().into(), join(dir, &attr(a, "src").unwrap_or_default())));
                }
            }
            Tok::Close("a") if !ncx => {
                if let Some(l) = label.take() {
                    out.push((depth, l.split_whitespace().collect::<Vec<_>>().join(" "), join(dir, &href)));
                }
            }
            Tok::Text(x) => {
                if let Some(l) = label.as_mut() {
                    l.push_str(&entities(x));
                }
            }
            _ => {}
        }
    }
    out
}

/// Pacchetto OPF: titolo, autore, manifest (id, percorso, tipo, proprietà), spine (percorsi
/// dei capitoli in ordine), copertina e indice NCX dichiarati.
pub struct Package {
    pub title: String,
    pub author: String,
    pub manifest: Vec<(String, String, String, String)>,
    pub spine: Vec<String>,
    cover_id: Option<String>,
    ncx_id: Option<String>,
}

pub fn package(z: &Zip) -> Result<Package, String> {
    let cont = z.text("META-INF/container.xml").ok_or("manca container.xml / missing container.xml")?;
    let opf_path = tokens(&cont).find_map(|t| match t {
        Tok::Open("rootfile", a, _) => attr(a, "full-path"),
        _ => None,
    }).ok_or("manca il file OPF / missing OPF")?;
    let opf = z.text(&opf_path).ok_or("OPF illeggibile / unreadable OPF")?;
    let dir = dir_of(&opf_path);
    let mut p = Package { title: String::new(), author: String::new(), manifest: Vec::new(), spine: Vec::new(), cover_id: None, ncx_id: None };
    let (mut field, mut spine) = (None::<&str>, Vec::<String>::new());
    for t in tokens(&opf) {
        match t {
            Tok::Open(n @ ("title" | "creator"), _, false) => field = Some(n),
            Tok::Close("title" | "creator") => field = None,
            Tok::Text(x) => match field {
                Some("title") if p.title.is_empty() => p.title = entities(x.trim()),
                Some("creator") if p.author.is_empty() => p.author = entities(x.trim()),
                _ => {}
            },
            Tok::Open("item", a, _) => p.manifest.push((attr(a, "id").unwrap_or_default(), join(dir, &attr(a, "href").unwrap_or_default()), attr(a, "media-type").unwrap_or_default(), attr(a, "properties").unwrap_or_default())),
            Tok::Open("itemref", a, _) => spine.extend(attr(a, "idref")),
            Tok::Open("spine", a, _) => p.ncx_id = attr(a, "toc"),
            Tok::Open("meta", a, _) if attr(a, "name").is_some_and(|n| n == "cover") => p.cover_id = attr(a, "content"),
            _ => {}
        }
    }
    p.spine = spine.iter().filter_map(|id| p.manifest.iter().find(|m| &m.0 == id)).map(|m| m.1.clone()).collect();
    Ok(p)
}

/// Documenti di Word (.docx) e OpenDocument (.odt): paragrafi e titoli, senza stili.
pub fn office(data: &[u8]) -> Result<Doc, String> {
    let z = Zip::open(data).ok_or("non è un archivio zip / not a zip")?;
    let (x, word) = match z.text("word/document.xml") {
        Some(x) => (x, true),
        None => (z.text("content.xml").ok_or("non è un documento docx o odt / not docx/odt")?, false),
    };
    let mut d = Doc::default();
    let (mut cur, mut kind, mut in_p, mut in_t) = (String::new(), Kind::P, false, false);
    for t in tokens(&x) {
        match t {
            Tok::Open("p", _, false) => (kind, in_p) = (Kind::P, true),
            Tok::Open("h", a, false) => (kind, in_p) = (Kind::H(attr(a, "outline-level").and_then(|l| l.parse().ok()).unwrap_or(1).clamp(1, 6)), true),
            // stile Word dei titoli: «Heading1», «Titolo1», «Title»
            Tok::Open("pStyle", a, _) => {
                let v = attr(a, "val").unwrap_or_default();
                if let Some(n) = v.strip_prefix("Heading").or_else(|| v.strip_prefix("Titolo")) {
                    kind = Kind::H(n.parse().unwrap_or(1u8).clamp(1, 6));
                } else if v == "Title" {
                    kind = Kind::H(1);
                }
            }
            Tok::Open("t", _, false) => in_t = true,
            Tok::Close("t") => in_t = false,
            Tok::Open("tab" | "s", _, true) if in_p => cur.push(' '),
            Tok::Open("br" | "line-break", ..) if in_p => cur.push('\n'),
            Tok::Text(s) if in_p && (in_t || !word) => cur.push_str(&entities(s)),
            Tok::Close("p" | "h") => {
                if !cur.trim().is_empty() {
                    d.blocks.push(Block { kind, spans: alloc::vec![Span { text: cur.trim().into(), st: 0, link: String::new() }] });
                }
                (cur, in_p) = (String::new(), false);
            }
            _ => {}
        }
    }
    if d.blocks.is_empty() {
        return Err("documento vuoto / empty document".into());
    }
    Ok(d.finish())
}

/// Legge un EPUB.
pub fn read(data: &[u8]) -> Result<Doc, String> {
    let z = Zip::open(data).ok_or("non è un archivio zip / not a zip")?;
    let Package { title, author, manifest, spine, cover_id, ncx_id } = package(&z)?;
    let mut d = Doc::named(&title, &author);
    let by_id = |id: &str| manifest.iter().find(|m| m.0 == id);
    // copertina: proprietà `cover-image` (EPUB 3) o meta name="cover" (EPUB 2)
    let cover = manifest.iter().find(|m| m.3.split(' ').any(|p| p == "cover-image")).or_else(|| cover_id.as_deref().and_then(by_id));
    if let Some(im) = cover.and_then(|c| z.get(&c.1)).and_then(|b| prisma::image::decode(&b).ok()) {
        d.images.push(im);
        d.cover = Some(0);
    }
    for f in &spine {
        let before = d.blocks.len();
        xhtml(&mut d, &z, f);
        // una pagina di sola copertina non serve: la copertina è già nella libreria
        if d.cover.is_some() && before == 0 && d.blocks.len() <= 2 && d.blocks.iter().all(|b| matches!(b.kind, Kind::Image(_)) || b.text().trim().is_empty()) {
            d.blocks.clear();
            d.images.truncate(1);
        }
    }
    if d.blocks.is_empty() {
        return Err("EPUB senza testo / empty EPUB".into());
    }
    let nav = manifest.iter().find(|m| m.3.split(' ').any(|p| p == "nav")).map(|m| (m.1.clone(), false));
    let ncx = ncx_id.as_deref().and_then(by_id).or_else(|| manifest.iter().find(|m| m.2 == "application/x-dtbncx+xml")).map(|m| (m.1.clone(), true));
    if let Some((f, is_ncx)) = nav.or(ncx) {
        for (level, title, href) in toc(&z, &f, is_ncx) {
            if let Some(&b) = d.anchors.get(&href).or_else(|| d.anchors.get(href.split('#').next().unwrap_or(""))) {
                d.toc.push(Toc { level: level.max(1), title, block: b.min(d.blocks.len() as u32 - 1) });
            }
        }
    }
    Ok(d.finish())
}
