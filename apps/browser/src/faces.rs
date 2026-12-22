//! Caratteri delle pagine: quelli di sistema e la maschera di ogni segno.

use crate::sheet::ceil;
use web::font::{Face, Family, Glyph};
use web::layout::TextMeasure;
use web::raster::{Mask, Raster};

/// Famiglie di sistema date da chi usa il Browser.
#[derive(Clone, Copy)]
pub struct Faces(pub &'static [Family]);

impl Default for Faces {
    /// Il solo carattere di `gui`.
    fn default() -> Faces {
        static ONE: [Family; 1] = [Family { names: &["serif"], files: &[(400, 400, false, haiku_gui::fonts::UI)] }];
        Faces(&ONE)
    }
}

// Anche l'interfaccia della scrivania scrive con questi: qui una volta sola.
pub static MONO: &[u8] = include_bytes!("../../../fonts/JetBrainsMono/JetBrainsMono-Regular.ttf");
pub static SERIF: &[u8] = include_bytes!("../../../fonts/SourceSerif4/SourceSerif4-Regular.ttf");
pub static TYPEWRITER: &[u8] = include_bytes!("../../../fonts/CourierPrime/CourierPrime-Regular.ttf");
pub static COMIC: &[u8] = include_bytes!("../../../fonts/ComicNeue/ComicNeue-Regular.ttf");
pub static SCRIPT: &[u8] = include_bytes!("../../../fonts/Caveat/Caveat-Variable.ttf");
static SIGNS: &[u8] = include_bytes!("../../../fonts/DejaVu/Segni.ttf");

/// Le famiglie di HaikuOS: larghe quanto quelle per cui i siti sono disegnati (Arial, Times New
/// Roman, Georgia, Courier New, Verdana), poi simboli ed emoji per i segni che mancano.
pub static SYSTEM: Faces = Faces(&[
    Family {
        names: &["sans-serif", "arial", "helvetica", "helvetica neue", "segoe ui", "tahoma", "liberation sans", "arimo"],
        files: &[
            (400, 400, false, include_bytes!("../../../fonts/Liberation/Sans-Regular.ttf")),
            (700, 700, false, include_bytes!("../../../fonts/Liberation/Sans-Bold.ttf")),
            (400, 400, true, include_bytes!("../../../fonts/Liberation/Sans-Italic.ttf")),
            (700, 700, true, include_bytes!("../../../fonts/Liberation/Sans-BoldItalic.ttf")),
        ],
    },
    Family {
        names: &["serif", "times new roman", "times", "liberation serif", "tinos"],
        files: &[
            (400, 400, false, include_bytes!("../../../fonts/Liberation/Serif-Regular.ttf")),
            (700, 700, false, include_bytes!("../../../fonts/Liberation/Serif-Bold.ttf")),
            (400, 400, true, include_bytes!("../../../fonts/Liberation/Serif-Italic.ttf")),
            (700, 700, true, include_bytes!("../../../fonts/Liberation/Serif-BoldItalic.ttf")),
        ],
    },
    Family {
        names: &["system-ui", "-apple-system", "blinkmacsystemfont", "ui-sans-serif", "ui-rounded", "inter"],
        files: &[(100, 900, false, include_bytes!("../../../fonts/Inter/Inter-Pagine.ttf"))],
    },
    Family { names: &["monospace", "ui-monospace", "sfmono-regular", "menlo", "monaco", "consolas", "jetbrains mono"], files: &[(400, 400, false, MONO)] },
    Family { names: &["courier new", "courier", "courier prime"], files: &[(400, 400, false, TYPEWRITER)] },
    Family {
        names: &["georgia", "gelasio"],
        files: &[
            (400, 700, false, include_bytes!("../../../fonts/Gelasio/Gelasio-Roman.ttf")),
            (400, 700, true, include_bytes!("../../../fonts/Gelasio/Gelasio-Italic.ttf")),
        ],
    },
    Family { names: &["ui-serif", "source serif 4", "source serif pro"], files: &[(400, 400, false, SERIF)] },
    Family { names: &["verdana", "dejavu sans"], files: &[(400, 400, false, SIGNS)] },
    Family { names: &["cursive", "comic sans ms", "comic neue"], files: &[(400, 400, false, COMIC)] },
    Family { names: &["fantasy", "caveat"], files: &[(400, 700, false, SCRIPT)] },
    Family { names: &[], files: &[(400, 400, false, SIGNS)] },
    Family { names: &[], files: &[(400, 400, false, include_bytes!("../../../fonts/Twemoji/Twemoji.ttf"))] },
]);

impl TextMeasure for Faces {
    fn families(&self) -> &'static [Family] {
        self.0
    }
}

/// Maschera di un segno a `px` pixel per em con la penna spostata di `dx` px; `(0, 0)` è la penna
/// sulla linea di base.
pub fn mask(face: &Face, g: &Glyph, px: f32, dx: f32) -> Mask {
    let path = face.outline(g);
    let Some(b) = path.bounds(&[px, 0.0, 0.0, px, dx, 0.0]) else { return Mask::default() };
    let (ox, oy) = (-ceil(-b[0]) - 1, -ceil(-b[1]) - 1);
    let (w, h) = (ceil(b[2]) - ox + 1, ceil(b[3]) - oy + 1);
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return Mask::default();
    }
    let mut r = Raster::new(w as usize, h as usize);
    path.pour(&mut r, &[px, 0.0, 0.0, px, dx - ox as f32, -oy as f32]);
    r.mask(ox, oy)
}
