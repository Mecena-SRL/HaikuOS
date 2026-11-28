//! iPhoto (primo passo): libreria di miniature procedurali, selezione a griglia,
//! regolazione di luminosità per canale. Senza heap, senza decoder (per ora).

use crate::gui::{Canvas, Pixel};

pub const THUMB_W: usize = 96;
pub const THUMB_H: usize = 64;
pub const COLS: usize = 4;

/// Pixel di una miniatura procedurale `i` in (x, y).
pub fn gradient(i: u8, x: usize, y: usize) -> u32 {
    let r = (x * 255 / (THUMB_W - 1)) as u32;
    let g = (y * 255 / (THUMB_H - 1)) as u32;
    let b = (i as u32 * 47) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// Luminosità per canale, con saturazione a 0..=255. Alpha invariato.
pub fn adjust(px: u32, bright: i16) -> u32 {
    let ch = |s: u32| ((s as i32 + bright as i32).clamp(0, 255)) as u32;
    (px & 0xFF00_0000) | (ch(px >> 16 & 0xFF) << 16) | (ch(px >> 8 & 0xFF) << 8) | ch(px & 0xFF)
}

/// Stato della vista: selezione nella griglia e luminosità della foto scelta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Browser {
    pub count: usize,
    pub sel: usize,
    pub bright: i16,
}

impl Browser {
    pub fn new(count: usize) -> Self {
        Self { count, sel: 0, bright: 0 }
    }

    /// Sposta la selezione di (dx, dy) nella griglia, senza uscire dalla libreria.
    pub fn move_sel(&mut self, dx: i8, dy: i8) {
        if self.count == 0 {
            return;
        }
        let (c, r) = ((self.sel % COLS) as i32 + dx as i32, (self.sel / COLS) as i32 + dy as i32);
        let c = c.clamp(0, COLS as i32 - 1) as usize;
        let r = r.max(0) as usize;
        self.sel = (r * COLS + c).min(self.count - 1);
    }

    pub fn brighter(&mut self, d: i16) {
        self.bright = (self.bright + d).clamp(-128, 127);
    }
}

/// Disegna la griglia di miniature a (x0, y0) con passo (sx, sy); la selezione ha cornice gialla.
pub fn draw_grid<P: Pixel>(c: &mut Canvas<P>, b: &Browser, x0: usize, y0: usize, sx: usize, sy: usize) {
    for i in 0..b.count {
        let (gx, gy) = (x0 + (i % COLS) * sx, y0 + (i / COLS) * sy);
        let sel = i == b.sel;
        for y in 0..THUMB_H {
            for x in 0..THUMB_W {
                let v = gradient(i as u8, x, y);
                let v = if sel { adjust(v, b.bright) } else { v };
                c.rect(gx + x, gy + y, 1, 1, v);
            }
        }
        if sel {
            c.frame(gx, gy, THUMB_W, THUMB_H, crate::theme::CORAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_clamps_and_keeps_alpha() {
        assert_eq!(adjust(0xFF_10_20_30, 300), 0xFF_FF_FF_FF);
        assert_eq!(adjust(0xFF_10_20_30, -300), 0xFF_00_00_00);
        assert_eq!(adjust(0x80_00_00_00, 5) >> 24, 0x80);
    }

    #[test]
    fn selection_stays_in_grid() {
        let mut b = Browser::new(6);
        b.move_sel(-1, 0);
        assert_eq!(b.sel, 0);
        b.move_sel(3, 1);
        assert_eq!(b.sel, 5); // ultima foto, nessuna uscita
        b.move_sel(0, -1);
        assert_eq!(b.sel, 1);
    }
}
