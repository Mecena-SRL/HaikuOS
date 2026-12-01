//! Motore web di HaikuOS. Logica pura `no_std` con `alloc`: nessun I/O, nessun hardware.
//! Il trasporto (TCP, TLS) entra da fuori tramite il trait [`http::Transport`].
//! Stato e lacune: `docs/browser-roadmap.md`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod browser;
pub mod css;
pub mod dom;
pub mod html;
pub mod http;
pub mod inflate;
pub mod layout;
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
    let doc = html::parse(html);
    let vp = Viewport { width: viewport.0, height: viewport.1 };
    let mut sheets = alloc::vec![Stylesheet::parse(UA_CSS, Origin::UserAgent, vp)];
    for css in extra_css {
        sheets.push(Stylesheet::parse(css, Origin::Author, vp));
    }
    sheets.extend(document_stylesheets(&doc, vp));
    let styles = compute_styles(&doc, &sheets, state, vp);
    let page = layout::layout_document(&doc, &styles, measure, base, viewport.0, viewport.1);
    (doc, page)
}

/// URL dei fogli `<link rel=stylesheet>` del documento, risolti rispetto a `base`.
pub fn stylesheet_links(doc: &dom::Document, base: &url::Url) -> alloc::vec::Vec<url::Url> {
    doc.find_all("link")
        .into_iter()
        .filter_map(|n| {
            let e = doc.element(n)?;
            let rel = e.attr("rel")?;
            if !rel.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("stylesheet")) {
                return None;
            }
            base.join(e.attr("href")?).ok()
        })
        .collect()
}
