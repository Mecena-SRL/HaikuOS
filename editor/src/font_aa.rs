//! Testo antialias: atlante di glifi Inter 13 px (ASCII 32..=126), generato offline da
//! `editor/assets/inter13.bin`. Ogni glifo: 1 byte di avanzamento + cella 12x14 di alfa.

use crate::gui::{Canvas, Pixel};

const DATA: &[u8] = include_bytes!("../assets/inter13.bin");
const CW: usize = 12;
const CH: usize = 14;
const REC: usize = 1 + CW * CH;

fn record(c: u8) -> &'static [u8] {
    let i = if (32..=126).contains(&c) { (c - 32) as usize } else { 0 };
    &DATA[i * REC..(i + 1) * REC]
}

/// Larghezza in pixel di `s`.
pub fn width(s: &str) -> usize {
    s.bytes().map(|c| record(c)[0] as usize).sum()
}

/// Miscela `fg` su `bg` con alfa `a` (0..=255), canale per canale.
fn mix(bg: u32, fg: u32, a: u32) -> u32 {
    let ch = |s: u32| {
        let b = bg >> s & 0xFF;
        let f = fg >> s & 0xFF;
        (b * (255 - a) + f * a) / 255
    };
    0xFF00_0000 | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Disegna `s` a (x, y), primo pixel della riga alta del carattere, su fondo `bg`.
pub fn text<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, s: &str, fg: u32, bg: u32) {
    let mut pen = x;
    for b in s.bytes() {
        let r = record(b);
        for row in 0..CH {
            for col in 0..CW {
                let a = r[1 + row * CW + col] as u32;
                if a != 0 {
                    c.rect(pen + col, y + row, 1, 1, mix(bg, fg, a));
                }
            }
        }
        pen += r[0] as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_endpoints_and_width() {
        assert_eq!(mix(0xFF000000, 0xFFFFFFFF, 0), 0xFF000000);
        assert_eq!(mix(0xFF000000, 0xFFFFFFFF, 255), 0xFFFFFFFF);
        assert!(width("HAIKU") > width("HA"));
    }
}
