//! Modo Lettura: trova il testo principale di una pagina e lo restituisce come HTML semplice
//! (titoli, paragrafi, elenchi, citazioni, immagini), senza script, menu, pubblicità e moduli.
use crate::dom::{Document, NodeData, NodeId};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const KEEP: &[&str] = &["p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "code", "em", "strong", "b", "i", "br", "figure", "figcaption", "sup", "sub", "dl", "dt", "dd"];
const DROP: &[&str] = &["script", "style", "nav", "aside", "form", "footer", "iframe", "noscript", "button", "select", "input", "textarea", "svg", "canvas", "header", "template"];
const BAD: &[&str] = &["comment", "sidebar", "footer", "nav", "menu", "share", "social", "advert", "promo", "related", "cookie", "banner", "popup", "newsletter", "subscribe"];

fn bad_name(doc: &Document, id: NodeId) -> bool {
    let Some(e) = doc.element(id) else { return false };
    let s = format!("{} {}", e.attr("class").unwrap_or(""), e.id().unwrap_or("")).to_ascii_lowercase();
    BAD.iter().any(|b| s.contains(b)) || e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true")
}

fn text_len(doc: &Document, id: NodeId) -> usize {
    doc.text_content(id).split_whitespace().map(|w| w.len() + 1).sum()
}

fn link_len(doc: &Document, id: NodeId) -> usize {
    doc.descendants(id).into_iter().filter(|&n| doc.element(n).is_some_and(|e| e.name == "a")).map(|n| text_len(doc, n)).sum()
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

fn emit(doc: &Document, id: NodeId, out: &mut String) {
    match &doc.nodes[id].data {
        NodeData::Text(t) => esc(t, out),
        NodeData::Element(e) => {
            let n = e.name.as_str();
            if DROP.contains(&n) || bad_name(doc, id) {
                return;
            }
            if n == "img" {
                if let Some(src) = e.attr("src") {
                    out.push_str("<img src=\"");
                    out.push_str(&src.replace('"', "&quot;"));
                    out.push_str("\" alt=\"");
                    out.push_str(&e.attr("alt").unwrap_or("").replace('"', "&quot;"));
                    out.push_str("\">");
                }
                return;
            }
            if n == "a" {
                match e.attr("href") {
                    Some(h) if !h.starts_with("javascript:") => {
                        out.push_str("<a href=\"");
                        out.push_str(&h.replace('"', "&quot;"));
                        out.push_str("\">");
                        for &c in doc.children(id) {
                            emit(doc, c, out);
                        }
                        out.push_str("</a>");
                    }
                    _ => {
                        for &c in doc.children(id) {
                            emit(doc, c, out);
                        }
                    }
                }
                return;
            }
            let keep = KEEP.contains(&n);
            if keep {
                out.push('<');
                out.push_str(n);
                out.push('>');
            }
            if n != "br" {
                for &c in doc.children(id) {
                    emit(doc, c, out);
                }
                if keep {
                    out.push_str("</");
                    out.push_str(n);
                    out.push('>');
                }
            }
        }
        _ => {}
    }
}

/// Il corpo del testo principale, o `None` se la pagina non ha abbastanza testo da leggere.
pub fn reader_html(doc: &Document) -> Option<String> {
    let mut best: Option<(i64, NodeId)> = None;
    for n in doc.descendants(Document::ROOT) {
        let Some(e) = doc.element(n) else { continue };
        if !matches!(e.name.as_str(), "article" | "main" | "div" | "section" | "td" | "body") || bad_name(doc, n) {
            continue;
        }
        let paras: i64 = doc.children(n).iter().filter(|&&c| doc.element(c).is_some_and(|x| x.name == "p")).map(|&c| {
            let t = text_len(doc, c) as i64;
            if t >= 25 { t + 10 * doc.text_content(c).matches(',').count() as i64 } else { 0 }
        }).sum();
        let total = text_len(doc, n) as i64;
        let links = link_len(doc, n) as i64;
        let mut score = paras * 3 + total / 20 - links * 2;
        if e.name == "article" || e.name == "main" {
            score += 40;
        }
        if best.map_or(true, |(b, _)| score > b) && paras > 0 {
            best = Some((score, n));
        }
    }
    let (_, root) = best?;
    let mut body = String::new();
    emit(doc, root, &mut body);
    if body.split_whitespace().count() < 30 {
        return None;
    }
    let title = doc.title().unwrap_or_default();
    let mut out = String::from("<title>");
    esc(&title, &mut out);
    out.push_str("</title><body><h1>");
    esc(&title, &mut out);
    out.push_str("</h1>");
    out.push_str(&body);
    out.push_str("</body>");
    Some(out)
}

#[allow(dead_code)]
fn _t(_: Vec<u8>) {}
