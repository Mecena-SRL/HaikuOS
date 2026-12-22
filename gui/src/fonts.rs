//! Font di sistema incorporati nel binario. Default per ruolo: vedi `fonts/README.md`.
use crate::ttf::Font;

// Carta e luce (docs/carta-e-luce.md): testo di sistema in Atkinson Hyperlegible, 54 KB contro gli 856 di Inter.
pub static UI: &[u8] = include_bytes!("../../fonts/AtkinsonHyperlegible/AtkinsonHyperlegible-Regular.ttf");

/// Font della UI (sans, default di sistema).
pub fn ui() -> Option<Font<'static>> {
    Font::parse(UI)
}
