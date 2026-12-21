//! Aiuti per le prove di impaginazione.

use web::layout::{ApproxMeasure, Item, Page, TextMeasure};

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
