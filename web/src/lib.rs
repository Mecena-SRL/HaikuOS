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
pub mod math;
pub mod net;
pub mod raster;
pub mod reader;
pub mod storage;
pub mod svg;
pub mod sw;
pub mod url;
pub mod video;

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use css::cascade::{document_stylesheets, Origin, StyleEngine, Stylesheet, Viewport, UA_CSS};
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
    render_html_with_images(html, base, extra_css, &image::ImageCache::default(), viewport, measure, state)
}

/// Come [`render_html`], con le immagini già scaricate e decodificate.
pub fn render_html_with_images(
    html: &str,
    base: Option<&url::Url>,
    extra_css: &[&str],
    images: &image::ImageCache,
    viewport: (f32, f32),
    measure: &dyn layout::TextMeasure,
    state: &MatchState,
) -> (dom::Document, layout::Page) {
    let mut doc = html::parse(html);
    let mut sheets = alloc::vec![Rc::new(Stylesheet::parse(UA_CSS, Origin::UserAgent))];
    sheets.extend(extra_css.iter().map(|css| Rc::new(Stylesheet::parse(css, Origin::Author))));
    sheets.extend(document_stylesheets(&doc));
    let mut engine = StyleEngine::new(sheets, Viewport { width: viewport.0, height: viewport.1 });
    let page = render(&mut doc, &mut engine, state, measure, base, images, viewport);
    (doc, page)
}

/// Stili e impaginazione di un documento. Se un `@container` guarda la misura del suo contenitore,
/// si rifà una volta quando la misura è nota.
pub fn render(
    doc: &mut dom::Document,
    engine: &mut StyleEngine,
    state: &MatchState,
    measure: &dyn layout::TextMeasure,
    base: Option<&url::Url>,
    images: &image::ImageCache,
    viewport: (f32, f32),
) -> layout::Page {
    let mut again = engine.uses_containers();
    loop {
        let mut styles = engine.compute(doc, state);
        engine.pseudos(doc, state, &mut styles);
        let mut sizes = alloc::collections::BTreeMap::new();
        let page = layout::layout_document(layout::Input { doc, styles: &styles, measure, base, images, viewport }, again.then_some(&mut sizes));
        if !again || sizes == engine.containers {
            return page;
        }
        engine.containers = sizes;
        again = false;
    }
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

/// File da cui la pagina prende dei disegni (`<use href="icone.svg#nome">`), solo della sua origine.
pub fn sprite_links(doc: &dom::Document, base: &url::Url) -> Vec<url::Url> {
    let mut out: Vec<url::Url> = Vec::new();
    for e in doc.find_all_in(dom::Document::ROOT, "use").into_iter().filter_map(|n| doc.element(n)) {
        let file = e.attr("href").or_else(|| e.attr("xlink:href")).and_then(|h| h.split_once('#')).map(|h| h.0.trim()).filter(|h| !h.is_empty());
        out.extend(file.and_then(|f| base.join(f).ok()).filter(|u| u.origin() == base.origin() && !out.contains(u)));
    }
    out
}

/// Indirizzi delle immagini del documento (`<img>`, bottoni, `<image>` degli SVG), risolti rispetto a
/// `base`, senza duplicati: sono le chiavi di `ImageCache`.
pub fn image_links(doc: &dom::Document, base: &url::Url) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in doc.descendants(dom::Document::ROOT).into_iter().filter_map(|n| doc.element(n)) {
        let src = match e.name.as_str() {
            "img" | "input" => img_src(e),
            "image" => e.attr("href").or_else(|| e.attr("xlink:href")),
            _ => None,
        };
        if let Some(u) = src.map(|s| layout::resolve(Some(base), s)).filter(|u| !out.contains(u)) {
            out.push(u);
        }
    }
    out
}

/// Sorgente di un `<video>`: `src`, il primo `<source>` WebM (o senza tipo), o il primo MP4.
pub fn video_src(doc: &dom::Document, n: dom::NodeId) -> Option<&str> {
    let e = doc.element(n)?;
    if let Some(s) = e.attr("src").filter(|s| !s.trim().is_empty()) {
        return Some(s);
    }
    let sources: Vec<_> = doc.find_all_in(n, "source").into_iter().filter_map(|k| doc.element(k)).filter(|s| s.attr("src").is_some()).collect();
    ["webm", "mp4"].iter().find_map(|f| sources.iter().find(|s| s.attr("type").is_none_or(|t| t.contains(f))))?.attr("src")
}

/// URL dei fogli `<link rel=stylesheet>` del documento, risolti rispetto a `base`.
/// Fogli collegati con il loro attributo `media` (se c'è e non è `all`).
pub fn stylesheet_links(doc: &dom::Document, base: &url::Url) -> Vec<(url::Url, Option<String>)> {
    doc.find_all("link")
        .into_iter()
        .filter_map(|n| {
            let e = doc.element(n)?;
            let rel = e.attr("rel")?;
            if !rel.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("stylesheet")) {
                return None;
            }
            let media = e.attr("media").map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("all")).map(String::from);
            Some((base.join(e.attr("href")?).ok()?, media))
        })
        .collect()
}
