//! Aiuti per le prove di impaginazione e di disegno.
#![allow(dead_code)]

use web::layout::{ApproxMeasure, Face, Item, Page, TextMeasure};
use web::svg::{path, Glyphs};

/// Caratteri finti: ogni lettera è un rettangolo largo mezzo em, dalla linea di base in su.
pub struct Squares;

impl Glyphs for Squares {
    fn glyph(&self, c: char, _: Face) -> Option<(path::Path, f32)> {
        Some((if c == ' ' { path::Path::default() } else { path::rect(0.0, -0.7, 0.5, 0.7, 0.0, 0.0) }, 0.5))
    }

    fn metrics(&self, _: Face) -> (f32, f32) {
        (0.8, 0.2)
    }
}

/// Parole della pagina e loro posizione: i comandi di testo sono righe intere.
pub fn words(p: &Page) -> Vec<(String, f32, f32)> {
    let mut out: Vec<(String, f32, f32)> = Vec::new();
    for i in &p.items {
        let Item::Text { text, x, y, size, face, gap, .. } = i else { continue };
        let step = ApproxMeasure.advance(' ', *face, None) * size + gap.0;
        let (mut at, mut new) = (*x, true);
        for c in text.chars() {
            if c == ' ' {
                (at, new) = (at + step + gap.1, true);
                continue;
            }
            if new {
                out.push((String::new(), at, *y));
            }
            out.last_mut().unwrap().0.push(c);
            (at, new) = (at + step, false);
        }
    }
    out
}
