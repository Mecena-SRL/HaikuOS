//! Caratteri delle pagine: quelli di sistema e la maschera di ogni segno.

use crate::sheet::{ceil, meet};
use haiku_gui::layout::Rect;
use web::font::{Face, Family, Glyph};
use web::layout::{Late, TextMeasure};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::{AcqRel, Acquire}};
use web::mem::Meter;
use web::raster::{Mask, Raster};

/// Famiglie di sistema date da chi usa il Browser.
#[derive(Clone, Copy)]
pub struct Faces(pub &'static [Family]);

/// Il solo carattere di `gui`.
pub static UI: Faces = Faces(&[Family { names: &["serif"], files: &[(400, 400, false, || haiku_gui::fonts::UI)] }]);

// Anche l'interfaccia della scrivania scrive con questi: qui una volta sola.
pub fn mono() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/JetBrainsMono/JetBrainsMono-Regular.ttf")
}
pub fn serif() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/SourceSerif4/SourceSerif4-Regular.ttf")
}
pub fn typewriter() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/CourierPrime/CourierPrime-Regular.ttf")
}
pub fn comic() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/ComicNeue/ComicNeue-Regular.ttf")
}
pub fn script() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/Caveat/Caveat-Variable.ttf")
}
fn signs() -> &'static [u8] {
    haiku_sistema::grande!("../../../fonts/DejaVu/Segni.ttf")
}

/// Le famiglie di HaikuOS: larghe quanto quelle per cui i siti sono disegnati (Arial, Times New
/// Roman, Georgia, Courier New, Verdana), poi simboli ed emoji per i segni che mancano.
pub static SYSTEM: Faces = Faces(&[
    Family {
        names: &["sans-serif", "arial", "helvetica", "helvetica neue", "segoe ui", "tahoma", "liberation sans", "arimo"],
        files: &[
            (400, 400, false, || haiku_sistema::grande!("../../../fonts/Liberation/Sans-Regular.ttf")),
            (700, 700, false, || haiku_sistema::grande!("../../../fonts/Liberation/Sans-Bold.ttf")),
            (400, 400, true, || haiku_sistema::grande!("../../../fonts/Liberation/Sans-Italic.ttf")),
            (700, 700, true, || haiku_sistema::grande!("../../../fonts/Liberation/Sans-BoldItalic.ttf")),
        ],
    },
    Family {
        names: &["serif", "times new roman", "times", "liberation serif", "tinos"],
        files: &[
            (400, 400, false, || haiku_sistema::grande!("../../../fonts/Liberation/Serif-Regular.ttf")),
            (700, 700, false, || haiku_sistema::grande!("../../../fonts/Liberation/Serif-Bold.ttf")),
            (400, 400, true, || haiku_sistema::grande!("../../../fonts/Liberation/Serif-Italic.ttf")),
            (700, 700, true, || haiku_sistema::grande!("../../../fonts/Liberation/Serif-BoldItalic.ttf")),
        ],
    },
    Family {
        names: &["system-ui", "-apple-system", "blinkmacsystemfont", "ui-sans-serif", "ui-rounded", "inter"],
        files: &[(100, 900, false, || haiku_sistema::grande!("../../../fonts/Inter/Inter-Pagine.ttf"))],
    },
    Family { names: &["monospace", "ui-monospace", "sfmono-regular", "menlo", "monaco", "consolas", "jetbrains mono"], files: &[(400, 400, false, mono)] },
    Family { names: &["courier new", "courier", "courier prime"], files: &[(400, 400, false, typewriter)] },
    Family {
        names: &["georgia", "gelasio"],
        files: &[
            (400, 700, false, || haiku_sistema::grande!("../../../fonts/Gelasio/Gelasio-Roman.ttf")),
            (400, 700, true, || haiku_sistema::grande!("../../../fonts/Gelasio/Gelasio-Italic.ttf")),
        ],
    },
    Family { names: &["ui-serif", "source serif 4", "source serif pro"], files: &[(400, 400, false, serif)] },
    Family { names: &["verdana", "dejavu sans"], files: &[(400, 400, false, signs)] },
    Family { names: &["cursive", "comic sans ms", "comic neue"], files: &[(400, 400, false, comic)] },
    Family { names: &["fantasy", "caveat"], files: &[(400, 700, false, script)] },
    Family { names: &[], files: &[(400, 400, false, signs)] },
    Family { names: &[], files: &[(400, 400, false, || haiku_sistema::grande!("../../../fonts/Twemoji/Twemoji.ttf"))] },
]);

impl TextMeasure for Faces {
    fn families(&self) -> &'static [Family] {
        self.0
    }
    fn late(&self) -> Option<Late> {
        Some(cjk)
    }
}

/// Cinese, giapponese, coreano (WenQuanYi Micro Hei, Apache 2.0): l'sfnt di `fonts/CJK/Cjk.woff2`, scompattato
/// al primo ideogramma e una volta sola per tutto il sistema (pagine e scrivania).
pub fn cjk() -> Option<&'static [u8]> {
    static SFNT: AtomicPtr<Vec<u8>> = AtomicPtr::new(null_mut());
    let mut p = SFNT.load(Acquire);
    if p.is_null() {
        let file = haiku_sistema::grande!("../../../fonts/CJK/Cjk.woff2");
        p = Box::into_raw(Box::new(web::font::sfnt(file, 16 << 20).unwrap_or_default()));
        if let Err(primo) = SFNT.compare_exchange(null_mut(), p, AcqRel, Acquire) {
            // Sicuro: questo non è mai uscito di qui.
            drop(unsafe { Box::from_raw(p) });
            p = primo;
        }
    }
    // Sicuro: una volta messo non si toglie né si cambia più.
    unsafe { &*p }.first().map(|_| unsafe { &*p }.as_slice())
}

/// Maschera di un segno a `px` pixel per em con la penna spostata di `dx` px, solo per la parte in `seen`; `(0, 0)` è la
/// penna sulla linea di base. `None` se non c'è memoria.
pub fn mask(face: &Face, g: &Glyph, px: f32, dx: f32, seen: Rect, k: &Meter) -> Option<Mask> {
    let path = face.outline(g);
    let Some(b) = path.bounds(&[px, 0.0, 0.0, px, dx, 0.0]) else { return Some(Mask::default()) };
    let (x, y) = (-ceil(-b[0]) - 1, -ceil(-b[1]) - 1);
    let r = meet(Rect::new(x, y, ceil(b[2]) - x + 1, ceil(b[3]) - y + 1), seen);
    let (n, cost) = (r.w as usize * r.h as usize, path.cost());
    if !k.limit.room(n * 5 + cost) || !k.spend(n * 4 + cost / 16 + 1000) {
        return None;
    }
    let mut m = Raster::new(r.w as usize, r.h as usize);
    path.pour(&mut m, &[px, 0.0, 0.0, px, dx - r.x as f32, -r.y as f32]);
    Some(m.mask(r.x, r.y))
}
