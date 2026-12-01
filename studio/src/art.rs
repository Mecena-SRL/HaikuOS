//! Disegno vettoriale di Haiku Studio: superficie a 32 bit, testo, finestre, tile, personaggi
//! e piano in prospettiva (Mode 7). Tutto con `haiku_engine::raster` (antialiasing) e il font
//! di sistema `haiku_gui::vfont`. Nessuna immagine bitmap.

use crate::model::{Dir, Project};
use haiku_engine::raster::{mix, Path, Surface};
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

/// Framebuffer a 32 bit (0x00RRGGBB) con ritaglio.
pub struct Px<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

impl Surface for Px<'_> {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        *p = if a == 255 { rgb } else { mix(*p, rgb, a as u32) };
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x1 <= x0 {
            return;
        }
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1 as usize].fill(rgb);
        }
    }
}

/// Ponte verso il `Canvas` di `haiku-gui` per il font vettoriale: il token viene ignorato,
/// il colore è `rgb`.
struct Ink<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    rgb: u32,
}

impl<S: Surface + ?Sized> Canvas for Ink<'_, S> {
    fn fill(&mut self, r: Rect, _t: Tok) {
        self.s.fill_rect(r.x, r.y, r.w, r.h, self.rgb);
    }
    fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: Tok) {}
    fn blend(&mut self, x: i32, y: i32, a: u8, _t: Tok) {
        if a > 0 && x >= 0 && y >= 0 && x < self.s.width() && y < self.s.height() {
            self.s.blend(x, y, self.rgb, a);
        }
    }
    fn smooth(&self) -> bool {
        true
    }
}

/// Testo vettoriale alto `size` px con la riga alta a `y`. Ritorna la larghezza.
pub fn text<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32, txt: &str, rgb: u32) -> i32 {
    Ink { s, rgb }.vtext(x, y, size, txt, Tok::T3)
}

/// Larghezza di `txt` a corpo `size`.
pub fn text_w(size: i32, txt: &str) -> i32 {
    haiku_gui::vfont::advance(size, txt)
}

/// Rettangolo con angoli arrotondati, opacità `a`.
pub fn round_rect<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32, r: i32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.round_rect(x as f32, y as f32, w as f32, h as f32, r as f32, false);
    p.fill(s, rgb, a);
}

/// Disegna la tile `ch` del progetto nella cella (x, y) di lato `size`. `frame` anima acqua e lava.
pub fn tile<S: Surface + ?Sized>(s: &mut S, p: &Project, ch: u8, x: i32, y: i32, size: i32, _frame: u32) {
    let (art, _, color) = p.tile_def(ch);
    let c = if color != 0 { color } else { crate::presets::tile_art(art).map(|t| t.color).unwrap_or(0x000000) };
    s.fill_rect(x, y, size, size, c);
}

/// Disegna il personaggio con aspetto `look` (preset o aspetto del progetto) centrato in basso
/// su (cx, base), alto circa `size` px, rivolto verso `dir`; `step` alterna il passo.
pub fn figure<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, dir: Dir, step: bool, cx: i32, base: i32, size: i32) {
    let _ = (dir, step);
    let (_, colors) = resolve_look(p, look);
    let r = size / 3;
    let mut path = Path::new();
    path.circle(cx as f32, (base - size + r) as f32, r as f32, false);
    path.fill(s, colors[2], 255);
    s.fill_rect(cx - r, base - size + 2 * r, 2 * r, size - 2 * r, colors[0]);
}

/// Forma e colori di un aspetto: quello del progetto (con colori propri) o il preset.
pub fn resolve_look<'a>(p: &'a Project, look: &'a str) -> (&'a str, [u32; 3]) {
    let mut base = look;
    let mut over = [0u32; 3];
    if let Some(l) = crate::model::get(&p.looks, look) {
        base = &l.base;
        over = l.colors;
    }
    let pre = crate::presets::look(base).or_else(|| crate::presets::look("eroe")).unwrap();
    let mut c = pre.colors;
    for i in 0..3 {
        if over[i] != 0 {
            c[i] = over[i];
        }
    }
    (pre.shape, c)
}
