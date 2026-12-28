//! Quel poco di XML in comune fra Final Cut 7 e FCPXML.
use crate::Errore;
use alloc::{format, string::String, vec::Vec};
use roxmltree::{Document, Node, ParsingOptions};

pub fn apri(testo: &str) -> Result<Document<'_>, Errore> {
    // Il DOCTYPE c'è sempre; il limite di nodi ferma i file ostili.
    let o = ParsingOptions { allow_dtd: true, nodes_limit: 4_000_000, ..Default::default() };
    Document::parse_with_options(testo.trim_start_matches('\u{feff}'), o).map_err(|e| Errore::Rotto(format!("XML: {e}")))
}

pub fn figlio<'a, 'i>(n: Node<'a, 'i>, nome: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(nome))
}
/// Il testo di un discendente, `a/b/c`.
pub fn testo_di<'a>(mut n: Node<'a, '_>, via: &str) -> &'a str {
    for p in via.split('/') {
        match figlio(n, p) {
            Some(c) => n = c,
            None => return "",
        }
    }
    n.text().unwrap_or("").trim()
}

/// Per scrivere dentro un attributo o un elemento.
pub fn fuga(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            c if c < ' ' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

/// Da `file://localhost/Volumi/A%20B.mov` al percorso, e ritorno.
pub fn percorso(url: &str) -> String {
    let Some(p) = url.strip_prefix("file://") else { return url.into() };
    let p = p.strip_prefix("localhost").unwrap_or(p);
    let (mut o, b) = (Vec::with_capacity(p.len()), p.as_bytes());
    let mut i = 0;
    let cifra = |i: usize| b.get(i).and_then(|&c| (c as char).to_digit(16));
    while i < b.len() {
        match (b[i], cifra(i + 1), cifra(i + 2)) {
            (b'%', Some(x), Some(y)) => {
                o.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                o.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&o).into_owned()
}
pub fn url(p: &str) -> String {
    if p.contains("://") {
        return p.into();
    }
    let mut o = String::from("file://");
    if !p.starts_with('/') {
        o.push('/');
    }
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}
