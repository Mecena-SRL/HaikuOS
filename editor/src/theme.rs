//! Tema HaikuOS (palette "terra calda"): colori e una finestra standard. Senza heap.

use crate::font::{text, LINE};
use crate::gui::{Canvas, Pixel};

// Palette ufficiale di HaikuOS (T0..T3, da design/configurator/configurator.html su main)
pub const NAVY: u32 = 0xFF10_2139; // T0
pub const CREAM: u32 = 0xFFF7_EFE7; // T1
pub const CORAL: u32 = 0xFFDE_7B63; // T2
pub const SAND: u32 = 0xFFEF_CE8C; // T3
/// Tono medio: crema con 55% di navy (derivato, non in palette).
pub const GREY: u32 = 0xFF787E87;
/// Tono chiaro per celle spente: crema con 12% di navy (derivato).
pub const PALE: u32 = 0xFFDBD6D2;

/// Altezza della barra del titolo (una riga di testo più margine).
pub const TITLE_H: usize = LINE + 6;

/// Finestra: corpo crema, barra del titolo navy con titolo crema e un punto corallo.
/// Restituisce l'area utile (x, y, w, h) sotto la barra.
pub fn window<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, title: &str) -> (usize, usize, usize, usize) {
    c.rect(x, y, w, h, CREAM);
    c.rect(x, y, w, TITLE_H, NAVY);
    c.rect(x + 6, y + 5, 6, 6, CORAL);
    text(c, x + 18, y + 3, title, CREAM);
    (x, y + TITLE_H, w, h - TITLE_H)
}

/// Pulsante piatto in stile HaikuOS: attivo corallo, inattivo grigio-blu.
pub fn button<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, label: &str, active: bool) {
    c.rect(x, y, w, h, if active { CORAL } else { NAVY });
    let tw = label.len() * crate::font::ADVANCE;
    text(c, x + w.saturating_sub(tw) / 2, y + h.saturating_sub(LINE - 1) / 2, label, CREAM);
}
