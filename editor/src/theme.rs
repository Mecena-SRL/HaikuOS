//! Tema HaikuOS (palette "terra calda"): colori e una finestra standard. Senza heap.

use crate::font::LINE;
use crate::icons::{icon, Icon, SIZE as ICON};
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
pub const TITLE_H: usize = LINE + 8;
/// Raggio degli angoli (la specifica dice 3 unità: qui 6 px).
pub const RADIUS: usize = 6;
/// Ombra leggera sotto le finestre (navy schiarito).
pub const SHADOW: u32 = 0xFF0C_1828;

/// Rettangolo con angoli arrotondati di raggio `r` (interi, senza heap).
pub fn rrect<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, r: usize, col: u32) {
    let r = r.min(w / 2).min(h / 2);
    for dy in 0..h {
        // inset orizzontale per la riga dy dentro l'angolo
        let inset = if dy < r {
            r - isqrt(r * r - (r - dy) * (r - dy))
        } else if dy >= h - r {
            r - isqrt(r * r - (dy + 1 + r - h) * (dy + 1 + r - h))
        } else {
            0
        };
        c.rect(x + inset, y + dy, w - 2 * inset, 1, col);
    }
}

/// Radice intera (floor), per il raggio degli angoli.
fn isqrt(n: usize) -> usize {
    let mut x = 0;
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

/// Ombra morbida semplice: due rettangoli arrotondati più scuri del fondo, sotto la finestra.
pub fn shadow<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, r: usize) {
    rrect(c, x + 2, y + 3, w, h, r, SHADOW);
}

/// Finestra: corpo crema, barra del titolo navy con titolo crema e un punto corallo.
/// Restituisce l'area utile (x, y, w, h) sotto la barra.
pub fn window<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, title: &str) -> (usize, usize, usize, usize) {
    rrect(c, x, y, w, h, RADIUS, CREAM);
    // barra del titolo: arrotondata solo in alto
    rrect(c, x, y, w, TITLE_H + RADIUS, RADIUS, NAVY);
    c.rect(x, y + TITLE_H, w, RADIUS, NAVY);
    c.rect(x, y + TITLE_H, w, 0, NAVY);
    c.rect(x + 6, y + 5, 6, 6, CORAL);
    crate::font_aa::text(c, x + 18, y + (TITLE_H - 14) / 2, title, CREAM, NAVY);
    (x, y + TITLE_H, w, h - TITLE_H)
}

/// Pulsante piatto in stile HaikuOS: attivo corallo, inattivo grigio-blu.
pub fn button<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, label: &str, active: bool) {
    rrect(c, x, y, w, h, 4, if active { CORAL } else { NAVY });
    let tw = crate::font_aa::width(label);
    let bg = if active { CORAL } else { NAVY };
    crate::font_aa::text(c, x + w.saturating_sub(tw) / 2, y + h.saturating_sub(14) / 2, label, CREAM, bg);
}

/// Pulsante con sola icona centrata (attivo corallo, inattivo navy).
pub fn icon_button<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, ic: Icon, active: bool) {
    rrect(c, x, y, w, h, 4, if active { CORAL } else { NAVY });
    icon(c, x + w.saturating_sub(ICON) / 2, y + h.saturating_sub(ICON) / 2, ic, CREAM);
}
