//! Motore web di HaikuOS. Logica pura `no_std` con `alloc`: nessun I/O, nessun hardware.
//! Il trasporto (TCP, TLS) entra da fuori tramite il trait [`http::Transport`].
//! Stato e lacune: `docs/browser-roadmap.md`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod adblock;
pub mod brotli;
pub mod browser;
pub mod css;
pub mod dom;
pub mod font;
pub mod h2;
pub mod html;
pub mod http;
pub mod image;
pub mod inflate;
pub mod js;
pub mod layout;
pub mod net;
pub mod reader;
pub mod storage;
pub mod sw;
pub mod url;
pub mod video;

use css::cascade::{compute_styles, document_stylesheets, Origin, Stylesheet, Viewport, UA_CSS};
use css::selector::MatchState;

/// Pipeline completa per una pagina già scaricata: parsing HTML, fogli `<style>` più quelli
/// esterni già caricati (`extra_css`), cascata e layout alla larghezza della finestra.
pub fn render_html(
    html: &str,
    base: Option<&url::Url>,
    extra_css: &[&str],
    viewport: (f32, f32),
    measure: &dyn layout::TextMeasure,
    state: &MatchState,
) -> (dom::Document, layout::Page) {
    render_html_with_images(html, base, extra_css, None, viewport, measure, state)
}

/// Come [`render_html`], con le immagini già scaricate e decodificate.
pub fn render_html_with_images(
    html: &str,
    base: Option<&url::Url>,
    extra_css: &[&str],
    images: Option<&image::ImageCache>,
    viewport: (f32, f32),
    measure: &dyn layout::TextMeasure,
    state: &MatchState,
) -> (dom::Document, layout::Page) {
    let mut doc = html::parse(html);
    let vp = Viewport { width: viewport.0, height: viewport.1 };
    let mut sheets = alloc::vec![Stylesheet::parse(UA_CSS, Origin::UserAgent, vp)];
    for css in extra_css {
        sheets.push(Stylesheet::parse(css, Origin::Author, vp));
    }
    sheets.extend(document_stylesheets(&doc, vp));
    let mut styles = compute_styles(&doc, &sheets, state, vp);
    css::cascade::generate_pseudos(&mut doc, &sheets, state, vp, &mut styles);
    let page = layout::layout_document_with_images(&doc, &styles, measure, base, images, viewport.0, viewport.1);
    (doc, page)
}

/// Sorgente da scaricare per un `<img>`: `data-src` dei caricamenti pigri, poi il candidato di
/// `srcset` più vicino a 640w (o 1x), infine `src`.
pub fn img_src(e: &dom::Element) -> Option<&str> {
    let lazy = ["data-src", "data-lazy-src", "data-original"].iter().find_map(|a| e.attr(a)).filter(|v| !v.trim().is_empty());
    let src = e.attr("src").filter(|v| !v.trim().is_empty() && !v.starts_with("data:"));
    let set = e.attr("srcset").or_else(|| e.attr("data-srcset")).and_then(|set| {
        let score = |d: &str| -> f32 {
            let d = d.trim();
            let n = d.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<f32>().unwrap_or(1.0);
            if d.ends_with('w') { (n - 640.0).abs() } else { (n - 1.0).abs() * 640.0 }
        };
        set.split(", ").filter_map(|c| {
            let mut it = c.trim().splitn(2, ' ');
            Some((it.next().filter(|u| !u.is_empty())?, score(it.next().unwrap_or("1x"))))
        }).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(core::cmp::Ordering::Equal)).map(|c| c.0)
    });
    lazy.or(set).or(src).or_else(|| e.attr("src"))
}

/// URL delle immagini `<img src>` del documento, risolti rispetto a `base`, senza duplicati.
pub fn image_links(doc: &dom::Document, base: &url::Url) -> alloc::vec::Vec<url::Url> {
    let mut out: alloc::vec::Vec<url::Url> = alloc::vec::Vec::new();
    for n in doc.find_all("img") {
        if let Some(u) = doc.element(n).and_then(img_src).and_then(|s| base.join(s.trim()).ok()) {
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out
}

/// Sorgente di un `<video>`: `src` o il primo `<source>` WebM (o senza tipo).
pub fn video_src(doc: &dom::Document, n: dom::NodeId) -> Option<&str> {
    let e = doc.element(n)?;
    if let Some(s) = e.attr("src").filter(|s| !s.trim().is_empty()) {
        return Some(s);
    }
    doc.find_all_in(n, "source").into_iter().filter_map(|k| doc.element(k)).find(|s| s.attr("type").map_or(true, |t| t.contains("webm")) && s.attr("src").is_some())?.attr("src")
}

/// URL dei fogli `<link rel=stylesheet>` del documento, risolti rispetto a `base`.
/// Fogli collegati con il loro attributo `media` (se c'è e non è `all`).
pub fn stylesheet_links(doc: &dom::Document, base: &url::Url) -> alloc::vec::Vec<(url::Url, Option<alloc::string::String>)> {
    doc.find_all("link")
        .into_iter()
        .filter_map(|n| {
            let e = doc.element(n)?;
            let rel = e.attr("rel")?;
            if !rel.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("stylesheet")) {
                return None;
            }
            let media = e.attr("media").map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("all")).map(alloc::string::String::from);
            Some((base.join(e.attr("href")?).ok()?, media))
        })
        .collect()
}
