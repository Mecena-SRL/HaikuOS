//! Widget immediate-mode minimi: pulsante con etichetta centrata. Senza heap.

use crate::font::{text, ADVANCE, LINE};
use crate::gui::{Canvas, Pixel};

pub const BUTTON_BG: u32 = 0xFF3A3A4E;
pub const BUTTON_ACTIVE: u32 = 0xFF2B6CB0;
pub const TEXT_COLOR: u32 = 0xFFFFFFFF;

/// Disegna un pulsante `x,y,w,h` con `label` centrata. `active` lo evidenzia.
pub fn button<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, label: &str, active: bool) {
    c.rect(x, y, w, h, if active { BUTTON_ACTIVE } else { BUTTON_BG });
    c.frame(x, y, w, h, TEXT_COLOR);
    let tw = label.len() * ADVANCE;
    let tx = x + w.saturating_sub(tw) / 2;
    let ty = y + h.saturating_sub(LINE - 1) / 2;
    text(c, tx, ty, label, TEXT_COLOR);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_has_frame_and_fill() {
        let mut buf = [0u32; 20 * 10];
        {
            let mut c = Canvas { px: &mut buf, w: 20, h: 10 };
            button(&mut c, 0, 0, 20, 10, "OK", true);
        }
        assert_eq!(buf[0], TEXT_COLOR); // bordo
        assert_eq!(buf[5 * 20 + 5], BUTTON_ACTIVE); // interno
    }
}
