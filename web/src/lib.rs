//! Motore web di HaikuOS. Logica pura `no_std` con `alloc`: nessun I/O, nessun hardware.
//! Il trasporto (TCP, TLS) entra da fuori tramite il trait [`http::Transport`].
//! Stato e lacune: `docs/browser-roadmap.md`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod adblock;
pub mod browser;
pub mod css;
pub mod dom;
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

/// URL delle immagini `<img src>` del documento, risolti rispetto a `base`, senza duplicati.
pub fn image_links(doc: &dom::Document, base: &url::Url) -> alloc::vec::Vec<url::Url> {
    let mut out: alloc::vec::Vec<url::Url> = alloc::vec::Vec::new();
    for n in doc.find_all("img") {
        if let Some(u) = doc.element(n).and_then(|e| e.attr("src")).and_then(|s| base.join(s.trim()).ok()) {
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out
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
