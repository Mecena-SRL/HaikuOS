//! Ciò che il kernel dice: va sul seriale e, se c'è, sullo schermo, dove si può leggere e fotografare.
use core::fmt::{self, Arguments, Write};
use core::ptr::addr_of_mut;

use crate::board::{self, Fb};

#[path = "../../x86/kernel/src/font.rs"]
mod font;

// Inchiostro, verde e rosso di docs/manuale-design.md.
const PAPER: u32 = 0x1B_2A41;
const INK: u32 = 0xEE_F2F6;
const GOOD: u32 = 0x0F_7768;
const BAD: u32 = 0xC0_3A20;

/// Lo schermo: quanti punti fa un punto dei caratteri, e dove va il prossimo.
struct Page {
    fb: Fb,
    zoom: usize,
    x: usize,
    y: usize,
}

static mut PAGE: Option<Page> = None;

fn page() -> Option<&'static mut Page> {
    // SAFETY: scrive solo il core 0; chi gestisce un errore non torna, o non era a metà di una riga.
    unsafe { (*addr_of_mut!(PAGE)).as_mut() }
}

impl Page {
    fn row(&self) -> usize {
        (font::GLYPH_H + 2) * self.zoom
    }

    /// Le righe stanno nella metà alta: finite quelle, si ricomincia da sopra.
    fn put(&mut self, c: u8) {
        let step = font::ADVANCE * self.zoom;
        if c == b'\n' || self.x + step > self.fb.w {
            (self.x, self.y) = (0, self.y + self.row());
            if self.y + self.row() > self.fb.h / 2 {
                self.y = 0;
            }
            self.paint(PAPER);
        }
        if c == b'\n' {
            return;
        }
        for (r, bits) in font::glyph(c).iter().enumerate() {
            for col in (0..font::GLYPH_W).filter(|col| bits >> (font::GLYPH_W - 1 - col) & 1 == 1) {
                self.fb.rect(self.x + col * self.zoom, self.y + (r + 1) * self.zoom, self.zoom, self.zoom, INK);
            }
        }
        self.x += step;
    }

    fn paint(&self, rgb: u32) {
        self.fb.rect(0, self.y, self.fb.w, self.row(), rgb);
    }
}

/// Da qui in poi si scrive anche su `fb`. Lo sfondo blu dice che il kernel è partito.
pub fn init(fb: Option<Fb>) {
    if let Some(fb) = fb {
        fb.rect(0, 0, fb.w, fb.h, PAPER);
        unsafe { PAGE = Some(Page { fb, zoom: (fb.w / 400).max(1), x: 0, y: 0 }) };
    }
}

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        // Lettere accentate e simili: i caratteri dello schermo non le hanno.
        for c in s.chars().map(|c| if c.is_ascii() { c as u8 } else { b'\'' }) {
            // Prima lo schermo: se il seriale si blocca, qualcosa si è già letto.
            if let Some(p) = page() {
                p.put(c);
            }
            board::putc(c);
        }
        Ok(())
    }
}

/// Una riga.
pub fn say(line: Arguments) {
    let _ = Out.write_fmt(format_args!("{line}\n"));
}

/// L'esito di una prova: su verde se è riuscita, su rosso se no.
pub fn report(ok: bool, line: Arguments) {
    if let Some(p) = page() {
        p.paint(if ok { GOOD } else { BAD });
    }
    say(format_args!("[{}] {line}", if ok { "ok" } else { "ERRORE" }));
}

/// Un numero sotto le righe, sempre nello stesso posto; `None` lo toglie.
#[cfg(feature = "flo")]
pub fn mark(n: Option<u32>) {
    if let Some(p) = page() {
        let back = (p.x, p.y);
        (p.x, p.y) = (0, p.fb.h / 2);
        p.fb.rect(0, p.y, 8 * font::ADVANCE * p.zoom, p.row(), PAPER);
        if let Some(n) = n {
            (0..8).rev().for_each(|i| p.put(b"0123456789abcdef"[(n >> (4 * i) & 15) as usize]));
        }
        (p.x, p.y) = back;
    }
}
