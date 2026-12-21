//! Superficie RGB a 32 bit che implementa `Canvas`. Con `ink` impostato, ogni primitiva usa quel
//! colore invece del token: così `vfont` e le primitive di `gui` disegnano i colori della pagina.

use haiku_gui::layout::Rect;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;

pub struct RgbSurface<'a> {
    pub buf: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    /// Colore 0xRRGGBB che sostituisce i token; `None` = colori della bibbia grafica.
    pub ink: Option<u32>,
    /// Opacità dell'inchiostro (0..=255).
    pub alpha: u8,
    /// Area di ritaglio.
    pub clip: Rect,
}

impl<'a> RgbSurface<'a> {
    pub fn new(buf: &'a mut [u32], w: i32, h: i32) -> Self {
        Self { buf, w, h, ink: None, alpha: 255, clip: Rect::new(0, 0, w, h) }
    }

    fn color(&self, t: Tok) -> u32 {
        self.ink.unwrap_or_else(|| t.rgb())
    }

    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        self.buf[(y * self.w + x) as usize]
    }

    fn clipped(&self, r: Rect) -> Option<Rect> {
        let c = self.clip;
        let x0 = r.x.max(c.x).max(0);
        let y0 = r.y.max(c.y).max(0);
        let x1 = (r.x + r.w).min(c.x + c.w).min(self.w);
        let y1 = (r.y + r.h).min(c.y + c.h).min(self.h);
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    pub fn mix(&mut self, x: i32, y: i32, a: u32, c: u32) {
        let i = (y * self.w + x) as usize;
        let d = self.buf[i];
        let ch = |s: u32| -> u32 {
            let (cs, ds) = ((c >> s) & 255, (d >> s) & 255);
            ((cs * a + ds * (255 - a)) / 255) << s
        };
        self.buf[i] = ch(16) | ch(8) | ch(0);
    }
}

impl RgbSurface<'_> {
    /// Disegna `img` scalata nel rettangolo `r` (campionamento al più vicino), con alfa e ritaglio.
    pub fn draw_image(&mut self, r: Rect, img: &web::image::Image) {
        let Some(c) = self.clipped(r) else { return };
        if r.w <= 0 || r.h <= 0 || img.width == 0 || img.height == 0 {
            return;
        }
        for y in c.y..c.y + c.h {
            let sy = ((y - r.y) as u64 * img.height as u64 / r.h as u64) as u32;
            for x in c.x..c.x + c.w {
                let sx = ((x - r.x) as u64 * img.width as u64 / r.w as u64) as u32;
                let p = img.get(sx.min(img.width - 1), sy.min(img.height - 1));
                let a = p >> 24;
                if a == 255 {
                    self.buf[(y * self.w + x) as usize] = p & 0x00ff_ffff;
                } else if a > 0 {
                    self.mix(x, y, a, p & 0x00ff_ffff);
                }
            }
        }
    }
}

impl Canvas for RgbSurface<'_> {
    fn rich(&self) -> bool {
        true
    }

    fn smooth(&self) -> bool {
        true
    }

    fn fill(&mut self, r: Rect, t: Tok) {
        let Some(r) = self.clipped(r) else { return };
        let c = self.color(t);
        if self.alpha == 255 {
            for y in r.y..r.y + r.h {
                let row = (y * self.w) as usize;
                self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(c);
            }
        } else {
            let a = self.alpha as u32;
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    self.mix(x, y, a, c);
                }
            }
        }
    }

    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        self.vtext(x, y, 12, s, t);
    }

    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        let c = self.clip;
        if x < c.x.max(0) || y < c.y.max(0) || x >= (c.x + c.w).min(self.w) || y >= (c.y + c.h).min(self.h) {
            return;
        }
        let a = a as u32 * self.alpha as u32 / 255;
        let col = self.color(t);
        self.mix(x, y, a, col);
    }
}
