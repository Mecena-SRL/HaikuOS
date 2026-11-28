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

/// Immagine RGB8 non compressa (formato PPM P6), senza copie.
#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub w: usize,
    pub h: usize,
    pub rgb: &'a [u8],
}

/// Legge un PPM binario (P6, maxval 255). `None` se il formato non torna.
pub fn parse_ppm(buf: &[u8]) -> Option<Image<'_>> {
    if buf.get(..2)? != b"P6" {
        return None;
    }
    let mut p = 2;
    let mut fields = [0usize; 3];
    for f in fields.iter_mut() {
        while buf.get(p)?.is_ascii_whitespace() {
            p += 1;
        }
        let start = p;
        while buf.get(p)?.is_ascii_digit() {
            p += 1;
        }
        *f = core::str::from_utf8(&buf[start..p]).ok()?.parse().ok()?;
    }
    if fields[2] != 255 {
        return None;
    }
    p += 1; // un solo spazio prima dei dati
    let (w, h) = (fields[0], fields[1]);
    let rgb = buf.get(p..p + w * h * 3)?;
    Some(Image { w, h, rgb })
}

/// Pixel della miniatura `i` in (x, y): ritaglio dell'immagine, spostato per ogni foto.
pub fn sample(img: &Image, i: usize, x: usize, y: usize) -> u32 {
    let sx = (x + i * 13) % img.w;
    let sy = y.min(img.h - 1);
    let k = (sy * img.w + sx) * 3;
    let (r, g, b) = (img.rgb[k] as u32, img.rgb[k + 1] as u32, img.rgb[k + 2] as u32);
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

/// Disegna la griglia di miniature a (x0, y0) con passo (sx, sy). Con `img`, le miniature sono foto reali.
pub fn draw_grid<P: Pixel>(c: &mut Canvas<P>, b: &Browser, img: Option<&Image>, x0: usize, y0: usize, sx: usize, sy: usize) {
    for i in 0..b.count {
        let (gx, gy) = (x0 + (i % COLS) * sx, y0 + (i / COLS) * sy);
        let sel = i == b.sel;
        for y in 0..THUMB_H {
            for x in 0..THUMB_W {
                let v = match img {
                    Some(im) => sample(im, i, x, y),
                    None => gradient(i as u8, x, y),
                };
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
    fn parses_ppm() {
        let buf = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06";
        let im = parse_ppm(buf).unwrap();
        assert_eq!((im.w, im.h), (2, 1));
        assert_eq!(sample(&im, 0, 1, 0), 0xFF04_0506);
        assert!(parse_ppm(b"P5\n1 1\n255\n\x00").is_none());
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
