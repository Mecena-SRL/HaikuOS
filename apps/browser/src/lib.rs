//! App browser: unisce il motore `web` (DOM, CSS, layout) e il sistema grafico `gui`.
//! `no_std` con `alloc`, come il motore; `gui` resta senza allocazione.
//!
//! - [`surface::RgbSurface`]: `Canvas` su framebuffer a 32 bit con "inchiostro" RGB, per i colori veri della pagina.
//! - [`view`]: disegno della display list nell'area del contenuto, con scorrimento, ritagli e livelli.
//! - [`sheet`]: i pixel (inchiostri, bordi, ombre, sfocatura, immagini ridimensionate).
//! - [`faces`]: i caratteri delle pagine, per misurare e per disegnare.
//! - [`chrome`]: schede, pulsanti, barra degli indirizzi con indicatore di sicurezza, a partire da 480×272.
//! - [`app`]: finestra completa: eventi (mouse, tasti, rotella) alla cornice o alla pagina.

#![no_std]

extern crate alloc;

pub mod app;
pub mod chrome;
pub mod faces;
pub mod sheet;
pub mod surface;
pub mod view;

/// Arrotondamento al più vicino (in `core` manca `f32::round`), fin dove le somme di coordinate non traboccano.
pub fn rnd(v: f32) -> i32 {
    let v = v.clamp(-5e8, 5e8);
    if v >= 0.0 {
        (v + 0.5) as i32
    } else {
        (v - 0.5) as i32
    }
}
