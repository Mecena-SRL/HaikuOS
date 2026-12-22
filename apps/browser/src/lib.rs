//! App browser: unisce il motore `web` (DOM, CSS, layout) e il sistema grafico `gui`.
//! `no_std` con `alloc`, come il motore; `gui` resta senza allocazione.
//!
//! - [`surface::RgbSurface`]: `Canvas` su framebuffer a 32 bit con "inchiostro" RGB, per i colori veri della pagina.
//! - [`view`]: disegno della display list nell'area del contenuto, con scorrimento e ritaglio.
//! - [`chrome`]: schede, pulsanti, barra degli indirizzi con indicatore di sicurezza, a partire da 480×272.
//! - [`app`]: eventi (clic, tasti, rotella) tradotti in azioni sul browser.

#![no_std]

extern crate alloc;

pub mod app;
pub mod chrome;
pub mod surface;
pub mod view;

/// Arrotondamento al più vicino (in `core` manca `f32::round`).
pub fn rnd(v: f32) -> i32 {
    if v >= 0.0 {
        (v + 0.5) as i32
    } else {
        (v - 0.5) as i32
    }
}

/// Misura del testo con il font di sistema di `gui` (metriche TrueType reali).
pub struct VfontMeasure;

impl web::layout::TextMeasure for VfontMeasure {
    fn width(&self, text: &str, size: f32, bold: bool, mono: bool) -> f32 {
        if mono {
            // Il font di sistema è proporzionale: il monospazio usa una griglia di 0,6 em.
            return text.chars().count() as f32 * size * 0.6;
        }
        // Misura a 128 px e scala: precisione sub-pixel per qualsiasi dimensione e zoom.
        let w = haiku_gui::vfont::advance(128, text) as f32 * size / 128.0;
        if bold {
            w + 1.0
        } else {
            w
        }
    }

    fn width_in(&self, font: &[u8], text: &str, size: f32, bold: bool) -> f32 {
        match haiku_gui::ttf::Font::parse(font) {
            Some(f) => haiku_gui::vfont::advance_with(&f, 128, text) as f32 * size / 128.0 + if bold { 1.0 } else { 0.0 },
            None => self.width(text, size, bold, false),
        }
    }
}
